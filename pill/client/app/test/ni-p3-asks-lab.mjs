// The NI-P3 asks lab: the real components of Inbox's typed pre-flight parts (`asks/OutwardDraftPart.tsx`,
// `asks/PreflightApprovalPart.tsx`, `asks/SecretLeasePart.tsx`), drawn through Vite with the app's own stylesheets,
// inside the markup of an ask's page in Inbox and of its card in a thread. Only the hub's line (`sync.ts`), the model
// and the picture store are stood in; every export of `sync.ts` the parts import is answered from `globalThis.__nip`
// (the `@pill/sync` package itself is the real one): `{ rows: { kind: { id: row } }, list: { kind: [rows] }, output:
// { command: answer }, reply: { command: { field: value } }, refuse: { command: reason }, sent: [] }`, where `reply` is
// what the hub's answer carries beside its output (an edit's `rev`). Read by the screenshot sheet
// (test/ni-p3-asks-shots.mjs) and by the driven test (test/ni-p3-asks-drive.test.mjs).
// Runs with no hub and no machine, so every state the parts draw is reached at once.
//
// Below the server, what drives the lab in a browser over CDP: `cdpLine` (every command answered, refused or timed out,
// never waited for without end), `labPage` (a tab, with what its load asked for and said) and `openLab` (a state opened
// and drawn, or an error that says what the page, its requests and the server were doing). Pinned, on a stand-in
// socket, by test/ni-p3-asks-lab.test.mjs.

import { readFileSync } from "node:fs";
import { get } from "node:http";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { appSheetImports } from "./app-sheets.mjs";
import { evalInSession, throwDescribed, wordsSaid } from "./eval-in-session.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const SRC = resolve(APP, "src");

/** The names a module exports, read from its source: functions, consts, classes and `export { a, b as c }`. */
function exportsOf(rel) {
  const text = readFileSync(resolve(SRC, rel), "utf8");
  const names = new Set([...text.matchAll(/^export (?:async function|function|const|let|class) ([A-Za-z0-9_$]+)/gm)].map((m) => m[1]));
  for (const m of text.matchAll(/^export \{([^}]*)\};?/gm)) for (const part of m[1].split(",")) {
    const name = part.trim().split(/\s+as\s+/).pop();
    if (name && !/^type\s/.test(part.trim())) names.add(name);
  }
  return [...names];
}

// What answers in place of the hub: every export of `sync.ts`, those the screens read answered from the lab's world.
const SYNC_KNOWN = `
  const w = () => globalThis.__nip;
  const answer = (name, args) => { w().sent.push([name, args]); if (w().hold?.includes(name)) return { answer: new Promise(() => {}) }; const r = w().refuse?.[name]; return { answer: Promise.resolve(r ? { ok: false, reason: r } : { ok: true, ...(w().reply?.[name] ?? {}), output: w().output?.[name] ?? {} }) }; };
  const known = {
    send: answer,
    read: () => Promise.reject(new Error("no hub")),
    asked: () => Promise.reject(new Error("no hub")),
    status: () => ({ member: "mem_lab", line: "open", features: "features" in w() ? w().features : ["feat:vault_lease"] }),
    link: () => 1,
    lineReady: () => true,
    useHealth: () => () => w().health ?? null,
    useRow: (kind, key) => () => { const k = key(); return k ? (w().rows[kind]?.[k] ?? null) : null; },
    useRows: (kind) => () => w().list[kind] ?? [],
    useRowsOf: (kind) => () => w().list[kind] ?? [],
    useRowsLoaded: (kind) => ({ rows: () => w().list[kind] ?? [], loaded: () => true }),
    useList: () => () => [],
    useListLoaded: () => ({ rows: () => [], loaded: () => true }),
    usePage: () => ({ rows: () => [], loaded: () => true, more: () => false, next: () => {} }),
    useThread: () => () => null,
    the: () => ({ row: (kind, id) => w().rows[kind]?.[id], send: answer, rows: () => [] }),
    hubConfig: () => null,
  };
  const quiet = () => () => undefined;
`;
function syncStub() {
  const lines = [SYNC_KNOWN];
  for (const name of exportsOf("sync.ts")) lines.push(`export const ${name} = known.${name} ?? quiet;`);
  return lines.join("\n");
}

/** A stand-in for `src/<rel>`: every name it exports, those in `known` (a JS object literal) answered, the rest quiet. */
function stubOf(rel, known) {
  const lines = [`const known = ${known};`, "const quiet = () => () => undefined;"];
  for (const name of exportsOf(rel)) lines.push(`export const ${name} = known.${name} ?? quiet;`);
  return lines.join("\n");
}

const STUBS = {
  sync: syncStub,
  model: () =>
    stubOf(
      "model.ts",
      `{
    asksMember: (a) => !a.for_hive && !a.held,
    makeModel: () => ({}),
    pastClaimsOf: () => [],
    pastCountOf: () => 0,
    ModelContext: {},
    useModel: () => ({ projects: () => globalThis.__nip.list.project ?? [], asks: () => [], places: () => [], roles: () => [], workspace: () => ({ local_node: "" }) }),
  }`,
    ),
  // The device's picture store (IndexedDB), read by \`ui.tsx\`'s pictures: none here.
  pictures: () =>
    stubOf(
      "pictures.ts",
      `{
    usePicture: () => () => null,
    isPictureSrc: () => false,
    loadPicture: () => Promise.resolve(null),
    awaitPicture: () => () => {},
    pictureInMemory: () => null,
    picturesOnline: () => true,
    warmPicture: () => {},
    seedPicture: () => {},
    picturesIdle: () => Promise.resolve(),
    detectPictureMediaType: () => null,
    PICTURE_ACCEPT: "image/png",
  }`,
    ),
};

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then those of the ask's page and the part. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "asks/ask-view.css", "asks/ask-origin.css", "design/asks-focus.css", "design/connect-part.css", "design/ni-p3-asks.css"].map((p) => resolve(SRC, p));
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

function labStubs() {
  return {
    name: "nip-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "virtual:nip-lab-css") return "\0nip:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0nip:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0nip:")) return null;
      const key = id.slice(5);
      if (key === "css") return appCss();
      return STUBS[key]();
    },
  };
}

/** The lab's Vite server, served on `port` for a browser. */
export async function labServer({ port = 0 } = {}) {
  return createServer({
    configFile: false,
    root: APP,
    logLevel: "error",
    appType: "spa",
    // This lab's page alone is scanned for dependencies. Vite scans every lab's by default, fails on their `virtual:` styles,
    // then finds the dependencies mid-load and can refuse the page a module (504): with no HMR to reload it, it never draws.
    optimizeDeps: { entries: ["test/fixtures/ni-p3-asks-lab/main.tsx"] },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    resolve: { alias: SYNC_ALIAS },
    plugins: [labStubs(), solid()],
    css: { postcss: { plugins: [] } },
  });
}

/** How long one CDP command may go unanswered. */
export const CDP_TIMEOUT_MS = 20_000;

/**
 * CDP over an open `ws`: `send(method, params, { sessionId, timeoutMs })`. A command unanswered in `timeoutMs`, and every
 * one still waiting as the socket closes or fails, is rejected with its method, its id and how long it waited (also
 * `cdpMethod`, `cdpId`, `elapsedMs`), its timer and its place in the map let go. `onEvent` gets each event. `drop(why)`
 * rejects every command waiting now; `gone()`: why the socket is no use any more, else null; `pending()`: how many wait.
 */
export function cdpLine(ws, { timeoutMs: usual = CDP_TIMEOUT_MS, onEvent = () => {} } = {}) {
  let n = 0;
  let gone = null;
  const waiting = new Map();
  const drop = (why) => {
    for (const w of [...waiting.values()]) w.fail(why);
  };
  const lost = (why) => drop((gone ??= why));
  ws.addEventListener("message", (e) => {
    const m = JSON.parse(String(e.data));
    if (m.id === undefined) return onEvent(m);
    const w = waiting.get(m.id);
    if (!w) return; // Answered after it was given up on.
    if (m.error) w.fail(m.error.message);
    else w.done(m.result);
  });
  ws.addEventListener("close", (e) => lost(`the browser's debugging socket closed (${e.code ?? "no code"})`));
  ws.addEventListener("error", (e) => lost(`the browser's debugging socket failed (${e.message || e.error?.message || "no reason given"})`));
  const send = (method, params = {}, { sessionId, timeoutMs = usual } = {}) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      const t0 = performance.now();
      const settle = () => {
        clearTimeout(timer);
        waiting.delete(id);
      };
      const fail = (why) => {
        settle();
        const elapsedMs = Math.round(performance.now() - t0);
        reject(Object.assign(new Error(`${method} (id ${id}): ${why} after ${elapsedMs} ms`), { cdpMethod: method, cdpId: id, elapsedMs }));
      };
      const done = (result) => {
        settle();
        resolve(result);
      };
      const timer = setTimeout(() => fail("no answer from the browser"), timeoutMs);
      waiting.set(id, { fail, done });
      if (gone || ws.readyState !== WebSocket.OPEN) return fail(gone ?? "the browser's debugging socket is not open");
      try {
        ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
      } catch (e) {
        fail(`not sent: ${e.message}`);
      }
    });
  return { send, drop, gone: () => gone, pending: () => waiting.size };
}

// The most kept of a load, so a page that asks or fails without end never grows the test's memory: of its requests far
// past what a load of the lab makes (some 800, 200 of them in flight at once), and of what it said.
const REQUESTS_KEPT = 4096;
const SAID_KEPT = 100;
const CRASHED = "the page crashed";

/**
 * What a tab's current load asked for and said, from its CDP events (`on`), kept for that load alone (`reset`):
 * `said` its console errors and uncaught exceptions, `logs` the browser's own log of it, `asked` its requests in
 * flight, `failed` those that failed or were answered 400 and up, `over` how many of each came past the most kept,
 * `ended` why the tab is no more (outlives a load).
 */
export function pageWatch() {
  const watch = { said: [], logs: [], asked: new Map(), failed: [], over: {}, ended: null, loader: null };
  const past = (name) => (watch.over[name] = (watch.over[name] ?? 0) + 1);
  // Its uncaught exceptions and console errors: one Chrome takes back (`Runtime.exceptionRevoked`) is taken out.
  const hear = wordsSaid(watch.said, { consoleErrors: true });
  const keep = (name, x, most = SAID_KEPT) => void (watch[name].length < most ? watch[name].push(x) : past(name));
  const failed = (r, why) => keep("failed", { ...r, why }, REQUESTS_KEPT);
  watch.reset = () => {
    watch.said.length = watch.logs.length = watch.failed.length = 0;
    watch.asked.clear();
    watch.over = {};
    watch.loader = null;
  };
  /** Of these requests, the current load's: one the page before made late is not its. */
  watch.ofLoad = (requests) => [...requests].filter((r) => !watch.loader || r.loader === watch.loader);
  watch.on = (m) => {
    const { method, params: p = {} } = m;
    const r = watch.asked.get(p.requestId);
    const says = method === "Runtime.exceptionThrown" || (method === "Runtime.consoleAPICalled" && p.type === "error");
    if (says && watch.said.length >= SAID_KEPT) past("said");
    else if (hear(m)) return;
    else if (method === "Log.entryAdded" && ["error", "warning"].includes(p.entry?.level)) keep("logs", `${p.entry.text}${p.entry.url ? ` (${p.entry.url.slice(0, 200)})` : ""}`);
    else if (method === "Network.requestWillBeSent") {
      if (!r && watch.asked.size >= REQUESTS_KEPT) past("asked");
      else watch.asked.set(p.requestId, { what: `${p.request?.method ?? "GET"} ${(p.request?.url ?? "").slice(0, 200)}`, loader: p.loaderId, at: performance.now(), status: 0 });
    } else if (method === "Network.responseReceived" && r) {
      r.status = p.response?.status ?? 0;
      if (r.status >= 400) failed(r, `HTTP ${r.status}`);
    } else if (method === "Network.loadingFinished") watch.asked.delete(p.requestId);
    else if (method === "Network.loadingFailed" && r) {
      watch.asked.delete(p.requestId);
      // One answered 400 and up is told of already: Chrome cuts a script's off too.
      if (r.status < 400) failed(r, [p.errorText || "failed", p.blockedReason && `blocked: ${p.blockedReason}`, p.canceled && "canceled"].filter(Boolean).join(", "));
    } else if (method === "Inspector.targetCrashed") watch.ended ??= CRASHED;
    else if (method === "Inspector.targetReloadedAfterCrash" && watch.ended === CRASHED) watch.ended = null;
    else if (method === "Inspector.detached") watch.ended ??= `the page let go of its debugger (${p.reason ?? "no reason given"})`;
    else if (method === "Target.detachedFromTarget") watch.ended ??= "the page's target went away";
  };
  return watch;
}

/** A new tab of the browser at the other end of the open `ws`, desktop size: `run` an expression's value in its page. */
export async function labPage(ws, { timeoutMs } = {}) {
  const watch = pageWatch();
  const line = cdpLine(ws, {
    timeoutMs,
    onEvent: (m) => {
      const before = watch.ended;
      watch.on(m);
      // Chrome never answers what a page was asked before it crashed.
      if (watch.ended && !before) line.drop(watch.ended);
    },
  });
  const { targetId } = await line.send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await line.send("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params = {}, opts = {}) => line.send(method, params, { ...opts, sessionId });
  for (const domain of ["Page", "Runtime", "Network", "Log", "Inspector"]) await send(`${domain}.enable`);
  await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  // Each call to the browser has `opts.timeoutMs`, else the line's, and the whole wait a little more: a browser that
  // answers nothing is then told of by the line, with what the page was doing, before the wait ends.
  const run = (expression, opts) => evalInSession((method, params) => send(method, params, opts), undefined, expression, { timeoutMs: (opts?.timeoutMs ?? timeoutMs ?? CDP_TIMEOUT_MS) + 250 }).catch(throwDescribed);
  return { send, run, watch, said: watch.said, pending: line.pending, gone: () => watch.ended ?? line.gone() };
}

/** Whether `url`'s server answers, asked past the browser on a connection of its own: its status, or why not. */
export function probe(url, ms = 2_000) {
  const t0 = performance.now();
  const took = () => `${Math.round(performance.now() - t0)} ms`;
  return new Promise((resolve) => {
    const req = get(url, { agent: false }, (res) => {
      end(`HTTP ${res.statusCode} in ${took()}`);
    });
    const end = (says) => {
      clearTimeout(timer);
      resolve(says);
      req.destroy();
    };
    const timer = setTimeout(() => end(`no answer in ${took()}`), ms);
    req.on("error", (e) => end(`${e.code ?? e.message} after ${took()}`));
  });
}

/** Why a look at the page failed, on one line of what is said: evalInSession names the expression after it. */
const firstLine = (e) => e.message.split("\n")[0];

/** What the page, its requests, its server and its browser are doing, a line each. The looks of its own take `ms` at most. */
async function whyNotDrawn(page, url, ms) {
  const { watch } = page;
  const look = `({ readyState: document.readyState, href: location.href, root: document.getElementById("root")?.childElementCount ?? "missing" })`;
  const [at, server] = await Promise.all([
    (page.gone() ? Promise.reject(new Error(page.gone())) : page.run(look, { timeoutMs: ms })).then((d) => `document.readyState ${d.readyState}, children of #root ${d.root}, at ${d.href}`, (e) => `document.readyState not read: ${firstLine(e)}`),
    probe(url, ms),
  ]);
  // The first `most` of them, then how many are not shown, and how many came past the most kept (`watch.over`).
  const list = (name, all, over = 0, most = 20) => `${name} (${all.length}${over ? `, and ${over} past the most kept` : ""}): ${all.slice(0, most).join("; ") || "none"}${all.length > most ? `; and ${all.length - most} more` : ""}`;
  const now = performance.now();
  return [
    `page: ${at}`,
    list("pending requests", watch.ofLoad(watch.asked.values()).map((r) => `${r.what} [${r.status ? `HTTP ${r.status}, body not in` : "no response"}, ${Math.round(now - r.at)} ms]`), watch.over.asked),
    list("failed requests", watch.ofLoad(watch.failed).map((r) => `${r.what} [${r.why}]`), watch.over.failed),
    `lab server: ${server}`,
    list("page errors", watch.said.map((s) => s.slice(0, 600)), watch.over.said, 5),
    list("browser log", watch.logs.map((s) => s.slice(0, 400)), watch.over.logs, 5),
    `browser: ${page.gone() ?? "connected"}`,
  ];
}

/**
 * Opens `url` in `page` (`labPage`) and waits up to `ms` for the lab to have drawn. Not drawn by then, or its page or
 * browser gone (said at once), it throws, saying `what` was opened and what everything was doing (`whyNotDrawn`). A test
 * of that ends the wait itself: once `enough()` is true, whatever the machine's speed.
 */
export async function openLab(page, url, { what = url, ms = 30_000, askMs = 5_000, lookMs = 2_000, enough = () => false } = {}) {
  const t0 = performance.now();
  const left = () => ms - (performance.now() - t0);
  // Nothing of the last load is told of as this one's, from the call on; then again of what it said as its memory went.
  page.watch.reset();
  // The last page's shared memory let go of first, some 1 GB a load: a few loads in a row fill /dev/shm, and Chrome then
  // refuses the next one's modules (ERR_INSUFFICIENT_RESOURCES). Seen on Playwright's Chromium 151; the pinned Chrome 159
  // does not do it, and loses nothing by this. A page that cannot is told of by what follows.
  await page.send("HeapProfiler.collectGarbage", {}, { timeoutMs: Math.min(askMs, ms) }).catch(() => {});
  page.watch.reset();
  // Why the navigation failed, and why the last look at the page did: refused, or never answered, as each says.
  let refused = "";
  let unseen = "";
  try {
    const { loaderId, errorText } = await page.send("Page.navigate", { url }, { timeoutMs: ms });
    page.watch.loader = loaderId ?? null;
    if (errorText) refused = errorText;
  } catch (e) {
    refused = e.message;
  }
  for (;;) {
    // A look gets `askMs`, so one lost answer is asked again rather than being the whole wait; the last one, half a second.
    unseen = "";
    const drawn = await page.run("!!window.__nipLab", { timeoutMs: Math.min(askMs, Math.max(500, left())) }).catch((e) => void (unseen = firstLine(e)));
    if (drawn) return;
    if (page.gone() || left() <= 0 || enough()) break;
    await new Promise((r) => setTimeout(r, Math.min(100, left())));
  }
  const waited = Math.round(performance.now() - t0);
  const why = await whyNotDrawn(page, url, lookMs);
  throw new Error([`the lab did not draw ${what} in ${waited} ms`, ...why, ...(refused ? [`navigation failed: ${refused}`] : []), ...(unseen ? [`last look at the page failed: ${unseen}`] : [])].join("\n  "));
}
