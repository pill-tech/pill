// How long a switch takes in the real app, with 1,000 threads in the
// project: from asking for a thread to the frame that shows it, painted.
// A real hub and stand-in node (demo/run.mjs), the built app, a headless
// Chrome spoken to over its own debugging protocol (no other library).
//
//   CHROME=/path/to/chrome-headless-shell node bench/switch.mjs [--threads 1000] [--times 300]
//        [--passes 1|3] [--long 2] [--entries 2000] [--back 0]
//
// Up to three passes over the same threads: the first open of each (its
// window comes from the hub), the second (from the device's copy), and the
// second with the pointer resting on the row first (warmed, as a hover
// does). Then the long threads, each of `--entries` entries at least:
// switching between them and a short one, and scrolling one from its end to
// its first entry (frame times, and how many turns are drawn at most).
// `--back N`: last, going back and forth N times, each move from a page at
// rest: two threads, two long ones, a thread and Agent Activity, Home and a
// project; from asking to the frame that shows it, painted (a page of a
// list: its first row).

import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { evalInSession } from "../test/eval-in-session.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const THREADS = Number(arg("threads", "1000"));
const TIMES = Number(arg("times", "300"));
const PORT = Number(arg("port", "8797"));
const PASSES = Number(arg("passes", "1"));
const LONG = Number(arg("long", "2"));
const ENTRIES = Number(arg("entries", "2000"));
const BACK = Number(arg("back", "0"));
const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");

const dir = await mkdtemp(join(tmpdir(), "pill-switch-"));
const demo = spawn(process.execPath, [resolve(here, "../demo/run.mjs"), "--port", String(PORT), "--dir", dir, "--threads", String(THREADS), "--long", String(LONG), "--entries", String(ENTRIES)], { stdio: ["ignore", "pipe", "pipe"] });
let log = "";
demo.stderr.on("data", (d) => (log += d));
await new Promise((res, rej) => {
  demo.stdout.on("data", (d) => {
    log += d;
    if (log.includes("app: http") && (LONG === 0 || log.includes("long: ready"))) res();
  });
  demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-3000)}`)));
});

const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
// Niced: the bench shares the machine.
const browser = spawn("nice", ["-n", "10", chrome, "--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const stat = (xs) => {
  const v = xs.filter((x) => Number.isFinite(x)).sort((a, b) => a - b);
  const q = (p) => v[Math.min(v.length - 1, Math.floor(v.length * p))] ?? NaN;
  return { n: xs.length, median: +q(0.5).toFixed(1), p90: +q(0.9).toFixed(1), p99: +q(0.99).toFixed(1), worst: +(v[v.length - 1] ?? NaN).toFixed(1) };
};
const wsUrl = await new Promise((res, rej) => {
  let text = "";
  browser.stderr.on("data", (d) => {
    text += d;
    const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
    if (m) res(m[1]);
  });
  browser.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
});
const ws = new WebSocket(wsUrl);
await new Promise((r) => (ws.onopen = r));
let n = 0;
const waiting = new Map();
ws.onmessage = (e) => {
  const m = JSON.parse(String(e.data));
  const w = waiting.get(m.id);
  if (!w) return;
  waiting.delete(m.id);
  m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
};
const send = (method, params = {}, sessionId) =>
  new Promise((resolve, reject) => {
    const id = ++n;
    waiting.set(id, { resolve, reject });
    ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });
const { targetId } = await send("Target.createTarget", { url: "about:blank" });
const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
// The app's debug hooks (`window.__pill`) are only there for a test harness.
await send("Page.enable", {}, sessionId);
await send("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" }, sessionId);
await send("Page.navigate", { url: `http://127.0.0.1:${PORT}/` }, sessionId);
// A promise is held by the page and asked after till it settles: seldom, as each look takes a little of the main thread
// being measured.
const run = (expression) => evalInSession(send, sessionId, expression, { pollMs: 100 });

try {
  for (let i = 0; i < 200 && !(await run("typeof __pill !== 'undefined'")); i++) await new Promise((r) => setTimeout(r, 50));
  const world = JSON.parse(readFileSync(join(dir, "seeded.json"), "utf8"));
  const project = world.projects[0];
  const threads = world.threads.slice(0, THREADS + 10).filter(Boolean);
  for (let i = 0; i < 400 && !(await run("!!document.querySelector('.col')")); i++) await new Promise((r) => setTimeout(r, 25));
  const pick = [];
  for (let i = 0; i < TIMES; i++) pick.push(threads[(i * 7919) % threads.length]);
  const pass = async (name, warmFirst) => {
    const r = await run(`(async () => {
      const ids = ${JSON.stringify(pick)}; const out = [];
      for (const id of ids) {
        ${warmFirst ? "__pill.warm(id); await new Promise(r => setTimeout(r, 30));" : ""}
        __pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id } });
        const t0 = __pill.marks.asked;
        for (let i = 0; i < 400 && __pill.marks.shown === 0; i++) await new Promise(r => requestAnimationFrame(r));
        out.push(__pill.marks.shown ? __pill.marks.shown - t0 : NaN);
        await new Promise(r => setTimeout(r, 5));
      }
      return out;
    })()`);
    const xs = r.filter((x) => Number.isFinite(x)).sort((a, b) => a - b);
    const q = (p) => xs[Math.min(xs.length - 1, Math.floor(xs.length * p))] ?? NaN;
    const out = { switches: r.length, painted: xs.length, median: +q(0.5).toFixed(1), p90: +q(0.9).toFixed(1), p99: +q(0.99).toFixed(1), worst: +(xs[xs.length - 1] ?? NaN).toFixed(1) };
    console.log(`${name}: ${JSON.stringify(out)}`);
    return out;
  };
  const results = { threads_in_project: threads.length, first_open: await pass("first_open", false) };
  if (PASSES > 1) {
    results.again = await pass("again", false);
    results.again_after_hover = await pass("again_after_hover", true);
  }
  for (const id of world.long ?? []) {
    // Switching between a long thread and a short one, then back.
    const ids = [];
    for (let i = 0; i < 20; i++) ids.push(id, threads[i]);
    results[`long_switch_${id.slice(-4)}`] = stat(
      await run(`(async () => {
        const out = [];
        for (const id of ${JSON.stringify(ids)}) {
          __pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id } });
          const t0 = __pill.marks.asked;
          for (let i = 0; i < 400 && __pill.marks.shown === 0; i++) await new Promise(r => requestAnimationFrame(r));
          if (id === ${JSON.stringify(id)}) out.push(__pill.marks.shown ? __pill.marks.shown - t0 : NaN);
          await new Promise(r => setTimeout(r, 20));
        }
        return out;
      })()`),
    );
    console.log(`long_switch ${id}: ${JSON.stringify(results[`long_switch_${id.slice(-4)}`])}`);
  }
  if ((world.long ?? []).length) {
    // From the end of a long thread to its first entry: 600px a frame, with
    // older pieces read in as the top nears.
    const id = world.long[0];
    const scroll = await run(`(async () => {
      __pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(id)} } });
      for (let i = 0; i < 400 && __pill.marks.shown === 0; i++) await new Promise(r => requestAnimationFrame(r));
      await new Promise(r => setTimeout(r, 300));
      const el = document.querySelector('.th:not([data-parked]) .msgs');
      const frames = []; let drawn = 0; let last = performance.now(); let top = 0;
      for (let i = 0; i < 3000; i++) {
        el.scrollTop = Math.max(0, el.scrollTop - 600);
        await new Promise(r => requestAnimationFrame(r));
        const now = performance.now(); frames.push(now - last); last = now;
        drawn = Math.max(drawn, el.querySelectorAll(':scope > [data-k]').length);
        const w = __pill.the().thread(${JSON.stringify(id)});
        if (el.scrollTop === 0 && w && !w.more && !w.loading) { top = i + 1; break; }
      }
      const w = __pill.the().thread(${JSON.stringify(id)});
      return { frames, drawn, top, pieces: w ? w.pieces.length : 0, turns: el.querySelectorAll(':scope > [data-k]').length };
    })()`);
    results.scroll_to_first = { frames: stat(scroll.frames), long_frames: scroll.frames.filter((f) => f > 50).length, frames_to_top: scroll.top, pieces: scroll.pieces, most_turns_drawn: scroll.drawn };
    console.log(`scroll_to_first: ${JSON.stringify(results.scroll_to_first)}`);
  }
  if (BACK > 0) {
    // One kind of move: to each place in turn, `n` times over, both opened once before any is timed.
    const back = async (name, places) => {
      const took = await run(`(async () => {
        const places = ${JSON.stringify(places)}; const took = places.map(() => []);
        const painted = () => new Promise((done) => requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = done; c.port2.postMessage(0); }));
        const there = (p) => p.thread ? __pill.marks.thread === p.thread && __pill.marks.shown > 0 : [...document.querySelectorAll(p.at)].some((e) => e.checkVisibility());
        for (let n = 0; n <= ${BACK}; n++) for (const [i, p] of places.entries()) {
          await new Promise((r) => setTimeout(r, 150));
          await painted();
          const t0 = performance.now();
          __pill.go(p.to);
          let end = NaN;
          for (let f = 0; f < 400; f++) { await painted(); if (there(p)) { end = performance.now(); break; } }
          if (n > 0) took[i].push(end - t0);
        }
        return took;
      })()`);
      places.forEach((p, i) => {
        const key = places.every((q) => q.thread) ? name : `${name}_${p.name}`;
        const xs = places.every((q) => q.thread) ? took.flat() : took[i];
        if (results[key]) return;
        results[key] = { ...stat(xs), painted: xs.filter(Number.isFinite).length };
        console.log(`${key}: ${JSON.stringify(results[key])}`);
      });
    };
    const thread = (id) => ({ name: "thread", thread: id, to: { project, screen: { kind: "thread", id } } });
    const [a, b] = threads;
    await back("back_threads", [thread(a), thread(b)]);
    if ((world.long ?? []).length > 1) await back("back_long_threads", world.long.slice(0, 2).map(thread));
    await back("back_activity", [{ name: "activity", at: ".ags-r", to: { project, screen: { kind: "agent-discussions" } } }, thread(a)]);
    // Each at a row of what it lists, never at the page alone: one drawn empty first, its rows a moment after, is not there
    // any sooner than one drawn whole.
    await back("back_home", [{ name: "home", at: ".home-th .htr, .home-th .nil", to: { project: null, screen: { kind: "none" } } }, { name: "project", at: ".main.pjo .gl-r, .main.pjo .pj-none", to: { project, screen: { kind: "none" } } }]);
  }
  console.log(JSON.stringify(results));
} finally {
  ws.close();
  browser.kill("SIGKILL");
  demo.kill("SIGTERM");
  await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  await rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
