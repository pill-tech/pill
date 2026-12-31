// The background group on a fresh page load, in a real headless Chrome (`CHROME`), with no hub: the pane's own row
// wiring (`thread/threadRows.ts`: `useChildRoles`, `startedLines`, `useTrayRows`) and the real `Tray`, built by Vite as
// the app builds them, over a stand-in for the device's copy (`../sync`) that behaves as the real one does for a cold
// store: `the().row` holds a row only while some view watches it, and each row comes only when it is let go here
// (`__store.release`), as rows come from IndexedDB or the hub on a cold load. Checked by behaviour:
//
//   1. the tray's rows name their roles once the roles come (never left on the kind's fallback words);
//   2. a live discussion with Hive opened from this thread leaves the tray once its role comes (`started` reads the
//      role reactively: a peek at `the().row("role")` read it once, missing, and never again);
//   3. the thread a question waits on (`waiting_on`), which no other view watches, is watched here (and asked for by id
//      on a working set): its title replaces "another thread" as it comes, and a rename redraws it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;

const ME = "thr_01MA7X0000000000000000000A";
const KID = "thr_01MA7X0000000000000000000B";
const DISCUSSION = "thr_01MA7X0000000000000000000C";
const HELPER = "thr_01MA7X0000000000000000000D";
const PEER = "thr_01MA7X0000000000000000000E";
const R_WORK = "rol_01MA7X0000000000000000000A";
const R_HIVE = "rol_01MA7X0000000000000000000B";
const R_REV = "rol_01MA7X0000000000000000000C";
const PRJ = "prj_01MA7X0000000000000000000A";

/** A Chrome of the test's own (`CHROME`), driven over its DevTools socket. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1200,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((res, rej) => {
      const id = ++n;
      waiting.set(id, { resolve: res, reject: rej });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Page.navigate", { url }, sessionId);
  const run = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, sessionId);
    if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails).slice(0, 1500));
    return r.result.value;
  };
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, close, said };
}

// The device's copy, stood in as the real client behaves (`pill/client/sync/src/client.ts` `row`, `watchRow`): a row is
// held only while watched, told at once to a later watcher once it came, and comes only once it is let go (a key put on
// hold waits for `release`). Every import of `src/sync` is this module, so `useRow` and `useRowsOf` here are inline
// copies of `src/sync.ts`'s (`useRow`, `useRowsOf`), its types and the copy's guards left out, over the stand-in: a
// change to those in `sync.ts` is not seen here unless made here too.
const FAKE_SYNC = `
import { createEffect, createMemo, createSignal, untrack } from "solid-js";
const disk = new Map();
const held = new Set();
const watched = new Map();
const keyOf = (kind, id) => kind + ":" + id;
function answer(k) {
  const w = watched.get(k);
  if (!w || w.has || held.has(k)) return;
  w.has = true;
  w.value = disk.get(k) ?? null;
  for (const fn of [...w.listeners]) fn(w.value, false);
}
const pill = {
  row(kind, id) {
    return watched.get(keyOf(kind, id))?.value;
  },
  watchRow(kind, id, fn) {
    const k = keyOf(kind, id);
    let w = watched.get(k);
    if (!w) {
      w = { value: undefined, has: false, listeners: new Set() };
      watched.set(k, w);
      setTimeout(() => answer(k), 10);
    } else if (w.has) fn(w.value, false);
    w.listeners.add(fn);
    const mine = w;
    return () => {
      mine.listeners.delete(fn);
      if (mine.listeners.size === 0 && watched.get(k) === mine) watched.delete(k);
    };
  },
};
window.__store = {
  wanted: [],
  put(kind, row) {
    const k = keyOf(kind, row.id);
    disk.set(k, row);
    const w = watched.get(k);
    if (w && w.has) {
      w.value = row;
      for (const fn of [...w.listeners]) fn(row, false);
    }
  },
  hold(k) { held.add(k); },
  release(k) { held.delete(k); answer(k); },
  peek(kind, id) { return pill.row(kind, id); },
};
export const the = () => pill;
export const link = () => 1;
export const status = () => null;
export const workingSetActive = () => true;
export const hydrator = { want(kind, id) { window.__store.wanted.push(kind + ":" + id); } };
export function useRow(kind, key) {
  const k = createMemo(() => key() || null);
  const [value, setValue] = createSignal(untrack(() => (k() ? pill.row(kind, k()) : undefined)), { ownedWrite: true });
  createEffect(
    () => k(),
    (k) => {
      if (!k) {
        setValue(undefined);
        return;
      }
      setValue(() => pill.row(kind, k));
      return pill.watchRow(kind, k, (row) => setValue(() => row));
    },
  );
  return value;
}
export function useRowsOf(kind, keys) {
  const [rows, setRows] = createSignal([], { ownedWrite: true });
  const held = new Map();
  let order = [];
  let queued = false;
  const publish = () => {
    if (queued) return;
    queued = true;
    queueMicrotask(() => {
      queued = false;
      const out = [];
      for (const k of order) {
        const r = held.get(k)?.row;
        if (r) out.push(r);
      }
      setRows(() => out);
    });
  };
  createEffect(
    () => keys(),
    (ks) => {
      order = ks;
      const want = new Set(ks);
      for (const [k, h] of held) {
        if (!want.has(k)) {
          h.stop();
          held.delete(k);
        }
      }
      for (const k of ks) {
        if (held.has(k)) continue;
        const h = { row: pill.row(kind, k) ?? null, stop: () => {} };
        held.set(k, h);
        h.stop = pill.watchRow(kind, k, (row) => {
          h.row = row;
          publish();
        });
      }
      publish();
    },
  );
  createEffect(
    () => 0,
    () => () => {
      for (const h of held.values()) h.stop();
      held.clear();
    },
  );
  return rows;
}
`;

const FAKE_ROUTE = `
export const openThread = (id, project) => (window.__opened ??= []).push([id, project]);
export const place = () => ({ project: null, screen: { kind: "none" } });
export const onLeave = () => () => {};
export const go = () => {};
export const phone = () => false;
export const stepInFlight = () => false;
`;

const ENTRY = `import { render } from "@solidjs/web";
import { createMemo, createSignal } from "solid-js";
import { Tray } from ${J(resolve(SRC, "thread/Tray.tsx"))};
import { sameStarted, startedLines, useChildRoles, useTrayRows } from ${J(resolve(SRC, "thread/threadRows.ts"))};
import { useRow } from ${J(resolve(SRC, "sync.ts"))};

const store = (window as any).__store;
// The thread on screen waits on a peer no other view watches; it delegated to a helper (a reviewer) its turns name.
store.put("thread", { id: ${J(ME)}, title: "Release prep", state: "running", project: ${J(PRJ)}, waiting_on: { thread: ${J(PEER)} } });
store.put("thread", { id: ${J(HELPER)}, title: "Audit the diff", role: ${J(R_REV)}, state: "running", project: ${J(PRJ)}, parent: { thread: ${J(ME)}, as: "helper" } });
store.put("thread", { id: ${J(PEER)}, title: "Pricing review", state: "running", project: ${J(PRJ)} });
store.put("role", { id: ${J(R_WORK)}, name: "workhorse" });
store.put("role", { id: ${J(R_HIVE)}, name: "hive", project_role: "hive" });
store.put("role", { id: ${J(R_REV)}, name: "reviewer" });
// Cold: the roles and the peer come only when the test lets them go.
for (const k of ["role:" + ${J(R_WORK)}, "role:" + ${J(R_HIVE)}, "role:" + ${J(R_REV)}, "thread:" + ${J(PEER)}]) store.hold(k);

// The threads it started and opened, as their list brings them (\`useChildThreadsLoaded\`, \`useRows\`): a worker it
// made, and a live discussion with Hive opened from it.
const CHILDREN = [
  { id: ${J(KID)}, title: "Map the module", role: ${J(R_WORK)}, state: "running", running_since: 10, created_rev: 10, project: ${J(PRJ)}, parent: { thread: ${J(ME)}, as: "made" } },
  { id: ${J(DISCUSSION)}, title: "Ship plan", role: ${J(R_HIVE)}, state: "running", running_since: 20, created_rev: 20, project: ${J(PRJ)}, parent: { thread: ${J(ME)}, as: "made" }, origin: { thread: ${J(ME)} } },
];
const TURNS = [{ kind: "ag", key: "a1", blocks: [{ kind: "helper", key: "h1", thread: ${J(HELPER)}, state: "running", at: 5, end: 5 }] }];

function Pane() {
  const row = useRow("thread", () => ${J(ME)});
  const [startedRows, setStartedRows] = createSignal<any[]>([], { ownedWrite: true });
  setTimeout(() => setStartedRows(() => CHILDREN), 30);
  // As Thread.tsx: the roles of the threads it started, then its discussion lines, then (after the turns) the tray.
  const children = useChildRoles(() => startedRows());
  const started = createMemo(() => startedLines(children.childById().values(), children.roleOf, ${J(ME)}), { equals: sameStarted });
  const { peerHolding, trayItems } = useTrayRows({ id: () => ${J(ME)}, row, turns: () => TURNS as any, jobs: () => [], running: () => true, waitingByAction: () => false, startedRows, started, children });
  // The foot has room for its list (\`thread/footRoom.ts\`).
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  const room = { drawn: () => open(), fits: () => true, press: (_: string, on: boolean) => void setOpen(on), fold: () => void setOpen(false) };
  return (
    <main>
      <p id="peer">{peerHolding() ?? ""}</p>
      <p id="discussions">{started().filter((d) => d.discussion).map((d) => d.thread).join(",")}</p>
      <Tray thread={${J(ME)}} items={trayItems()} ready onJob={() => {}} onShow={() => {}} onGone={() => {}} room={room} field={() => null} />
    </main>
  );
}
render(() => <Pane />, document.getElementById("root")!);
(window as any).__ready = true;
`;

async function harness() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".tray-fresh-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-tray-fresh-out-"));
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  // `src/sync.ts` and `src/route.ts`, wherever they are imported from (the entry, threadRows, Tray, PeerCard, ui's
  // pictures), are the stand-ins above.
  const fakes = {
    name: "tray-fresh-fakes",
    enforce: "pre",
    resolveId(source, importer) {
      const path = source.startsWith(".") && importer ? resolve(dirname(importer.split("?")[0]), source) : source.startsWith("/") ? source : null;
      if (!path) return null;
      const bare = path.replace(/\.tsx?$/, "");
      if (bare === resolve(SRC, "sync")) return "\0tray-fresh-sync";
      if (bare === resolve(SRC, "route")) return "\0tray-fresh-route";
      return null;
    },
    load(id) {
      if (id === "\0tray-fresh-sync") return FAKE_SYNC;
      if (id === "\0tray-fresh-route") return FAKE_ROUTE;
      return null;
    },
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"></head><body><div id="root"></div><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [fakes, solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`);
    await page.until("window.__ready === true", 30_000);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close };
}

/** The tray's rows as drawn: key, first line, second line. */
const ROWS = `[...document.querySelectorAll('.tray-l li')].map((li) => [li.dataset.trayKey, li.querySelector('.tray-1')?.textContent ?? '', li.querySelector('.tray-2')?.textContent ?? ''])`;

test("a fresh load: the tray names its roles as they come, drops the live Hive discussion, and the peer waited on is named", { skip: !process.env.CHROME && "CHROME is not set: the path to a headless Chrome" }, async () => {
  const { page, close } = await harness();
  try {
    // The tray opens once the started threads' list comes; folded, its line counts them.
    await page.until(`!!document.querySelector('.tray .tray-h')`);
    await page.run(`(document.querySelector('.tray .tray-h').click(), true)`);
    await page.until(`document.querySelectorAll('.tray-l li').length > 0`);

    // Cold: no role read yet. The helper's own row came (asked for by id: no other view watches it); every row reads the
    // kind's words, and the discussion with Hive is not known for one yet.
    await page.until(`(() => { const r = ${ROWS}; return r.length === 3 && JSON.stringify(r[0]) === ${J(J([`thr:${HELPER}`, "Audit the diff", "Helper thread"]))}; })()`);
    const cold = await page.run(ROWS);
    assert.deepEqual(cold, [
      [`thr:${HELPER}`, "Audit the diff", "Helper thread"],
      [`thr:${KID}`, "Map the module", "Thread for another role"],
      [`thr:${DISCUSSION}`, "Ship plan", "Thread for another role"],
    ]);
    assert.equal(await page.run(`document.getElementById('discussions').textContent`), "");
    assert.equal(await page.run(`document.getElementById('peer').textContent`), "another thread", "the peer's row has not come");
    assert.equal(await page.run(`__store.peek("role", ${J(R_HIVE)}) === undefined`), true, "the copy holds no role yet");
    const wanted = await page.run(`__store.wanted`);
    assert.ok(wanted.includes(`thread:${PEER}`) && wanted.includes(`thread:${HELPER}`), `the threads the row and turns name are asked for by id: ${J(wanted)}`);

    // The roles come: each row names its role, and the live discussion with Hive leaves the tray (a line in the flow).
    await page.run(`(["${R_WORK}", "${R_HIVE}", "${R_REV}"].forEach((r) => __store.release("role:" + r)), true)`);
    await page.until(`document.querySelectorAll('.tray-l li').length === 2`);
    assert.deepEqual(await page.run(ROWS), [
      [`thr:${HELPER}`, "Audit the diff", "Reviewer"],
      [`thr:${KID}`, "Map the module", "Workhorse"],
    ]);
    assert.equal(await page.run(`document.getElementById('discussions').textContent`), DISCUSSION);

    // The peer waited on comes, then is renamed: its title is drawn, and redrawn.
    await page.run(`(__store.release("thread:${PEER}"), true)`);
    await page.until(`document.getElementById('peer').textContent === "Pricing review"`);
    await page.run(`(__store.put("thread", { id: ${J(PEER)}, title: "Pricing review v2", state: "running" }), true)`);
    await page.until(`document.getElementById('peer').textContent === "Pricing review v2"`);
    // A helper's rename redraws its row too.
    await page.run(`(__store.put("thread", { id: ${J(HELPER)}, title: "Audit the diff again", role: ${J(R_REV)}, state: "running", parent: { thread: ${J(ME)}, as: "helper" } }), true)`);
    await page.until(`JSON.stringify(${ROWS}[0]) === ${J(J([`thr:${HELPER}`, "Audit the diff again", "Reviewer"]))}`);
    assert.deepEqual(page.said, [], "the page said nothing wrong");
  } finally {
    await close();
  }
});
