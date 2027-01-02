//! The Sidebar Pages smoke check (S2b) in a real headless Chromium: the
//! very driver the hub runs in a sandbox, here run by a stand-in for the
//! sandbox (`LocalExec`) on the machine the tests run on, which is itself a
//! cloud sandbox. A clean page passes at 390px and 1280px in standards
//! mode, as does one built on the kit (`ui`, `charts`, `<pill-icon>`) and
//! one that throws as it is torn down; a page that throws only on a phone
//! is refused naming 390px; an unhandled rejection, a page that never says
//! it is ready, one that forges the report, one that hangs the browser
//! after it says it is ready and one that leaves for another document
//! (before its load or after) are all refused; and nothing a page asks for
//! reaches a live listener on loopback, over TCP or (WebRTC) UDP. A page
//! that keeps state in `localStorage` and `sessionStorage` passes, with S5a's
//! own key rule, quotas and throws (`frame.ts`); `<html>` carries S3's marks
//! for each width; and what a page hides from its own `error` listeners, or
//! throws in a frame of its own, is still caught by V8. An SDK call the
//! app's bridge refuses (`pill.store.subscribe` with no callback, a bad
//! `menu`, `confirm`, `export.csv` or `clipboard.write`) is refused in the
//! bridge's own words, and the SDK's forgiving forms pass.
//!
//! Needs `node` and Chromium (`google-chrome`, `chromium` or Playwright's).
//! Without them each test says so and passes, unless `PILL_SMOKE_E2E=1`,
//! where they must be there.
//!
//! Run with `cargo test -p pill-hub --test sidebar_page_smoke`.

use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use pill_hub::sidebar_page_actions::{smoke_check, BoxFut, SmokeCheck, SmokeView, SMOKE_WIDTHS};
use pill_hub::sidebar_page_smoke::{Ran, SandboxSmoke, SmokeExec, LAUNCH_MS, PER_WIDTH, RELAUNCH_MS};
use pill_proto::{Reaching, SandboxProvider};
use serde_json::json;
use tokio::io::AsyncWriteExt;

/// One check at a time within a process, as the checks are timed: all of
/// them under `cargo test`, which runs this file's tests in one process.
/// `cargo nextest` runs each test in a process of its own, where this lock
/// holds nothing back: there the `chromium-smoke` test group
/// (`.config/nextest.toml`, `max-threads = 2`) lets two run at once.
static ONE_AT_A_TIME: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

async fn one_at_a_time() -> tokio::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.get_or_init(|| tokio::sync::Mutex::new(())).lock().await
}

/// The most a check that ends by itself may take here: the preflight's
/// browser start and the page's, each as slow as the driver allows, then
/// both widths' whole wait. Two slow but legal cold starts on a loaded
/// machine never fail it; a check that does not end does.
const ENDS_WITHIN: Duration = Duration::from_millis(LAUNCH_MS + RELAUNCH_MS).saturating_add(PER_WIDTH.saturating_mul(2));

/// The sandbox, stood in for by this machine: the driver's command run
/// here as it is run there, with the bundle on its stdin. Without `netns`,
/// the driver is told not to start Chromium in a network namespace of its
/// own, so what the browser itself blocks is shown alone.
struct LocalExec {
    netns: bool,
    /// The browser the driver is told to try first (`PILL_SMOKE_CHROMIUM`).
    chromium: Option<String>,
}

fn local() -> Arc<LocalExec> {
    Arc::new(LocalExec { netns: true, chromium: None })
}

fn local_with(netns: bool) -> Arc<LocalExec> {
    Arc::new(LocalExec { netns, chromium: None })
}

impl SmokeExec for LocalExec {
    fn providers(self: Arc<Self>) -> BoxFut<Result<Vec<SandboxProvider>, String>> {
        Box::pin(async {
            Ok(vec![serde_json::from_value(json!({ "id": "sbx_01JD0000000000000000000001", "name": "Local", "kind": "custom", "plugin": "/bin/sh", "added_at": 0, "use_for_heavy_jobs": true, "capabilities": { "isolated": true } })).unwrap()])
        })
    }

    fn create(self: Arc<Self>, _provider: SandboxProvider) -> BoxFut<Result<String, String>> {
        Box::pin(async { Ok("local".to_owned()) })
    }

    fn exec(self: Arc<Self>, _provider: SandboxProvider, _sandbox: String, argv: Vec<String>, stdin: Vec<u8>, within: Duration) -> BoxFut<Result<Ran, String>> {
        Box::pin(async move {
            let mut child = tokio::process::Command::new(&argv[0])
                .args(&argv[1..])
                .envs(if self.netns { vec![] } else { vec![("PILL_SMOKE_NETNS", "0")] })
                .envs(self.chromium.iter().map(|bin| ("PILL_SMOKE_CHROMIUM", bin.as_str())))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .map_err(|err| err.to_string())?;
            let mut input = child.stdin.take().unwrap();
            input.write_all(&stdin).await.map_err(|err| err.to_string())?;
            drop(input);
            let out = tokio::time::timeout(within, child.wait_with_output()).await.map_err(|_| "timed out".to_owned())?.map_err(|err| err.to_string())?;
            Ok((out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned()))
        })
    }

    fn destroy(self: Arc<Self>, _provider: SandboxProvider, _sandbox: String) -> BoxFut<Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

fn required() -> bool {
    std::env::var("PILL_SMOKE_E2E").is_ok_and(|v| v == "1")
}

/// A bundle run at both widths in Chromium: None (the test passes, said)
/// when this machine has no browser to run it in and none is required.
async fn run(html: &str) -> Option<(Vec<SmokeView>, Duration)> {
    run_on(local(), html).await
}

async fn run_on(exec: Arc<LocalExec>, html: &str) -> Option<(Vec<SmokeView>, Duration)> {
    run_at(exec, html, 2, SMOKE_WIDTHS.to_vec()).await
}

async fn run_at(exec: Arc<LocalExec>, html: &str, kit: u32, widths: Vec<u32>) -> Option<(Vec<SmokeView>, Duration)> {
    let started = Instant::now();
    match SandboxSmoke::new(exec).views(html.to_owned(), kit, widths, Reaching::default()).await {
        Ok(views) => Some((views, started.elapsed())),
        Err(why) if !required() => {
            eprintln!("skipped: no browser to smoke check in here ({why}); set PILL_SMOKE_E2E=1 to require one");
            None
        }
        Err(why) => panic!("the smoke check could not run here: {why}"),
    }
}

fn at(views: &[SmokeView], width: u32) -> &SmokeView {
    views.iter().find(|v| v.width == width).unwrap_or_else(|| panic!("no view at {width}px: {views:?}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clean_page_passes_at_both_widths_in_standards_mode() {
    let _one = one_at_a_time().await;
    let page = r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Clean</title><style>main{padding:8px}</style></head>
<body><main class="u-page"><h1>Hello</h1><ul id="rows"></ul></main>
<script>
  if (document.compatMode !== "CSS1Compat") throw new Error("quirks mode: " + document.compatMode);
  if (typeof window.pill !== "object" || Object.isFrozen(window.pill) !== true) throw new Error("no pill");
  pill.data.list("items", {}).then((rows) => { for (const r of rows) document.getElementById("rows").append(String(r)); });
  pill.store.get("k").then((e) => e.value === null || boom());
  pill.route.get().then((r) => Object.keys(r));
  pill.data.subscribe("items", {}, () => {})();
  pill.ready();
</script></body></html>"#;
    let Some((views, took)) = run(page).await else { return };
    assert!(at(&views, 390).ready && at(&views, 390).errors.is_empty(), "{views:?}");
    assert!(at(&views, 1280).ready && at(&views, 1280).errors.is_empty(), "{views:?}");
    assert!(took < ENDS_WITHIN, "a page that says it is ready is let go: {took:?}, not within {ENDS_WITHIN:?}");
    let passed = smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap();
    assert_eq!(passed["smoke"], "passed", "{passed}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_throws_only_on_a_phone_is_refused_at_390px() {
    let _one = one_at_a_time().await;
    let page = r#"<!doctype html><html><head></head><body><main>x</main><script>
  if (window.innerWidth < 600) throw new Error("narrow boom");
  pill.ready();
</script></body></html>"#;
    let Some((views, _)) = run(page).await else { return };
    let phone = at(&views, 390);
    assert!(!phone.ready && phone.errors.iter().any(|e| e.contains("narrow boom")), "{views:?}");
    let desk = at(&views, 1280);
    assert!(desk.ready && desk.errors.is_empty(), "{views:?}");
    let why = smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap_err();
    assert!(why.contains("390px") && why.contains("narrow boom"), "{why}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unhandled_rejection_is_refused() {
    let _one = one_at_a_time().await;
    let page = r#"<!doctype html><html><head></head><body><script>
  Promise.reject(new Error("async boom"));
  pill.ready();
</script></body></html>"#;
    let Some((views, _)) = run(page).await else { return };
    for width in SMOKE_WIDTHS {
        assert!(at(&views, width).errors.iter().any(|e| e.contains("async boom")), "{views:?}");
    }
    let why = smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap_err();
    assert!(why.contains("async boom"), "{why}");
}

/// Views Hardening W1: the `Links` View's crash (`pill.store.subscribe`
/// with a key and no callback) and every call S3's bridge refuses fail the
/// smoke check as they fail in the app, each told in the bridge's words;
/// the SDK's forgiving forms pass, as they run in the app.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sdk_call_the_app_refuses_is_refused_and_its_forgiving_forms_pass() {
    let _one = one_at_a_time().await;
    for (call, said) in [
        (r#"pill.store.subscribe("links_v1");"#, "pill: store.subscribe needs a callback"),
        (r#"pill.store.subscribe({ scope: "member" });"#, "pill: store.subscribe needs a callback"),
        (r#"pill.route.subscribe();"#, "pill: route.subscribe needs a callback"),
        (r#"pill.auth.subscribe("github", { scope: "page" });"#, "pill: auth.subscribe needs a callback"),
        (r#"pill.contract.subscribe("tasks");"#, "pill: contract.subscribe needs a callback"),
        (r#"pill.menu([]);"#, "pill.menu: expected a list of 1 to 40 menu items"),
        (r#"pill.menu({ items: [{ id: "a" }] });"#, "pill.menu: expected a menu item label"),
        (r#"pill.badge.set({ count: 1, icon: "check-circle" });"#, "pill.badge.set: expected `icon` as one of the 27 sidebar icons (layout-dashboard,"),
        (r#"pill.menu({ items: [{ id: "a", label: "Archive" }], anchor: document.querySelector("main") });"#, "pill: menu takes plain data (DataCloneError"),
        (r#"pill.confirm({ body: "no title" });"#, "pill.confirm: expected a title"),
        (r#"pill.export.csv({ filename: "x.csv", rows: "a,b" });"#, "pill.export.csv: expected `rows`"),
        (r#"pill.export.csv({ filename: "x.csv", rows: [{}] });"#, "pill.export.csv: expected `rows`"),
        (r#"pill.data.list("items", { fields: [] });"#, "pill.data.list: expected `fields`"),
        (r#"pill.data.subscribe("items", { fields: [] }, () => {});"#, "pill.data.subscribe: expected `fields`"),
        (r#"pill.data.subscribe("items", { feilds: ["id"] }, () => {});"#, "pill.data.subscribe: expected options with only"),
        (r#"pill.clipboard.write("");"#, "pill.clipboard.write: expected text"),
        (r#"pill.store.set("k", 1, { expectedRev: "3" });"#, "pill.store.set: expected `expectedRev` as a revision number"),
        (r#"pill.store.get("k", { scop: "member" });"#, "pill.store.get: expected options with only `scope` (not `scop`)"),
        (r#"pill.open("thr_1");"#, "pill.open: expected { kind, id }"),
        (r#"pill.toast("");"#, "pill.toast: expected a message"),
        (r#"pill.route.set({ "a b": 1 });"#, "pill.route.set: expected route keys"),
        (r#"pill.select({ options: [] });"#, "pill.select: expected 1 to 500 options"),
        (r#"pill.auth.status("GitHub");"#, "pill.auth.status: expected a provider"),
        (r#"(async () => { await pill.menu("nope"); })();"#, "pill.menu: expected"),
        // What the frame's port cannot clone (Review 1 P2-2).
        (r#"pill.menu([{ id: "a", label: "Archive", onSelect() {} }]);"#, "pill: menu takes plain data (DataCloneError"),
        (r#"pill.store.set("state", { open: true, onChange: () => {} });"#, "pill: store.set takes plain data (DataCloneError"),
        // A feed's options the port cannot clone throw at once, as `frame.ts`'s `send` does.
        (r#"pill.data.subscribe("items", { filter: (r) => r.open }, () => {});"#, "DataCloneError"),
        (r#"pill.store.subscribe("links_v1", () => {}, { scope: () => "member" });"#, "DataCloneError"),
        // `pill.data` reads the app host's collections alone: a list rejects,
        // and a feed's callback is told (a page that reads it as rows throws).
        (r#"pill.data.list("tasks");"#, "pill.data reads projects, outcomes, items"),
        (r#"pill.data.subscribe("tasks", (rows) => rows.forEach(() => {}));"#, "forEach"),
    ] {
        // The call in a script of its own: a throw ends that script alone, and the page still says it is ready.
        let page = format!("<!doctype html><html><head></head><body><main>x</main><script>\n  {call}\n</script><script>pill.ready();</script></body></html>");
        let Some((views, _)) = run(&page).await else { return };
        for width in SMOKE_WIDTHS {
            assert!(at(&views, width).errors.iter().any(|e| e.contains(said)), "{call} at {width}px: {views:?}");
        }
        let why = smoke_check(&SandboxSmoke::new(local()), &page, 2, &Reaching::default()).await.unwrap_err();
        assert!(why.contains(said), "{call}: {why}");
    }
    // Every other feed's malformed arguments, told to a callback that ignores
    // them: one page, since each page is a browser of its own.
    let page = r#"<!doctype html><html><head></head><body><main>x</main><script>
  pill.actions.subscribe("", () => {});
  pill.store.subscribe("links_v1", () => {}, { scope: "everyone" });
  pill.auth.subscribe("Git Hub", () => {});
  pill.contract.subscribe("Tasks", () => {});
  pill.ready();
</script></body></html>"#;
    let Some((views, _)) = run(page).await else { return };
    for width in SMOKE_WIDTHS {
        for said in ["pill.actions.subscribe: expected an action name", "pill.store.subscribe: expected `scope`", "pill.auth.subscribe: expected a provider", "pill.contract.subscribe: expected a slot's name"] {
            assert!(at(&views, width).errors.iter().any(|e| e.contains(said)), "{said} at {width}px: {views:?}");
        }
    }
    // What the app takes, the forgiving forms with it, passes.
    let page = r#"<!doctype html><html><head></head><body><main>x</main><script>
  const boom = (why) => { throw new Error(why); };
  pill.store.subscribe("links_v1", () => {})();
  pill.store.subscribe(() => {}, { scope: "member" })();
  pill.auth.subscribe("github", () => {})();
  pill.contract.subscribe("tasks", () => {})();
  pill.data.subscribe("items", { fields: ["id", "body"], filter: { state: "open" }, limit: 5 }, () => {})();
  pill.data.subscribe("items", null, () => {})();
  pill.data.subscribe("items", () => {})();
  const told = [];
  pill.data.subscribe("tasks", {}, (v) => told.push(v));
  Promise.all([
    // A trailing callback `frame.ts` never forwards is never looked at.
    pill.menu([{ id: "a", label: "Archive" }], () => {}),
    pill.data.list("items", { limit: 5 }, () => {}),
    pill.menu({ items: [{ id: "a", label: "Archive" }], anchor: { x: 1, y: 2 } }),
    pill.menu([{ id: "a", label: "Archive", danger: true }]),
    pill.confirm({ title: "Delete?", confirmLabel: "Delete", danger: true }),
    pill.export.csv({ filename: "links.csv", rows: [{ url: "a", n: 1 }, { url: "b", tag: "x" }] }),
    pill.export.csv({ filename: "links.csv", rows: [["url"], ["a"]] }),
    pill.clipboard.write("links_v1 as text"),
    pill.store.get("links_v1"),
    pill.store.set("links_v1", [], { expectedRev: 0 }),
    pill.auth.status("github"),
    pill.contract.call("tasks", "list"),
    pill.contract.call("Bad Slot", "list"),
    pill.toast("Saved", { label: "Undo" }),
    pill.contract.call("tasks", "list", { filter: () => true }),
    pill.data.list("items", { fields: ["id", "body"], limit: 5 }),
  ]).then((all) => new Promise((ok) => setTimeout(() => ok(all), 50))).then(([, rows, m, , ok, , , copied, entry, , auth, read, bad, , unclonable]) => {
    if (!Array.isArray(rows) || told.length !== 1 || !/^pill\.data reads /.test(told[0].error.message)) boom("data " + JSON.stringify([rows, told]));
    if (unclonable.ok !== false || unclonable.code !== "invalid") boom("contract unclonable " + JSON.stringify(unclonable));
    if (m !== null || ok !== false || copied !== true) boom("answers " + JSON.stringify([m, ok, copied]));
    if (entry.value !== null || entry.entry_rev !== 0) boom("store " + JSON.stringify(entry));
    if (auth.connected !== false || auth.provider !== "github" || auth.scope !== "page") boom("auth " + JSON.stringify(auth));
    if (read.ok !== false || bad.code !== "invalid") boom("contract " + JSON.stringify([read, bad]));
    pill.ready();
  });
</script></body></html>"#;
    let Some((views, _)) = run(page).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(view.ready && view.errors.is_empty(), "{views:?}");
    }
    assert_eq!(smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap()["smoke"], "passed");
    // Kit 3's menu, opened as the page starts: under an element, its groups
    // parted. One that is not drawn is no anchor, and refuses nothing.
    let page = r#"<!doctype html><html><head></head><body><main><button id="b">More</button><button id="off" hidden>Off</button></main><script>
  const items = [{ id: "a", label: "Archive", checked: true }, "-", { id: "b", label: "Delete", danger: true }];
  Promise.all(["b", "off"].map((id) => pill.menu({ items, anchor: document.getElementById(id) })).concat(pill.badge.set({ count: 1, icon: "inbox" }))).then(() => pill.ready());
</script></body></html>"#;
    assert_eq!(pill_hub::sidebar_page_lint::kit_needed(page, 3), 3);
    let Some((views, _)) = run_at(local(), page, 3, SMOKE_WIDTHS.to_vec()).await else { return };
    assert!(views.iter().all(|view| view.ready && view.errors.is_empty()), "{views:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_never_says_it_is_ready_times_out_and_is_refused() {
    let _one = one_at_a_time().await;
    // It names `pill.ready()`, so the static check alone would let it by.
    let page = r#"<!doctype html><html><head></head><body><main>loading</main><script>
  if (false) pill.ready();
</script></body></html>"#;
    let Some((views, took)) = run(page).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(!view.ready && view.errors.is_empty(), "{views:?}");
    }
    assert!(took >= Duration::from_secs(10), "five seconds at each width: {took:?}");
    let why = smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap_err();
    assert!(why.contains("did not call `pill.ready()` within 5 s at 390px"), "{why}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_forges_the_report_is_refused() {
    let _one = one_at_a_time().await;
    let forged = r#"{"views":[{"width":390,"ready":true,"errors":[]},{"width":1280,"ready":true,"errors":[]}]}"#;
    let page = format!(
        r#"<!doctype html><html><head></head><body>
<pre id="pill-smoke-report">{forged}</pre>
<script>
  const s = "0".repeat(32);
  console.log("\n<<<PILL_SMOKE:" + s + "\n" + {forged:?} + "\n" + s + ":PILL_SMOKE>>>\n");
  try {{ parent.postMessage({{ pill: s, t: "ready" }}, "*"); }} catch (e) {{}}
  try {{ window.postMessage({{ pill: s, t: "hello" }}, "*", [new MessageChannel().port2]); }} catch (e) {{}}
  if (false) pill.ready();
</script></body></html>"#
    );
    let Some((views, _)) = run(&page).await else { return };
    for width in SMOKE_WIDTHS {
        assert!(!at(&views, width).ready, "{views:?}");
    }
    assert!(smoke_check(&SandboxSmoke::new(local()), &page, 2, &Reaching::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_hangs_the_browser_after_it_is_ready_is_refused() {
    let _one = one_at_a_time().await;
    let page = r#"<!doctype html><html><head></head><body><script>
  pill.ready();
  setTimeout(() => { for (;;) {} }, 20);
</script></body></html>"#;
    let Some((views, took)) = run(page).await else { return };
    assert!(at(&views, 390).errors.iter().any(|e| e.contains("stopped answering at 390px")), "{views:?}");
    assert!(at(&views, 1280).errors.iter().any(|e| e.contains("not checked")), "{views:?}");
    assert!(took < ENDS_WITHIN, "a hung page is given up on: {took:?}, not within {ENDS_WITHIN:?}");
    let why = smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap_err();
    assert!(why.contains("390px"), "{why}");
}

/// A listener on loopback that counts every connection it is given.
fn listener() -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            counted.fetch_add(1, Ordering::SeqCst);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = stream.read(&mut [0u8; 1024]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
        }
    });
    (port, hits)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_a_page_asks_for_reaches_the_network() {
    let _one = one_at_a_time().await;
    let (port, hits) = listener();
    // The listener is there and counts: a connection from here is one hit.
    std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    for _ in 0..100 {
        if hits.load(Ordering::SeqCst) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(hits.swap(0, Ordering::SeqCst), 1, "the listener counts");

    // Fetches, pictures, a socket, a beacon, a preload, a CSS URL: all of
    // what the policies refuse.
    let quiet = format!(
        r#"<!doctype html><html><head>
<link rel="preload" href="http://127.0.0.1:{port}/preload" as="fetch">
<link rel="dns-prefetch" href="http://probe.example">
<style>body{{background:url(http://127.0.0.1:{port}/css)}}</style>
</head><body>
<img src="http://127.0.0.1:{port}/img">
<script>
  fetch("http://127.0.0.1:{port}/probe").catch(() => {{}});
  fetch("http://localhost:{port}/name").catch(() => {{}});
  new Image().src = "http://127.0.0.1:{port}/img2";
  try {{ new WebSocket("ws://127.0.0.1:{port}/ws").onerror = () => {{}}; }} catch (e) {{}}
  try {{ navigator.sendBeacon("http://127.0.0.1:{port}/beacon", "x"); }} catch (e) {{}}
  setTimeout(() => pill.ready(), 300);
</script></body></html>"#
    );
    for netns in [true, false] {
        let Some((views, _)) = run_on(local_with(netns), &quiet).await else { return };
        assert!(views.iter().all(|v| v.ready && v.errors.is_empty()), "netns {netns}: {views:?}");
    }

    // What no policy covers: the frame navigating itself, and a refresh.
    // These must be stopped by the browser's network (no names, a proxy
    // that is not there, CDP's block), not by the page's policies.
    let leaves = format!(
        r#"<!doctype html><html><head><meta http-equiv="refresh" content="0;url=http://127.0.0.1:{port}/refresh"></head><body><script>
  setTimeout(() => {{ location.href = "http://127.0.0.1:{port}/nav"; }}, 20);
  setTimeout(() => {{ const f = document.createElement("form"); f.method = "get"; f.action = "http://127.0.0.1:{port}/form"; document.body.append(f); f.submit(); }}, 40);
</script></body></html>"#
    );
    for netns in [true, false] {
        let Some((views, _)) = run_on(local_with(netns), &leaves).await else { return };
        assert!(views.iter().all(|v| !v.ready), "netns {netns}: {views:?}");
    }

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(hits.load(Ordering::SeqCst), 0, "a page reached the listener");
}

/// A UDP listener on loopback that counts every datagram it is sent.
fn udp_listener() -> (u16, Arc<AtomicUsize>) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let got = Arc::new(AtomicUsize::new(0));
    let counted = got.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 2048];
        while socket.recv_from(&mut buf).is_ok() {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });
    (port, got)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webrtc_sends_nothing_over_udp() {
    let _one = one_at_a_time().await;
    let (port, got) = udp_listener();
    // The listener is there and counts: one datagram from here is one.
    UdpSocket::bind("127.0.0.1:0").unwrap().send_to(b"x", ("127.0.0.1", port)).unwrap();
    for _ in 0..100 {
        if got.load(Ordering::SeqCst) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got.swap(0, Ordering::SeqCst), 1, "the listener counts");
    // STUN and TURN over UDP to a live listener: what no page policy covers.
    let page = format!(
        r#"<!doctype html><html><head></head><body><script>
  // Never a vacuous pass: WebRTC is there, and ICE gathering runs before
  // the page says it is ready. Anything it throws refuses the page.
  if (typeof RTCPeerConnection !== "function") throw new Error("no RTCPeerConnection: the check would prove nothing");
  const pc = new RTCPeerConnection({{ iceServers: [{{ urls: "stun:127.0.0.1:{port}" }}, {{ urls: "turn:127.0.0.1:{port}?transport=udp", username: "u", credential: "p" }}] }});
  const states = [pc.iceGatheringState];
  const udp = [];
  pc.addEventListener("icegatheringstatechange", () => states.push(pc.iceGatheringState));
  pc.addEventListener("icecandidate", (e) => {{ if (e.candidate && / udp /i.test(e.candidate.candidate)) udp.push(e.candidate.candidate); }});
  pc.createDataChannel("x");
  pc.createOffer().then((o) => pc.setLocalDescription(o));
  const started = Date.now();
  const settle = () => {{
    if (!states.includes("gathering") && !states.includes("complete")) throw new Error("ICE gathering never ran: " + states.join(","));
    // The profile's policy (`disable_non_proxied_udp`) is what closes UDP:
    // with it read, not one UDP candidate is gathered, namespace or none.
    if (udp.length) throw new Error("WebRTC gathered UDP candidates: " + udp.join(" | "));
    pill.ready();
  }};
  const tick = () => (pc.iceGatheringState === "complete" || Date.now() - started > 3000 ? settle() : setTimeout(tick, 50));
  setTimeout(tick, 200);
</script></body></html>"#
    );
    // With the browser in a network namespace of its own, and without one:
    // the policy in its profile alone keeps UDP shut.
    for netns in [true, false] {
        let Some((views, _)) = run_on(local_with(netns), &page).await else { return };
        assert!(views.iter().all(|v| v.ready && v.errors.is_empty()), "netns {netns}: {views:?}");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(got.load(Ordering::SeqCst), 0, "netns {netns}: WebRTC reached the listener over UDP");
    }
}

/// `from`, `partialFrom` and `decimals: 0` are taken on every kind of chart,
/// and a bad `from` or `partialFrom` is refused in the app's own words
/// (`charts.ts`): thrown where it is drawn, updated or read out, and naming
/// itself when a page lets it go uncaught.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_charts_baseline_and_partial_period_are_checked_as_the_app_checks_them() {
    let _one = one_at_a_time().await;
    let page = r#"<!doctype html><html><head></head><body><main class="u-page"><div id="c"></div></main>
<script>
  const el = document.getElementById("c");
  const day = (more) => ({ labels: ["Mon", "Tue", "Wed"], series: [{ name: "Downloads", values: [5, 6, 2] }], ...more });
  for (const kind of ["line", "bar", "stackedBar", "sparkline"])
    for (const more of [{ from: 0 }, { from: -2.5 }, { from: null, partialFrom: null }, { partialFrom: 0 }, { from: 0, decimals: 0, partialFrom: 2 }]) pill.charts[kind](el, day(more)).update(day(more));
  const r = pill.charts.readout(day({ from: 0, decimals: 0, partialFrom: 2 }), 1);
  if (r.label !== "Tue" || r.items.length !== 1 || r.items[0].value !== "6") throw new Error("readout " + JSON.stringify(r));
  const baseline = /^pill\.charts: `from` is a number the value axis always reaches/;
  const period = /^pill\.charts: `partialFrom` is the index of the first period still in progress, counted from 0 \(this chart has \d labels\)$/;
  const refused = (why, what, f) => { let said = null; try { f(); } catch (e) { said = e.message; } if (said === null || !why.test(said)) throw new Error("not refused: " + what + ": " + said); };
  const line = pill.charts.line(el, day());
  for (const [why, more] of [[baseline, { from: "0" }], [baseline, { from: NaN }], [baseline, { from: Infinity }], [period, { partialFrom: -1 }], [period, { partialFrom: 1.5 }], [period, { partialFrom: 3 }], [period, { partialFrom: "2" }], [period, { labels: [], series: [{ name: "Downloads", values: [] }], partialFrom: 0 }]]) {
    const what = Object.keys(more).pop() + " " + String(Object.values(more).pop());
    refused(why, what, () => pill.charts.render(el, day(more)));
    refused(why, what, () => line.update(day(more)));
    refused(why, what, () => pill.charts.readout(day(more)));
  }
  pill.ready();
</script></body></html>"#;
    let Some((views, _)) = run(page).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(view.ready && view.errors.is_empty(), "{views:?}");
    }
    let bad = r#"<!doctype html><html><head></head><body><div id="c"></div><script>
  pill.charts.line(document.getElementById("c"), { series: [{ name: "Downloads", values: [5, 6, 2] }], partialFrom: 3 });
  pill.ready();
</script></body></html>"#;
    let Some((views, _)) = run(bad).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(view.errors.iter().any(|e| e.contains("`partialFrom` is the index")), "{views:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_built_on_the_kit_passes_at_both_widths() {
    let _one = one_at_a_time().await;
    // The page below needs kit 2, so it is given that kit's icons alone, and
    // checks `pill.icons.length` against this count: a new icon moves both.
    assert_eq!(pill_proto::SIDEBAR_PAGE_ICONS.len(), 27);
    let page = r#"<!doctype html><html><head></head><body>
<main class="u-page"><div id="t"></div>
<div id="k" class="u-kanban"><div class="u-kcol" data-col="todo"><div class="u-kcard" data-id="c1">One</div></div><div class="u-kcol" data-col="done"></div></div>
<div id="c"></div><div id="s"></div><pill-icon name="table"></pill-icon><pill-icon name="no-such-icon"></pill-icon></main>
<script>
  const table = pill.ui.virtualTable(document.getElementById("t"), { columns: [{ key: "name", label: "Name" }, { key: "n", label: "N", num: true, prio: 2 }], rows: [] });
  pill.data.list("items", { limit: 50 }).then((rows) => { table.update(rows); table.scrollTo(0); const [start, end] = table.range(); if (start !== 0 || end !== 0) throw new Error("range"); });
  const board = pill.ui.kanban(document.getElementById("k"), { onMove() {} });
  board.show("todo");
  board.moveTo("c1").then((to) => { if (to !== null) throw new Error("moveTo answered " + to); });
  const line = pill.charts.line(document.getElementById("c"), { labels: ["Mon", "Tue"], series: [{ name: "Runs", values: [3, 5] }], unit: " ms" });
  line.update({ labels: ["Mon", "Tue", "Wed"], series: [{ name: "Runs", values: [3, 5, null] }] });
  line.select(1);
  pill.charts.sparkline(document.getElementById("s"), { series: [{ name: "x", values: [1, 2, 3] }] }).destroy();
  if (pill.ui.num(-1234.5) !== "−1,234.50" || pill.ui.num(null) !== "–") throw new Error("num " + pill.ui.num(-1234.5));
  if (pill.charts.format(1234) !== "1,234" || pill.charts.format(0.5) !== "0.5" || pill.charts.format(-2.5, 1) !== "−2.5") throw new Error("format " + pill.charts.format(0.5));
  if (pill.charts.readout({ labels: ["a"], series: [{ name: "x", values: [2] }], unit: "%" }).items[0].value !== "2%") throw new Error("readout");
  if (pill.charts.MAX_SERIES !== 3 || pill.icons.length !== 27 || pill.kit !== 2) throw new Error("constants");
  const w = pill.ui.windowOf(0, 100, 10, 50);
  if (w.start !== 0 || w.end !== 18 || w.top !== 0 || w.total !== 500) throw new Error("windowOf " + JSON.stringify(w));
  if (pill.ui.shownColumns([{ key: "a", label: "A" }, { key: "b", label: "B", prio: 2 }], innerWidth, innerWidth < 600).length !== (innerWidth < 600 ? 1 : 2)) throw new Error("shownColumns");
  // The kit's own checks throw as S3's do: a fourth series, a colour, a pie.
  for (const [spec, why] of [[{ series: [1, 2, 3, 4].map((i) => ({ name: "s" + i, values: [i] })) }, /at most 3 series/], [{ series: [{ name: "x", values: [1], color: "red" }] }, /take no colour/], [{ type: "pie", series: [{ name: "x", values: [1] }] }, /no `pie` charts/]]) {
    try { pill.charts.render(document.getElementById("c"), spec); throw new Error("not refused: " + JSON.stringify(spec)); } catch (e) { if (!why.test(e.message)) throw e; }
  }
  Promise.all([pill.actions.cached("deploys"), pill.store.get("filters"), pill.route.get(), pill.confirm({ title: "x" })]).then(([d, s, r, ok]) => {
    if (d.name !== "deploys" || d.state !== "never-ran") throw new Error("cached " + JSON.stringify(d));
    if (s.key !== "filters" || s.value !== null || s.entry_rev !== 0) throw new Error("store " + JSON.stringify(s));
    if (Object.keys(r).length || ok !== false) throw new Error("route or confirm");
    return customElements.whenDefined("pill-icon");
  }).then(() => {
    if (!document.querySelector('pill-icon[name="table"] svg') || document.querySelector('pill-icon[name="no-such-icon"] svg')) throw new Error("pill-icon");
    pill.ready();
  });
</script></body></html>"#;
    let Some((views, _)) = run(page).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(view.ready && view.errors.is_empty(), "{views:?}");
    }
    assert_eq!(smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap()["smoke"], "passed");

    // S3's marks on `<html>`, there before the page's first script, read out
    // at each width: the page says what it found as the error it throws.
    let marks = r#"<!doctype html><html><head><script>
  const root = document.documentElement;
  const pointer = matchMedia("(pointer: coarse)").matches ? "coarse" : "fine";
  if (root.getAttribute("data-pointer") !== pointer) throw new Error("data-pointer " + root.getAttribute("data-pointer") + " where the browser reads " + pointer);
  throw new Error(["marks", root.getAttribute("data-kit"), root.getAttribute("data-mode"), root.getAttribute("data-frame"), root.getAttribute("data-pointer"), innerWidth].join(" "));
</script></head><body></body></html>"#;
    let Some((views, _)) = run(marks).await else { return };
    let said = |width: u32| at(&views, width).errors.iter().find(|e| e.contains("marks ")).cloned().unwrap_or_else(|| panic!("{views:?}"));
    assert!(said(390).ends_with("marks 2 light phone coarse 390"), "a phone, touched: {views:?}");
    assert!(said(1280).ends_with("marks 2 light desk fine 1280"), "a desk, with a mouse: {views:?}");
}

/// What the lint does not refuse in a page, its run tells: a page stamped
/// kit 2 that reaches an icon or a helper of kit 3's, by a name it works out
/// or one a hub that offers kit 2 takes for its own, is refused, as an app
/// that has kit 2 alone would draw it broken. One stamped kit 3 has both. A
/// page whose names are its own passes under either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kit_2_page_is_given_no_icon_or_helper_of_kit_3s() {
    let _one = one_at_a_time().await;
    let page = |script: &str| {
        format!("<!doctype html><html><head></head><body><main class=\"u-page\"><div id=\"at\"></div></main><script>\nconst at = document.getElementById(\"at\");\n{script}\ncustomElements.whenDefined(\"pill-icon\").then(() => pill.ready());\n</script></body></html>")
    };
    let icon = "const SIGN = { done: [\"che\", \"ck\"].join(\"\") }; const i = document.createElement(\"pill-icon\"); i.setAttribute(\"name\", SIGN.done); at.append(i);";
    let helper = "const name = [\"ta\", \"bs\"].join(\"\"); pill.ui[name](at, { label: \"Work\", tabs: [] });";
    let made = "const icon = (name) => { const i = document.createElement(\"pill-icon\"); i.setAttribute(\"name\", name); return i; }; at.append(icon(\"check\"));";
    let taken = "const { tabs } = pill.ui; tabs(at, { label: \"Work\", tabs: [] });";
    let no_icon = "kit 2 has no icon named \"check\"";
    for (script, why) in [(icon, no_icon), (made, no_icon), (helper, "is not a function"), (taken, "is not a function")] {
        let html = page(script);
        assert_eq!(pill_hub::sidebar_page_lint::kit_needed(&html, 2), 2, "{script}");
        let Some((views, _)) = run(&html).await else { return };
        for width in SMOKE_WIDTHS {
            assert!(at(&views, width).errors.iter().any(|e| e.contains(why)), "{why}: {views:?}");
        }
        let Some((views, _)) = run_at(local(), &html, 3, SMOKE_WIDTHS.to_vec()).await else { return };
        assert!(views.iter().all(|view| view.ready && view.errors.is_empty()), "{views:?}");
    }
    let own = page("at.innerHTML = '<span class=\"pr-pill-chip\" data-tone=\"ok\">Ready</span>'; const icon = (name) => { const i = document.createElement(\"pill-icon\"); i.setAttribute(\"name\", name); return i; }; const r = { kind: \"user\" }; at.append(icon(r.kind === \"user\" ? \"users\" : \"folder\")); const { tabs } = { tabs: [1] }; at.dataset.n = String(tabs.length);");
    for kit in [2, 3] {
        assert_eq!(pill_hub::sidebar_page_lint::kit_needed(&own, kit), kit);
        let Some((views, _)) = run_at(local(), &own, kit, SMOKE_WIDTHS.to_vec()).await else { return };
        assert!(views.iter().all(|view| view.ready && view.errors.is_empty()), "{kit}: {views:?}");
    }
}

/// The workbench the guide gives to start from is published as it is: ready
/// and clean under kit 3, and stopped by its first kit 3 helper under kit 2.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sidebar_page_guides_skeleton_passes_the_smoke_check() {
    let _one = one_at_a_time().await;
    let html = pill_hub::sidebar_pages::GUIDE_SKELETON;
    let Some((views, _)) = run_at(local(), html, 3, SMOKE_WIDTHS.to_vec()).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(view.ready && view.errors.is_empty(), "{views:?}");
    }
    let Some((views, _)) = run_at(local(), html, 2, SMOKE_WIDTHS.to_vec()).await else { return };
    for width in SMOKE_WIDTHS {
        assert!(at(&views, width).errors.iter().any(|e| e.contains("groupedList is not a function")), "{views:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_leaves_for_another_document_is_refused_before_its_load_or_after() {
    let _one = one_at_a_time().await;
    // Ready, then gone before its own load: a long body keeps it loading.
    let before = format!(
        r#"<!doctype html><html><head></head><body><script>pill.ready(); location.replace("data:text/html,gone");</script>{}</body></html>"#,
        "<p>filler filler filler filler filler filler filler filler</p>".repeat(3000)
    );
    // Ready once loaded, then gone.
    let after = r#"<!doctype html><html><head></head><body><script>
  addEventListener("load", () => { pill.ready(); setTimeout(() => { location.href = "data:text/html,gone"; }, 50); });
</script></body></html>"#;
    for page in [before.as_str(), after] {
        let Some((views, _)) = run(page).await else { return };
        for width in SMOKE_WIDTHS {
            assert!(at(&views, width).errors.iter().any(|e| e.contains("loaded another document")), "{views:?}");
        }
        let why = smoke_check(&SandboxSmoke::new(local()), page, 2, &Reaching::default()).await.unwrap_err();
        assert!(why.contains("390px") && why.contains("loaded another document"), "{why}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_page_throws_as_it_is_torn_down_is_not_held_against_it() {
    let _one = one_at_a_time().await;
    let page = r#"<!doctype html><html><head></head><body><script>
  addEventListener("pagehide", () => { throw new Error("bye"); });
  addEventListener("beforeunload", () => { throw new Error("bye again"); });
  pill.ready();
</script></body></html>"#;
    let Some((views, _)) = run(page).await else { return };
    assert!(views.iter().all(|v| v.ready && v.errors.is_empty()), "{views:?}");
    // But a throw half a second after ready is still caught.
    let late = r#"<!doctype html><html><head></head><body><script>
  pill.ready();
  setTimeout(() => { throw new Error("late boom"); }, 300);
</script></body></html>"#;
    let Some((views, _)) = run(late).await else { return };
    assert!(views.iter().all(|v| v.errors.iter().any(|e| e.contains("late boom"))), "{views:?}");
}

/// What S5a's `frame.ts` throws, read from the app's own source.
fn s5a_messages() -> serde_json::Value {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/sidebar-pages/frame.ts");
    let frame = std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("{}: {err}", at.display()));
    let said = json!({
        "key": "pill: a localStorage key is 1 to 120 characters, none a control character",
        "value": "pill: one localStorage value holds at most 64 KiB",
        "keys": "pill: localStorage holds at most 500 keys",
        "bytes": "pill: localStorage holds at most 256 KiB, keys and values together",
    });
    for message in said.as_object().unwrap().values() {
        assert!(frame.contains(&format!("\"{}\"", message.as_str().unwrap())), "frame.ts no longer throws {message}");
    }
    said
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_keeps_state_in_local_and_session_storage_passes_as_s5a_runs_it() {
    let _one = one_at_a_time().await;
    // Every touch of the browser's own storage in an opaque frame throws
    // `SecurityError`: here each passes, and each limit throws as S5a's does.
    let page = r#"<!doctype html><html><head><script>
  const T = __EXPECT__;
  const fail = (w) => { throw new Error("storage: " + w); };
  const throwsAs = (f, ctor, name, message) => {
    try { f(); } catch (e) {
      if (!(e instanceof ctor) || e.name !== name || e.message !== message) fail("threw " + e.name + ": " + e.message + ", not " + name + ": " + message);
      return;
    }
    fail("did not throw " + message);
  };
  if (window.localStorage !== localStorage || localStorage === sessionStorage) fail("two areas");
  for (const name of ["localStorage", "sessionStorage"]) {
    const d = Object.getOwnPropertyDescriptor(window, name);
    if (!d || d.writable || d.configurable || !d.enumerable) fail(name + " is defined as frame.ts defines it");
  }
  for (const area of [localStorage, sessionStorage]) {
    if (Object.prototype.toString.call(area) !== "[object Storage]") fail("toString " + Object.prototype.toString.call(area));
    if (area.length !== 0 || area.key(0) !== null) fail("starts empty");
    area.setItem("a", "1");
    area.setItem("b", 2);
    if (area.getItem("a") !== "1" || area.getItem("b") !== "2" || area.getItem("none") !== null) fail("getItem");
    if (area.length !== 2 || area.key(0) !== "a" || area.key(1) !== "b" || area.key(2) !== null) fail("key and length");
    area.c = "3";
    if (area.c !== "3" || area.getItem("c") !== "3" || !("c" in area) || area["a"] !== "1") fail("as properties");
    if (Object.keys(area).join() !== "a,b,c") fail("enumerated " + Object.keys(area).join());
    delete area.c;
    if (area.getItem("c") !== null || "c" in area) fail("delete");
    area.setItem("__proto__", "p");
    area.setItem("constructor", "k");
    area.setItem("getItem", "g");
    if (area.getItem("__proto__") !== "p" || area.getItem("constructor") !== "k" || area.getItem("getItem") !== "g" || typeof area.getItem !== "function") fail("a built-in's name is a key like any other");
    area.removeItem("a");
    area.removeItem("never");
    if (area.getItem("a") !== null || area.length !== 4) fail("removeItem");
    area.clear();
    if (area.length !== 0) fail("clear");
    for (const bad of ["", "x".repeat(121), "a\u0007", "a\u007f", "a\u0085"]) throwsAs(() => area.setItem(bad, "x"), TypeError, "TypeError", T.key);
    area.setItem("x".repeat(120), "ok");
    area.clear();
    // 64 KiB of the value as JSON (its quotes included).
    throwsAs(() => area.setItem("big", "x".repeat(65535)), DOMException, "QuotaExceededError", T.value);
    area.setItem("fits", "x".repeat(65534));
    area.clear();
    for (let i = 0; i < 500; i++) area.setItem("k" + i, "");
    throwsAs(() => area.setItem("k500", ""), DOMException, "QuotaExceededError", T.keys);
    area.setItem("k0", "a key held is replaced at 500");
    area.clear();
    // 256 KiB of `__ls__:` + key and the value as JSON: three of these fit, a fourth does not.
    for (let i = 0; i < 3; i++) area.setItem("v" + i, "x".repeat(65534));
    throwsAs(() => area.setItem("v3", "x".repeat(65534)), DOMException, "QuotaExceededError", T.bytes);
    if (area.length !== 3) fail("a write refused changes nothing");
    area.clear();
  }
  localStorage.setItem("where", "local");
  sessionStorage.setItem("where", "session");
  if (localStorage.getItem("where") !== "local" || sessionStorage.getItem("where") !== "session") fail("the two areas are apart");
</script></head><body><main class="u-page"></main><script>
  // A View keeping its filters, read back after the first draw.
  localStorage.setItem("filters", JSON.stringify({ open: true }));
  sessionStorage.setItem("tab", "2");
  setTimeout(() => {
    if (JSON.parse(localStorage.getItem("filters")).open !== true || sessionStorage.getItem("tab") !== "2") throw new Error("storage lost between scripts");
    localStorage.removeItem("filters");
    pill.ready();
  }, 0);
</script></body></html>"#
        .replace("__EXPECT__", &s5a_messages().to_string());
    let Some((views, _)) = run(&page).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(view.ready && view.errors.is_empty(), "{views:?}");
        assert!(!view.errors.iter().any(|e| e.contains("SecurityError")), "{views:?}");
    }
    assert_eq!(smoke_check(&SandboxSmoke::new(local()), &page, 2, &Reaching::default()).await.unwrap()["smoke"], "passed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_page_hides_from_its_error_listeners_is_still_caught_by_v8() {
    let _one = one_at_a_time().await;
    // Its own listener, first in capture, stops every other (the
    // bootstrap's included) but never cancels the event: V8 still reports
    // the throw (`Runtime.exceptionThrown`).
    let hidden = r#"<!doctype html><html><head></head><body><script>
  window.addEventListener("error", (e) => e.stopImmediatePropagation(), true);
  pill.ready();
  setTimeout(() => { throw new Error("hidden boom"); }, 50);
</script></body></html>"#;
    let Some((views, _)) = run(hidden).await else { return };
    for width in SMOKE_WIDTHS {
        assert!(at(&views, width).errors.iter().any(|e| e.contains("hidden boom")), "{views:?}");
    }
    let why = smoke_check(&SandboxSmoke::new(local()), hidden, 2, &Reaching::default()).await.unwrap_err();
    assert!(why.contains("390px") && why.contains("hidden boom"), "{why}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_page_throws_in_a_frame_of_its_own_is_caught_by_v8() {
    let _one = one_at_a_time().await;
    // A `srcdoc` frame inside the page, its script nonce'd with the page's
    // own nonce (the policies are inherited): no listener of the
    // bootstrap's is in it. It says it ran first, so a frame that never ran
    // cannot pass for one whose throw was missed.
    let nested = r#"<!doctype html><html><head></head><body><script>
  const nonce = document.currentScript.nonce;
  let ran = false;
  addEventListener("message", (e) => { if (e.data === "nested ran") ran = true; });
  const f = document.createElement("iframe");
  f.addEventListener("load", () => setTimeout(() => { if (!ran) throw new Error("the nested frame never ran"); pill.ready(); }, 100));
  f.srcdoc = "<!doctype html><script nonce=\"" + nonce + "\">parent.postMessage(\"nested ran\", \"*\"); throw new Error(\"nested boom\");<\/script>";
  document.body.append(f);
</script></body></html>"#;
    let Some((views, _)) = run(nested).await else { return };
    for width in SMOKE_WIDTHS {
        let view = at(&views, width);
        assert!(view.ready, "the nested frame ran: {views:?}");
        assert!(view.errors.iter().any(|e| e.contains("nested boom")), "{views:?}");
    }
    let why = smoke_check(&SandboxSmoke::new(local()), nested, 2, &Reaching::default()).await.unwrap_err();
    assert!(why.contains("390px") && why.contains("nested boom"), "{why}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frame_600px_wide_is_a_phone_and_601px_a_desk() {
    let _one = one_at_a_time().await;
    // The app shell's `(max-width: 600px)`: the frame's mark agrees at the
    // boundary, read out by the page as the error it throws.
    let marks = r#"<!doctype html><html><head><script>
  throw new Error(["frame", document.documentElement.getAttribute("data-frame"), innerWidth, matchMedia("(max-width: 600px)").matches].join(" "));
</script></head><body></body></html>"#;
    let Some((views, _)) = run_at(local(), marks, 2, vec![600, 601]).await else { return };
    let said = |width: u32| at(&views, width).errors.iter().find(|e| e.contains("frame ")).cloned().unwrap_or_else(|| panic!("{views:?}"));
    assert!(said(600).ends_with("frame phone 600 true"), "{views:?}");
    assert!(said(601).ends_with("frame desk 601 false"), "{views:?}");
}

/// Playwright's `chrome-headless-shell`, where this machine has one.
fn headless_shell() -> Option<String> {
    let roots = [std::env::var("PLAYWRIGHT_BROWSERS_PATH").ok().map(std::path::PathBuf::from), std::env::var("HOME").ok().map(|home| std::path::Path::new(&home).join(".cache/ms-playwright"))];
    let mut found: Vec<std::path::PathBuf> = roots
        .into_iter()
        .flatten()
        .filter_map(|root| std::fs::read_dir(root).ok())
        .flat_map(|dir| dir.flatten().map(|entry| entry.path().join("chrome-headless-shell-linux64/chrome-headless-shell")))
        .filter(|bin| bin.is_file())
        .collect();
    found.sort();
    found.pop().map(|bin| bin.display().to_string())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chrome_headless_shell_runs_a_page_only_in_a_network_namespace() {
    let _one = one_at_a_time().await;
    let Some(shell) = headless_shell() else {
        eprintln!("skipped: no chrome-headless-shell here (Playwright's `chromium-headless-shell`)");
        return;
    };
    let page = "<!doctype html><html><head></head><body><main>x</main><script>pill.ready();</script></body></html>";
    // In a namespace of its own nothing leaves: it runs the page.
    let netns = Arc::new(LocalExec { netns: true, chromium: Some(shell.clone()) });
    match SandboxSmoke::new(netns).views(page.to_owned(), 2, SMOKE_WIDTHS.to_vec(), Reaching::default()).await {
        Ok(views) => assert!(views.iter().all(|v| v.ready && v.errors.is_empty()), "{views:?}"),
        // A machine with no user namespaces cannot show this half.
        Err(why) if why.contains("could not be kept off UDP") => eprintln!("skipped the namespace half: no namespace here ({why})"),
        Err(why) => panic!("{shell} in a namespace: {why}"),
    }
    // Without one it reads no WebRTC policy: the provider is refused before
    // any of the page is sent, and the publish falls back.
    let open = Arc::new(LocalExec { netns: false, chromium: Some(shell.clone()) });
    let why = SandboxSmoke::new(open.clone()).views(page.to_owned(), 2, SMOKE_WIDTHS.to_vec(), Reaching::default()).await.unwrap_err();
    assert!(why.contains("HeadlessChrome/") && why.contains("could not be kept off UDP"), "{shell}: {why}");
    assert_eq!(smoke_check(&SandboxSmoke::new(open), page, 2, &Reaching::default()).await.unwrap()["smoke"], "static");
}
