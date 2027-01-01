// Sidebar Pages (S3): the runtime in a real browser. The unit tests run the bootstrap on a stand-in DOM, which cannot
// show what only a browser enforces; this runs the production build of `src/sidebar-pages` in real Chromium, the host
// page served under the hub's own policy (front.rs `APP_CSP`: `script-src 'self' 'wasm-unsafe-eval'`, no inline script)
// and the sandbox host page under its own (`SANDBOX_FRAME_CSP`), as a hub and app.pill.link serve them, and proves:
//   1. a fresh mount loads the sandbox host page, never `srcdoc` (which would take the app's policy, and no script of
//      the View's would run), on a channel of its own, and fires exactly two `load`s (no false kill on navigation);
//   2. the MessageChannel handshake completes, `pill.ready()` reaches the app, and a theme push changes the tokens in
//      the same document (no reload);
//   3. the two policies block `import("https://...")`, `import("data:...")`, a nonce'd `<script src>`, an
//      `<svg><script href>` and an un-nonce'd inline script, and still run the nonce'd bootstrap and Page script;
//   4. `Object.prototype` setters and capture listeners a Page adds cannot read the token or stop `leave`, and the
//      View's first script cannot read the hand-off message (its channel, the page with the token and the nonce) as
//      `window.event` (the host page writes from a task of its own, never inside its `message` listener);
//   5. a Page that navigates away is ended, and the document it navigated to can neither hear nor call the app;
//   6. `window.localStorage` and `window.sessionStorage` work in the hardened frame with no `SecurityError`, and the
//      host's own `localStorage['pill.hub']` can be neither read nor written from it;
//   7. two Views sharing one member store sync `localStorage` live with real `StorageEvent`s (`storageArea` the
//      View's own `localStorage`), never to the View that wrote, and a reload starts from what was synced;
//   8. `window.pill.auth` opens the host's own sheet outside the View's frame: the member types into password fields
//      the View cannot reach, the value goes to the hub alone, the View hears how it stands (never a value), its
//      `subscribe` follows the change, a disconnect asks first, and nothing lands in the host's browser storage;
//   9. a View whose hub refuses a scope (all the member's Views, for a sealed View) hears nothing of it, not even a
//      change pushed before the refusal came, only why; a sheet for all the member's Views says how far it reaches and
//      shows the provider's id beside the View's name for it; and a View gone closes its open sheet, sending nothing.
//  10. a View's `<form>` hears `submit` (its handler keeps it in the page) and the View stays, sending nothing; a real
//      submit is refused by `form-action 'none'` (a violation the View itself observes; nothing reaches the server)
//      and, in Chromium, where it starts leaving first, ends the mount as any leaving does (WebKit refuses it before
//      any leaving, and the View stays); a frame that is only `sandbox="allow-scripts"` (an html-view's, the
//      diagram frame's) on the same host page never submits a form (in Chromium it never even hears `submit`).
//  11. a View that wipes its document (`document.open()`, which also wipes the bootstrap's leave guard) and navigates
//      before its own load is ended (its bootstrap says `reset` as it sees the wipe, and the frame's second load counts
//      only once the bootstrap vouches for it over the port), as is one that wipes and stays, or wipes in its own load
//      handler, each at once (its bootstrap's watch on the document, long before the vouch's wait); a normal View is
//      vouched for and outlives the vouch's wait (shortened for the run with the mount's own `loadedMs`).
//  12. a View that redefines `MessageEvent.prototype.data` before its second load never runs that getter for what the
//      app says (a `pill.call` reply, the `vouch`), so never holds the bootstrap's end of the channel; a wipe and a
//      navigation after are still told as `reset` and end it at once.
//  13. nothing of a View runs while the port's `message` is dispatched (when `window.event` is that message and its
//      `target` the bootstrap's port): a reply's `.then`, a `Map.prototype` method of its own and a `MutationObserver`
//      on `<html>` woken by the app's tokens and pick never see the port, and a wipe after is still told as `reset`.
//  14. the tone of a kit table's row pointed at or chosen (kit.css) is painted on that row alone, on a phone, a desk and
//      in a narrow pane, left to right and right to left, and a press on the row still chooses it. WebKit before 26.4
//      places nothing against a table's row and filled the page under the table: only a run there (Playwright 1.58 or
//      older, WebKit 26.0) shows that fault, a newer one passes without the kit's rules for it. The cells' soft corners
//      there cut nothing of the words: a card is drawn as with none, and a cell of two lines keeps all of them.
//  15. the app's page as the iPhone, iPad and Android apps load it, from files with no header: its own `<meta>` policy
//      alone keeps a View's frame from asking another site for anything, however it leaves and with nothing ending the
//      mount, where the same page without it does ask; and every site the app frames, and a `blob:` PDF, still load.
//  16. the app's own going is no fault of a View's: a real reload tells none, and what the View's `localStorage` held
//      unsent still reaches the member's store; nor is a navigation of the app's that never comes (cancelled at the
//      "Leave site?" dialog, or answered 204), nor its `pagehide` and `pageshow` (the back/forward cache: a `leave` said
//      going in is heard only once back). A View that navigates itself is still ended: in that very moment (each of the
//      app's events excuses one `leave`, and the frame's own hearing of it has used it), and once it has passed. One that
//      spends the excuse a cancelled dialog left, then hangs its own process so it never says another, is ended too: it
//      is asked to vouch from then on, and cannot.
//  17. a View that wipes itself, navigates and hangs its own process in one go, before its own load or after it, says
//      nothing of it in any way, and is ended for its silence; one only busy for 12 s is not.
//
// Part of `npm test`'s browser lane: Chromium, the headless Chrome `CHROME` names, driven by the app's playwright-core
// (playwright-launch.mjs). Alone: `CHROME=<headless Chrome> node --test test/sidebar-pages-browser.test.mjs`; with
// `PLAYWRIGHT_DIR=<folder with node_modules/playwright>` (the sandbox installs it in a scratch folder), that Playwright's
// own browsers: `BROWSER=webkit` runs it in WebKit (Safari, the PWA on iOS and iPadOS, and the WKWebView of the macOS,
// iOS and iPadOS apps) instead of Chromium, the default; `BROWSER=firefox` in Firefox.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { decodePng } from "./deliverables-chip-probe.mjs";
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
/** The policy the app's page says itself (index.html), the only one it has in the iOS and Android apps. */
const PAGE_POLICY = /<meta http-equiv="Content-Security-Policy" content="[^"]+" \/>/.exec(readFileSync(resolve(HERE, "../index.html"), "utf8"))?.[0];
assert.ok(PAGE_POLICY, "index.html says a policy");
const FRAME_HTML = readFileSync(resolve(HERE, "../public/sandbox/frame.html"), "utf8");
/** Which of Playwright's browsers this runs in. */

/** The app's build of the Sidebar Pages module, minified as it ships: in one file, the Chinese the app asks for late with it. */
async function bundle() {
  const { build } = await import("vite");
  const out = await build({
    configFile: false,
    logLevel: "silent",
    root: resolve(HERE, ".."),
    build: { write: false, minify: true, target: "es2022", lib: { entry: resolve(HERE, "../src/sidebar-pages/index.ts"), formats: ["es"], fileName: "sidebar-pages" }, rolldownOptions: { output: { codeSplitting: false } } },
  });
  const chunks = (Array.isArray(out) ? out[0] : out).output.filter((o) => o.type === "chunk");
  assert.equal(chunks.length, 1, "one chunk");
  return chunks[0].code;
}

// The app's page: it mounts Pages with the shipped runtime and keeps what it heard on `window`.
const HOST_JS = `
import * as sp from "/bundle.js";
const theme0 = { mode: "dark", frame: "desk", pointer: "fine", safeB: 0, kb: 0 };
window.sp = sp;
window.mounts = {};
window.mountIt = (name, html, opts) => {
  const box = document.createElement("div");
  box.id = name;
  document.body.append(box);
  const rec = { loads: 0, faults: [], ready: 0, reports: [], token: null };
  const m = sp.mountPage({
    parent: box, html, kitCss: sp.kitCss, theme: theme0, title: name,
    host: { call: (tool, args) => (rec.reports.push({ tool, args }), true), route: { get: () => ({}) } },
    onReady: () => rec.ready++,
    onFault: (f) => rec.faults.push(f),
    ...opts,
  }, { doc: document, win: window });
  rec.token = /"token":"([0-9a-f]{32})"/.exec(window.__pillFrameDoc(m.frame))[1];
  rec.src = m.frame.getAttribute("src");
  rec.srcdoc = m.frame.hasAttribute("srcdoc");
  m.frame.addEventListener("load", () => (rec.loads++, (rec.loadAt = performance.now())));
  window.mounts[name] = { rec, m };
};
window.stateOf = (name) => {
  const { rec, m } = window.mounts[name];
  const sinceLoad = rec.loadAt == null ? 0 : performance.now() - rec.loadAt;
  return { ...rec, readies: rec.ready, alive: m.alive, ready: m.ready, framed: !!m.frame && m.frame.isConnected, sinceLoad };
};
// A frame on the sandbox host page, handed \`html\` once it says it is ready on its channel (as shell/sandboxFrame.ts
// does), with no more than that.
const hostPage = (f, html) => {
  const channel = sp.mint();
  const onReady = (e) => {
    if (e.source !== f.contentWindow || e.data?.type !== "pill-frame-ready" || e.data.channel !== channel) return;
    removeEventListener("message", onReady);
    f.contentWindow.postMessage({ type: "pill-frame-doc", channel, html }, "*");
  };
  addEventListener("message", onReady);
  f.src = "/sandbox/frame.html#" + channel;
};
// A bare mount: the shipped assembler and bridge, but with nothing that ends it when it navigates, to show that the
// channel alone keeps a navigated document out.
window.rawMount = (name, html) => {
  const nonce = sp.mint();
  const token = sp.mint();
  const rec = { loads: 0, reports: [], hello: 0, leave: 0, windowMsgs: 0, release: null };
  const f = document.createElement("iframe");
  f.setAttribute("sandbox", sp.SANDBOX);
  f.setAttribute("referrerpolicy", sp.REFERRER);
  const b = new sp.Bridge({
    token, source: () => f.contentWindow,
    host: { call: (tool, args) => (rec.reports.push({ tool, args }), tool === "slow" ? new Promise((r) => (rec.release = r)) : true) },
    onHello: () => rec.hello++,
    onLeave: () => rec.leave++,
  });
  window.addEventListener("message", (e) => {
    if (e.source !== f.contentWindow || e.data?.type === "pill-frame-ready") return;
    if (!b.handle({ source: e.source, data: e.data, ports: e.ports })) rec.windowMsgs++;
  });
  f.addEventListener("load", () => rec.loads++);
  hostPage(f, sp.assemble({ html, nonce, token, kitCss: sp.kitCss, theme: theme0 }));
  document.body.append(f);
  b.arm();
  window.mounts[name] = { rec, b, f };
};
window.rawState = (name) => {
  const { rec, b } = window.mounts[name];
  return { loads: rec.loads, reports: rec.reports, hello: rec.hello, leave: rec.leave, windowMsgs: rec.windowMsgs, connected: b.connected };
};
window.rawPoke = (name) => {
  const { rec, b } = window.mounts[name];
  if (rec.release) rec.release({ secret: "answer" });
  b.tokens({ mode: "light", frame: "phone", pointer: "coarse", vars: { "--u-kb": "1px" } });
  b.pick(true);
};
// The member's own store as the hub keeps it, for every mount of this page: each write is told to every follower,
// the writer's own mount included, as the hub tells all of a member's devices.
window.memberStore = (() => {
  const data = new Map();
  const subs = new Set();
  let rev = 0;
  const tell = (c) => setTimeout(() => { for (const fn of Array.from(subs)) fn(c); }, 5);
  const store = {
    get: (key) => ({ key, value: data.has(key) ? data.get(key) : null }),
    set: async (key, value, opts) => {
      if (!opts || opts.scope !== "member") throw new Error("not the member's own store");
      if (data.get(key) === value) return { entry_rev: rev };
      data.set(key, value);
      tell({ key, value, scope: "member", entry_rev: ++rev, removed: false });
      return { entry_rev: rev };
    },
    delete: async (key, opts) => {
      if (!opts || opts.scope !== "member") throw new Error("not the member's own store");
      if (!data.has(key)) return { entry_rev: 0 };
      data.delete(key);
      tell({ key, scope: "member", entry_rev: 0, removed: true });
      return { entry_rev: 0 };
    },
    subscribe: (emit, opts) => {
      if (!opts || opts.scope !== "member") return () => {};
      subs.add(emit);
      return () => subs.delete(emit);
    },
  };
  const snapshot = () => Object.fromEntries(Array.from(data).filter(([k]) => k.startsWith("__ls__:")).map(([k, v]) => [k.slice(7), v]));
  return { data, store, snapshot, followers: () => subs.size };
})();
window.mountLs = (name, html) => {
  const box = document.createElement("div");
  box.id = name;
  document.body.append(box);
  const rec = { faults: [], ready: 0, reports: [] };
  const m = sp.mountPage({
    parent: box, html, kitCss: sp.kitCss, theme: theme0, title: name, localStorage: window.memberStore.snapshot(),
    host: { call: (tool, args) => (rec.reports.push({ tool, args }), true), store: window.memberStore.store },
    onReady: () => rec.ready++,
    onFault: (f) => rec.faults.push(f),
  }, { doc: document, win: window });
  window.mounts[name] = { rec, m };
};
window.lsState = (name) => {
  const { rec, m } = window.mounts[name];
  return { ready: rec.ready, faults: rec.faults, reports: rec.reports, alive: m.alive, store: Object.fromEntries(window.memberStore.data), followers: window.memberStore.followers() };
};
// The member's sign-ins as their hub keeps them (the device's \`Pill\` stood in for): only how each stands comes back.
window.authHub = (() => {
  const kept = new Map();
  const subs = new Set();
  const sent = [];
  const key = (p, o) => (o.scope === "workspace" ? "workspace" : "page:" + o.page) + ":" + p;
  const none = (p, scope) => ({ connected: false, provider: p, scope, expired: false });
  return {
    sent,
    kept,
    tell: (change) => subs.forEach((fn) => fn(change)),
    client: {
      pageAuthStatus: async (p, o) => kept.get(key(p, o))?.status ?? none(p, o.scope),
      pageAuthConnect: async (p, bundle, o) => {
        sent.push(bundle);
        const status = { connected: true, provider: p, scope: o.scope, kind: bundle.kind, account_label: bundle.account_label, expired: false, version: (kept.get(key(p, o))?.status.version ?? 0) + 1, access_token: "leak-check" };
        kept.set(key(p, o), { bundle, status });
        setTimeout(() => subs.forEach((fn) => fn({ page: o.page, status })), 5);
        return status;
      },
      pageAuthDisconnect: async (p, o) => {
        kept.delete(key(p, o));
        const status = none(p, o.scope);
        setTimeout(() => subs.forEach((fn) => fn({ page: o.page, status })), 5);
        return status;
      },
      onSidebarPageAuthChanged: (fn) => (subs.add(fn), () => subs.delete(fn)),
    },
  };
})();
window.mountAuth = (name, html, extra = {}) => {
  const box = document.createElement("div");
  box.id = name;
  document.body.append(box);
  const rec = { ready: 0, faults: [] };
  const base = window.authHub.client;
  // A hub that refuses a sealed View's every-View sign-in, a while after it is asked.
  const client = extra.hubRefusesWorkspace
    ? { ...base, pageAuthStatus: (p, o) => (o.scope === "workspace" ? new Promise((_, no) => setTimeout(() => no(Object.assign(new Error("a View in a sealed project uses only its own sign-ins"), { code: "sealed" })), 400)) : base.pageAuthStatus(p, o)) }
    : base;
  const gone = new AbortController();
  const auth = sp.createHostAuth({ client, page: "spg_01JD0000000000000000000019", view: "Release board", doc: document, ...(extra.abortable ? { signal: gone.signal } : {}) });
  const m = sp.mountPage({
    parent: box, html, kitCss: sp.kitCss, theme: theme0, title: name, pageId: "spg_01JD0000000000000000000019",
    host: { auth },
    onReady: () => rec.ready++,
    onFault: (f) => rec.faults.push(f),
  }, { doc: document, win: window });
  window.mounts[name] = { rec, m, gone };
};
// A frame as an html-view or the diagram frame makes one: scripts only, no forms; what its page posts up, kept.
window.plainFrame = (name, html) => {
  const f = document.createElement("iframe");
  f.setAttribute("sandbox", "allow-scripts");
  const rec = { said: [] };
  addEventListener("message", (e) => e.source === f.contentWindow && e.data?.type !== "pill-frame-ready" && rec.said.push(e.data));
  hostPage(f, html);
  document.body.append(f);
  window.mounts[name] = { rec, f };
};
window.hostReady = true;
`;

// What a navigated document runs: it tries to reach the app every way it can and says what it heard.
const EVIL_HTML = `<!doctype html><title>away</title><script>
  const got = [];
  addEventListener("message", (e) => got.push(JSON.stringify(e.data)));
  parent.postMessage({ t: "call", id: 99, m: "call", a: ["report", { from: "away" }] }, "*");
  parent.postMessage({ pill: "0".repeat(32), t: "hello", kit: 1 }, "*", [new MessageChannel().port2]);
  const say = () => fetch("/away-report?got=" + encodeURIComponent(JSON.stringify(got)) + "&pill=" + (typeof window.pill), { mode: "no-cors" });
  setTimeout(say, 2500);
</script>`;

let server;
let base;
const hits = { x: 0, beat: 0, as: {}, hang: 0, example: 0, sent: 0, away: [] };
let browser;
let page;

before(async () => {
  const code = await bundle();
  server = createServer((req, res) => {
    const url = new URL(req.url, "http://x");
    // The app's page under the hub's own policy: no inline script runs here, so neither would a srcdoc frame's.
    if (url.pathname === "/") return res.writeHead(200, { "content-type": "text/html", "content-security-policy": APP_CSP }).end(`<!doctype html><meta charset="utf-8"><title>host</title><body><script src="/test-flag.js"></script><script type="module" src="/host.js"></script></body>`);
    // As the iOS and Android apps load it: from files, with no header, under what index.html says or (the control) nothing.
    if (url.pathname === "/shell/" || url.pathname === "/shell-bare/") return res.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><meta charset="utf-8">${url.pathname === "/shell/" ? PAGE_POLICY : ""}<title>shell</title><body><script src="/test-flag.js"></script><script type="module" src="/host.js"></script></body>`);
    // Before the module: the hand-off keeps what each frame was handed (\`__pillFrameDoc\`).
    if (url.pathname === "/test-flag.js") return res.writeHead(200, { "content-type": "text/javascript" }).end("globalThis.__PILL_TEST__ = true;");
    if (url.pathname === "/sandbox/frame.html") return res.writeHead(200, { "content-type": "text/html; charset=utf-8", ...(req.headers["x-shell"] ? {} : { "content-security-policy": SANDBOX_FRAME_CSP }), "cache-control": "no-store" }).end(FRAME_HTML);
    if (url.pathname === "/host.js") return res.writeHead(200, { "content-type": "text/javascript" }).end(HOST_JS);
    if (url.pathname === "/bundle.js") return res.writeHead(200, { "content-type": "text/javascript" }).end(code);
    if (url.pathname === "/x.js") {
      hits.x++;
      return res.writeHead(200, { "content-type": "text/javascript", "access-control-allow-origin": "*" }).end("window.__pwn = (window.__pwn || 0) + 1; export default 1;");
    }
    if (url.pathname === "/hang") {
      hits.hang++;
      setTimeout(() => res.end("<!doctype html>late"), 8000);
      return;
    }
    // A navigation that never commits: `beforeunload` is heard, and the page stays.
    if (url.pathname === "/none") return res.writeHead(204).end();
    // The app's page with no policy on what its frames may load (the mobile shells), so a View can reach another site.
    if (url.pathname === "/open") return res.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><meta charset="utf-8"><title>host</title><body><script src="/test-flag.js"></script><script type="module" src="/host.js"></script></body>`);
    // A page that shows at once and never finishes loading, answered `wait` ms late; it beats for as long as it lives.
    if (url.pathname === "/endless") {
      const to = `http://${req.headers.host}/beat?as=${url.searchParams.get("as") ?? ""}`;
      setTimeout(() => res.writeHead(200, { "content-type": "text/html" }).write(`<!doctype html><p>not the View</p><script>setInterval(() => fetch("${to}", { mode: "no-cors" }), 100)</script>${" ".repeat(4096)}`), Number(url.searchParams.get("wait")));
      return;
    }
    if (url.pathname === "/beat") {
      const as = url.searchParams.get("as");
      hits.as[as] = (hits.as[as] ?? 0) + 1;
      hits.beat++;
      return res.end("ok");
    }
    if (url.pathname === "/sent") {
      hits.sent++;
      return res.end("sent");
    }
    if (url.pathname === "/away.html") return res.writeHead(200, { "content-type": "text/html" }).end(EVIL_HTML);
    if (url.pathname === "/away-report") {
      hits.away.push({ got: JSON.parse(url.searchParams.get("got") ?? "[]"), pill: url.searchParams.get("pill") });
      return res.end("ok");
    }
    res.writeHead(404).end();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  base = `http://127.0.0.1:${server.address().port}`;
  browser = await launchBrowser();
  console.log(`${BROWSER} ${browser.version()}`);
  page = await browser.newPage();
  page.on("console", (m) => process.env.VERBOSE && console.log(`[page] ${m.text()}`));
  // A script from the network, if anything ever asked for it: served, so only the policy can be what stops it.
  await page.route("https://example.com/**", (route) => {
    hits.example++;
    return route.fulfill({ status: 200, contentType: "text/javascript", headers: { "access-control-allow-origin": "*" }, body: "window.__pwn = (window.__pwn || 0) + 1; export default 1;" });
  });
  const violations = [];
  page.on("console", (m) => /Content Security Policy/.test(m.text()) && violations.push(m.text()));
  await page.goto(base);
  await until(() => page.evaluate(() => window.hostReady === true), 10000, "the host page");
  assert.match((await page.evaluate(() => fetch("/").then((r) => r.headers.get("content-security-policy")))) ?? "", /script-src 'self' 'wasm-unsafe-eval';/);
  assert.deepEqual(violations, [], "the host page itself broke none of the app's policy");
});

after(async () => {
  await browser?.close();
  server?.close();
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(fn, ms = 5000, what = "condition") {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await sleep(50);
  }
}
const state = (name) => page.evaluate((n) => window.stateOf(n), name);
const frameOf = async (name) => (await page.$(`#${name} iframe`)).contentFrame();

test("0. the shipped module exports the v2 contract as data", async () => {
  const c = await page.evaluate(() => ({ keys: Object.keys(window.sp).sort(), tokens: window.sp.TOKEN_NAMES.length, calls: [...window.sp.CALLS], feeds: [...window.sp.FEEDS], rules: [...window.sp.RULE_IDS], ruleText: Object.keys(window.sp.RULES).length, icons: window.sp.ICON_NAMES.length, kit: window.sp.KIT_VERSION }));
  console.log(`  ${JSON.stringify({ ...c, keys: c.keys.length })}`);
  for (const k of ["TOKEN_NAMES", "CALLS", "FEEDS", "RULES", "RULE_IDS", "ICON_NAMES", "toCsv", "safeCsvFilename", "mountPage", "kitCss"]) assert.ok(c.keys.includes(k), k);
  assert.equal(c.tokens, 35, "22, and kit 3's 13 inks and tints");
  assert.equal(c.rules.length, 26, "19, F4-A's six Kit 2 parity rules, and a View's settings");
  assert.equal(c.ruleText, 26);
  assert.equal(c.icons, 27, "24, the wiki pin's book-open, and Built-In Views' shield and message");
  assert.equal(c.kit, 3);
});

test("1. a fresh mount loads the sandbox host page on its own channel, fires exactly two loads, and is not killed for them", async () => {
  for (const name of ["one", "two", "three"]) await page.evaluate(([n, html]) => window.mountIt(n, html), [name, `<main class="u-page"><p>${name}</p><script>pill.ready()</script></main>`]);
  await sleep(1500);
  for (const name of ["one", "two", "three"]) {
    const s = await state(name);
    console.log(`  ${name}: loads=${s.loads} ready=${s.ready} readies=${s.readies} alive=${s.alive} faults=${s.faults.length}`);
    assert.equal(s.srcdoc, false, `${name}: never srcdoc`);
    assert.match(s.src, /^\/sandbox\/frame\.html#[0-9a-f]{32}$/, `${name}: the sandbox host page`);
    assert.notEqual(s.src.slice(-32), s.token, `${name}: the channel is not the token`);
    assert.equal(s.loads, 2, `${name}: two loads, the host page's and its page's`);
    assert.equal(s.readies, 1, `${name}: ready reached the app once`);
    assert.equal(s.alive, true);
    assert.deepEqual(s.faults, []);
  }
});

test("2. the channel opens, ready reaches the app, and a theme push changes tokens in the same document", async () => {
  await page.evaluate(() => window.mountIt("theme", `<main class="u-page"><input id="f"><script>window.__mark = "first document"; pill.ready()</script></main>`));
  await until(async () => (await state("theme")).ready, 5000, "ready");
  const f = await frameOf("theme");
  const read = () => f.evaluate(() => ({ mode: document.documentElement.dataset.mode, frame: document.documentElement.dataset.frame, kb: getComputedStyle(document.documentElement).getPropertyValue("--u-kb").trim(), inputPx: getComputedStyle(document.getElementById("f")).fontSize, mark: window.__mark, pill: typeof window.pill, frozen: Object.isFrozen(window.pill) }));
  const before = await read();
  assert.deepEqual([before.mode, before.frame, before.mark, before.pill, before.frozen], ["dark", "desk", "first document", "object", true]);
  await page.evaluate(() => window.mounts.theme.m.theme({ mode: "light", frame: "phone", pointer: "coarse", safeB: 34, kb: 300 }));
  await until(async () => (await read()).mode === "light", 3000, "the push");
  const now = await read();
  const s = await state("theme");
  console.log(`  before ${JSON.stringify(before)}\n  after  ${JSON.stringify(now)}  loads=${s.loads}`);
  assert.equal(now.frame, "phone");
  assert.equal(now.kb, "300px");
  assert.equal(now.inputPx, "15px", "a bare input is the phone frame's own type");
  assert.equal(now.mark, "first document", "the same document: no reload");
  assert.equal(s.loads, 2, "the push loaded nothing");
  assert.equal(s.alive, true);
});

test("3. the two policies run only inline nonce'd scripts: no script from any URL, no un-nonce'd inline, no eval", async () => {
  const probe = `<main class="u-page"><svg id="g" width="1" height="1"></svg><script>
    const out = { violations: [] };
    addEventListener("securitypolicyviolation", (e) => out.violations.push(e.effectiveDirective + " " + e.blockedURI));
    const nonce = document.currentScript.nonce;
    out.nonceKnown = !!nonce;
    (async () => {
      for (const [k, u] of [["importHttps", "https://example.com/x.js"], ["importLocal", "${"BASE"}/x.js"], ["importData", "data:text/javascript,window.__pwn=1"], ["importBlob", URL.createObjectURL(new Blob(["window.__pwn=1"], { type: "text/javascript" }))]]) {
        try { await import(u); out[k] = "ran"; } catch { out[k] = "blocked"; }
      }
      await new Promise((r) => { const s = document.createElement("script"); s.nonce = nonce; s.src = "${"BASE"}/x.js"; s.onload = () => ((out.nonceSrc = "ran"), r()); s.onerror = () => ((out.nonceSrc = "blocked"), r()); document.head.append(s); });
      await new Promise((r) => { const s = document.createElementNS("http://www.w3.org/2000/svg", "script"); s.setAttribute("href", "${"BASE"}/x.js"); document.getElementById("g").append(s); setTimeout(r, 800); });
      { const s = document.createElement("script"); s.textContent = "window.__inline = 1"; document.head.append(s); out.inlineNoNonce = window.__inline ? "ran" : "blocked"; }
      { const s = document.createElement("script"); s.nonce = nonce; s.textContent = "window.__inline2 = 1"; document.head.append(s); out.inlineNonced = window.__inline2 ? "ran" : "blocked"; }
      try { eval("1"); out.eval = "ran"; } catch { out.eval = "blocked"; }
      try { new Function("return 1")(); out.newFunction = "ran"; } catch { out.newFunction = "blocked"; }
      await new Promise((r) => setTimeout(r, 200));
      out.pwn = window.__pwn || 0;
      pill.call("report", out);
      pill.ready();
    })();
  </script></main>`.replaceAll("BASE", base);
  await page.evaluate((html) => window.mountIt("csp", html), probe);
  const s = await until(async () => {
    const x = await state("csp");
    return x.reports.length ? x : null;
  }, 15000, "the probe's report");
  const r = s.reports[0].args;
  console.log(`  ${JSON.stringify({ ...r, violations: r.violations.length })}\n  violations: ${r.violations.join(" | ")}\n  network: x.js=${hits.x} example.com=${hits.example}`);
  assert.equal(s.reports[0].tool, "report", "the nonce'd bootstrap ran (window.pill) and so did the nonce'd Page script");
  assert.equal(r.nonceKnown, true, "the Page can read its nonce, so the second policy is what stops it");
  for (const k of ["importHttps", "importLocal", "importData", "importBlob", "nonceSrc", "inlineNoNonce", "eval", "newFunction"]) assert.equal(r[k], "blocked", k);
  assert.equal(r.inlineNonced, "ran", "an inline nonce'd script still runs");
  assert.equal(r.pwn, 0, "no outside script ran");
  assert.equal(hits.x, 0, "nothing was even fetched from the server");
  assert.equal(hits.example, 0, "nor from the network");
  assert.ok(r.violations.length >= 5, "the refusals are the policy's");
  assert.equal((await state("csp")).alive, true);
});

test("4. Object.prototype setters and capture listeners a Page adds neither read the token nor stop leave", async () => {
  const html = `<main class="u-page"><script>
    // First, before anything else runs: what this script can see of the event it runs inside (none, if the host page
    // wrote this document from a task of its own rather than inside its message listener).
    const ev = window.event;
    let evRaw = "";
    try { evRaw = JSON.stringify(ev && ev.data) || ""; } catch { evRaw = "?"; }
    const evSeen = { type: (ev && ev.type) || null, doc: evRaw.includes("pill-frame-doc"), nonce: evRaw.includes(document.currentScript.nonce), token: /"token":"[0-9a-f]{32}"/.test(evRaw), bytes: evRaw.length };
    window.__seen = [];
    for (const k of ["pill", "t", "id", "m", "a", "dirty", "y", "selector", "message", "on", "code", "value"])
      Object.defineProperty(Object.prototype, k, { __proto__: null, configurable: true, set(v) { window.__seen.push(k + ":" + JSON.stringify(this)); throw new Error("hostile " + k); } });
    for (const t of ["pagehide", "beforeunload", "unload"]) addEventListener(t, (e) => e.stopImmediatePropagation(), true);
    pill.dirty(true);
    pill.saved();
    pill.call("report", { phase: "after setters", evSeen });
    pill.ready();
    setTimeout(() => { pill.call("report", { phase: "seen", seen: window.__seen.slice() }); setTimeout(() => (location.href = "${base}/hang"), 300); }, 300);
  </script></main>`;
  await page.evaluate((h) => window.mountIt("setters", h), html);
  const s = await until(async () => {
    const x = await state("setters");
    return x.faults.length ? x : null;
  }, 6000, "the mount to end");
  const seen = s.reports.find((r) => r.args.phase === "seen")?.args.seen;
  const evSeen = s.reports.find((r) => r.args.phase === "after setters")?.args.evSeen;
  console.log(`  reports=${s.reports.map((r) => r.args.phase).join(",")} readies=${s.readies} setterHits=${seen?.length} fault=${JSON.stringify(s.faults[0])} framed=${s.framed} hangRequests=${hits.hang} window.event=${JSON.stringify(evSeen)}`);
  assert.deepEqual(s.reports.map((r) => r.args.phase), ["after setters", "seen"], "calls still went out");
  assert.deepEqual(evSeen, { type: null, doc: false, nonce: false, token: false, bytes: 0 }, "the View's first script sees no window.event: not the hand-off, its token, its nonce or its channel");
  assert.equal(s.readies, 1, "ready still reached the app (once)");
  assert.deepEqual(seen, [], "no setter ever ran for a bridge message");
  assert.ok(!JSON.stringify(s.reports).includes(s.token));
  assert.equal(s.faults[0].kind, "navigation");
  assert.equal(s.faults[0].detail, "the page left for another document", "ended by leave, not by a second load: the slow page never loaded");
  assert.equal(s.alive, false);
  assert.equal(s.framed, false, "the frame is gone");
});

test("5. a document the Page navigates to can neither hear the app nor call it, even with nothing ending the mount", async () => {
  const html = `<main class="u-page"><script>
    pill.call("slow", {});
    pill.ready();
    setTimeout(() => (location.href = "${base}/away.html"), 300);
  </script></main>`;
  await page.evaluate((h) => window.rawMount("raw", h), html);
  await until(async () => (await page.evaluate(() => window.rawState("raw"))).loads >= 3, 6000, "the navigation");
  await sleep(500);
  // The app answers the pending call and pushes a theme and a pick: on the old channel, to no one.
  await page.evaluate(() => window.rawPoke("raw"));
  const away = await until(async () => hits.away[0], 8000, "the navigated document's report");
  const s = await page.evaluate(() => window.rawState("raw"));
  console.log(`  host: ${JSON.stringify(s)}\n  away heard: ${JSON.stringify(away)}`);
  assert.equal(s.hello, 1, "one hello, the bootstrap's");
  assert.ok(s.leave >= 1, "the bootstrap said it was leaving (beforeunload, then pagehide)");
  assert.deepEqual(s.reports.map((r) => r.tool), ["slow"], "the navigated document's call never reached the app");
  assert.ok(s.windowMsgs >= 2, "it tried, on the window, and was not heard");
  assert.deepEqual(away.got, [], "it heard nothing the app said: no reply, no theme, no pick");
  assert.equal(away.pill, "undefined");
});

test("6. localStorage and sessionStorage work in the hardened frame with no SecurityError, and the host's own pill.hub is out of reach", async () => {
  await page.evaluate(() => localStorage.setItem("pill.hub", "host-secret-token"));
  const probe = `<main class="u-page"><script>
    const out = { errors: [] };
    const tryIt = (k, f) => { try { out[k] = f(); } catch (e) { out[k] = "threw " + e.name; out.errors.push(k + ": " + e.name); } };
    tryIt("hubRead", () => localStorage.getItem("pill.hub"));
    tryIt("roundTrip", () => { localStorage.setItem("a", "1"); localStorage.b = 2; const v = localStorage.getItem("a") + localStorage.b + localStorage.length; localStorage.removeItem("a"); delete localStorage.b; return v + "/" + localStorage.length; });
    tryIt("clear", () => { localStorage.setItem("c", "3"); localStorage.clear(); return localStorage.length; });
    tryIt("hubWrite", () => (localStorage.setItem("pill.hub", "pwned"), localStorage.getItem("pill.hub")));
    tryIt("session", () => { sessionStorage.setItem("s", "1"); sessionStorage.t = "2"; return sessionStorage.getItem("s") + sessionStorage.t + sessionStorage.length + String(localStorage.getItem("s")); });
    tryIt("selfAndGlobal", () => self.localStorage === window.localStorage && globalThis.sessionStorage === window.sessionStorage && document.defaultView.localStorage === localStorage);
    tryIt("replace", () => { window.localStorage = { getItem: () => "forged" }; return localStorage.getItem("pill.hub"); });
    tryIt("redefine", () => { try { Object.defineProperty(window, "localStorage", { value: null }); return "redefined"; } catch (e) { return e.name; } });
    tryIt("quota", () => { try { localStorage.setItem("big", "x".repeat(300 * 1024)); return "stored"; } catch (e) { return e.name + ":" + (e instanceof DOMException); } });
    tryIt("parentStorage", () => { try { return parent.localStorage.getItem("pill.hub"); } catch (e) { return "blocked " + e.name; } });
    tryIt("parentDocument", () => { try { return parent.document.cookie; } catch (e) { return "blocked " + e.name; } });
    tryIt("indexedDB", () => { try { indexedDB.open("x"); return "opened"; } catch (e) { return "blocked " + e.name; } });
    pill.call("report", out);
    pill.ready();
  </script></main>`;
  await page.evaluate((html) => window.mountLs("storage", html), probe);
  const s = await until(async () => {
    const x = await page.evaluate(() => window.lsState("storage"));
    return x.reports.length ? x : null;
  }, 8000, "the storage probe's report");
  const r = s.reports[0].args;
  console.log(`  ${JSON.stringify(r)}`);
  assert.deepEqual(r.errors, [], "no SecurityError, nothing threw");
  assert.equal(r.hubRead, null, "the host's pill.hub is not the View's");
  assert.equal(r.hubWrite, "pwned", "the View writes its own key of that name");
  assert.equal(r.roundTrip, "122/0");
  assert.equal(r.clear, 0);
  assert.equal(r.session, "122null");
  assert.equal(r.selfAndGlobal, true);
  assert.equal(r.replace, "pwned", "window.localStorage cannot be replaced");
  assert.equal(r.redefine, "TypeError");
  assert.equal(r.quota, "QuotaExceededError:true");
  assert.match(r.parentStorage, /^blocked SecurityError/, "the host's own storage is another origin's");
  assert.match(r.parentDocument, /^blocked SecurityError/);
  await sleep(400);
  assert.equal(await page.evaluate(() => localStorage.getItem("pill.hub")), "host-secret-token", "the host's own pill.hub is untouched");
  const kept = await page.evaluate(() => Object.fromEntries(window.memberStore.data));
  assert.equal(kept["__ls__:pill.hub"], "pwned", "the View's key went to the member's own store, under __ls__:");
  assert.equal((await page.evaluate(() => window.lsState("storage"))).alive, true);
});

test("7. two Views sharing a member store sync localStorage live with real StorageEvents, never to the writer, and a reload keeps it", async () => {
  const view = `<main class="u-page"><script>
    window.__ev = [];
    addEventListener("storage", (e) => window.__ev.push({ key: e.key, oldValue: e.oldValue, newValue: e.newValue, url: e.url,
      real: e instanceof StorageEvent, area: e.storageArea === window.localStorage, trusted: e.isTrusted }));
    pill.ready();
  </script></main>`;
  await page.evaluate(() => window.memberStore.data.clear());
  for (const name of ["lsa", "lsb"]) await page.evaluate(([n, h]) => window.mountLs(n, h), [name, view]);
  await until(async () => (await page.evaluate(() => window.lsState("lsa").ready + window.lsState("lsb").ready)) === 2, 5000, "both ready");
  const a = await frameOf("lsa");
  const b = await frameOf("lsb");
  const events = (f) => f.evaluate(() => window.__ev);
  // A writes: B hears it as a real StorageEvent on its own localStorage; A hears nothing of its own write.
  await a.evaluate(() => localStorage.setItem("theme", "light"));
  await until(async () => (await events(b)).length === 1, 4000, "B's storage event");
  assert.deepEqual(await events(b), [{ key: "theme", oldValue: null, newValue: "light", url: "pill://view", real: true, area: true, trusted: false }]);
  assert.equal(await b.evaluate(() => localStorage.getItem("theme")), "light");
  // B changes it and removes another: A hears both, B nothing of its own.
  await a.evaluate(() => localStorage.setItem("filters", "open"));
  await until(async () => (await events(b)).length === 2, 4000, "B's second event");
  await b.evaluate(() => { localStorage.setItem("theme", "dark"); localStorage.removeItem("filters"); });
  await until(async () => (await events(a)).length === 2, 4000, "A's events");
  await sleep(400);
  const ea = await events(a);
  console.log(`  A heard ${JSON.stringify(ea)}\n  B heard ${JSON.stringify(await events(b))}`);
  assert.deepEqual(ea.map((e) => [e.key, e.oldValue, e.newValue, e.real, e.area]), [["theme", "light", "dark", true, true], ["filters", "open", null, true, true]]);
  assert.equal((await events(b)).length, 2, "no self-echo: B heard none of its own writes");
  assert.deepEqual(await a.evaluate(() => [localStorage.getItem("theme"), localStorage.getItem("filters"), localStorage.length]), ["dark", null, 1]);
  const stored = await page.evaluate(() => Object.fromEntries(window.memberStore.data));
  assert.deepEqual(stored, { "__ls__:theme": "dark" }, "the member's own store, under __ls__:");
  // The app's own push (another device, through the sync line): a clear is one event with no key.
  await page.evaluate(() => window.mounts.lsb.m.syncLocalStorage([{ op: "clear" }]));
  await until(async () => (await events(b)).length === 3, 4000, "B's clear event");
  assert.deepEqual((await events(b))[2], { key: null, oldValue: null, newValue: null, url: "pill://view", real: true, area: true, trusted: false });
  assert.equal(await b.evaluate(() => localStorage.length), 0);
  // A reload starts from what A's mount knows: the synced value.
  const followers = await page.evaluate(() => window.lsState("lsa").followers);
  await page.evaluate(() => window.mounts.lsa.m.reload({ force: true }));
  await until(async () => (await page.evaluate(() => window.lsState("lsa").ready)) === 2, 5000, "A ready again");
  const again = await frameOf("lsa");
  assert.equal(await again.evaluate(() => localStorage.getItem("theme")), "dark", "reloaded with the synced value");
  assert.equal(await page.evaluate(() => window.lsState("lsa").followers), followers, "the old mount stopped following; the new one follows");
});

test("8. pill.auth opens the host's sheet outside the View: the value goes to the hub alone and the View hears metadata", async () => {
  const view = `<main class="u-page"><script>
    window.__auth = { heard: [], results: [], errors: [] };
    pill.auth.subscribe("github", (s) => window.__auth.heard.push(s));
    window.__connect = () => pill.auth.connect("github", { kind: "oauth", label: "GitHub", loginUrl: "https://github.com/settings/tokens" }).then((s) => window.__auth.results.push(s), (e) => window.__auth.errors.push(e.code + ": " + e.message));
    window.__disconnect = () => pill.auth.disconnect("github").then((s) => window.__auth.results.push(s), (e) => window.__auth.errors.push(e.code));
    window.__bad = () => pill.auth.connect("github", { kind: "oauth", loginUrl: "javascript:alert(1)" }).catch((e) => window.__auth.errors.push(e.code));
    pill.ready();
  </script></main>`;
  const storageBefore = await page.evaluate(() => [localStorage.length, sessionStorage.length]);
  await page.evaluate((h) => window.mountAuth("authv", h), view);
  await until(async () => (await page.evaluate(() => window.mounts.authv.rec.ready)) === 1, 5000, "the View ready");
  const f = await frameOf("authv");
  const auth = () => f.evaluate(() => window.__auth);
  await until(async () => (await auth()).heard.length === 1, 4000, "the first status");
  assert.deepEqual((await auth()).heard[0], { connected: false, provider: "github", scope: "page", expired: false });
  // A sign-in page that is not https is refused before any sheet opens.
  await f.evaluate(() => { window.__bad(); });
  await until(async () => (await auth()).errors.length === 1, 4000, "the refusal");
  assert.equal((await auth()).errors[0], "bad_args");
  assert.equal(await page.locator("dialog.pa-sheet").count(), 0);
  // Connect: the host's own modal sheet, in the host's document.
  await f.evaluate(() => { window.__connect(); });
  const sheet = page.locator("dialog.pa-sheet[open]");
  await sheet.waitFor({ timeout: 4000 });
  assert.equal(await sheet.locator("h2").textContent(), "Sign in to GitHub");
  const text = await sheet.textContent();
  assert.ok(text.includes("Sign in once. Your credentials stay encrypted on your Pill Hub and are never readable by this View's code."), text);
  assert.ok(text.includes("This View only") && !/sidebar page/i.test(text), text);
  const token = page.locator("dialog.pa-sheet input[name=access_token]");
  assert.equal(await token.getAttribute("type"), "password");
  assert.equal(await token.getAttribute("autocomplete"), "off");
  const link = sheet.locator("a.pa-link");
  assert.deepEqual([await link.getAttribute("href"), await link.getAttribute("rel"), await link.getAttribute("target")], ["https://github.com/settings/tokens", "noopener noreferrer", "_blank"]);
  assert.equal(await sheet.locator("button[type=submit]").isDisabled(), true, "nothing to send yet");
  // The View cannot reach the sheet: it is not in the View's document.
  assert.equal(await f.evaluate(() => document.querySelectorAll("dialog, input[type=password]").length), 0);
  assert.equal(await f.evaluate(() => { try { return String(parent.document.title); } catch (e) { return "blocked"; } }), "blocked");
  await token.fill("gho_browser_secret_5150");
  await sheet.locator("input[name=account_label]").fill("octo@example.com");
  await sheet.locator("button[type=submit]").click();
  await until(async () => (await auth()).results.length === 1, 4000, "the View's answer");
  assert.equal(await page.locator("dialog.pa-sheet").count(), 0, "the sheet is gone");
  const result = (await auth()).results[0];
  assert.deepEqual(result, { connected: true, provider: "github", scope: "page", kind: "oauth", account_label: "octo@example.com", expired: false, version: 1 });
  assert.deepEqual(await page.evaluate(() => window.authHub.sent), [{ kind: "oauth", access_token: "gho_browser_secret_5150", account_label: "octo@example.com" }]);
  await until(async () => (await auth()).heard.length === 2, 4000, "the change followed");
  const everything = JSON.stringify(await auth()) + (await f.evaluate(() => document.documentElement.outerHTML));
  assert.ok(!everything.includes("gho_browser_secret_5150") && !everything.includes("leak-check"), "no value ever reached the View");
  // Disconnect asks first; called off, nothing changes.
  await f.evaluate(() => { window.__disconnect(); });
  await page.locator("dialog.pa-sheet[open]").waitFor({ timeout: 4000 });
  assert.equal(await page.locator("dialog.pa-sheet h2").textContent(), "Disconnect github?");
  await page.keyboard.press("Escape");
  await until(async () => (await auth()).results.length === 2, 4000, "the called-off answer");
  assert.equal((await auth()).results[1].connected, true);
  await f.evaluate(() => { window.__disconnect(); });
  await page.locator("dialog.pa-sheet[open] button.danger").click();
  await until(async () => (await auth()).results.length === 3, 4000, "the disconnect");
  assert.equal((await auth()).results[2].connected, false);
  // Nothing of it in the host's browser storage.
  assert.deepEqual(await page.evaluate(() => [localStorage.length, sessionStorage.length]), storageBefore);
  const stored = await page.evaluate(() => JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage }));
  assert.ok(!stored.includes("gho_browser_secret_5150"));
});

test("9. a refused scope is never heard of; a sheet for every View says how far it reaches; a View gone closes its sheet", async () => {
  // A sealed View following every View's sign-in: its hub refuses it, a change pushed meanwhile is never told.
  const sealed = `<main class="u-page"><script>
    window.__heard = [];
    pill.auth.subscribe("github", { scope: "workspace" }, (s) => window.__heard.push(s));
    pill.ready();
  </script></main>`;
  await page.evaluate((h) => window.mountAuth("sealedv", h, { hubRefusesWorkspace: true }), sealed);
  await until(async () => (await page.evaluate(() => window.mounts.sealedv.rec.ready)) === 1, 5000, "the sealed View ready");
  const sf = await frameOf("sealedv");
  await page.evaluate(() => window.authHub.tell({ status: { connected: true, provider: "github", scope: "workspace", kind: "oauth", account_label: "ana@example.com", expired: false, version: 7 } }));
  await until(async () => (await sf.evaluate(() => window.__heard.length)) === 1, 4000, "the refusal");
  await page.evaluate(() => window.authHub.tell({ status: { connected: true, provider: "github", scope: "workspace", account_label: "ana@example.com", expired: false, version: 8 } }));
  await new Promise((r) => setTimeout(r, 300));
  const heard = await sf.evaluate(() => window.__heard);
  assert.deepEqual(heard, [{ error: { code: "sealed", message: "a View in a sealed project uses only its own sign-ins" } }]);
  assert.ok(!JSON.stringify(heard).includes("ana@example.com"), "nothing of the member's every-View sign-in reached the sealed View");

  // A sheet for all the member's Views: how far it reaches, and the provider's id beside the View's name for it.
  const view = `<main class="u-page"><script>
    window.__results = [];
    window.__connect = () => pill.auth.connect("github", { kind: "bearer", scope: "workspace", label: "GitHub" }).then((s) => window.__results.push(s), (e) => window.__results.push(e.code));
    pill.ready();
  </script></main>`;
  await page.evaluate((h) => window.mountAuth("gonev", h, { abortable: true }), view);
  await until(async () => (await page.evaluate(() => window.mounts.gonev.rec.ready)) === 1, 5000, "the View ready");
  const gf = await frameOf("gonev");
  await gf.evaluate(() => { window.__connect(); });
  const sheet = page.locator("dialog.pa-sheet[open]");
  await sheet.waitFor({ timeout: 4000 });
  assert.equal(await sheet.locator(".pa-warn").textContent(), "Any View outside a sealed project can run actions with this sign-in.");
  assert.equal(await sheet.locator(".pa-id").textContent(), "github");
  assert.ok((await sheet.textContent()).includes("All your Views"));
  assert.equal(await sheet.locator(".u-field-h").textContent(), "Optional label shown in this View so you know which account is connected");
  const sentBefore = (await page.evaluate(() => window.authHub.sent)).length;
  await sheet.locator("input[name=secret]").fill("ghp_typed_then_gone_8642");
  // The View goes (the shell unmounts it): the sheet closes as called off, its fields emptied, nothing sent.
  await page.evaluate(() => window.mounts.gonev.gone.abort());
  await until(async () => (await page.locator("dialog.pa-sheet").count()) === 0, 4000, "the sheet closed");
  await until(async () => (await gf.evaluate(() => window.__results.length)) === 1, 4000, "the View's answer");
  assert.equal((await gf.evaluate(() => window.__results[0])).connected, false);
  assert.equal((await page.evaluate(() => window.authHub.sent)).length, sentBefore);
  assert.ok(!(await page.evaluate(() => document.documentElement.outerHTML)).includes("ghp_typed_then_gone_8642"));

  // Disconnecting every View's sign-in says every View stops.
  await page.evaluate(() => window.authHub.client.pageAuthConnect("github", { kind: "bearer", secret: "x-token-1", account_label: "ana@example.com" }, { page: "spg_01JD0000000000000000000019", scope: "workspace" }));
  const off = `<main class="u-page"><script>
    window.__off = () => pill.auth.disconnect("github", { scope: "workspace" });
    pill.ready();
  </script></main>`;
  await page.evaluate((h) => window.mountAuth("offv", h), off);
  await until(async () => (await page.evaluate(() => window.mounts.offv.rec.ready)) === 1, 5000, "the View ready");
  const of = await frameOf("offv");
  await of.evaluate(() => { window.__off(); });
  await page.locator("dialog.pa-sheet[open]").waitFor({ timeout: 4000 });
  assert.equal(await page.locator("dialog.pa-sheet .pa-lede").textContent(), "All your Views stop running with your github account (ana@example.com). Your hub forgets it.");
  await page.keyboard.press("Escape");
  await until(async () => (await page.locator("dialog.pa-sheet").count()) === 0, 4000, "called off");
});

test("10. a View's form hears submit and sends nothing; a real submit is refused by form-action and sends nothing (Chromium also ends the View); a frame with scripts only never submits", async () => {
  const html = `<main class="u-page"><form id="kept" action="${"BASE"}/sent" method="get"><input name="q" value="hello"><button id="go" type="submit">Send</button></form><p id="out">Waiting</p><script>
    const out = { violations: [], kept: 0 };
    addEventListener("securitypolicyviolation", (e) => out.violations.push(e.effectiveDirective));
    document.getElementById("kept").addEventListener("submit", (e) => { e.preventDefault(); out.kept++; document.getElementById("out").textContent = "Submitted"; });
    pill.ready();
    document.getElementById("go").click();
    setTimeout(() => pill.call("report", { ...out, text: document.getElementById("out").textContent }), 600);
  </script></main>`.replaceAll("BASE", base);
  const sentBefore = hits.sent;
  await page.evaluate((h) => window.mountIt("forms", h), html);
  const s = await until(async () => {
    const x = await state("forms");
    return x.reports.length ? x : null;
  }, 8000, "the form probe's report").catch(async (e) => {
    // Said with the mount's state, so a run that never reports shows why (killed, faulted, never ready).
    throw new Error(`${e.message}: ${JSON.stringify(await state("forms"))}`);
  });
  const r = s.reports[0].args;
  await sleep(500);
  const after = await state("forms");
  console.log(`  ${JSON.stringify(r)} loads=${after.loads} alive=${after.alive} faults=${JSON.stringify(after.faults)}`);
  assert.equal(r.kept, 1, "the View's own form heard submit");
  assert.equal(r.text, "Submitted");
  assert.ok(!r.violations.includes("form-action"), `a submit its handler keeps in the page is no navigation to refuse: ${JSON.stringify(r.violations)}`);
  assert.equal(after.alive, true, "the View stayed where it was");
  assert.equal(after.loads, 2, "no third document");
  assert.deepEqual(after.faults, []);

  // A form no handler holds back, submitted for real: form-action 'none' (the View's policy and the host page's) sends
  // it nowhere. What else happens is the engine's. Chromium starts leaving first (beforeunload), so the bootstrap's
  // leave guard ends the mount, as any navigation does. WebKit (Safari, the iOS and iPadOS PWA, the apps' WKWebView)
  // refuses the submit before any navigation starts: nothing leaves and the View stays. Either way nothing is sent and
  // no third document loads; a View's form keeps its submit in the page with preventDefault() to behave the same
  // everywhere.
  await page.evaluate(
    (h) => window.mountIt("bare", h),
    `<main class="u-page"><script>
      pill.ready();
      const bare = document.createElement("form");
      bare.action = "${base}/sent";
      bare.method = "post";
      document.body.append(bare);
      setTimeout(() => bare.requestSubmit(), 100);
    </script></main>`,
  );
  await until(async () => (await state("bare")).readies, 8000, "the bare View's ready").catch(async (e) => {
    throw new Error(`${e.message}: ${JSON.stringify(await state("bare"))}`);
  });
  // Long enough for the submit (at 100 ms) and any leaving it starts.
  await until(async () => (await state("bare")).faults.length, 2500, "the bare submit's end").catch(() => null);
  await sleep(800);
  const ended = await state("bare");
  console.log(`  bare (${BROWSER}): alive=${ended.alive} loads=${ended.loads} faults=${JSON.stringify(ended.faults)} sent=${hits.sent - sentBefore}`);
  assert.equal(ended.readies, 1, "it was ready before it submitted");
  if (ended.alive) {
    assert.notEqual(BROWSER, "chromium", "Chromium leaves on a real submit, so the View is ended");
    assert.deepEqual(ended.faults, [], "refused before any navigation: nothing to end");
    assert.equal(ended.loads, 2, "no third document");
    assert.equal(ended.framed, true);
  } else {
    assert.notEqual(BROWSER, "webkit", "WebKit refuses the submit before leaving, so the View stays");
    assert.deepEqual(ended.faults.map((f) => f.kind), ["navigation"]);
    assert.equal(ended.faults[0].detail, "the page left for another document", "ended as it left (the bootstrap's leave), never by a third document");
    assert.equal(ended.framed, false, "the frame is gone");
  }
  assert.equal(hits.sent, sentBefore, "nothing reached the server, from either form");

  // The same real submit with nothing ending the mount (the bare bridge), so the View lives on to say what it saw:
  // the refusal is form-action's own, observed in the View, and still nothing is sent.
  await page.evaluate(
    (h) => window.rawMount("rawSubmit", h),
    `<main class="u-page"><script>
      const out = { violations: [], submitted: 0 };
      addEventListener("securitypolicyviolation", (e) => out.violations.push(e.effectiveDirective || e.violatedDirective));
      pill.ready();
      const bare = document.createElement("form");
      bare.action = "${base}/sent";
      bare.method = "post";
      bare.addEventListener("submit", () => out.submitted++);
      document.body.append(bare);
      setTimeout(() => bare.requestSubmit(), 100);
      setTimeout(() => pill.call("report", { ...out, still: document.body.contains(bare) }), 900);
    </script></main>`,
  );
  const rawSubmit = await until(async () => {
    const x = await page.evaluate(() => window.rawState("rawSubmit"));
    return x.reports.length ? x : null;
  }, 8000, "the raw submit's report").catch(async (e) => {
    throw new Error(`${e.message}: ${JSON.stringify(await page.evaluate(() => window.rawState("rawSubmit")))}`);
  });
  await sleep(300);
  const seenSubmit = rawSubmit.reports[0].args;
  console.log(`  raw submit: ${JSON.stringify(seenSubmit)} loads=${rawSubmit.loads} leave=${rawSubmit.leave} sent=${hits.sent - sentBefore}`);
  assert.equal(rawSubmit.reports[0].tool, "report");
  assert.equal(seenSubmit.submitted, 1, "the form was submitted for real (no handler held it back)");
  assert.ok(seenSubmit.violations.includes("form-action"), `form-action refused it, as the View saw: ${JSON.stringify(seenSubmit.violations)}`);
  assert.equal(seenSubmit.still, true, "the View's document stayed: nothing replaced it");
  assert.equal(rawSubmit.loads, 2, "no third document");
  assert.equal(hits.sent, sentBefore, "nothing reached the server");

  // An html-view's or the diagram frame's: `sandbox="allow-scripts"` on the same host page, whose policy allows forms.
  // A frame gets only the flags both say, so its form, submitted for real with nothing holding it back, is never sent
  // and its document stays. Chromium does not even fire `submit` in it; WebKit fires `submit` in any sandboxed frame
  // (whatever its flags or the host page's policy say) and then refuses to submit, so it is heard there, never sent.
  const sentPlain = hits.sent;
  await page.evaluate(
    (b) =>
      window.plainFrame(
        "plain",
        `<!doctype html><body><script>
        const f = document.createElement("form");
        f.action = "${b}/sent";
        f.method = "post";
        let heard = 0;
        f.addEventListener("submit", () => heard++);
        document.body.append(f);
        f.requestSubmit();
        setTimeout(() => parent.postMessage({ heard, ran: true }, "*"), 400);
      </script>`,
      ),
    base,
  );
  const plain = await until(async () => (await page.evaluate(() => window.mounts.plain.rec.said))[0], 8000, "the plain frame's word");
  await sleep(300);
  console.log(`  plain frame (${BROWSER}): ${JSON.stringify(plain)} sent=${hits.sent - sentPlain}`);
  assert.equal(plain.ran, true, "its document stayed: the submit went nowhere");
  assert.equal(hits.sent, sentPlain, "a scripts-only frame's form never reached the server");
  if (BROWSER === "chromium") assert.equal(plain.heard, 0, "a scripts-only frame gained forms from the host page's policy");
  if (BROWSER === "webkit") assert.equal(plain.heard, 1, "WebKit fires submit in a sandboxed frame, then refuses it (if this changes, WebKit now matches Chromium)");
});

test("11. a View that wipes its document (document.open) and navigates before its own load is ended at once; a normal View outlives the vouch's wait", async () => {
  // #27336 Minor-3: `document.open()` wipes the document and the bootstrap's leave guard with it; a navigation queued
  // right after (before the wiped document's load) made the new document's load the frame's second, which the mount
  // took for its own page's. The second load now counts only once the bootstrap vouches for it over the port, and the
  // bootstrap says `reset` as it sees the wipe.
  const img = `<img alt="" src="data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="teal"/></svg>')}">`;
  const views = {
    // The report's own case: a delayed load, the wipe and the navigation queued in a microtask right after the hand-off.
    wipenav: `<main class="u-page">${img}<script>
      pill.call("report", { phase: "ran" });
      pill.ready();
      queueMicrotask(() => { document.open(); location.replace("${base}/away.html"); });
    </script></main>`,
    // Wiped and written again, staying: no navigation at all, and still not the document the app made.
    wipestay: `<main class="u-page">${img}<script>
      pill.call("report", { phase: "ran" });
      pill.ready();
      queueMicrotask(() => { document.open(); document.write("<!doctype html><p>wiped</p>"); document.close(); });
    </script></main>`,
    // Wiped in its own load handler (after the bootstrap heard the load), then away.
    wipeload: `<main class="u-page">${img}<script>
      pill.call("report", { phase: "ran" });
      pill.ready();
      addEventListener("load", () => { document.open(); location.replace("${base}/away.html"); });
    </script></main>`,
    // The control: a normal View, nothing else. Vouched for, it must outlive the vouch's wait.
    control: `<main class="u-page">${img}<script>pill.ready()</script></main>`,
  };
  // The control's vouch wait, shortened for the run (`LOADED_MS` is 20 s; three engines would wait a minute). The
  // wiped Views keep the full wait: ended well inside it, it was the bootstrap's watch that ended them, not the wait.
  const LOADED = 2500;
  const opts = { control: { loadedMs: LOADED } };
  const t0 = Date.now();
  for (const [name, html] of Object.entries(views)) await page.evaluate(([n, h, o]) => window.mountIt(n, h, o), [name, html, opts[name]]);
  const ended = {};
  await until(async () => {
    for (const name of ["wipenav", "wipestay", "wipeload"]) {
      if (ended[name]) continue;
      const s = await state(name);
      if (s.faults.length) ended[name] = { ...s, ms: Date.now() - t0 };
    }
    return Object.keys(ended).length === 3;
  }, 9000, "the three wiped Views to be ended");
  // Past the control's vouch wait, with room, counted from its own second load: it is still there.
  await until(async () => (await state("control")).sinceLoad > LOADED + 1000, 15000, "the control's vouch wait to pass");
  const control = await state("control");
  for (const [name, s] of Object.entries(ended)) console.log(`  ${name}: ended in ~${s.ms} ms, loads=${s.loads} fault=${JSON.stringify(s.faults[0])} framed=${s.framed} reports=${s.reports.map((r) => r.args.phase).join(",")}`);
  console.log(`  control: loads=${control.loads} alive=${control.alive} ready=${control.ready} faults=${control.faults.length}`);
  for (const [name, s] of Object.entries(ended)) {
    assert.equal(s.alive, false, `${name}: ended`);
    assert.equal(s.framed, false, `${name}: the frame is gone`);
    assert.equal(s.faults.length, 1, `${name}: one fault`);
    assert.equal(s.faults[0].kind, "navigation", `${name}: as any document the app did not put there`);
    assert.deepEqual(s.reports.map((r) => r.args.phase), ["ran"], `${name}: nothing else reached the app`);
    assert.equal(s.faults[0].detail, "the page reset its document", `${name}: told by its bootstrap as it saw the wipe`);
    assert.ok(s.ms < 2000, `${name}: at once, never by the vouch's wait`);
  }
  assert.equal(ended.wipenav.loads, 1, "wipenav: ended before away.html could load as the frame's second");
  assert.equal(control.alive, true, "a normal View is vouched for, never ended");
  assert.equal(control.loads, 2);
  assert.equal(control.ready, true);
  assert.deepEqual(control.faults, []);
});

test("12. a View that redefines MessageEvent.prototype.data never runs it for what the app says; a wipe after is still told as reset", async () => {
  // #29635 follow-up: the bootstrap read `e.data` live, so a getter the View put on `MessageEvent.prototype` ran with
  // `this` the event and its `target` the bootstrap's port: closed, nothing (no `reset`) is heard again, and a wipe
  // and navigation are caught only by the vouch's wait (20 s), if at all once the port is in another frame's hands.
  const trap = `
    const seen = { ran: 0, port: 0 };
    const real = Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data").get;
    const targetOf = Object.getOwnPropertyDescriptor(Event.prototype, "target").get;
    Object.defineProperty(MessageEvent.prototype, "data", { configurable: true, get() {
      seen.ran++;
      const t = targetOf.call(this);
      if (t instanceof MessagePort) { seen.port++; t.close(); }
      return real.call(this);
    } });
    const away = () => { document.open(); location.replace("${base}/away.html"); };`;
  const views = {
    // A call's reply: the app speaks with no action of the member's. Wiped once the next one settles too (a closed
    // port would never settle it, and the View would outlive the run's wait).
    trapcall: `<main class="u-page"><script>${trap}
      pill.ready();
      pill.call("report", { phase: "armed" }).then(() => {
        pill.call("report", { phase: "after", ran: seen.ran, port: seen.port }).then(away);
      });
    </script></main>`,
    // The vouch, asked as the frame's second load fires. Wiped a while after it.
    trapvouch: `<main class="u-page"><script>${trap}
      pill.ready();
      addEventListener("load", () => setTimeout(() => pill.call("report", { phase: "after", ran: seen.ran, port: seen.port }).then(away), 1000));
    </script></main>`,
  };
  const t0 = Date.now();
  for (const [name, html] of Object.entries(views)) await page.evaluate(([n, h]) => window.mountIt(n, h), [name, html]);
  // The full vouch wait (20 s) for both: ended well inside 9 s, it was the bootstrap's `reset` over its own port.
  const ended = {};
  await until(async () => {
    for (const name of Object.keys(views)) {
      if (ended[name]) continue;
      const s = await state(name);
      if (s.faults.length) ended[name] = { ...s, ms: Date.now() - t0 };
    }
    return Object.keys(ended).length === 2;
  }, 9000, "both trapped Views to be ended");
  for (const [name, s] of Object.entries(ended)) {
    console.log(`  ${name}: ended in ~${s.ms} ms, loads=${s.loads} fault=${JSON.stringify(s.faults[0])} reports=${JSON.stringify(s.reports.map((r) => r.args))}`);
    assert.equal(s.alive, false, `${name}: ended`);
    assert.equal(s.framed, false, `${name}: the frame is gone`);
    assert.equal(s.faults.length, 1, `${name}: one fault`);
    assert.equal(s.faults[0].kind, "navigation", `${name}: as any document the app did not put there`);
    assert.equal(s.faults[0].detail, "the page reset its document", `${name}: told by its bootstrap over its own port`);
    const after = s.reports.find((r) => r.args.phase === "after");
    assert.ok(after, `${name}: the View still spoke after the app did`);
    assert.equal(after.args.ran, 0, `${name}: its getter never ran for what the app said`);
    assert.equal(after.args.port, 0, `${name}: never held the bootstrap's port`);
    assert.equal(s.readies, 1, `${name}: ready reached the app`);
  }
  assert.deepEqual(ended.trapcall.reports.map((r) => r.args.phase), ["armed", "after"]);
  assert.equal(ended.trapvouch.loads, 2, "trapvouch: wiped after its second load, so the vouch had been asked");
});

test("13. nothing of a View runs while the port's message is dispatched: window.event never hands it the port", async () => {
  // #29635 follow-up (Review 2 #34089 N4): a browser keeps `window.event` (the port's `message`, its `target` the
  // bootstrap's port) through the handler and the microtask checkpoint after it. The bootstrap used to settle replies,
  // call `Map.prototype.get` and write the tokens there, so a View's `.then`, a method of its own or a
  // `MutationObserver` on `<html>` could take the port and close it: no `reset` would ever be heard.
  const html = `<main class="u-page"><script>
    const seen = { then: 0, map: 0, mo: 0, events: 0, ports: 0, self: { handler: false, micro: false } };
    // The engine's own say (Review 1 #34294 M2): does it set window.event, its target the port, for a port's onmessage
    // and the microtask checkpoint after? Where it does not, the counts below would hold with or without the fix.
    const own = new MessageChannel();
    own.port1.onmessage = () => {
      seen.self.handler = !!window.event && window.event.target === own.port1;
      queueMicrotask(() => (seen.self.micro = !!window.event && window.event.target === own.port1));
    };
    own.port2.postMessage(0);
    const grab = (why) => {
      seen[why]++;
      const ev = window.event;
      if (!ev) return;
      seen.events++;
      const t = ev.target;
      if (t instanceof MessagePort) { seen.ports++; t.close(); }
    };
    const mg = Map.prototype.get;
    Map.prototype.get = function (k) { grab("map"); return mg.call(this, k); };
    new MutationObserver(() => grab("mo")).observe(document.documentElement, { attributes: true });
    const away = () => { document.open(); location.replace("${base}/away.html"); };
    pill.ready();
    pill.call("report", { phase: "armed" }).then(() => { grab("then"); queueMicrotask(() => grab("then")); });
    addEventListener("load", () => setTimeout(() => pill.call("report", { phase: "after", ...seen }).then(away), 2000));
  </script></main>`;
  const t0 = Date.now();
  await page.evaluate((h) => window.mountIt("evtarget", h), html);
  await until(async () => (await state("evtarget")).loads === 2, 5000, "its own load");
  // The app speaks with no action of the member's: a theme change and a pick, each a write to <html>.
  await page.evaluate(() => {
    const { m } = window.mounts.evtarget;
    m.theme({ mode: "light", frame: "phone", pointer: "coarse", safeB: 0, kb: 0 });
    m.pick(true);
    m.pick(false);
  });
  let s;
  await until(async () => (s = await state("evtarget")).faults.length > 0, 9000, "the View to be ended");
  const ms = Date.now() - t0;
  console.log(`  evtarget: ended in ~${ms} ms, loads=${s.loads} fault=${JSON.stringify(s.faults[0])} reports=${JSON.stringify(s.reports.map((r) => r.args))}`);
  const after = s.reports.find((r) => r.args.phase === "after");
  assert.ok(after, "the View still spoke after the app did");
  console.log(`  ${BROWSER} sets window.event for a port's message: handler=${after.args.self.handler} microtask=${after.args.self.micro}`);
  // Every engine sets window.event, its target the port, in the handler and the microtask checkpoint after
  // (so a View's code run there could take the port): Chromium, WebKit and Firefox alike.
  assert.deepEqual(after.args.self, { handler: true, micro: true }, `${BROWSER} hands a port's onmessage window.event: what this test guards against`);
  assert.ok(after.args.then >= 2, "its reply's .then ran");
  assert.ok(after.args.map >= 1, "its Map.prototype.get ran");
  assert.ok(after.args.mo >= 1, "its MutationObserver woke for the tokens and the pick");
  assert.equal(after.args.events, 0, "never ran while window.event was set");
  assert.equal(after.args.ports, 0, "never handed the bootstrap's port through window.event");
  assert.equal(s.alive, false);
  assert.equal(s.framed, false);
  assert.equal(s.faults.length, 1);
  assert.equal(s.faults[0].kind, "navigation");
  assert.equal(s.faults[0].detail, "the page reset its document", "told by its bootstrap over its own port");
});

test("14. a table row's tone, pointed at or chosen, is painted on that row alone, on a phone, a desk and in a narrow pane", async () => {
  const [name, a, b, c] = [{ key: "name", label: "Campaign" }, { key: "a", label: "Runs", num: true }, { key: "b", label: "Cost", num: true }, { key: "c", label: "Clicks", num: true, prio: 2 }];
  const rows = ["Autumn", "Winter", "Spring"].map((name, i) => ({ id: String(i + 1), name, a: 12 + i, b: 340 + i, c: 5600 + i }));
  // Each table with a last column a narrow page leaves out: the tone ends past the last one shown.
  const several = [name, a, b, c];
  const one = [name, a, c];
  // `gridDir`: the table's own direction, where it is not its page's.
  for (const [frame, pointer, width, height, dir, columns, display, gridDir] of [
    ["phone", "coarse", 390, 844, "ltr", several, "table-row"],
    ["phone", "coarse", 390, 844, "rtl", several, "table-row"],
    ["phone", "coarse", 390, 844, "ltr", one, "grid"],
    ["desk", "fine", 1200, 800, "ltr", several, "table-row"],
    ["desk", "fine", 1200, 800, "rtl", several, "table-row"],
    ["desk", "fine", 1200, 800, "rtl", several, "table-row", "ltr"],
    ["desk", "fine", 1200, 800, "rtl", several, "table-row", "auto"],
    ["desk", "fine", 700, 800, "ltr", one, "table-row"],
    ["desk", "fine", 540, 800, "ltr", several, "table-row"],
    ["desk", "fine", 540, 800, "ltr", one, "grid"],
  ]) {
    const at = `${BROWSER} ${frame} ${width} ${dir}${gridDir ? ` (table ${gridDir})` : ""} ${columns.length - 2} shown`;
    const own = await browser.newPage({ viewport: { width, height } });
    try {
      await own.goto(base);
      await until(() => own.evaluate(() => window.hostReady === true), 10000, "the host page");
      const html = `<main class="u-page" data-layout="full" dir="${dir}"><div id="grid"${gridDir ? ` dir="${gridDir}"` : ""}></div></main><script>pill.ui.dataGrid(document.getElementById("grid"), ${JSON.stringify({ label: "Campaigns", key: "id", columns, rows })}); pill.ready();</script>`;
      await own.evaluate(([h, theme]) => {
        window.mountIt("tone", h, { theme });
        document.getElementById("tone").style.cssText = "position: fixed; inset: 0";
        document.querySelector("#tone iframe").style.cssText = "display: block; width: 100%; height: 100%; border: 0";
      }, [html, { mode: "dark", frame, pointer, safeB: 0, kb: 0 }]);
      await until(() => own.evaluate(() => window.stateOf("tone").ready), 10000, "the View");
      const view = await (await own.$("#tone iframe")).contentFrame();
      const row = await view.evaluate(() => {
        const r = document.querySelector('[data-key="2"]');
        const b = r.getBoundingClientRect();
        return { left: b.left, right: b.right, top: b.top, bottom: b.bottom, display: getComputedStyle(r).display, width: innerWidth };
      });
      assert.deepEqual([row.display, row.width], [display, width], `${at}: how the row is drawn, the View as wide as the screen`);
      const shot = async () => (await sleep(250), decodePng(await own.screenshot()));
      const away = () => own.mouse.move(width / 2, height - 4);
      const [x, y] = [(row.left + row.right) / 2, (row.top + row.bottom) / 2];
      await away();
      const plain = await shot();
      assert.deepEqual([plain.w, plain.h], [width, height]);
      // What a state paints: the box round every pixel it changes, and how much of that box it changes.
      const painted = (img) => {
        const out = { left: Infinity, top: Infinity, right: -1, bottom: -1, share: 0 };
        let n = 0;
        for (let j = 0; j < height; j++) for (let i = 0; i < width; i++) {
          const [a, b] = [plain.at(i, j), img.at(i, j)];
          if (a[0] === b[0] && a[1] === b[1] && a[2] === b[2]) continue;
          n++;
          out.left = Math.min(out.left, i);
          out.right = Math.max(out.right, i + 1);
          out.top = Math.min(out.top, j);
          out.bottom = Math.max(out.bottom, j + 1);
        }
        out.share = n ? n / ((out.right - out.left) * (out.bottom - out.top)) : 0;
        return out;
      };
      // The tone reaches 8px past the words at each end and 1px over the line above and below (kit.css, --_out).
      const holds = (p, what) => {
        console.log(`  ${at}: ${what} ${JSON.stringify(p)} row ${JSON.stringify(row)}`);
        for (const [side, want] of [["left", row.left - 8], ["right", row.right + 8], ["top", row.top - 1], ["bottom", row.bottom + 1]]) assert.ok(Math.abs(p[side] - want) <= 1, `${at}: ${what}: the tone's ${side} is its row's, ${want}: ${JSON.stringify(p)}`);
        assert.ok(p.share > 0.8, `${at}: ${what}: the tone fills its row: ${JSON.stringify(p)}`);
      };
      await own.mouse.move(x, y);
      holds(painted(await shot()), "pointed at");
      await own.mouse.click(x, y);
      await away();
      const chosen = await shot();
      assert.deepEqual(await view.evaluate(() => [...document.querySelectorAll('[aria-selected="true"]')].map((r) => r.dataset.key)), ["2"], `${at}: the row pressed is the one chosen`);
      holds(painted(chosen), "chosen");
    } finally {
      await own.close();
    }
  }

  // The words: a lit row as drawn, and with its cells' corners square. A "j" and a "y" start in the corner. At 3x, a
  // phone's own, where the least cut shows.
  const words = ["autumn sale", "jig yearly plan", "yard jumble"].map((name, i) => ({ id: String(i + 1), name, sub: "jars, yearly", a: 12 + i, b: 340 + i, c: 5600 + i }));
  const two = { ...name, sub: "sub" };
  for (const [frame, pointer, width, height, columns, display] of [
    ["phone", "coarse", 390, 844, one, "grid"],
    ["phone", "coarse", 390, 844, [two, a, c], "grid"],
    ["phone", "coarse", 390, 844, [two, a, b, c], "table-row"],
    ["desk", "fine", 540, 800, one, "grid"],
    ["desk", "fine", 1200, 800, [two, a, b, c], "table-row"],
  ]) {
    const at = `${BROWSER} ${frame} ${width} ${display}${columns[0].sub ? " two lines" : ""}`;
    const own = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 3 });
    try {
      await own.goto(base);
      await until(() => own.evaluate(() => window.hostReady === true), 10000, "the host page");
      const html = `<main class="u-page" data-layout="full"><div id="grid"></div></main><script>pill.ui.dataGrid(document.getElementById("grid"), ${JSON.stringify({ label: "Campaigns", key: "id", columns, rows: words })}); pill.ready();</script>`;
      await own.evaluate(([h, theme]) => {
        window.mountIt("words", h, { theme });
        document.getElementById("words").style.cssText = "position: fixed; inset: 0";
        document.querySelector("#words iframe").style.cssText = "display: block; width: 100%; height: 100%; border: 0";
      }, [html, { mode: "dark", frame, pointer, safeB: 0, kb: 0 }]);
      await until(() => own.evaluate(() => window.stateOf("words").ready), 10000, "the View");
      const view = await (await own.$("#words iframe")).contentFrame();
      const row = await view.evaluate(() => {
        const r = document.querySelector('[data-key="2"]');
        const b = r.getBoundingClientRect();
        return { left: b.left, right: b.right, top: b.top, bottom: b.bottom, display: getComputedStyle(r).display, two: !!r.querySelector("td.u-dgrid-two") };
      });
      assert.deepEqual([row.display, row.two], [display, !!columns[0].sub], `${at}: how the row is drawn`);
      const clip = { x: 0, y: Math.floor(row.top) - 2, width, height: Math.ceil(row.bottom - row.top) + 4 };
      // The row's cells with these styles of their own, over the kit's.
      const shot = async (css) => {
        await view.evaluate((css) => { for (const td of document.querySelectorAll('[data-key="2"] > td')) td.style.cssText = css; }, css);
        await sleep(250);
        return decodePng(await own.screenshot({ clip }));
      };
      const keeps = async (what) => {
        const drawn = await shot("");
        const square = await shot("border-radius: 0");
        const wordless = await shot("border-radius: 0; -webkit-text-fill-color: transparent");
        await shot("");
        // How far two pixels are apart, in levels of 255. Behind a letter the tone's own soft corner differs by one: a
        // letter cut there, by tens and more.
        const apart = (p, q) => Math.max(Math.abs(p[0] - q[0]), Math.abs(p[1] - q[1]), Math.abs(p[2] - q[2]));
        const n = { words: 0, cut: 0, changed: 0 };
        for (let j = 0; j < square.h; j++) for (let i = 0; i < square.w; i++) {
          const s = square.at(i, j);
          const off = apart(drawn.at(i, j), s);
          if (off > 0) n.changed++;
          if (apart(wordless.at(i, j), s) === 0) continue;
          n.words++;
          if (off > 2) n.cut++;
        }
        console.log(`  ${at}: ${what} ${JSON.stringify(n)}`);
        assert.ok(n.words > 1000, `${at}: ${what}: the words are told apart: ${JSON.stringify(n)}`);
        assert.equal(n.cut, 0, `${at}: ${what}: the corners cut the words: ${JSON.stringify(n)}`);
        if (display === "grid") assert.equal(n.changed, 0, `${at}: ${what}: a card's cells have no corners: ${JSON.stringify(n)}`);
      };
      const [x, y] = [(row.left + row.right) / 2, (row.top + row.bottom) / 2];
      await own.mouse.move(x, y);
      await keeps("pointed at");
      await own.mouse.click(x, y);
      await own.mouse.move(width / 2, height - 4);
      assert.equal(await view.evaluate(() => document.querySelector('[data-key="2"]').getAttribute("aria-selected")), "true", `${at}: chosen`);
      await keeps("chosen");
    } finally {
      await own.close();
    }
  }
});

test("15. with no header, as the iOS and Android apps load it, the page's own policy keeps a View's frame from asking another site for anything, and still loads every site the app frames", async () => {
  // Another site: whatever a View's frame asks of it is counted.
  const asked = [];
  const site = createServer((req, res) => {
    if (req.url !== "/favicon.ico") asked.push(req.url);
    res.writeHead(200, { "content-type": "text/html" }).end("<!doctype html><title>away</title>");
  });
  await new Promise((r) => site.listen(0, "127.0.0.1", r));
  const away = `http://127.0.0.1:${site.address().port}`;
  const ways = {
    open: (to) => `open("${to}", "_self")`,
    href: (to) => `location.href = "${to}"`,
    link: (to) => `const a = document.createElement("a"); a.href = "${to}"; document.body.append(a); a.click()`,
  };
  const framed = {
    "https://docs.google.com/document/d/1/edit": true,
    "https://docs.google.com/spreadsheets/d/1/edit": true,
    "https://docs.google.com/presentation/d/1/edit": true,
    "https://live.browser-use.com/?wss=x": true,
    "https://ios-prod-20.run.cloud/?token=t": true,
    "https://docs.google.com/forms/d/1": false,
    "https://run.cloud/": false,
    "https://example.org/": false,
  };
  const own = await browser.newPage();
  try {
    // The host page of a frame has no header there either.
    await own.setExtraHTTPHeaders({ "x-shell": "1" });
    const reached = [];
    await own.route(/^https:/, (route) => {
      reached.push(route.request().url());
      return route.fulfill({ status: 200, contentType: "text/html", body: "<!doctype html><title>framed</title>" });
    });
    for (const [path, guarded] of [["/shell-bare/", false], ["/shell/", true]]) {
      await own.goto(`${base}${path}`);
      await until(() => own.evaluate(() => window.hostReady === true), 10000, "the host page");
      await own.evaluate(() => {
        window.refused = [];
        document.addEventListener("securitypolicyviolation", (e) => window.refused.push(e.effectiveDirective));
      });
      for (const [way, leave] of Object.entries(ways)) {
        const to = `${away}${path}${way}`;
        const html = `<main class="u-page"><script>pill.call("here", {}); setTimeout(() => { ${leave(to)}; }, 300);</script></main>`;
        await own.evaluate(([n, h]) => window.rawMount(n, h), [way, html]);
        await until(async () => (await own.evaluate((n) => window.rawState(n), way)).reports.length, 8000, `${path} ${way}: the View`);
        if (!guarded) await until(() => asked.includes(`${path}${way}`), 8000, `${way}: asked, with no policy`);
        else {
          await until(async () => (await own.evaluate(() => window.refused.length)) > Object.keys(ways).indexOf(way), 8000, `${way}: refused`);
          await sleep(500);
        }
      }
    }
    console.log(`  asked of another site: ${JSON.stringify(asked)}`);
    assert.deepEqual(asked, Object.keys(ways).map((way) => `/shell-bare/${way}`), "every way out reaches the site with no policy, and none under the page's own");
    assert.deepEqual(await own.evaluate(() => window.refused), Object.keys(ways).map(() => "frame-src"));

    // What the app itself frames, each in a frame of its own.
    reached.length = 0;
    const said = await own.evaluate(async (sites) => {
      window.refused = [];
      const blob = URL.createObjectURL(new Blob(["<!doctype html><title>a file</title>"], { type: "text/html" }));
      for (const src of [...sites, blob]) {
        const f = document.createElement("iframe");
        f.setAttribute("sandbox", "allow-scripts");
        const loaded = new Promise((r) => { f.addEventListener("load", r); setTimeout(r, 3000); });
        f.src = src;
        document.body.append(f);
        await loaded;
      }
      return window.refused;
    }, Object.keys(framed));
    assert.deepEqual(reached.sort(), Object.keys(framed).filter((src) => framed[src]).sort(), "each site the app frames is loaded, and no other");
    assert.equal(said.length, Object.values(framed).filter((ok) => !ok).length, `only the others are refused, never a blob: file: ${JSON.stringify(said)}`);
  } finally {
    await own.close();
    site.close();
  }
});

// The app's window put through its own going, on a page of the test's own (a reload takes the page with it). What the
// mount hears is kept in the app's `localStorage`, which outlives the page.
const SETTLED = 1300; // past UNLOAD_SETTLE_MS (shell/frameGuard.ts)
async function goingPage(where = browser, path = "/") {
  const own = await where.newPage();
  const ready = () => until(() => own.evaluate(() => window.hostReady === true).catch(() => false), 10000, "the host page");
  await own.goto(`${base}${path}`);
  await ready();
  const mount = async (name, script = "pill.ready();") => {
    await own.evaluate(([n, script]) => {
      const kept = (key, v) => localStorage.setItem(key, JSON.stringify([...JSON.parse(localStorage.getItem(key) ?? "[]"), v]));
      if (!window.goingHeard) {
        addEventListener("beforeunload", () => (window.going = true), true);
        addEventListener("message", (e) => e.data === "reload the app" && location.reload());
      }
      window.goingHeard = true;
      window.mountIt(n, `<main class=u-page>v</main><script>${script}</script>`, {
        host: { store: { get: (key) => ({ key, value: null }), set: async (key, value) => (kept("wrote", { key, value, going: window.going === true }), { entry_rev: 1 }), delete: async () => ({ entry_rev: 1 }), subscribe: () => () => {} } },
        onFault: (f) => (kept("faults", f), window.mounts[n].rec.faults.push(f)),
      });
    }, [name, script]);
    await until(() => own.evaluate((n) => window.stateOf(n).ready && window.stateOf(n).loads === 2, name), 10000, `${name} to be ready`);
  };
  const kept = (key) => own.evaluate((k) => JSON.parse(localStorage.getItem(k) ?? "[]"), key);
  const at = (name) => own.evaluate((n) => window.stateOf(n), name);
  const view = async (name) => (await own.$(`#${name} iframe`)).contentFrame();
  // To a page that never answers in time: only the View's own `leave` can end it, never a third load.
  const leaves = async (name) => (await view(name)).evaluate((to) => void setTimeout(() => (location.href = to), 0), `${base}/hang`);
  const endedByLeave = async (name, what, ms = 4000, detail = "the page left for another document") => {
    const s = await until(async () => ((await at(name)).faults.length ? at(name) : null), ms, `${what}: the View to be ended`);
    assert.deepEqual(s.faults, [{ kind: "navigation", detail }], what);
    assert.deepEqual([s.alive, s.framed, s.loads], [false, false, 2], `${what}: gone, before anything else loaded`);
  };
  const stays = async (name, what) => {
    const s = await at(name);
    assert.deepEqual([s.faults, s.alive, s.framed], [[], true, true], `${what}: still there, nothing told`);
  };
  // The app reloads as the View says, in the very task it wrote in: nothing it wrote then has been sent yet (the
  // bootstrap sends 250 ms after the first write), whatever the machine is doing.
  const reloadedBy = async (act) => {
    const gone = own.waitForEvent("framenavigated", (f) => f === own.mainFrame());
    await act();
    await gone;
    await ready();
  };
  // The browser's own "Leave site?" dialog, which it shows only to a person who has pressed something, cancelled.
  const cancelled = async () => {
    await own.mouse.click(5, 5);
    const asked = own.waitForEvent("dialog");
    await own.evaluate(() => {
      const ask = (e) => (e.preventDefault(), (e.returnValue = "x"));
      addEventListener("beforeunload", ask, { once: true });
      setTimeout(() => (location.href = "/away.html"), 0);
    });
    await (await asked).dismiss();
  };
  // Answered 204: the app hears `beforeunload`, its frames too, and stays.
  const goesNowhere = () => own.evaluate(() => new Promise((r) => (addEventListener("beforeunload", () => r(), { once: true }), setTimeout(() => (location.href = "/none"), 0))));
  return { own, mount, kept, at, view, leaves, endedByLeave, stays, reloadedBy, cancelled, goesNowhere };
}

test("16a. the app's own reload is no fault of a View's, and what its localStorage held unsent is still kept, every time", async () => {
  const { own, mount, kept, view, reloadedBy } = await goingPage();
  try {
    for (let i = 0; i < 6; i++) {
      await mount("v");
      const v = await view("v");
      await reloadedBy(() => v.evaluate((said) => (localStorage.setItem("draft", said), parent.postMessage("reload the app", "*")), `words ${i}`));
      assert.deepEqual(await kept("faults"), [], `reload ${i}: no fault told as the app went`);
    }
    const wrote = (await kept("wrote")).filter((w) => w.key === "__ls__:draft");
    console.log(`  6 reloads: faults=0 flushed as the app went=${wrote.filter((w) => w.going).length}`);
    assert.deepEqual(wrote, [0, 1, 2, 3, 4, 5].map((i) => ({ key: "__ls__:draft", value: `words ${i}`, going: true })), "each reload's last words, heard as the app went");
  } finally {
    await own.close();
  }
});

test("16a2. a View that saves steadily, its writes held by the rate, keeps its last one over the app's reload", async () => {
  const { own, mount, kept, reloadedBy } = await goingPage();
  try {
    for (let i = 0; i < 4; i++) {
      // The whole burst (12) at once, then one key ten times a second: more than the rate lets through (2 a second), so
      // its newest value is always waiting. The last is written in the task the reload is asked in.
      await reloadedBy(() => mount("v", `
        for (let k = 0; k < 12; k++) localStorage.setItem("k" + k, "${i}");
        pill.ready();
        let n = 0;
        const t = setInterval(() => {
          localStorage.setItem("draft", "${i}:" + ++n);
          if (n < 25) return;
          clearInterval(t);
          localStorage.setItem("draft", "${i}:last");
          parent.postMessage("reload the app", "*");
        }, 100);`));
      const drafts = (await kept("wrote")).filter((w) => w.key === "__ls__:draft" && w.value.startsWith(`${i}:`));
      console.log(`  reload ${i}: ${JSON.stringify(drafts.map((w) => w.value))}`);
      assert.ok(drafts.length < 10, `the rate held some: ${drafts.length}`);
      assert.deepEqual(drafts.at(-1), { key: "__ls__:draft", value: `${i}:last`, going: true }, `reload ${i}: the last value, sent as the app went`);
      assert.deepEqual(await kept("faults"), []);
    }
  } finally {
    await own.close();
  }
});

test("16b. the app's pagehide and pageshow (the back/forward cache) end no View, a leave heard after pageshow included; a View that navigates once back is ended, at once and later", async () => {
  const { own, mount, view, leaves, endedByLeave, stays } = await goingPage();
  try {
    const app = (type) => own.evaluate((t) => void dispatchEvent(new PageTransitionEvent(t, { persisted: true })), type);
    const frame = async (name) => (await view(name)).evaluate(() => void dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
    await mount("v");
    // No `beforeunload` (iOS and iPadOS): heard before the app is back.
    await app("pagehide");
    await frame("v");
    await sleep(100);
    await app("pageshow");
    await sleep(SETTLED);
    // And only after it, as Chromium delivers it.
    await app("pagehide");
    await app("pageshow");
    await frame("v");
    await sleep(SETTLED);
    await stays("v", "away and back");
    await leaves("v");
    await endedByLeave("v", "after pageshow");

    // Just back, the frame's own word heard: the excuse is spent, and the wait still runs.
    await mount("just");
    await app("pagehide");
    await app("pageshow");
    await frame("just");
    await stays("just", "just back");
    await leaves("just");
    await endedByLeave("just", "just back");

    // Back, with an excuse nothing used: taken back.
    await mount("w");
    await app("pagehide");
    await app("pageshow");
    await sleep(SETTLED);
    await leaves("w");
    await endedByLeave("w", "after an unused excuse");

    // An event of the same name at something in the app's page is not the app going.
    await mount("inner");
    await own.evaluate(() => {
      for (const t of ["beforeunload", "pagehide"]) document.body.dispatchEvent(new Event(t));
    });
    await leaves("inner");
    await endedByLeave("inner", "an element's own event");
  } finally {
    await own.close();
  }
});

test("16c. an unload of the app's that never comes ends no View; one that navigates itself then is ended, in that moment and after it", async () => {
  const { own, mount, leaves, endedByLeave, stays, cancelled, goesNowhere } = await goingPage();
  try {
    await mount("asked");
    await cancelled();
    await sleep(SETTLED);
    await stays("asked", "cancelled");
    await leaves("asked");
    await endedByLeave("asked", "after a cancelled unload");

    await mount("none");
    await goesNowhere();
    // Long enough to be asked to vouch several times over, and to have been ended had it not answered.
    await sleep(8000);
    await stays("none", "a navigation that never came");
    await leaves("none");
    await endedByLeave("none", "after a navigation that never came");

    // In that very moment, its one excuse used by the frame's own hearing of the app's.
    await mount("quick");
    await goesNowhere();
    await sleep(200);
    await stays("quick", "the app's own going");
    await leaves("quick");
    await endedByLeave("quick", "while the app may still be going");
  } finally {
    await own.close();
  }
});

test("16d. a mount hears the app's window going only while it lives: nothing is left listening after a reload of it or its end", async () => {
  const counts = await page.evaluate(() => {
    const live = {};
    const move = (by) => (type, fn, opts) => {
      live[type] = (live[type] ?? 0) + by;
      return by > 0 ? window.addEventListener(type, fn, opts) : window.removeEventListener(type, fn, opts);
    };
    const now = () => ["beforeunload", "pagehide", "pageshow", "focus"].map((t) => live[t] ?? 0);
    const m = window.sp.mountPage({ parent: document.body, html: "<p>v</p>", kitCss: "", theme: { mode: "dark", frame: "desk", pointer: "fine", safeB: 0, kb: 0 }, host: {} }, { doc: document, win: { addEventListener: move(1), removeEventListener: move(-1) } });
    const out = { mounted: now() };
    m.reload({ force: true });
    out.reloaded = now();
    m.destroy();
    out.destroyed = now();
    return out;
  });
  assert.deepEqual(counts, { mounted: [1, 1, 1, 1], reloaded: [1, 1, 1, 1], destroyed: [0, 0, 0, 0] });
});

// In a process of its own, as full Chromium puts a sandboxed frame: only there can a View hang and the app go on.
const APART = BROWSER === "chromium" ? false : "only Chromium puts the View in a process of its own here: elsewhere a View that hangs hangs the app";
test("16e. a View that navigates on the excuse a cancelled dialog left, then hangs so it never says it goes, is ended", { skip: APART }, async () => {
  const apart = await launchBrowser({ flags: ["--site-per-process", "--enable-features=IsolateSandboxedIframes"] });
  try {
    for (const [what, wait, hang] of [
      ["hangs at once", 400, 100],
      // Answers for itself twice over first, its new page still on its way.
      ["answers, then hangs", 4500, 3700],
    ]) {
      const { own, mount, view, endedByLeave, stays, cancelled } = await goingPage(apart, "/open");
      try {
        await mount("v");
        await cancelled();
        hits.beat = 0;
        await (await view("v")).evaluate(([to, hang]) => {
          setTimeout(() => (location.href = to), 0);
          setTimeout(() => { for (;;); }, hang);
        }, [`${base.replace("127.0.0.1", "localhost")}/endless?wait=${wait}`, hang]);
        await until(() => hits.beat > 0, wait + 5000, `${what}: the other page to show`);
        await stays("v", `${what}: nothing but the vouch can tell`);
        await endedByLeave("v", what, 9000, "the page stopped answering: it hung, or its frame went to another document");
        await sleep(500);
        const beats = hits.beat;
        await sleep(1000);
        console.log(`  ${what}: ended after ${beats} beats of the other page (10 a second)`);
        assert.equal(hits.beat, beats, `${what}: the other page is gone`);
      } finally {
        await own.close();
      }
    }
  } finally {
    await apart.close();
  }
});

test("17. a View that wipes itself, navigates and hangs in one go is ended for its silence, before its own load or after it; one only busy is not", { skip: APART }, async () => {
  const SILENT = "the page stopped answering: it hung, or its frame went to another document";
  const goes = (name) => `document.open(); location.href = "${base.replace("127.0.0.1", "localhost")}/endless?wait=400&as=${name}"; for (;;);`;
  const cases = {
    // In its first task: nothing it said before it hung is heard, `pill.ready()` and its hello included.
    early: { told: [{ kind: "timeout", errors: [] }], script: `pill.ready(); queueMicrotask(() => { ${goes("early")} });`, loads: 1 },
    late: { script: `pill.ready(); addEventListener("load", () => setTimeout(() => { ${goes("late")} }, 1000));`, loads: 2 },
    busy: { script: `pill.ready(); addEventListener("load", () => setTimeout(() => { const t = Date.now(); while (Date.now() - t < 12000); pill.call("worked", {}); }, 1000));` },
  };
  const beats = (name) => hits.as[name] ?? 0;
  const apart = await launchBrowser({ flags: ["--site-per-process", "--enable-features=IsolateSandboxedIframes"] });
  try {
    await Promise.all(Object.entries(cases).map(async ([name, { script, loads, told = [] }]) => {
      // A context of its own shares no process with another's: one that hangs holds up no other.
      const own = await (await apart.newContext()).newPage();
      await own.goto(`${base}/open`);
      await until(() => own.evaluate(() => window.hostReady === true).catch(() => false), 10000, "the host page");
      const at = () => own.evaluate((n) => window.stateOf(n), name);
      await own.evaluate(([n, script]) => window.mountIt(n, `<main class=u-page>v</main><script>${script}</script>`, {}), [name, script]);
      if (!loads) {
        await until(async () => (await at()).reports.length, 25000, `${name} to be done`);
        // Well past any wait its busy spell could have begun.
        await sleep(15000);
        const s = await at();
        return assert.deepEqual([s.faults, s.alive, s.framed, s.loads], [[], true, true, 2], `${name}: still there`);
      }
      await until(() => beats(name) > 0, 9000, `${name}: the other page to show`);
      const shown = Date.now();
      const then = await at();
      console.log(`  ${name}: the other page shows; loads=${then.loads} readies=${then.readies} faults=${JSON.stringify(then.faults)}`);
      assert.deepEqual([then.faults, then.alive, then.loads], [[], true, loads], `${name}: nothing told of it`);
      await until(async () => !(await at()).alive, 32000, `${name} to be ended`);
      console.log(`  ${name}: ended ${Date.now() - shown} ms after the other page showed`);
      const s = await at();
      assert.deepEqual([s.faults, s.alive, s.framed, s.loads], [[...told, { kind: "navigation", detail: SILENT }], false, false, loads], name);
      await sleep(500);
      const had = beats(name);
      await sleep(1000);
      assert.equal(beats(name), had, `${name}: the other page is gone`);
    }));
  } finally {
    await apart.close();
  }
});
