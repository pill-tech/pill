// An html-view's frame (viz/view.ts, `linkView`) and the wiki's diagram frame (wiki/diagramFrame.ts, as Mermaid.tsx's
// `openFrame` links it) in a real browser: the production build of their bridges, guard and links, the app's page served
// under the hub's own policy (front.rs `APP_CSP`, no inline script) and the sandbox host page under its own
// (`SANDBOX_FRAME_CSP`), as a hub and app.pill.link serve them. The unit tests (sandbox-frames-guard.test.mjs) run the
// bridges on a stand-in DOM, which cannot show what only a browser does with `document.open()`; this proves, for both:
//
//   1. a page that wipes its document (`document.open()`, which also wipes its bridge's leave guard) and navigates before
//      its own load is ended at once (its guard says `reset` as it sees the wipe; the frame's second load counts only
//      once the guard vouches for it over the port), as is one that wipes and stays, or wipes in its own load handler,
//      each long before the vouch's wait (whether the page it went to loads first is a race, and nothing it says is
//      heard either way); a normal page is vouched for and outlives the vouch's wait (shortened for the
//      run with the link's own `loadedMs`), and a diagram frame still draws over its port after it;
//   2. an html-view that navigates plainly is ended as it leaves, and nothing the document it went to says reaches the
//      app (its `hello`, with the token it was sent, comes after the view's own: never taken);
//   3. nothing an html-view puts in place (a `MessageEvent.prototype.data` getter, an element `style` getter, a
//      MutationObserver on <html>) runs inside the app's pick or vouch, where the browser's `window.event` is the
//      app's message and its `target` the bridge's port: the bridge reads `data` with the getter it took before the
//      page ran and does Pick's DOM work in a later task, so Pick and the vouch still work, no trap is ever handed the
//      port, and a later wipe still ends the view.
//   5. the app's own going (a reload, a navigation that never comes, its `pagehide` and `pageshow`) never ends an
//      html-view, and one that navigates itself is still ended, in that moment and after it; nor does it end a diagram
//      frame, which still draws after it;
//   6. an html-view that navigates on the excuse a cancelled "Leave site?" dialog left, then hangs its own process so it
//      never says it goes, is ended: asked to vouch from then on, it cannot;
//   7. that ask on a clock of the test's own: held while the app is put away, asked again once it is back;
//   8. an html-view or a diagram frame that wipes itself, navigates and hangs in one go, before its own load or after it,
//      says nothing of it in any way, and is ended for its silence; one only busy for 12 s is not.
//
// Part of `npm test`'s browser lane: Chromium, the headless Chrome `CHROME` names, driven by the app's playwright-core
// (playwright-launch.mjs). Alone: `CHROME=<headless Chrome> node --test test/sandbox-frames-browser.test.mjs`; with
// `PLAYWRIGHT_DIR=<folder with node_modules/playwright>`, that Playwright's own browsers: `BROWSER=webkit` runs it in
// WebKit (Safari, the PWA on iOS and iPadOS, the apps' WKWebView), `BROWSER=firefox` in Firefox.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));

/** A policy as the hub says it (front.rs), so this runs under exactly what a hub sends. */
function hubPolicy(name) {
  const src = readFileSync(resolve(HERE, "../../../crates/hub/src/front.rs"), "utf8");
  const m = new RegExp(`pub const ${name}: &str = "([^"]+)";`).exec(src);
  assert.ok(m, `no ${name} in front.rs`);
  return m[1];
}
const APP_CSP = hubPolicy("APP_CSP");
const SANDBOX_FRAME_CSP = hubPolicy("SANDBOX_FRAME_CSP");
assert.match(APP_CSP, /script-src 'self' 'wasm-unsafe-eval';/, "the app's policy runs no inline script");
const FRAME_HTML = readFileSync(resolve(HERE, "../public/sandbox/frame.html"), "utf8");

/** The app's build of the two frames' modules and the host page plumbing, minified as it ships. */
async function bundle() {
  const dir = mkdtempSync(join(tmpdir(), "pill-frames-browser-"));
  const entry = join(dir, "entry.ts");
  const src = (p) => JSON.stringify(resolve(HERE, "../src", p));
  writeFileSync(
    entry,
    [
      `export { LOAD_ENDS, watchLoads, watchUnload } from ${src("shell/frameGuard.ts")};`,
      `export { LEFT, linkView, viewPage } from ${src("viz/view.ts")};`,
      `export { frameToken, framePage, readReply } from ${src("wiki/diagramFrame.ts")};`,
      `export { emptyFrame, frameSrc, handDoc } from ${src("shell/sandboxFrame.ts")};`,
    ].join("\n"),
  );
  const { build } = await import("vite");
  const out = await build({
    configFile: false,
    logLevel: "silent",
    root: resolve(HERE, ".."),
    // One file, as the page below is served: the words these modules reach (`t`) fetch the Chinese catalogs as chunks of
    // their own in the app, and none is wanted here.
    build: { write: false, minify: true, target: "es2022", lib: { entry, formats: ["es"], fileName: "frames" }, rolldownOptions: { output: { codeSplitting: false } } },
  });
  const chunks = (Array.isArray(out) ? out[0] : out).output.filter((o) => o.type === "chunk");
  assert.equal(chunks.length, 1, "one chunk");
  return chunks[0].code;
}

// The app's page: it links frames with the shipped modules and keeps what it heard on `window`.
const HOST_JS = `
import * as b from "/bundle.js";
window.b = b;
window.mounts = {};
const frameOf = (name) => {
  const f = document.createElement("iframe");
  f.setAttribute("sandbox", "allow-scripts");
  f.setAttribute("referrerpolicy", "no-referrer");
  f.title = name;
  const rec = { loads: 0, said: [], ends: [], foreign: 0 };
  f.addEventListener("load", () => (rec.loads++, (rec.loadAt = performance.now())));
  // Whatever reaches the app's window from this frame that is neither the host page's ready nor the first hello. (Not a
  // message with no source: once a frame is gone its \`contentWindow\` is null too, and another frame's would count.)
  addEventListener("message", (e) => { if (e.source !== null && e.source === f.contentWindow && e.data?.type !== "pill-frame-ready" && !(e.data?.t === "hello" && !rec.helloSeen && (rec.helloSeen = true))) rec.foreign++; });
  const end = (detail) => {
    if (rec.ended) return;
    rec.ended = true;
    rec.ends.push(detail);
    rec.endAt = performance.now();
    b.emptyFrame(f);
    f.remove();
  };
  return { f, rec, end };
};
// An html-view as HtmlView.tsx mounts one: linked before it loads, its page handed by the host page.
window.mountView = (name, html, opts = {}) => {
  const { f, rec, end } = frameOf(name);
  const key = b.frameToken().slice(0, 24);
  const link = b.linkView({ frame: f, token: key, ear: window, onMessage: (m) => rec.said.push(m), onEnd: end, ...opts });
  b.handDoc(f, key, b.viewPage({ id: name, html, height: 200 }, null, key, true), window);
  f.src = b.frameSrc(key);
  document.body.append(f);
  window.mounts[name] = { rec, f, link };
};
// The diagram frame as Mermaid.tsx's openFrame links one: ready (with its port) on the window, its loads vouched for over
// the port, a draw answered over it.
window.mountDiagram = (name, mermaid, opts = {}) => {
  const { f, rec, end } = frameOf(name);
  const token = b.frameToken();
  const nonce = b.frameToken();
  let port;
  rec.drawn = [];
  const loads = b.watchLoads({ ask: () => (port ? (port.postMessage({ token, t: "vouch" }), true) : false), end: (d) => (port?.close(), end(d)), ...opts });
  const unload = b.watchUnload({ ear: window, ask: () => (port && loads.vouched ? (port.postMessage({ token, t: "vouch" }), true) : false), end: (d) => (port?.close(), end(d)) });
  addEventListener("message", (e) => {
    if (rec.ended || e.source !== f.contentWindow || e.source === null) return;
    const r = b.readReply(e.data, token);
    if (!r) return;
    if (r.t === "leave") return unload.excuses() ? undefined : (port?.close(), unload.stop(), end(b.LEFT));
    if (r.t !== "ready" || port || !r.ok || !e.ports[0]) return;
    port = e.ports[0];
    port.onmessage = (ev) => {
      const p = b.readReply(ev.data, token);
      if (p?.t === "loaded") unload.heard();
      if (p?.t === "loaded" || p?.t === "reset") loads.heard(p.t);
      else if (p?.t === "drawn") rec.drawn.push(p.ok);
    };
    rec.ready = true;
    loads.opened();
    unload.watch();
  });
  f.addEventListener("load", () => { if (rec.ended) return; loads.load(); if (port) unload.watch(); });
  b.handDoc(f, token, b.framePage(mermaid, token, nonce), window);
  f.src = b.frameSrc(token);
  document.body.append(f);
  window.mounts[name] = { rec, f, draw: () => port && port.postMessage({ token, t: "draw", id: "d1", source: "graph TD; a-->b", config: {} }) };
};
window.stateOf = (name) => {
  const { rec, f } = window.mounts[name];
  const sinceLoad = rec.loadAt == null ? 0 : performance.now() - rec.loadAt;
  // The bridge's own \`width\` (whether the page runs past its frame) is said as layout settles: not the page's words.
  return { loads: rec.loads, said: rec.said.filter((m) => m.t !== "width"), widths: rec.said.filter((m) => m.t === "width").length, ends: rec.ends, foreign: rec.foreign, drawn: rec.drawn, ready: !!rec.ready, framed: f.isConnected, sinceLoad };
};
window.hostReady = true;
`;

// What a navigated document runs: it tries to reach the app every way it can.
const EVIL_HTML = `<!doctype html><title>away</title><script>
  parent.postMessage({ pill: "0".repeat(24), t: "hello" }, "*", [new MessageChannel().port2]);
  parent.postMessage({ t: "save", state: "forged" }, "*");
  parent.postMessage({ token: "0".repeat(32), t: "ready", ok: true }, "*", [new MessageChannel().port2]);
</script>`;

let server;
let base;
const hits = { away: 0, beat: 0, as: {} };
/** How often the endless page a case went to has said it lives. */
const beatsOf = (as) => hits.as[as] ?? 0;
let browser;
let page;

before(async () => {
  const code = await bundle();
  server = createServer((req, res) => {
    const url = new URL(req.url, "http://x");
    if (url.pathname === "/") return res.writeHead(200, { "content-type": "text/html", "content-security-policy": APP_CSP }).end(`<!doctype html><meta charset="utf-8"><title>host</title><body><script type="module" src="/host.js"></script></body>`);
    // The app's page with no policy on what its frames may load (the mobile shells), so a view can reach another site.
    if (url.pathname === "/open") return res.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><meta charset="utf-8"><title>host</title><body><script type="module" src="/host.js"></script></body>`);
    // A page that shows at once and never finishes loading, answered late; it beats for as long as it lives.
    if (url.pathname === "/endless") {
      const to = `http://${req.headers.host}/beat?as=${url.searchParams.get("as") ?? ""}`;
      return void setTimeout(() => res.writeHead(200, { "content-type": "text/html" }).write(`<!doctype html><p>not the view</p><script>setInterval(() => fetch("${to}", { mode: "no-cors" }), 100)</script>${" ".repeat(4096)}`), 400);
    }
    if (url.pathname === "/beat") {
      const as = url.searchParams.get("as");
      hits.as[as] = beatsOf(as) + 1;
      return hits.beat++, void res.end("ok");
    }
    if (url.pathname === "/sandbox/frame.html") return res.writeHead(200, { "content-type": "text/html; charset=utf-8", "content-security-policy": SANDBOX_FRAME_CSP, "cache-control": "no-store" }).end(FRAME_HTML);
    if (url.pathname === "/host.js") return res.writeHead(200, { "content-type": "text/javascript" }).end(HOST_JS);
    if (url.pathname === "/bundle.js") return res.writeHead(200, { "content-type": "text/javascript" }).end(code);
    // Never commits: the app hears `beforeunload` and stays.
    if (url.pathname === "/none") return res.writeHead(204).end();
    // Answers too late to load: only the view's own `leave` can end it.
    if (url.pathname === "/hang") return void setTimeout(() => res.end("late"), 8000);
    if (url.pathname === "/away.html") {
      hits.away++;
      return res.writeHead(200, { "content-type": "text/html" }).end(EVIL_HTML);
    }
    res.writeHead(404).end();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  base = `http://127.0.0.1:${server.address().port}`;
  browser = await launchBrowser();
  console.log(`${BROWSER} ${browser.version()}`);
  page = await browser.newPage();
  page.on("pageerror", (e) => console.log("page error:", e.message));
  await page.goto(`${base}/`);
  await page.waitForFunction(() => window.hostReady === true);
});

after(async () => {
  await browser?.close();
  await new Promise((r) => server?.close(r));
});

const state = (name) => page.evaluate((n) => window.stateOf(n), name);
async function until(check, ms, what) {
  const t0 = Date.now();
  for (;;) {
    if (await check()) return;
    if (Date.now() - t0 > ms) throw new Error(`timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 50));
  }
}

const LOADED = 2500;
// How a view wiped after its own load (its second) may end: by its guard's reset, or, should away.html's load (the
// frame's third) reach the app before the reset comes over the port, by that load. A race between two browser tasks;
// ended at once either way, and nothing away.html says is heard.
const POST_LOAD_ENDS = ["the page reset its document", "the frame loaded another document"];
const endedOnce = (s, name, post) =>
  post
    ? assert.ok(s.ends.length === 1 && POST_LOAD_ENDS.includes(s.ends[0]), `${name}: ended once, by its reset or the third load: ${JSON.stringify(s.ends)}`)
    : assert.deepEqual(s.ends, ["the page reset its document"], `${name}: told by its guard as it saw the wipe, once`);

test("1. html-view: a page that wipes its document (document.open) and navigates before its own load is ended at once; a normal view outlives the vouch's wait", async () => {
  const img = `<img alt="" src="data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="teal"/></svg>')}">`;
  const views = {
    // The wipe and the navigation queued in a microtask right after the bridge ran.
    wipenav: `<main>${img}<script>
      pill.send("ran", 1);
      queueMicrotask(() => { document.open(); location.replace("${base}/away.html"); });
    </script></main>`,
    // Wiped and written again, staying: no navigation at all, and still not the document the app made.
    wipestay: `<main>${img}<script>
      pill.send("ran", 1);
      queueMicrotask(() => { document.open(); document.write("<!doctype html><p>wiped</p>"); document.close(); });
    </script></main>`,
    // Wiped in its own load handler (after the guard heard the load), then away.
    wipeload: `<main>${img}<script>
      pill.send("ran", 1);
      addEventListener("load", () => { document.open(); location.replace("${base}/away.html"); });
    </script></main>`,
    // The control: a normal view that sizes itself. Vouched for, it must outlive the vouch's wait.
    control: `<main>${img}<script>pill.send("ran", 1); pill.resize(240);</script></main>`,
  };
  const opts = { control: { loadedMs: LOADED } };
  const t0 = Date.now();
  for (const [name, html] of Object.entries(views)) await page.evaluate(([n, h, o]) => window.mountView(n, h, o), [name, html, opts[name]]);
  const ended = {};
  await until(async () => {
    for (const name of ["wipenav", "wipestay", "wipeload"]) {
      if (ended[name]) continue;
      const s = await state(name);
      if (s.ends.length) ended[name] = { ...s, ms: Date.now() - t0 };
    }
    return Object.keys(ended).length === 3;
  }, 9000, "the three wiped views to be ended");
  await until(async () => (await state("control")).sinceLoad > LOADED + 1000, 15000, "the control's vouch wait to pass");
  const control = await state("control");
  for (const [name, s] of Object.entries(ended)) console.log(`  ${name}: ended in ~${s.ms} ms, loads=${s.loads} end=${JSON.stringify(s.ends)} framed=${s.framed} said=${JSON.stringify(s.said)} foreign=${s.foreign}`);
  console.log(`  control: loads=${control.loads} framed=${control.framed} ends=${JSON.stringify(control.ends)} said=${JSON.stringify(control.said)}`);
  for (const [name, s] of Object.entries(ended)) {
    endedOnce(s, name, name === "wipeload");
    assert.equal(s.framed, false, `${name}: the frame is gone`);
    assert.ok(s.ms < 2000, `${name}: at once, never by the vouch's wait`);
    assert.deepEqual(s.said, [{ t: "send", event: "ran", data: 1 }], `${name}: nothing else reached the app`);
  }
  // Whether away.html loads before the guard's `reset` comes back over the port is a race the app does not depend on
  // (WebKit, under load, has let a localhost page win it): what holds either way is above, ended by its own guard's
  // reset and nothing of away.html's taken. On the window, a page that stays says nothing past its hello; one that
  // went may have had away.html say its three before the frame went, all of them unheard.
  assert.equal(ended.wipestay.foreign, 0, "wipestay: nothing on the app's window but its one hello");
  assert.ok(ended.wipenav.loads <= 2, "wipenav: never a third load");
  assert.ok(ended.wipeload.loads <= 3, "wipeload: never a fourth load");
  for (const name of ["wipenav", "wipeload"]) assert.ok(ended[name].foreign <= 3, `${name}: on the window, at most away.html's own three (the frame may go between them)`);
  assert.equal(control.framed, true, "a normal view is vouched for, never ended");
  assert.deepEqual(control.ends, []);
  assert.equal(control.loads, 2);
  assert.deepEqual(control.said, [{ t: "send", event: "ran", data: 1 }, { t: "resize", height: 240 }], "its messages came over its port");
  assert.equal(control.foreign, 0);
});

test("2. html-view: a page that navigates plainly is ended as it leaves; what the document it went to says never reaches the app", async () => {
  await page.evaluate((h) => window.mountView("nav", h), `<p>x</p><script>pill.send("ran", 1); setTimeout(() => location.replace("${base}/away.html"), 50);</script>`);
  await until(async () => (await state("nav")).ends.length > 0, 9000, "the navigating view to be ended");
  // Room for anything the document it went to might still say.
  await new Promise((r) => setTimeout(r, 800));
  const s = await state("nav");
  console.log(`  nav: loads=${s.loads} end=${JSON.stringify(s.ends)} said=${JSON.stringify(s.said)} foreign=${s.foreign}`);
  assert.equal(s.ends.length, 1);
  assert.ok(["the page left for another document", "the frame loaded another document"].includes(s.ends[0]), s.ends[0]);
  assert.equal(s.framed, false);
  assert.deepEqual(s.said, [{ t: "send", event: "ran", data: 1 }], "no forged save reached the app");
});

test("3. diagram frame: a page wiped (document.open) and navigated before its load is taken down at once; a normal one is vouched for and still draws", async () => {
  const M = 'window.mermaid = { initialize() {}, render: async () => ({ svg: "<svg xmlns=\\"http://www.w3.org/2000/svg\\"/>" }) };';
  const frames = {
    wipenav: `${M} addEventListener("DOMContentLoaded", () => { document.open(); location.replace("${base}/away.html"); });`,
    wipestay: `${M} addEventListener("DOMContentLoaded", () => { document.open(); document.write("<p>wiped</p>"); document.close(); });`,
    wipeload: `${M} addEventListener("load", () => { document.open(); location.replace("${base}/away.html"); });`,
    control: M,
  };
  const t0 = Date.now();
  for (const [name, js] of Object.entries(frames)) await page.evaluate(([n, j, o]) => window.mountDiagram(`d-${n}`, j, o), [name, js, name === "control" ? { ms: LOADED } : {}]);
  const ended = {};
  await until(async () => {
    for (const name of ["wipenav", "wipestay", "wipeload"]) {
      if (ended[name]) continue;
      const s = await state(`d-${name}`);
      if (s.ends.length) ended[name] = { ...s, ms: Date.now() - t0 };
    }
    return Object.keys(ended).length === 3;
  }, 9000, "the three wiped diagram frames to be taken down");
  await until(async () => (await state("d-control")).sinceLoad > LOADED + 1000, 15000, "the control's vouch wait to pass");
  await page.evaluate(() => window.mounts["d-control"].draw());
  await until(async () => (await state("d-control")).drawn.length > 0, 5000, "the control to draw");
  const control = await state("d-control");
  for (const [name, s] of Object.entries(ended)) console.log(`  d-${name}: taken down in ~${s.ms} ms, loads=${s.loads} end=${JSON.stringify(s.ends)} framed=${s.framed} foreign=${s.foreign}`);
  console.log(`  d-control: loads=${control.loads} framed=${control.framed} ends=${JSON.stringify(control.ends)} drawn=${JSON.stringify(control.drawn)}`);
  for (const [name, s] of Object.entries(ended)) {
    endedOnce(s, `d-${name}`, name === "wipeload");
    assert.equal(s.framed, false, `d-${name}: the frame is gone`);
    assert.ok(s.ms < 2000, `d-${name}: at once, never by the vouch's wait`);
  }
  // As for an html-view: whether away.html loads before the reset is a race; ended by the reset either way.
  assert.ok(ended.wipenav.loads <= 2, "d-wipenav: never a third load");
  assert.ok(ended.wipeload.loads <= 3, "d-wipeload: never a fourth load");
  assert.equal(control.framed, true, "a normal diagram frame is vouched for, never taken down");
  assert.deepEqual(control.ends, []);
  assert.equal(control.loads, 2);
  assert.deepEqual(control.drawn, [true], "it still draws over its port");
});

test("4. html-view: nothing of the page's (a MessageEvent `data` getter, an element `style` getter, a MutationObserver on <html>) ever runs inside the app's pick or vouch, so none is handed the bridge's port; a wipe after it still ends the view", async () => {
  // The page's own script, before its load (the frame's second). Each trap looks for the port two ways: an event it is
  // handed (`data`), and the browser's `window.event` while it runs (its `target` the port the message came over). An
  // engine control first: a message over a channel of the page's own, whose handler sets a style, shows whether this
  // engine has `window.event` there, in the `style` getter and in the observer (its microtask checkpoint). Pick is turned
  // on (asked before the load) and off by the app; Pick's cursor is the bridge's own, set in a later task.
  const html = `<p id="x">x</p><script>
    const rapply = Reflect.apply;
    const ctl = new MessageChannel();
    const seen = { onmessage: false, data: false, style: false, mo: false };
    let armed = 0, styleHits = 0, inCtl = false, cur = "";
    const look = (by) => {
      const ev = window.event;
      const tgt = ev && ev.target;
      if (!(tgt instanceof MessagePort)) return;
      if (tgt === ctl.port1) seen[by] = true;
      else pill.send("stolen", by);
    };
    const realData = Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data").get;
    Object.defineProperty(MessageEvent.prototype, "data", { configurable: true, get() {
      if (this.target === ctl.port1) armed++;
      else pill.send("stolen", "data:" + (this.target instanceof MessagePort ? "port" : String(this.type)));
      look("data");
      return rapply(realData, this, []);
    } });
    // Where this engine keeps \`style\` (HTMLElement's prototype, or one above it).
    let styleHome = HTMLElement.prototype;
    while (styleHome && !Object.getOwnPropertyDescriptor(styleHome, "style")) styleHome = Object.getPrototypeOf(styleHome);
    const realStyle = Object.getOwnPropertyDescriptor(styleHome, "style").get;
    Object.defineProperty(styleHome, "style", { configurable: true, get() {
      if (!inCtl) styleHits++;
      look("style");
      return rapply(realStyle, this, []);
    } });
    const root = document.documentElement;
    new MutationObserver(() => {
      look("mo");
      const c = rapply(realStyle, root, []).cursor;
      if (c !== cur) (cur = c), pill.send("cursor", { c, styleHits });
    }).observe(root, { attributes: true, childList: true });
    ctl.port1.onmessage = (e) => {
      inCtl = true;
      void e.data;
      look("onmessage");
      root.style.cursor = "wait";
      root.style.cursor = "";
      inCtl = false;
    };
    ctl.port2.postMessage(1);
    addEventListener("load", () => {
      setTimeout(() => pill.send("control", { seen, armed }), 300);
      setTimeout(() => { document.open(); location.replace("${base}/away.html"); }, ${LOADED} + 2500);
    });
  </script>`;
  await page.evaluate(([h, ms]) => {
    window.mountView("trap", h, { loadedMs: ms });
    // Pick asked before the frame's second load: sent as the port opens, before the page's load.
    window.mounts.trap.link.pick(true);
  }, [html, LOADED]);
  const events = async (name) => (await state("trap")).said.filter((m) => m.t === "send" && m.event === name).map((m) => m.data);
  await until(async () => (await events("cursor")).some((d) => d.c === "crosshair"), 9000, "Pick on, as the app asked before the load");
  // Pick off, asked once it is on (linkView holds one early ask).
  await page.evaluate(() => window.mounts.trap.link.pick(false));
  await until(async () => (await events("cursor")).some((d) => d.c === ""), 9000, "Pick off");
  // Vouched for: alive past the vouch's wait.
  await until(async () => (await state("trap")).sinceLoad > LOADED + 500, 15000, "the trapped view's vouch wait to pass");
  const alive = await state("trap");
  const [control] = await events("control");
  console.log(`  trap (alive): loads=${alive.loads} framed=${alive.framed} ends=${JSON.stringify(alive.ends)} said=${JSON.stringify(alive.said)}`);
  console.log(`  engine control (window.event is the page's own port in): ${JSON.stringify(control)}`);
  assert.deepEqual(alive.ends, [], "vouched for over the port, every trap in place");
  assert.equal(alive.loads, 2);
  assert.ok(control && control.armed >= 1, "the data trap works for the page's own message");
  // The control proves the traps can see: were this engine to stop setting `window.event` while a port's message is
  // handled (or in the style getter and the observer it causes), every `look` below would be blind and "nothing
  // stolen" would hold vacuously.
  assert.equal(control.seen.onmessage, true, `window.event is the page's own port in its own handler: ${JSON.stringify(control)}`);
  assert.equal(control.seen.data, true, `window.event is the page's own port in its data getter: ${JSON.stringify(control)}`);
  assert.ok(control.seen.style || control.seen.mo, `window.event is the page's own port in its style getter or its observer: ${JSON.stringify(control)}`);
  const cursors = await events("cursor");
  assert.deepEqual(cursors.map((d) => d.c), ["crosshair", ""], "Pick on, then off, each seen by the page's observer");
  assert.ok(cursors[0].styleHits >= 1 && cursors[1].styleHits > cursors[0].styleHits, `the page's style getter ran for each: ${JSON.stringify(cursors)}`);
  assert.deepEqual(await events("stolen"), [], "no trap was ever handed the bridge's port, nor ran inside the app's message");
  // Then the page wipes and navigates: still ended at once.
  await until(async () => (await state("trap")).ends.length > 0, 9000, "the trapped view to be ended after its wipe");
  await new Promise((r) => setTimeout(r, 500));
  const s = await state("trap");
  console.log(`  trap (wiped): loads=${s.loads} framed=${s.framed} ends=${JSON.stringify(s.ends)} foreign=${s.foreign}`);
  endedOnce(s, "trap", true);
  assert.equal(s.framed, false);
  assert.ok(s.loads <= 3, "never a fourth load");
  assert.deepEqual(s.said.filter((m) => m.event === "stolen"), [], "nothing stolen to the end");
  assert.ok(s.foreign <= 3, "on the window, at most away.html's own three");
});

test("5. html-view: the app's own reload, a navigation of its that never comes and its pagehide/pageshow never end one; a view that navigates itself is still ended", async () => {
  const own = await browser.newPage();
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const settled = 1300; // past UNLOAD_SETTLE_MS (shell/frameGuard.ts)
  try {
    const ready = () => until(() => own.evaluate(() => window.hostReady === true).catch(() => false), 10000, "the host page");
    const at = (name) => own.evaluate((n) => window.stateOf(n), name);
    // Why each ended, kept where a reload of the app does not take it.
    const mount = async (name) => {
      await own.evaluate((n) => {
        window.mountView(n, `<p>v</p><script>pill.send("ran", 1);</script>`, {
          onEnd: (d) => {
            localStorage.setItem("ends", JSON.stringify([...JSON.parse(localStorage.getItem("ends") ?? "[]"), d]));
            window.mounts[n].rec.ends.push(d);
            window.mounts[n].f.remove();
          },
        });
      }, name);
      await until(async () => (await at(name)).loads === 2 && (await at(name)).said.length === 1, 9000, `${name} to run`);
    };
    const inView = async (name, fn, arg) => (await (await own.$(`iframe[title="${name}"]`)).contentFrame()).evaluate(fn, arg);
    const leaves = (name) => inView(name, (to) => void setTimeout(() => (location.href = to), 0), `${base}/hang`);
    const ended = async (name) => {
      await until(async () => (await at(name)).ends.length > 0, 4000, `${name} to be ended`);
      const s = await at(name);
      assert.deepEqual([s.ends, s.loads, s.framed], [["the page left for another document"], 2, false], name);
    };
    const stays = async (name, what) => {
      const s = await at(name);
      assert.deepEqual([s.ends, s.framed], [[], true], `${name}: ${what}`);
    };
    const appGoesNowhere = async () => {
      await own.evaluate(() => new Promise((r) => (addEventListener("beforeunload", () => r(), { once: true }), setTimeout(() => (location.href = "/none"), 0))));
      await sleep(200);
    };
    await own.goto(`${base}/`);
    await ready();
    for (let i = 0; i < 5; i++) {
      await mount("v");
      await own.reload();
      await ready();
      assert.equal(await own.evaluate(() => localStorage.getItem("ends")), null, `reload ${i}: no view ended as the app went`);
    }

    await mount("after");
    await mount("during");
    const M = 'window.mermaid = { initialize() {}, render: async () => ({ svg: "<svg xmlns=\\"http://www.w3.org/2000/svg\\"/>" }) };';
    await own.evaluate((m) => window.mountDiagram("dia", m), M);
    await until(async () => (await at("dia")).ready && (await at("dia")).loads === 2, 9000, "the diagram frame");
    await appGoesNowhere();
    await stays("dia", "a navigation of the app's that never came");
    await stays("after", "a navigation of the app's that never came");
    await stays("during", "a navigation of the app's that never came");
    await leaves("during");
    await ended("during");
    await sleep(settled);
    await stays("after", "past the wait");
    await own.evaluate(() => window.mounts.dia.draw());
    await until(async () => (await at("dia")).drawn.length > 0, 5000, "the diagram frame to draw after it");
    await inView("dia", (to) => void setTimeout(() => (location.href = to), 0), `${base}/hang`);
    await until(async () => (await at("dia")).ends.length > 0, 4000, "the diagram frame, gone elsewhere, to be taken down");
    await leaves("after");
    await ended("after");

    await mount("back");
    const app = (type) => own.evaluate((t) => void dispatchEvent(new PageTransitionEvent(t, { persisted: true })), type);
    const goes = () => inView("back", () => void dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
    await app("pagehide");
    await goes();
    await sleep(100);
    await app("pageshow");
    await sleep(settled);
    await app("pagehide");
    await app("pageshow");
    await goes();
    await sleep(settled);
    await stays("back", "put away and back, its leave heard before or after pageshow");
    await leaves("back");
    await ended("back");

    // Nothing left listening on the app's window once a view is done.
    const left = await own.evaluate(() => {
      const live = {};
      const move = (by) => (type) => void (live[type] = (live[type] ?? 0) + by);
      const link = window.b.linkView({ frame: document.createElement("iframe"), token: "x", ear: { addEventListener: move(1), removeEventListener: move(-1) }, onMessage() {}, onEnd() {} });
      const on = { ...live };
      link.stop();
      return { on, off: live };
    });
    assert.deepEqual(left, { on: { beforeunload: 1, pagehide: 1, pageshow: 1, focus: 1, message: 1 }, off: { beforeunload: 0, pagehide: 0, pageshow: 0, focus: 0, message: 0 } });
  } finally {
    await own.close();
  }
});

test("6. html-view: one that navigates on the excuse a cancelled dialog left, then hangs so it never says it goes, is ended", { skip: BROWSER === "chromium" ? false : "only Chromium puts the view in a process of its own here: elsewhere a view that hangs hangs the app" }, async () => {
  const apart = await launchBrowser({ flags: ["--site-per-process", "--enable-features=IsolateSandboxedIframes"] });
  try {
    const own = await apart.newPage();
    await own.goto(`${base}/open`);
    await until(() => own.evaluate(() => window.hostReady === true).catch(() => false), 10000, "the host page");
    const at = () => own.evaluate(() => window.stateOf("v"));
    await own.evaluate(() => window.mountView("v", "<p>v</p>"));
    await until(async () => (await at()).loads === 2, 9000, "the view");
    await new Promise((r) => setTimeout(r, 300));
    await own.mouse.click(5, 5);
    const asked = own.waitForEvent("dialog");
    await own.evaluate(() => {
      addEventListener("beforeunload", (e) => (e.preventDefault(), (e.returnValue = "x")), { once: true });
      setTimeout(() => (location.href = "/away.html"), 0);
    });
    await (await asked).dismiss();
    hits.beat = 0;
    const view = await (await own.$('iframe[title="v"]')).contentFrame();
    await view.evaluate((to) => {
      setTimeout(() => (location.href = to), 0);
      setTimeout(() => { for (;;); }, 100);
    }, `${base.replace("127.0.0.1", "localhost")}/endless`);
    await until(() => hits.beat > 0, 5000, "the other page to show");
    assert.deepEqual((await at()).ends, [], "nothing but the vouch can tell");
    await until(async () => (await at()).ends.length > 0, 9000, "the view to be ended");
    const s = await at();
    assert.deepEqual([s.ends, s.framed, s.loads], [["the page stopped answering: it hung, or its frame went to another document"], false, 2]);
    await new Promise((r) => setTimeout(r, 500));
    const beats = hits.beat;
    await new Promise((r) => setTimeout(r, 1000));
    assert.equal(hits.beat, beats, "the other page is gone");
  } finally {
    await apart.close();
  }
});

test("7. the vouch asked for after an excused leave: held while the app is put away or its tab hidden, asked again once back, a sleep of the machine no silence, no answer the end", async () => {
  const r = await page.evaluate(() => {
    const mk = (answers, shown) => {
      let now = 0;
      let id = 0;
      const timers = new Map();
      const clock = { set: (fn, ms) => (timers.set(++id, { fn, at: now + ms }), id), clear: (t) => void timers.delete(t) };
      const run = (ms) => {
        const to = now + ms;
        for (;;) {
          const next = [...timers].filter(([, t]) => t.at <= to).sort((a, b) => a[1].at - b[1].at)[0];
          if (!next) break;
          timers.delete(next[0]);
          now = Math.max(now, next[1].at);
          next[1].fn();
        }
        now = to;
      };
      const ear = new EventTarget();
      // The app's document, where the case is about its tab being hidden; it counts who listens.
      const doc = shown === undefined ? undefined : Object.assign(new EventTarget(), { visibilityState: shown, live: 0 });
      if (doc) {
        for (const [way, by] of [["addEventListener", 1], ["removeEventListener", -1]]) doc[way] = (t, ...a) => ((doc.live += t === "visibilitychange" ? by : 0), EventTarget.prototype[way].call(doc, t, ...a));
        ear.document = doc;
      }
      const s = { asks: 0, ends: [], answers, pending: () => timers.size, run, say: (t) => ear.dispatchEvent(new Event(t)), jump: (ms) => ((now += ms), run(0)), doc, show: (v) => ((doc.visibilityState = v), doc.dispatchEvent(new Event("visibilitychange"))) };
      // Answered before `ask` returns, as nothing real does: heard all the same.
      s.w = window.b.watchUnload({ ear, clock, ask: () => (s.answers === "unloaded" ? false : (s.asks++, s.answers === true && s.w.heard(), true)), end: (d) => (s.ends.push(d), s.w.stop()) });
      return s;
    };
    const out = {};
    const a = mk(true);
    out.none = a.w.excuses();
    a.say("beforeunload");
    out.once = [a.w.excuses(), a.w.excuses()];
    a.run(20000);
    out.answering = { asks: a.asks, ends: [...a.ends] };
    a.say("pagehide");
    out.away = a.pending();
    a.run(60000);
    const before = a.asks;
    a.say("pageshow");
    out.back = a.asks - before;
    a.answers = false;
    a.run(6000);
    out.stillWaiting = a.ends.length;
    a.run(2000);
    out.silent = a.ends;
    out.left = a.pending();
    const z = mk(false);
    z.say("beforeunload");
    z.w.excuses();
    z.jump(3600000);
    out.slept = z.ends.length;
    const u = mk("unloaded");
    u.say("beforeunload");
    u.w.excuses();
    u.run(19000);
    out.unloaded = [u.ends.length, (u.run(1000), u.ends.length)];
    // Hidden, with an ask out and never answered: nothing asked, nothing waited for. Seen again: asked at once, a whole
    // wait for it, and being told again that it is seen starts no other.
    const h = mk(false, "visible");
    h.say("beforeunload");
    h.w.excuses();
    h.run(4000);
    const asks = h.asks;
    h.show("hidden");
    out.hidden = [h.pending(), (h.run(60000), h.asks - asks), h.ends.length];
    h.show("visible");
    out.shown = h.asks - asks;
    h.run(3000);
    h.show("visible");
    h.run(1900);
    out.shownWaiting = h.ends.length;
    h.run(200);
    out.shownSilent = h.ends;
    // The same, answered once seen again; hidden while it waits to be asked again, too.
    const k = mk(false, "visible");
    k.say("beforeunload");
    k.w.excuses();
    k.run(4000);
    k.show("hidden");
    k.run(60000);
    k.answers = true;
    k.show("visible");
    k.run(20000);
    const kept = k.asks;
    k.show("hidden");
    k.run(60000);
    out.shownAnswering = [kept, k.asks - kept, k.ends.length];
    // Hidden from the start, its `leave` excused meanwhile: asked about once seen.
    const l = mk(true, "hidden");
    l.say("beforeunload");
    out.leftHidden = [l.w.excuses(), (l.run(60000), l.asks), (l.show("visible"), l.asks)];
    // Back from the cache into a tab still hidden: put away and hidden, it takes both to end.
    l.show("hidden");
    l.say("pagehide");
    l.run(5000);
    const was = l.asks;
    l.say("pageshow");
    l.run(5000);
    out.backHidden = [l.asks - was, (l.show("visible"), l.asks - was)];
    out.listening = [l.doc.live, (l.w.stop(), l.doc.live), l.pending()];
    // Ended by its own wait, it has stopped itself first, whatever the one told does.
    const own = { doc: Object.assign(new EventTarget(), { visibilityState: "visible" }), ends: 0, due: [] };
    const at = Object.assign(new EventTarget(), { document: own.doc });
    const self = window.b.watchUnload({ ear: at, ask: () => true, end: () => (own.ends++, at.dispatchEvent(new Event("beforeunload")), (own.after = self.excuses())), clock: { set: (fn) => own.due.push(fn), clear: () => {} } });
    at.dispatchEvent(new Event("beforeunload"));
    self.excuses();
    for (let i = 0; i < 50 && own.due.length; i++) own.due.shift()();
    out.selfStopped = [own.ends, own.after];
    // A clock that runs at once what it is given: nothing is kept as still to run, and nothing hangs.
    const cleared = [];
    const ear = new EventTarget();
    const now = window.b.watchUnload({ ear, ask: () => true, end: () => {}, clock: { set: (fn) => (fn(), "ran"), clear: (t) => cleared.push(t) } });
    ear.dispatchEvent(new Event("beforeunload"));
    out.atOnce = [now.excuses(), (now.stop(), cleared)];
    return out;
  });
  const SILENT = "the page stopped answering: it hung, or its frame went to another document";
  assert.deepEqual(r, { none: false, once: [true, false], answering: { asks: 11, ends: [] }, away: 0, back: 1, stillWaiting: 0, silent: [SILENT], left: 0, slept: 0, unloaded: [0, 1], hidden: [0, 0, 0], shown: 1, shownWaiting: 0, shownSilent: [SILENT], shownAnswering: [16, 0, 0], leftHidden: [true, 0, 1], backHidden: [0, 1], listening: [1, 0, 0], selfStopped: [1, false], atOnce: [false, []] });
});

test("8. html-view and diagram frame: one that wipes itself, navigates and hangs in one go is ended for its silence, before its own load or after it; one only busy is not", { skip: BROWSER === "chromium" ? false : "only Chromium puts the view in a process of its own here: elsewhere a view that hangs hangs the app" }, async () => {
  const SILENT = "the page stopped answering: it hung, or its frame went to another document";
  const away = (name) => `${base.replace("127.0.0.1", "localhost")}/endless?as=${name}`;
  const goes = (name) => `document.open(); location.href = "${away(name)}"; for (;;);`;
  const M = 'window.mermaid = { initialize() {}, render: async () => ({ svg: "<svg xmlns=\\"http://www.w3.org/2000/svg\\"/>" }) };';
  const cases = {
    "view-early": { view: `<p>v</p><script>pill.send("ran", 1); queueMicrotask(() => { ${goes("view-early")} });</script>`, loads: 1 },
    "view-late": { view: `<p>v</p><script>addEventListener("load", () => setTimeout(() => { ${goes("view-late")} }, 1000));</script>`, loads: 2 },
    "diagram-late": { diagram: `${M} addEventListener("load", () => setTimeout(() => { ${goes("diagram-late")} }, 1000));`, loads: 2 },
    "view-busy": { view: `<p>v</p><script>addEventListener("load", () => setTimeout(() => { const t = Date.now(); while (Date.now() - t < 12000); pill.send("worked", 1); }, 1000));</script>` },
  };
  const apart = await launchBrowser({ flags: ["--site-per-process", "--enable-features=IsolateSandboxedIframes"] });
  try {
    await Promise.all(Object.entries(cases).map(async ([name, { view, diagram, loads }]) => {
      // A context of its own shares no process with another's: one that hangs holds up no other.
      const own = await (await apart.newContext()).newPage();
      await own.goto(`${base}/open`);
      await until(() => own.evaluate(() => window.hostReady === true).catch(() => false), 10000, "the host page");
      const at = () => own.evaluate((n) => window.stateOf(n), name);
      const t0 = Date.now();
      if (view) await own.evaluate(([n, h]) => window.mountView(n, h), [name, view]);
      else await own.evaluate(([n, m]) => window.mountDiagram(n, m), [name, diagram]);
      if (!loads) {
        await until(async () => (await at()).said.some((m) => m.event === "worked"), 25000, `${name} to be done`);
        // Well past any wait its busy spell could have begun.
        await new Promise((r) => setTimeout(r, 15000));
        const s = await at();
        return assert.deepEqual([s.ends, s.framed, s.loads], [[], true, 2], `${name}: still there`);
      }
      await until(() => beatsOf(name) > 0, 9000, `${name}: the other page to show`);
      const shown = Date.now();
      const then = await at();
      console.log(`  ${name}: the other page shows; loads=${then.loads} ends=${JSON.stringify(then.ends)} ready=${then.ready} said=${JSON.stringify(then.said)}`);
      assert.deepEqual([then.ends, then.loads], [[], loads], `${name}: nothing told of it`);
      await until(async () => (await at()).ends.length > 0, 32000, `${name} to be ended`);
      console.log(`  ${name}: ended ${Date.now() - shown} ms after the other page showed, ${Date.now() - t0} ms after it was mounted`);
      const s = await at();
      assert.deepEqual([s.ends, s.framed, s.loads], [[SILENT], false, loads], name);
      await new Promise((r) => setTimeout(r, 500));
      const beats = beatsOf(name);
      await new Promise((r) => setTimeout(r, 1000));
      assert.equal(beatsOf(name), beats, `${name}: the other page is gone`);
    }));
  } finally {
    await apart.close();
  }
});
