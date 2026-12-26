// What one cell's edit costs a frame in a spreadsheet beside its thread (itm_01MABYYDRNVQC5D73V7B4M1SZN; waves/active
// #48442, split from #42414): Chromium laid out the whole page uncached (~440 ms) for one cell's new words. The app as a
// person meets it (demo/run.mjs: a real hub, a stand-in node, the built app, the realistic seed), the seeded workbook
// ("Q4 budget.xlsx", deliverables-seed.mjs) opened beside its thread from its card, at Desktop 1440x900 (mouse) and
// iPad Pro 1376x1032 (touch), in Chromium and WebKit.
//
//   --mode bench (default)  per engine and view:
//     raw      one cell's words changed from the page and laid out at once (forced), its median and p95 over 24 changes
//     inline   a real edit: the cell double-clicked, typed into, Enter; each frame from Enter until the grid is still
//     bar      the same through the formula bar
//     open     the inline editor opened (F2 on a picked cell, in view) until the page is still: its blocks, and the
//              grid's focus and scroll calls in it, the editor's input's own focus apart
//     each frame's interval (rAF to rAF), the layout forced at its start (what the last task left to lay out) and, in
//     Chromium, its long-animation-frame entries (script, style and layout); and the grid's own focus and scroll calls
//     in it (N1b), timed: the style and layout each forces, and how many scroll.
//   --mode dom              the grid read after each of a few steps (sheet-cell-edit-dom-diff.mjs compares two builds),
//     then the reveal steps below (`--reveal 0` leaves them out).
//   --mode reveal           off-screen moves (arrows past every fold, Enter and Tab commits from the last cell in view,
//     the formula bar's Enter with its cell scrolled away, the inline editor opened (F2) on a cell scrolled away, Find's
//     jump, frozen panes' edges and an editor opened in a frozen pane, in a frozen column scrolled down and in a frozen
//     row scrolled sideways): where the grid scrolled and whether the active cell shows after each; `--strict-reveal 1`
//     fails the run on one that does not, or was never read. An editor's `clear` (reported, never failed on) says which
//     of its left end, middle and right end nothing lies over: a row head or a frozen pane may.
//   --mode shots            screenshots for a visual sign-off (--shots <folder>), Dark and Light: on desktop and ipad the
//     inline editor opened on a cell scrolled away (beside its thread), on tablet and phone (834x1194, 390x844, by
//     touch) the workbook Expanded and its editor opened by a double tap, then on that cell scrolled away
//     (`--strict-reveal 1` fails the run where it does not show).
//   --mode diag             Chromium and WebKit: which change costs (a cell's words, its text node's data, an attribute,
//     words in a hidden box, in a box of its own, in the thread, in the sidebar), with which rules taken away (`:has()`,
//     `:dir()`, structural pseudo-classes, counters, anchoring, animations), with which part of the page hidden, and
//     (Chromium) a trace of what each slow Layout holds.
//
//   PLAYWRIGHT_DIR=<folder with node_modules/playwright> node test/webkit-qa/sheet-cell-edit-perf.mjs \
//     --out <file.json> [--label before] [--dist <built app>] [--mode bench|diag|dom|reveal|shots] [--engines chromium,webkit]
//     [--views desktop,ipad (tablet,phone: --mode shots)] [--edits 8] [--strict-reveal 1] [--shots <folder>]
//
// Needs a built app (dist/, or --dist) and the hub and stand-in node in pill/target/release (sheet-cell-edit-perf-boat.sh).

import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "../..");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const OUT = resolve(arg("out", join(tmpdir(), "sheet-cell-edit.json")));
const LABEL = arg("label", "run");
const DIST = arg("dist", "");
const MODE = arg("mode", "bench");
const ENGINES = arg("engines", "chromium,webkit").split(",").filter(Boolean);
const VIEW_IDS = arg("views", "desktop,ipad").split(",").filter(Boolean);
const EDITS = Number(arg("edits", "8"));
const ONLY = (arg("only", "") ?? "").split(",").filter(Boolean);
/** `--strict-reveal 1`: a move that leaves its active cell out of view fails the run (`--mode dom` and `reveal`). */
const STRICT_REVEAL = arg("strict-reveal", "0") === "1";
/** `--shots <folder>`: a screenshot of each reveal step that opens an editor on a cell scrolled away, as it shows. */
const SHOTS = arg("shots", "");
if (SHOTS) mkdirSync(resolve(SHOTS), { recursive: true });

const IPAD_UA = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPHONE_UA = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
// `tablet` and `phone` (--mode shots only): the workbook Expanded, as a narrow screen opens it, never beside its thread.
const VIEWS = [
  { id: "desktop", width: 1440, height: 900, coarse: false, dsf: 2 },
  { id: "ipad", width: 1376, height: 1032, coarse: true, dsf: 2, ua: IPAD_UA },
  { id: "tablet", width: 834, height: 1194, coarse: true, dsf: 2, ua: IPAD_UA },
  { id: "phone", width: 390, height: 844, coarse: true, dsf: 3, ua: IPHONE_UA },
].filter((v) => VIEW_IDS.includes(v.id));

const GRID = ".dlp .dlv-grid";
/** The cell edited: a value cell well inside the grid (row 5, column 2), drawn on every view. */
const CELL = `${GRID} td[data-cell="5:2"]`;

// ------------------------------------------------------------------------------------------------------------ the demo

function freePort() {
  return new Promise((res, rej) => {
    const s = createServer();
    s.on("error", rej);
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });
}

/**
 * The demo's hub folder and process, taken down however the run ends: done, failed, or stopped by a signal. The demo
 * runs in a process group of its own (spawned detached) with the hub and the stand-in node it starts, and the whole
 * group goes: demo/run.mjs only signals its children as it exits, never waits for them.
 */
const live = { dir: "", demo: null };
/** Signals the demo's whole group; whether any of it was still there. */
const signalGroup = (demo, sig) => {
  try {
    process.kill(-demo.pid, sig);
    return true;
  } catch {
    return false;
  }
};
async function stopDemo() {
  const { demo, dir } = live;
  live.demo = null;
  live.dir = "";
  if (demo?.pid) {
    if (demo.exitCode === null && demo.signalCode === null) {
      const gone = new Promise((r) => demo.once("exit", r));
      signalGroup(demo, "SIGTERM");
      const late = setTimeout(() => signalGroup(demo, "SIGKILL"), 5000);
      await gone;
      clearTimeout(late);
    }
    // The hub and the node it started, once the demo is gone: a moment to stop as asked, then killed.
    for (let i = 0; i < 50 && signalGroup(demo, 0); i++) await sleep(100);
    signalGroup(demo, "SIGKILL");
  }
  if (dir) rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
}
for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) process.once(sig, () => void stopDemo().finally(() => process.exit(130)));
// Whatever ends the process, an uncaught exception too: only synchronous work runs here, the demo's whole group (the
// hub and the node with it) killed before its folder goes.
process.on("exit", () => {
  if (live.demo?.pid) signalGroup(live.demo, "SIGKILL");
  if (live.dir) rmSync(live.dir, { recursive: true, force: true, maxRetries: 3 });
});

async function startDemo() {
  const port = await freePort();
  const dir = (live.dir = mkdtempSync(join(tmpdir(), "pill-sheet-cell-edit-")));
  const args = [join(APP, "demo/run.mjs"), "--port", String(port), "--dir", dir, "--threads", "0", "--realistic", ...(DIST ? ["--dist", resolve(DIST)] : [])];
  const demo = (live.demo = spawn(process.execPath, args, { stdio: ["ignore", "pipe", "pipe"], detached: true }));
  let log = "";
  demo.stderr.on("data", (d) => (log += d));
  await new Promise((res, rej) => {
    const t = setTimeout(() => rej(new Error(`the demo did not start in 240s: ${log.slice(-3000)}`)), 240_000);
    demo.stdout.on("data", (d) => {
      log += d;
      if (String(d).includes("app: http")) clearTimeout(t), res();
    });
    demo.on("exit", (c) => (clearTimeout(t), rej(new Error(`the demo stopped (${c}): ${log.slice(-3000)}`))));
  });
  const { seedDeliverables, registerKept, workbook } = await import("../deliverables-seed.mjs");
  const hub = join(dir, "hub");
  const file = seedDeliverables(hub);
  // The seeded workbook's newest revision is a proposal, which opens View only: the edits go to a workbook of its own
  // beside it in the same thread, one revision committed, every one of its 40 rows by 18 columns filled.
  const table = [Array.from({ length: 18 }, (_, c) => (c === 0 ? "Line" : `M${c}`))];
  for (let r = 1; r < 40; r++) table.push(Array.from({ length: 18 }, (_, c) => (c === 0 ? `Line ${r}` : (r * 37 + c * 101) % 9000)));
  const mime = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
  const editable = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 detail.xlsx", mime, bytes: workbook(table) });
  // The same table with its first two rows and columns frozen (the file's own panes), for the reveal steps' frozen edges.
  const { zipEntries, zipOf } = await import("../zip.mjs");
  const pane = `<sheetViews><sheetView workbookViewId="0"><pane xSplit="2" ySplit="2" topLeftCell="C3" activePane="bottomRight" state="frozen"/></sheetView></sheetViews>`;
  const frozenBytes = zipOf(zipEntries(workbook(table)).map((e) => (e.name === "xl/worksheets/sheet1.xml" ? { name: e.name, data: Buffer.from(e.data.toString("utf8").replace("<sheetData>", `${pane}<sheetData>`), "utf8") } : e)));
  const frozen = registerKept(hub, { project: file.project, thread: file.thread, name: "Q4 frozen.xlsx", mime, bytes: frozenBytes });
  return { port, dir, file: { ...file, editable, frozen }, demo };
}

// --------------------------------------------------------------------------------------------------------- in the page

const INIT = `(() => {
  globalThis.__PILL_TEST__ = true;
  // Chromium: every long animation frame kept, read per edit.
  const L = (window.__loaf = []);
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) L.push({ start: e.startTime, dur: e.duration, block: e.blockingDuration, render: e.renderStart, styleLayout: e.styleAndLayoutStart, scripts: (e.scripts || []).map((s) => ({ dur: s.duration, inv: String(s.invoker || '').slice(0, 80), src: String(s.sourceFunctionName || '').slice(0, 60), forced: s.forcedStyleAndLayoutDuration })) }); }).observe({ type: 'long-animation-frame', buffered: false }); } catch {}
  // N1b: the grid's own focus and scroll calls while a frame record runs, each timed (the style and layout it forces,
  // in every engine): which, with preventScroll or not, and how long. The harness's own calls run with it off.
  const V = (window.__reveal = { on: false, calls: [] });
  for (const [proto, name] of [[HTMLElement.prototype, 'focus'], [Element.prototype, 'scrollIntoView'], [Element.prototype, 'scrollIntoViewIfNeeded']]) {
    const f = proto[name];
    if (typeof f !== 'function') continue;
    proto[name] = function (...a) {
      if (!V.on || !(this.closest && this.closest('.dlv-grid'))) return f.apply(this, a);
      const t = performance.now();
      try { return f.apply(this, a); } finally { V.calls.push({ name, tag: this.tagName, ms: performance.now() - t, prevent: !!(a[0] && typeof a[0] === 'object' && a[0].preventScroll) }); }
    };
  }
})()`;

/** Each frame from now on: its rAF time, the interval, and the layout forced at its start (what the last task left). */
const REC_START = `(() => {
  const R = (window.__rec = { frames: [], on: true });
  window.__reveal.calls = [];
  window.__reveal.on = true;
  let last = 0;
  (function f(ts) {
    if (!R.on) return;
    const t = performance.now(); void document.body.offsetHeight; const lay = performance.now() - t;
    R.frames.push({ ts, at: t, dt: last ? ts - last : 0, lay });
    last = ts;
    requestAnimationFrame(f);
  })(0);
  return true;
})()`;
const REC_STOP = `(() => { const R = window.__rec; R.on = false; const B = window.__busy; B.on = false; const V = window.__reveal; V.on = false; return { frames: R.frames.slice(1), gaps: B.gaps, reveal: V.calls }; })()`;
/**
 * The main thread's blocks, the same in every engine: a task posted again as soon as it runs (a MessageChannel ping),
 * each gap between two pings longer than 8 ms kept. A gap is everything that ran in between: script, style, layout,
 * paint. A frame under 16.7 ms of work never leaves a gap over it.
 */
const BUSY_START = `(() => {
  const B = (window.__busy = { gaps: [], on: true });
  let last = performance.now();
  const ch = new MessageChannel();
  ch.port1.onmessage = () => { const t = performance.now(); if (t - last > 8) B.gaps.push({ at: last, g: t - last }); last = t; if (B.on) ch.port2.postMessage(0); };
  ch.port2.postMessage(0);
  return true;
})()`;
/** Where an edit did not take: what is under the point, what has the focus, which cell is active, the edit chrome. */
const WHY = (x, y, sel) => `(() => {
  const at = document.elementFromPoint(${x}, ${y});
  const d = (e) => e ? e.tagName.toLowerCase() + (e.className && typeof e.className === 'string' ? '.' + e.className.trim().split(/\\s+/).slice(0, 3).join('.') : '') + (e.dataset?.cell ? '[' + e.dataset.cell + ']' : '') : null;
  const cell = document.querySelector(${J(sel)});
  const r = cell?.getBoundingClientRect();
  return { at: d(at), inCell: !!(at && cell && cell.contains(at)), focus: d(document.activeElement), active: document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent ?? null, bar: !!document.querySelector('.dlp .dlv-formula input.dlv-input'), barRO: document.querySelector('.dlp .dlv-formula input.dlv-input')?.readOnly ?? null, viewOnly: !!document.querySelector('.dlp .dlv-view-only'), editing: !!document.querySelector('.dlp .dlv-cell-input'), editingAt: document.querySelector('.dlp .dlv-cell-input')?.closest('td')?.dataset.cell ?? null, cellRect: r ? [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)] : null, sel: cell?.getAttribute('aria-selected'), text: cell?.textContent?.slice(0, 20) };
})()`;

/** Shared in-page helpers: a forced layout timed, medians, a change's toggler. */
const LIB = `
  const q = (s) => document.querySelector(s);
  const raf = () => new Promise((d) => requestAnimationFrame(d));
  const time = (f) => { void document.body.offsetHeight; const t = performance.now(); f(); void document.body.offsetHeight; return performance.now() - t; };
  const stat = (xs) => { const s = [...xs].sort((a, b) => a - b); const r = (x) => Math.round(x * 10) / 10; return { p50: r(s[Math.floor(s.length / 2)]), p95: r(s[Math.min(s.length - 1, Math.floor(s.length * 0.95))]), max: r(s[s.length - 1]) }; };
  const toggle = (set) => { let on = false; return () => { on = !on; set(on); }; };
  const box = (css) => { const d = document.createElement('div'); d.className = 'perf-probe'; d.style.cssText = css; d.textContent = 'x'; document.body.appendChild(d); return d; };
  const VARIANTS = {
    'cell-text': () => { const c = q(${J(CELL + " .dlv-cell-v")}); const was = c.textContent; return toggle((on) => (c.textContent = on ? was + '1' : was)); },
    'cell-data': () => { const c = q(${J(CELL + " .dlv-cell-v")}); const t = c.firstChild && c.firstChild.nodeType === 3 ? c.firstChild : c.appendChild(document.createTextNode('')); const was = t.data; return toggle((on) => (t.data = on ? was + '1' : was)); },
    'cell-attr': () => { const c = q(${J(CELL)}); return toggle((on) => c.toggleAttribute('data-perf', on)); },
    'cell-class': () => { const c = q(${J(CELL + " .dlv-cell-v")}); return toggle((on) => c.classList.toggle('perf-x', on)); },
    'cell-pad': () => { const c = q(${J(CELL + " .dlv-cell-v")}); return toggle((on) => c.style.setProperty('padding-left', on ? '1px' : '')); },
    'hidden-text': () => { const d = box('display:none'); return toggle((on) => (d.textContent = on ? 'xy' : 'x')); },
    'own-box-text': () => { const d = box('position:fixed;top:0;left:0;width:20px;height:20px;overflow:hidden;contain:strict;pointer-events:none;opacity:0'); return toggle((on) => (d.textContent = on ? 'xy' : 'x')); },
    'msgs-text': () => { const p = q('.th .msgs p'); if (!p) return null; const was = p.textContent; return toggle((on) => (p.textContent = on ? was + '1' : was)); },
    'col-text': () => { const e = [...document.querySelectorAll('.app.r27 > .col *')].find((x) => x.children.length === 0 && (x.textContent || '').trim().length > 2); if (!e) return null; const was = e.textContent; return toggle((on) => (e.textContent = on ? was + '1' : was)); },
  };
  const measure = async (id, n = 16) => { const mk = VARIANTS[id]; const st = mk && mk(); if (!st) return null; await raf(); const xs = []; for (let i = 0; i < n; i++) xs.push(time(st)); if (n % 2) st(); document.querySelectorAll('.perf-probe').forEach((d) => d.remove()); await raf(); await raf(); return stat(xs); };
`;

const RAW = (ids, n = 16) => `(async () => { ${LIB} const out = {}; for (const id of ${J(ids)}) out[id] = await measure(id, ${n}); return out; })()`;

/** Rules whose selector matches `re` taken away, wherever they sit (media, supports, layers, scopes, containers). */
const DROP_RULES = (re) => `(() => {
  const RE = new RegExp(${J(re)});
  let n = 0;
  const walk = (list, owner) => { for (let i = list.length - 1; i >= 0; i--) { const r = list[i]; if (r.cssRules && !(r.selectorText)) { walk(r.cssRules, r); continue; } if (r.selectorText && RE.test(r.selectorText)) { owner.deleteRule(i); n++; continue; } if (r.cssRules && r.cssRules.length) walk(r.cssRules, r); } };
  for (const s of document.styleSheets) { try { walk(s.cssRules, s); } catch {} }
  return n;
})()`;

/** Each ablation: a sheet, rules dropped, or a script; read against the same page's base (each a fresh page). */
const ABLATIONS = [
  { id: "base" },
  { id: "drop-has", drop: ":has\\(" },
  { id: "drop-dir", drop: ":dir\\(" },
  { id: "drop-struct", drop: ":(empty|first-child|last-child|only-child|nth-|first-of-type|last-of-type|only-of-type)" },
  { id: "drop-focus", drop: ":(focus-within|focus-visible|focus)" },
  { id: "no-dirauto", js: `(document.querySelectorAll('[dir=auto]').forEach((e) => e.removeAttribute('dir')), true)` },
  { id: "no-counters", css: `*,*::before,*::after,*::marker{counter-reset:none!important;counter-increment:none!important;counter-set:none!important}` },
  { id: "no-anchor", css: `*{overflow-anchor:none!important}` },
  { id: "no-anim", css: `*,*::before,*::after{animation:none!important;transition:none!important}` },
  { id: "no-anchor-pos", css: `*{anchor-name:none!important;position-anchor:auto!important}` },
  { id: "hide-shell", css: `.app.r27>:not(.th){display:none!important}` },
  { id: "hide-th-kids", css: `.app.r27>.th>:not(.dlp){display:none!important}` },
  { id: "hide-msgs", css: `.th .msgs{display:none!important}` },
  { id: "only-grid", css: `.app.r27>:not(.th){display:none!important}.app.r27>.th>:not(.dlp){display:none!important}` },
];

/** The page's children hidden one at a time (shell, pane, panel surface): the cell's cost with each gone. */
const BISECT = `(async () => {
  ${LIB}
  const name = (e) => e.tagName.toLowerCase() + (e.classList.length ? '.' + [...e.classList].slice(0, 3).join('.') : '');
  const targets = [];
  const kids = (sel) => { const p = q(sel); if (p) for (const c of p.children) if (!c.querySelector(${J(CELL)}) && !c.matches(${J(CELL)})) targets.push(c); };
  kids('body'); kids('.app.r27'); kids('.app.r27 > .th'); kids('.dlp'); kids('.dlp .dlv'); kids('.dlp .dlv-body'); kids('.dlp .dlv-main');
  const out = { base: (await measure('cell-text', 8)).p50 };
  for (const t of targets) {
    const was = t.style.getPropertyValue('display'), pri = t.style.getPropertyPriority('display');
    t.style.setProperty('display', 'none', 'important');
    await raf();
    let r; try { r = (await measure('cell-text', 8))?.p50; } catch (e) { r = String(e).slice(0, 60); }
    if (was) t.style.setProperty('display', was, pri); else t.style.removeProperty('display');
    await raf();
    out[name(t) + '<' + name(t.parentElement)] = r;
  }
  return out;
})()`;

/** The page's shape where it bears on a cell's change: the cell's ancestors and what in the page could reach it. */
const SHAPE = `(() => {
  const c = document.querySelector(${J(CELL)});
  const chain = [];
  for (let e = c; e && e !== document.documentElement; e = e.parentElement) {
    const cs = getComputedStyle(e);
    chain.push([e.tagName.toLowerCase() + '.' + [...e.classList].slice(0, 3).join('.'), cs.display, cs.position, cs.overflowX + '/' + cs.overflowY, cs.contain, cs.containerType, cs.width, cs.height, cs.direction, e.getAttribute('dir') || ''].join(' | '));
  }
  const all = [...document.querySelectorAll('*')];
  const count = (f) => all.filter((e) => { try { return f(getComputedStyle(e), e); } catch { return false; } }).length;
  let has = 0, dir = 0, rules = 0;
  const walk = (list) => { for (const r of list) { if (r.selectorText) { rules++; if (/:has\\(/.test(r.selectorText)) has++; if (/:dir\\(/.test(r.selectorText)) dir++; } if (r.cssRules) walk(r.cssRules); } };
  for (const s of document.styleSheets) { try { walk(s.cssRules); } catch {} }
  return { chain, dom: all.length, dirAuto: count((cs, e) => e.getAttribute('dir') === 'auto'), sticky: count((cs) => cs.position === 'sticky'), anchors: count((cs) => cs.anchorName && cs.anchorName !== 'none'), counters: count((cs) => cs.counterIncrement && cs.counterIncrement !== 'none'), containers: count((cs) => cs.containerType && cs.containerType !== 'normal'), rules, hasRules: has, dirRules: dir };
})()`;

/** The cell's words changed 6 times, for a trace of what each slow Layout holds. */
const TRACE_STEPS = `(async () => {
  const c = document.querySelector(${J(CELL + " .dlv-cell-v")}); const was = c.textContent;
  for (let i = 0; i < 6; i++) { c.textContent = i % 2 ? was : was + '1'; void document.body.offsetHeight; await new Promise((d) => requestAnimationFrame(d)); }
  return true;
})()`;

async function traced(p, run) {
  const cdp = await p.ctx.newCDPSession(p.page);
  const events = [];
  cdp.on("Tracing.dataCollected", (m) => events.push(...m.value));
  await cdp.send("Tracing.start", {
    traceConfig: { includedCategories: ["devtools.timeline", "disabled-by-default-devtools.timeline", "disabled-by-default-devtools.timeline.invalidationTracking", "blink", "blink.debug", "blink_style", "disabled-by-default-blink.debug.layout", "disabled-by-default-blink.invalidation", "v8.execute", "loading"] },
    transferMode: "ReportEvents",
  });
  await run();
  const done = new Promise((r) => cdp.once("Tracing.tracingComplete", r));
  await cdp.send("Tracing.end");
  await done;
  await cdp.detach();
  return events;
}

/** What each slow Layout (>20 ms) holds: every event on its thread inside it, by name; and invalidation reasons. */
function traceSummary(events) {
  const slow = events.filter((e) => e.name === "Layout" && e.ph === "X" && (e.dur ?? 0) > 20_000);
  const inside = {};
  for (const L of slow) {
    for (const e of events) {
      if (e === L || e.tid !== L.tid || e.ph !== "X" || e.ts < L.ts || e.ts + (e.dur ?? 0) > L.ts + L.dur) continue;
      const b = (inside[e.name] ??= { n: 0, ms: 0 });
      b.n++;
      b.ms += (e.dur ?? 0) / 1000;
    }
  }
  const reasons = {};
  const nodes = {};
  for (const e of events) {
    if (e.name !== "LayoutInvalidationTracking" && e.name !== "StyleInvalidatorInvalidationTracking" && e.name !== "StyleRecalcInvalidationTracking") continue;
    const d = e.args?.data ?? {};
    const k = `${e.name.replace("InvalidationTracking", "")}:${d.reason ?? d.invalidationList?.[0]?.classes ?? "?"}`;
    reasons[k] = (reasons[k] ?? 0) + 1;
    const n = `${e.name.slice(0, 6)} ${String(d.nodeName ?? "?").slice(0, 70)}`;
    nodes[n] = (nodes[n] ?? 0) + 1;
  }
  const top = (o, k = 14) => Object.entries(o).sort((a, b) => (b[1].ms ?? b[1]) - (a[1].ms ?? a[1])).slice(0, k);
  const layouts = events.filter((e) => e.name === "Layout" && e.ph === "X").map((e) => [e.args?.beginData?.dirtyObjects, e.args?.beginData?.totalObjects, e.args?.beginData?.partialLayout, Math.round((e.dur ?? 0) / 100) / 10]).slice(0, 10);
  const recalc = events.filter((e) => (e.name === "UpdateLayoutTree" || e.name === "RecalculateStyles") && e.ph === "X" && (e.dur ?? 0) > 1000).map((e) => [e.name, e.args?.elementCount ?? e.args?.beginData?.elementCount, Math.round((e.dur ?? 0) / 100) / 10]).slice(0, 8);
  return { layouts, recalc, inside: top(inside, 24).map(([k, v]) => `${k} ${v.n}x ${Math.round(v.ms)}ms`), reasons: top(reasons), nodes: top(nodes) };
}

/** A CPU profile's functions by self time (ms), the top 25, named by function and where it sits. */
function topSelf(prof) {
  const dt = new Map();
  const ts = prof.timeDeltas ?? [];
  (prof.samples ?? []).forEach((id, i) => dt.set(id, (dt.get(id) ?? 0) + (ts[i] ?? 0) / 1000));
  const by = new Map();
  for (const n of prof.nodes) {
    const ms = dt.get(n.id) ?? 0;
    if (!ms) continue;
    const f = n.callFrame;
    const k = `${f.functionName || "(anon)"} ${String(f.url).replace(/^.*\//, "")}:${f.lineNumber + 1}:${f.columnNumber + 1}`;
    by.set(k, (by.get(k) ?? 0) + ms);
  }
  return [...by.entries()].sort((a, b) => b[1] - a[1]).slice(0, 25).map(([k, v]) => `${Math.round(v * 10) / 10}ms ${k}`);
}

/** A commit's trace: the main thread's long tasks and what each holds by name (Layout with its objects, style). */
function commitTrace(events) {
  const tasks = events.filter((e) => e.ph === "X" && (e.name === "RunTask" || e.name === "ThreadControllerImpl::RunTask") && (e.dur ?? 0) > 8000);
  return tasks
    .sort((a, b) => b.dur - a.dur)
    .slice(0, 4)
    .map((t) => {
      const inside = {};
      for (const e of events) {
        if (e === t || e.tid !== t.tid || e.ph !== "X" || e.ts < t.ts || e.ts + (e.dur ?? 0) > t.ts + t.dur) continue;
        const k = e.name === "Layout" ? `Layout(${e.args?.beginData?.dirtyObjects}/${e.args?.beginData?.totalObjects})` : e.name === "UpdateLayoutTree" ? `UpdateLayoutTree(${e.args?.elementCount ?? "?"})` : e.name;
        const b = (inside[k] ??= { n: 0, ms: 0 });
        b.n++;
        b.ms += (e.dur ?? 0) / 1000;
      }
      return { ms: Math.round(t.dur / 100) / 10, inside: Object.entries(inside).sort((a, b) => b[1].ms - a[1].ms).slice(0, 14).map(([k, v]) => `${k} ${v.n}x ${Math.round(v.ms * 10) / 10}ms`) };
    });
}

// ------------------------------------------------------------------------------------------------------------ the page

async function openPage(browser, view, scheme = "dark") {
  const ctx = await browser.newContext({ viewport: { width: view.width, height: view.height }, deviceScaleFactor: view.dsf, hasTouch: view.coarse, isMobile: view.coarse, ...(view.ua ? { userAgent: view.ua } : {}), colorScheme: scheme });
  await ctx.addInitScript(INIT);
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e?.message ?? e).slice(0, 300)));
  const run = (expr) => page.evaluate(expr);
  const until = async (expr, ms = 30_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await page.evaluate(expr).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expr.slice(0, 200)}`);
      await sleep(80);
    }
  };
  return { ctx, page, run, until, errors };
}

const STILL = `(async () => { let last = '', same = 0; for (let n = 0; n < 240 && same < 3; n++) { await new Promise(requestAnimationFrame); const now = document.getElementsByTagName('*').length + ''; same = now === last ? same + 1 : 0; last = now; } return true; })()`;

/** The thread, a workbook opened beside it from its card (the seeded one, or with `edit` the editable one), the grid
 *  drawn and still; with `edit`, until it may be edited (its edit session open). */
async function openFile(p, demo, edit = false, which = edit ? demo.file.editable : demo.file.deliverable, scheme = "dark") {
  await p.page.goto(`http://127.0.0.1:${demo.port}/?mode=${scheme === "light" ? "paper" : "ink"}`);
  await p.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27 > .col')`, 60_000);
  await p.run(`(__pill.go({ project: ${J(demo.file.project)}, screen: { kind: "thread", id: ${J(demo.file.thread)} } }), true)`);
  const { openDeliverableBeside } = await import("../sidebar-resize-panel.mjs");
  await openDeliverableBeside({ run: p.run, until: p.until }, which);
  await p.until(`!!document.querySelector('.dlp[data-mode=beside] > .dlp-grip') && !!document.querySelector(${J(CELL + " .dlv-cell-v")})`, 30_000);
  await p.run(STILL);
  if (edit) {
    const ready = await p.until(`(() => { const b = document.querySelector('.dlp .dlv-formula input.dlv-input'); return !!b && !b.readOnly && !document.querySelector('.dlp .dlv-view-only'); })()`, 45_000).then(() => true, () => false);
    if (!ready) throw new Error(`the workbook never became editable: ${J(await p.run(`({ viewOnly: !!document.querySelector('.dlp .dlv-view-only'), bar: !!document.querySelector('.dlp .dlv-formula input.dlv-input'), title: document.querySelector('.dlp .dlv-title')?.textContent ?? null, panel: (document.querySelector('.dlp')?.innerText ?? '').slice(0, 300) })`))} errors ${J(p.errors.slice(0, 3))}`);
    await p.run(STILL);
  }
  await sleep(600);
}

async function ablate(p, a) {
  let note = null;
  if (a.css) await p.page.addStyleTag({ content: a.css });
  if (a.drop) note = { dropped: await p.run(DROP_RULES(a.drop)) };
  if (a.js) await p.run(a.js);
  await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
  await sleep(250);
  return note;
}

// ------------------------------------------------------------------------------------------------------------ the edits

const r1 = (x) => Math.round(x * 10) / 10;
const pct = (xs, q) => {
  if (!xs.length) return 0;
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor((q / 100) * s.length))];
};

/**
 * One real edit: the cell (row 5 + i % 4, column 2) entered (double-click, or a click and the formula bar), its words
 * replaced, Enter. Frames recorded from just before Enter until the cell shows the new words and the page is still.
 */
async function realEdit(p, how, i, engine) {
  const r = 5 + (i % 4);
  const sel = `${GRID} td[data-cell="${r}:2"]`;
  const value = String(1000 + i * 7 + (how === "bar" ? 3 : 0));
  const where = async () => {
    await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); return true; })()`);
    await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
    return p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
  };
  let [x, y] = await where();
  const why = () => p.run(WHY(x, y, sel));
  let entered = "";
  if (how === "inline") {
    await p.page.mouse.dblclick(x, y);
    const open = await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 2500).then(() => true, () => false);
    if (open) entered = "dblclick";
    else {
      // The keyboard's way in: the cell picked, its first key typed opens the editor with it.
      const w0 = await why();
      await p.page.mouse.click(x, y);
      await p.run(`(document.querySelector(${J(sel)}).focus({ preventScroll: true }), true)`);
      await p.page.keyboard.press("F2");
      const open2 = await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 2500).then(() => true, () => false);
      if (!open2) throw new Error(`no inline editor: ${J({ dbl: w0, f2: await why() })}`);
      entered = "f2";
    }
    await p.run(`(() => { const e = document.querySelector(${J(sel + " input.dlv-cell-input")}); e.select(); return true; })()`);
  } else {
    await p.page.mouse.click(x, y);
    const picked = await p.until(`document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent === ${J(`C${r + 1}`)}`, 2500).then(() => true, () => false);
    if (!picked) {
      await p.run(`(document.querySelector(${J(sel)}).dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 0 })), true)`);
      const picked2 = await p.until(`document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent === ${J(`C${r + 1}`)}`, 2500).then(() => true, () => false);
      if (!picked2) throw new Error(`cell not picked: ${J(await why())}`);
      entered = "mousedown";
    } else entered = "click";
    await p.page.click(".dlp .dlv-formula input.dlv-input");
    await p.run(`(document.querySelector('.dlp .dlv-formula input.dlv-input').select(), true)`);
  }
  await p.page.keyboard.type(value);
  await p.run(STILL);
  await p.run(`(window.__loaf.length = 0, true)`);
  await p.run(REC_START);
  await p.run(BUSY_START);
  const t0 = await p.run(`performance.now()`);
  await p.page.keyboard.press("Enter");
  const ok = await p
    .until(`document.querySelector(${J(sel + " .dlv-cell-v")})?.textContent?.includes(${J(value)})`, 8000)
    .then(() => true)
    .catch(() => false);
  const tShown = await p.run(`performance.now()`);
  await p.run(STILL);
  await sleep(150);
  const { frames: all, gaps: allGaps, reveal } = await p.run(REC_STOP);
  const frames = all.filter((f) => f.at >= t0);
  const gaps = allGaps.filter((g) => g.at >= t0 - 1).map((g) => g.g);
  const loaf = engine === "chromium" ? await p.run(`window.__loaf.filter((e) => e.start + e.dur >= ${t0})`) : [];
  const dts = frames.map((f) => f.dt).filter((d) => d > 0);
  const lays = frames.map((f) => f.lay);
  const out = {
    how,
    entered,
    ok,
    shownMs: r1(tShown - t0),
    frames: frames.length,
    dtP50: r1(pct(dts, 50)),
    dtP95: r1(pct(dts, 95)),
    dtMax: r1(Math.max(0, ...dts)),
    over: dts.filter((d) => d > 16.7 * 1.5).length,
    busyMax: r1(Math.max(0, ...gaps)),
    busyOver: gaps.filter((g) => g > 16.7).length,
    busyTop: [...gaps].sort((a, b) => b - a).slice(0, 4).map(r1),
    layMax: r1(Math.max(0, ...lays)),
    layP95: r1(pct(lays, 95)),
    loafMax: r1(Math.max(0, ...loaf.map((e) => e.dur))),
    loafStyleLayoutMax: r1(Math.max(0, ...loaf.map((e) => (e.styleLayout ? e.start + e.dur - e.styleLayout : 0)))),
    loafScriptMax: r1(Math.max(0, ...loaf.map((e) => e.scripts.reduce((s, x) => s + x.dur, 0)))),
    ...revealOf(reveal),
    loafTop: loaf
      .sort((a, b) => b.dur - a.dur)
      .slice(0, 2)
      .map((e) => ({ dur: r1(e.dur), styleLayout: r1(e.styleLayout ? e.start + e.dur - e.styleLayout : 0), scripts: e.scripts.slice(0, 3).map((s) => ({ ...s, dur: r1(s.dur), forced: r1(s.forced ?? 0) })) })),
  };
  if (!ok) out.why = await why();
  return out;
}

/**
 * The grid's focus and scroll calls in an edit's record (N1b): how many, how long in all (the style and layout each
 * forced), how many scrolled (scrollIntoView, or a focus without preventScroll, which scrolls as it focuses).
 */
function revealOf(calls = []) {
  return {
    revealCalls: calls.length,
    revealMs: r1(calls.reduce((s, c) => s + c.ms, 0)),
    revealScrolls: calls.filter((c) => c.name !== "focus" || !c.prevent).length,
  };
}

function summarizeEdits(xs) {
  const ok = xs.filter((x) => !x.error);
  const k = (f, q) => r1(pct(ok.map(f), q));
  return {
    n: ok.length,
    failed: xs.length - ok.length,
    shown: xs.filter((x) => x.ok).length,
    shownP50: k((x) => x.shownMs, 50),
    dtP50: k((x) => x.dtP50, 50),
    dtP95: k((x) => x.dtP95, 95),
    dtMax: r1(Math.max(0, ...ok.map((x) => x.dtMax))),
    over: ok.reduce((s, x) => s + x.over, 0),
    busyP50: k((x) => x.busyMax, 50),
    busyP95: k((x) => x.busyMax, 95),
    busyMax: r1(Math.max(0, ...ok.map((x) => x.busyMax))),
    busyOver: ok.reduce((s, x) => s + x.busyOver, 0),
    entered: [...new Set(ok.map((x) => x.entered))].join("+"),
    framesTotal: ok.reduce((s, x) => s + x.frames, 0),
    layP50: k((x) => x.layMax, 50),
    layP95: k((x) => x.layMax, 95),
    loafMaxP95: k((x) => x.loafMax, 95),
    loafStyleLayoutP95: k((x) => x.loafStyleLayoutMax, 95),
    loafScriptP95: k((x) => x.loafScriptMax, 95),
    revealMsP50: k((x) => x.revealMs, 50),
    revealMsP95: k((x) => x.revealMs, 95),
    revealMsMax: r1(Math.max(0, ...ok.map((x) => x.revealMs ?? 0))),
    revealScrolls: ok.reduce((s, x) => s + (x.revealScrolls ?? 0), 0),
  };
}

/** Every DOM change from now on, tallied: attributes by name, nodes added and removed by what they are, text. */
const CENSUS_START = `(() => {
  const C = (window.__census = { attrs: {}, attrEls: {}, added: {}, removed: {}, text: 0, records: 0 });
  const d = (n) => n.nodeType === 3 ? '#text' : n.nodeType === 1 ? n.tagName.toLowerCase() + (n.classList.length ? '.' + n.classList[0] : '') : '#' + n.nodeType;
  const mo = (window.__censusMo = new MutationObserver((l) => {
    for (const m of l) {
      C.records++;
      if (m.type === 'attributes') { const k = d(m.target) + '@' + m.attributeName; C.attrs[k] = (C.attrs[k] || 0) + 1; }
      else if (m.type === 'characterData') C.text++;
      else { for (const n of m.addedNodes) C.added[d(n)] = (C.added[d(n)] || 0) + 1; for (const n of m.removedNodes) C.removed[d(n)] = (C.removed[d(n)] || 0) + 1; }
    }
  }));
  mo.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  return true;
})()`;
const CENSUS_STOP = `(() => { window.__censusMo.takeRecords(); window.__censusMo.disconnect(); const C = window.__census; const top = (o) => Object.entries(o).sort((a, b) => b[1] - a[1]).slice(0, 16); return { records: C.records, text: C.text, attrs: top(C.attrs), added: top(C.added), removed: top(C.removed) }; })()`;

/**
 * The inline editor opened alone (F2 on a picked cell in view, the cell row 10 + i % 4, column 3) until the page is
 * still, then closed (Escape): its main-thread blocks, the grid's focus and scroll calls, the input's focus apart.
 */
async function editorOpen(p, i) {
  const sel = `${GRID} td[data-cell="${10 + (i % 4)}:3"]`;
  await p.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }), true)`);
  const [x, y] = await p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
  await p.page.mouse.click(x, y);
  await p.run(STILL);
  await p.run(REC_START);
  await p.run(BUSY_START);
  const t0 = await p.run(`performance.now()`);
  await p.page.keyboard.press("F2");
  await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
  await p.run(STILL);
  await sleep(100);
  const { gaps, reveal } = await p.run(REC_STOP);
  await p.page.keyboard.press("Escape");
  await p.until(`!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
  await p.run(STILL);
  const g = gaps.filter((x) => x.at >= t0 - 1).map((x) => x.g);
  const input = reveal.filter((c) => c.name === "focus" && c.tag === "INPUT");
  return { busyMax: r1(Math.max(0, ...g)), busyTop: [...g].sort((a, b) => b - a).slice(0, 3).map(r1), inputFocusMs: r1(input.reduce((s, c) => s + c.ms, 0)), inputFocusScrolls: input.filter((c) => !c.prevent).length, ...revealOf(reveal) };
}

/** A selection's move alone (ArrowDown from a picked cell): its main-thread blocks and DOM changes. */
async function arrowMove(p, i) {
  const sel = `${GRID} td[data-cell="${10 + (i % 4)}:3"]`;
  await p.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }), true)`);
  const [x, y] = await p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
  await p.page.mouse.click(x, y);
  await p.run(STILL);
  await p.run(REC_START);
  await p.run(BUSY_START);
  const t0 = await p.run(`performance.now()`);
  await p.page.keyboard.press("ArrowDown");
  await p.run(STILL);
  await sleep(100);
  const { gaps, reveal } = await p.run(REC_STOP);
  const g = gaps.filter((x) => x.at >= t0 - 1).map((x) => x.g);
  return { busyMax: r1(Math.max(0, ...g)), busyTop: [...g].sort((a, b) => b - a).slice(0, 3).map(r1), ...revealOf(reveal) };
}

// ------------------------------------------------------------------------------------------------------------ the runs

async function bench(browser, view, demo, engine, report) {
  const p = await openPage(browser, view);
  try {
    await openFile(p, demo, true);
    const raw = await p.run(RAW(["cell-text", "cell-data", "own-box-text"], 24));
    const edits = { inline: [], bar: [] };
    for (const how of ["inline", "bar"]) {
      // One edit first, unrecorded: the editor's first open loads what it needs.
      try {
        await realEdit(p, how, 99, engine);
      } catch (e) {
        edits[how].push({ error: `warm: ${String(e?.message ?? e).slice(0, 200)}` });
      }
      for (let i = 0; i < EDITS; i++) {
        try {
          edits[how].push(await realEdit(p, how, i, engine));
        } catch (e) {
          edits[how].push({ error: String(e?.message ?? e).slice(0, 300) });
        }
      }
    }
    // What one commit and one move change in the page.
    const census = {};
    for (const how of ["inline", "bar"]) {
      try {
        await p.run(CENSUS_START);
        const one = await realEdit(p, how, 60, engine);
        census[how] = { busyMax: one.busyMax, ...(await p.run(CENSUS_STOP)) };
      } catch (e) {
        census[how] = { error: String(e?.message ?? e).slice(0, 200) };
      }
    }
    const opens = [];
    await editorOpen(p, 99).catch(() => undefined);
    for (let i = 0; i < EDITS; i++) opens.push(await editorOpen(p, i).catch((e) => ({ error: String(e?.message ?? e).slice(0, 160) })));
    const openOk = opens.filter((o) => !o.error);
    const open = { n: openOk.length, failed: opens.length - openOk.length, busyP50: r1(pct(openOk.map((o) => o.busyMax), 50)), busyMax: r1(Math.max(0, ...openOk.map((o) => o.busyMax))), inputFocusMsP50: r1(pct(openOk.map((o) => o.inputFocusMs), 50)), inputFocusMsP95: r1(pct(openOk.map((o) => o.inputFocusMs), 95)), inputFocusScrolls: openOk.reduce((s, o) => s + o.inputFocusScrolls, 0), revealMsP50: r1(pct(openOk.map((o) => o.revealMs), 50)), revealScrolls: openOk.reduce((s, o) => s + o.revealScrolls, 0) };
    console.log(`${LABEL} ${engine} ${view.id} open ${J(open)}`);
    for (const o of opens.filter((o) => o.error)) console.log(`${LABEL} ${engine} ${view.id} OPEN ERROR ${o.error}`);
    const moves = [];
    for (let i = 0; i < 6; i++) moves.push(await arrowMove(p, i).catch((e) => ({ error: String(e?.message ?? e).slice(0, 120) })));
    try {
      await p.run(CENSUS_START);
      await arrowMove(p, 9);
      census.move = await p.run(CENSUS_STOP);
    } catch (e) {
      census.move = { error: String(e?.message ?? e).slice(0, 200) };
    }
    const moveBusy = moves.filter((m) => !m.error).map((m) => m.busyMax);
    const moveOk = moves.filter((m) => !m.error);
    const move = { busyP50: r1(pct(moveBusy, 50)), busyMax: r1(Math.max(0, ...moveBusy)), revealMsP50: r1(pct(moveOk.map((m) => m.revealMs), 50)), revealMsMax: r1(Math.max(0, ...moveOk.map((m) => m.revealMs))), revealScrolls: moveOk.reduce((s, m) => s + m.revealScrolls, 0) };
    console.log(`${LABEL} ${engine} ${view.id} move ${J(move)}`);
    console.log(`${LABEL} ${engine} ${view.id} CENSUS ${J(census)}`);
    // Chromium: one more commit under the profiler and the tracer, for what its blocks hold.
    let profile = null;
    if (engine === "chromium") {
      try {
        const cdp = await p.ctx.newCDPSession(p.page);
        await cdp.send("Profiler.enable");
        await cdp.send("Profiler.setSamplingInterval", { interval: 100 });
        await cdp.send("Profiler.start");
        let one = null;
        const events = await traced(p, async () => (one = await realEdit(p, "inline", 50, engine)));
        const { profile: prof } = await cdp.send("Profiler.stop");
        await cdp.detach();
        profile = { edit: one, top: topSelf(prof), trace: commitTrace(events) };
        console.log(`${LABEL} ${engine} ${view.id} PROFILE ${J(profile)}`);
      } catch (e) {
        console.log(`${LABEL} ${engine} ${view.id} PROFILE ERROR ${String(e?.message ?? e).slice(0, 300)}`);
      }
    }
    const row = { label: LABEL, engine, view: view.id, raw, inline: summarizeEdits(edits.inline), bar: summarizeEdits(edits.bar), open, opens, move, census, edits, profile, errors: p.errors.slice(0, 5) };
    report.bench.push(row);
    console.log(`${LABEL} ${engine} ${view.id} raw ${J(raw)}`);
    console.log(`${LABEL} ${engine} ${view.id} inline ${J(row.inline)}`);
    console.log(`${LABEL} ${engine} ${view.id} bar ${J(row.bar)}`);
    const worst = [...edits.inline, ...edits.bar].filter((x) => !x.error).sort((a, b) => b.dtMax - a.dtMax)[0];
    if (worst) console.log(`${LABEL} ${engine} ${view.id} worst ${J(worst)}`);
    for (const x of [...edits.inline, ...edits.bar].filter((x) => x.error)) console.log(`${LABEL} ${engine} ${view.id} EDIT ERROR ${x.error}`);
    for (const x of [...edits.inline, ...edits.bar].filter((x) => !x.error && !x.ok)) console.log(`${LABEL} ${engine} ${view.id} NOT SHOWN ${x.how} ${J(x.why)}`);
  } catch (e) {
    report.bench.push({ label: LABEL, engine, view: view.id, error: String(e?.message ?? e).slice(0, 500), errors: p.errors.slice(0, 5) });
    console.log(`${LABEL} ${engine} ${view.id}: ERROR ${e?.message ?? e}`);
  } finally {
    await p.ctx.close();
  }
}

/** The grid as its cells say it: every cell's attributes (but `style`'s order) and words, and the row and column heads'. */
const GRID_DOM = `(() => {
  const g = document.querySelector(${J(GRID)});
  if (!g) return null;
  const out = [];
  for (const e of g.querySelectorAll('th, td')) {
    const a = [...e.attributes].map((x) => x.name + '=' + (x.name === 'class' ? x.value.split(/\\s+/).filter(Boolean).sort().join(' ') : x.value)).sort().join(' ');
    const inner = [...e.querySelectorAll('*')].map((k) => k.tagName.toLowerCase() + '.' + [...k.classList].sort().join('.')).join(',');
    out.push(e.tagName + '|' + a + '|' + (e.textContent || '').trim() + '|' + inner);
  }
  return out;
})()`;

/**
 * The same steps on a build, the grid read after each: picked, moved, a range stretched, typed into, committed, moved
 * on, the bar committed. Two builds whose readings match draw the same grid at every step.
 */
async function domSteps(browser, view, demo, engine, report) {
  const p = await openPage(browser, view);
  const steps = {};
  const settle = async () => { await p.run(STILL); await sleep(200); };
  const click = async (sel, opts = {}) => {
    const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
    if (opts.dbl) await p.page.mouse.dblclick(x, y);
    else if (opts.shift) { await p.page.keyboard.down("Shift"); await p.page.mouse.click(x, y); await p.page.keyboard.up("Shift"); }
    else await p.page.mouse.click(x, y);
  };
  const td = (r, c) => `${GRID} td[data-cell="${r}:${c}"]`;
  try {
    await openFile(p, demo, true);
    steps.rest = await p.run(GRID_DOM);
    await click(td(3, 2)); await settle(); steps.picked = await p.run(GRID_DOM);
    await p.page.keyboard.press("ArrowDown"); await settle(); steps.moved = await p.run(GRID_DOM);
    await click(td(7, 5), { shift: true }); await settle(); steps.stretched = await p.run(GRID_DOM);
    await click(td(5, 2), { dbl: true }); await p.until(`!!document.querySelector(${J(td(5, 2) + " input.dlv-cell-input")})`, 5000); await settle(); steps.editing = await p.run(GRID_DOM);
    await p.page.keyboard.press("Control+A"); await p.page.keyboard.type("4321"); await p.page.keyboard.press("Enter");
    await p.until(`document.querySelector(${J(td(5, 2) + " .dlv-cell-v")})?.textContent?.includes('4321')`, 8000); await settle(); steps.committed = await p.run(GRID_DOM);
    await p.page.keyboard.press("ArrowRight"); await settle(); steps.right = await p.run(GRID_DOM);
    await click(".dlp .dlv-formula input.dlv-input"); await p.page.keyboard.press("Control+A"); await p.page.keyboard.type("=1+2"); await p.page.keyboard.press("Enter");
    await p.until(`document.querySelector(${J(td(6, 3) + " .dlv-cell-v")})?.textContent?.trim() === '3'`, 8000); await settle(); steps.bar = await p.run(GRID_DOM);
    await p.page.keyboard.press("Escape"); await settle(); steps.escaped = await p.run(GRID_DOM);
  } catch (e) {
    steps.error = String(e?.message ?? e).slice(0, 400);
  } finally {
    await p.ctx.close();
  }
  report.dom.push({ label: LABEL, engine, view: view.id, steps });
  console.log(`${LABEL} ${engine} ${view.id} DOM ${Object.entries(steps).map(([k, v]) => `${k}:${Array.isArray(v) ? v.length : v}`).join(" ")}`);
}

/**
 * Where the grid sits after each move that may carry its active cell out of view (N1b): the active cell, the focus,
 * the scroller's and the window's scroll, and whether the cell shows whole in the scroller. Read after the move has
 * settled, so two builds that scroll at different moments but to the same place read the same; `misses` counts the
 * moves along a run of keys after which the active cell was not in view.
 */
const REVEAL_READ = `(() => {
  const w = document.querySelector('.dlp .dlv-grid-wrap');
  const a = document.activeElement;
  const cell = a && a.closest ? a.closest('td[data-cell]') : null;
  const tab = document.querySelector('.dlp .dlv-grid td[tabindex="0"]');
  const el = cell || tab;
  const r = w.getBoundingClientRect();
  const port = { top: r.top + w.clientTop, left: r.left + w.clientLeft, bottom: r.top + w.clientTop + w.clientHeight, right: r.left + w.clientLeft + w.clientWidth };
  const b = el ? el.getBoundingClientRect() : null;
  const inView = !!b && b.top >= port.top - 1 && b.left >= port.left - 1 && b.bottom <= port.bottom + 1 && b.right <= port.right + 1 && b.bottom <= innerHeight + 1 && b.right <= innerWidth + 1 && b.top >= -1 && b.left >= -1;
  const R = (x) => Math.round(x);
  const why = inView || !b ? null : 'cell ' + [b.top, b.bottom, b.left, b.right].map(R).join(',') + ' port ' + [port.top, port.bottom, port.left, port.right].map(R).join(',') + ' window ' + innerWidth + 'x' + innerHeight;
  return { at: document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent ?? null, focus: cell ? cell.dataset.cell : null, active: tab ? tab.dataset.cell : null, scroll: Math.round(w.scrollTop) + ',' + Math.round(w.scrollLeft), win: Math.round(scrollX) + ',' + Math.round(scrollY), inView, why };
})()`;
const revealWords = (x, misses) => [`at=${x.at}`, `focus=${x.focus}`, `active=${x.active}`, `scroll=${x.scroll}`, `win=${x.win}`, `inView=${x.inView}`, ...(x.why ? [`why=${x.why}`] : []), ...(misses === undefined ? [] : [`misses=${misses}`])];
/** The last row (in column `c`) or column (in row `r`) drawn whole inside the grid's scroller. */
const LAST_WHOLE = (axis, at) => `(() => {
  const w = document.querySelector('.dlp .dlv-grid-wrap');
  const r = w.getBoundingClientRect();
  const bottom = r.top + w.clientTop + w.clientHeight, right = r.left + w.clientLeft + w.clientWidth;
  let best = -1;
  for (const td of document.querySelectorAll('.dlp .dlv-grid td[data-cell]')) {
    const [rr, cc] = td.dataset.cell.split(':').map(Number);
    const b = td.getBoundingClientRect();
    if (${J(axis)} === 'row' && cc === ${at} && b.bottom <= bottom - 30 && b.top >= r.top) best = Math.max(best, rr);
    if (${J(axis)} === 'col' && rr === ${at} && b.right <= right - 30 && b.left >= r.left) best = Math.max(best, cc);
  }
  return best;
})()`;

/**
 * `key` pressed `n` times on page `p`, each move settled and read: how many left the active cell out of view, and the
 * scroller's scroll after each (`path`, compared between builds). With `trace`, the grid's focus and scroll calls of
 * each press are logged too (never compared: a build that skips a call in view makes fewer).
 */
async function keyRun(p, key, n, trace = "") {
  let misses = 0;
  const path = [];
  const calls = [];
  for (let i = 0; i < n; i++) {
    if (trace) await p.run(`(window.__reveal.calls = [], window.__reveal.on = true, true)`);
    await p.page.keyboard.press(key);
    await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
    await sleep(60);
    const x = await p.run(REVEAL_READ);
    if (!x.inView) misses++;
    path.push(x.scroll.replace(",", "/"));
    if (trace) calls.push(`${x.active}@${x.scroll}:` + (await p.run(`(window.__reveal.on = false, window.__reveal.calls.map((c) => c.name === 'focus' ? (c.prevent ? 'fp' : 'f') : c.name === 'scrollIntoView' ? 's' : 'n').join('+'))`)));
  }
  await p.run(STILL);
  if (trace) console.log(`${LABEL} REVEAL_TRACE ${trace} ${calls.join(" ")}`);
  return [...revealWords(await p.run(REVEAL_READ), misses), `path=${path.join(" ")}`];
}

/** The inline editor's left end, middle and right end: 1 where it is what shows, 0 where something lies over it. */
const CLEAR = `(() => {
  const i = document.querySelector('input.dlv-cell-input');
  if (!i) return null;
  const b = i.getBoundingClientRect();
  return [b.left + 4, b.left + b.width / 2, b.right - 4].map((x) => (document.elementFromPoint(x, b.top + b.height / 2) === i ? 1 : 0)).join('');
})()`;

/**
 * The inline editor opened with F2 on cell `sel`, picked by `pick`, once the grid has been scrolled to its far corner:
 * read with the editor open (where its input's focus left the grid), then closed with Escape.
 */
async function editAway(p, sel, pick, shot = "") {
  await pick();
  await p.run(STILL);
  await p.run(`(() => { const w = document.querySelector('.dlp .dlv-grid-wrap'); w.scrollTo(w.scrollWidth, w.scrollHeight); return true; })()`);
  await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
  await sleep(60);
  await p.page.keyboard.press("F2");
  const opened = await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000).then(() => true, () => false);
  if (!opened) return [...revealWords(await p.run(REVEAL_READ)), `editor=not opened`, `editingAt=${await p.run(`document.querySelector('.dlp .dlv-cell-input')?.closest('td')?.dataset.cell ?? null`)}`];
  await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`);
  await sleep(60);
  const open = [...revealWords(await p.run(REVEAL_READ)), `clear=${await p.run(CLEAR)}`];
  if (SHOTS && shot) await p.page.screenshot({ path: join(resolve(SHOTS), `${shot}-${LABEL}.png`) }).catch(() => undefined);
  await p.page.keyboard.press("Escape");
  await p.until(`!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
  await p.run(STILL);
  return open;
}

/**
 * Off-screen moves, read on a build (N1b): arrows past the bottom and right folds and back past the top and left,
 * an Enter and a Tab commit from the last cell in view, the formula bar's Enter with the cell scrolled away, the inline
 * editor opened (F2) on a cell scrolled away (its input's focus brings it back), Find's jump, and arrows across frozen
 * panes' edges (a workbook frozen at C3 in the file itself) then an editor opened on a frozen cell and on one past the
 * panes, each scrolled away. In view after every move, and (with sheet-cell-edit-dom-diff.mjs) the same scroll as the
 * build before.
 */
async function revealSteps(browser, view, demo, engine, report) {
  const p = await openPage(browser, view);
  const steps = {};
  const settle = async () => { await p.run(`new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)))`); await sleep(60); };
  const read = async (misses) => revealWords(await p.run(REVEAL_READ), misses);
  const td = (r, c) => `${GRID} td[data-cell="${r}:${c}"]`;
  const click = async (sel, opts = {}) => {
    const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
    if (opts.dbl) await p.page.mouse.dblclick(x, y);
    else await p.page.mouse.click(x, y);
  };
  /** `key` pressed `n` times, each move settled and read: how many left the active cell out of view. */
  const run = (key, n) => keyRun(p, key, n);
  const commitFrom = async (r, c, value, key) => {
    await click(td(r, c), { dbl: true });
    await p.until(`!!document.querySelector(${J(td(r, c) + " input.dlv-cell-input")})`, 5000);
    await p.page.keyboard.press("Control+A");
    await p.page.keyboard.type(value);
    await p.page.keyboard.press(key);
    await p.until(`document.querySelector(${J(td(r, c) + " .dlv-cell-v")})?.textContent?.includes(${J(value)})`, 8000);
    await p.run(STILL);
    await settle();
    return read();
  };
  try {
    await openFile(p, demo, true);
    await click(td(1, 1));
    await p.run(STILL);
    steps.start = await read();
    steps["down-fold"] = await run("ArrowDown", 44);
    steps["right-fold"] = await run("ArrowRight", 20);
    steps["up-fold"] = await run("ArrowUp", 44);
    steps["left-fold"] = await run("ArrowLeft", 20);
    // An Enter from the last row in view, and a Tab from the last column in view: the next cell is past the fold.
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    const lastRow = await p.run(LAST_WHOLE("row", 2));
    steps["enter-fold"] = lastRow >= 0 ? await commitFrom(lastRow, 2, "2468", "Enter") : ["no row in view"];
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    const lastCol = await p.run(LAST_WHOLE("col", 3));
    steps["tab-fold"] = lastCol >= 0 ? await commitFrom(3, lastCol, "1357", "Tab") : ["no column in view"];
    // The formula bar's Enter with its cell scrolled out of view: the focus goes back to the cell, which shows.
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    await click(td(2, 2));
    await p.run(STILL);
    await p.run(`(() => { const w = document.querySelector('.dlp .dlv-grid-wrap'); w.scrollTo(w.scrollWidth, w.scrollHeight); return true; })()`);
    await settle();
    await p.page.click(".dlp .dlv-formula input.dlv-input");
    await p.page.keyboard.press("Control+A");
    await p.page.keyboard.type("=2+5");
    await p.page.keyboard.press("Enter");
    await p.until(`document.querySelector(${J(td(2, 2) + " .dlv-cell-v")})?.textContent?.trim() === '7'`, 8000);
    await p.run(STILL);
    await settle();
    steps["bar-away"] = await read();
    // The inline editor opened (F2) on its cell scrolled out of view: the input's focus brings the cell back.
    steps["inline-away"] = await editAway(p, td(4, 3), () => click(td(4, 3)), `${engine}-${view.id}-inline-away`);
    // Find's jump to a row past the fold.
    await p.run(`(document.querySelector('.dlp .dlv-grid-wrap').scrollTo(0, 0), true)`);
    await settle();
    const find = await p.run(`(() => { const i = document.querySelector('.dlp input[aria-label="Find in sheet"]'); if (!i || !i.getClientRects().length) return false; i.focus({ preventScroll: true }); i.value = 'Line 37'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    if (find) {
      await p.page.keyboard.press("Enter");
      await p.until(`document.querySelector('.dlp .dlv-formula .dlv-formula-at')?.textContent === 'A38'`, 8000).catch(() => undefined);
      await p.run(STILL);
      await settle();
      steps["find-jump"] = await read();
    } else steps["find-jump"] = ["find not shown"];
  } catch (e) {
    steps.error = String(e?.message ?? e).slice(0, 400);
  } finally {
    await p.ctx.close();
  }
  // Frozen panes (the file's own: two rows and two columns): arrows past the folds and back across the panes' edges.
  const f = await openPage(browser, view);
  try {
    await openFile(f, demo, true, demo.file.frozen);
    const stuck = await f.until(`[...document.querySelectorAll('.dlp .dlv-grid-wrap style')].some((s) => s.textContent.includes('position:sticky;top:'))`, 15_000).then(() => true, () => false);
    if (!stuck) steps["frozen-down"] = ["the file's panes never stuck"];
    else {
      const fclick = async (sel) => {
        const [x, y] = await f.run(`(() => { const e = document.querySelector(${J(sel)}); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
        await f.page.mouse.click(x, y);
      };
      await fclick(td(2, 2));
      await f.run(STILL);
      const frun = (key, n) => keyRun(f, key, n, `${engine} ${view.id} frozen ${key}`);
      steps["frozen-down"] = await frun("ArrowDown", 40);
      steps["frozen-right"] = await frun("ArrowRight", 18);
      steps["frozen-up"] = await frun("ArrowUp", 40);
      steps["frozen-left"] = await frun("ArrowLeft", 18);
      // An editor opened on a frozen cell (its pane stuck) and on one past the panes, each with the grid scrolled away.
      // Picked with the keys from A1 (where frozen-left ends), the way a person moves: B2 in the panes, then D5 past them.
      const keys = async (...ks) => {
        for (const k of ks) await f.page.keyboard.press(k);
        await f.run(STILL);
      };
      steps["frozen-inline"] = await editAway(f, td(1, 1), () => keys("ArrowDown", "ArrowRight"), `${engine}-${view.id}-frozen-inline`);
      steps["frozen-inline-away"] = await editAway(f, td(4, 3), () => keys("ArrowDown", "ArrowDown", "ArrowDown", "ArrowRight", "ArrowRight"), `${engine}-${view.id}-frozen-inline-away`);
      // Frozen one way only, scrolled away the other: B5 in a frozen column, D2 in a frozen row.
      steps["frozen-col-away"] = await editAway(f, td(4, 1), () => keys("ArrowLeft", "ArrowLeft"));
      steps["frozen-row-away"] = await editAway(f, td(1, 3), () => keys("ArrowUp", "ArrowUp", "ArrowUp", "ArrowRight", "ArrowRight"));
    }
  } catch (e) {
    steps["frozen-error"] = [String(e?.message ?? e).slice(0, 300)];
  } finally {
    await f.ctx.close();
  }
  report.dom.push({ label: LABEL, engine, view: `${view.id}/reveal`, steps });
  // A step never read (the frozen panes' steps threw, the panes never stuck, an editor never opened) is a miss too.
  const missed = Object.values(steps).some((v) => Array.isArray(v) && (!v.some((w) => /^inView=/.test(w)) || v.some((w) => w === "inView=false" || w === "editor=not opened" || (/^misses=/.test(w) && w !== "misses=0"))));
  console.log(`${LABEL} ${engine} ${view.id} REVEAL ${missed ? "MISSED" : "IN VIEW"} ${J(steps)}`);
  if (missed) report.revealMissed = (report.revealMissed ?? 0) + 1;
}

/** The workbook Expanded (a narrow screen's way: its own page, not beside the thread), once it may be edited. */
const EXPANDED = "section.dlv:not([data-placement=inline])";
async function openExpanded(p, demo, scheme) {
  await p.page.goto(`http://127.0.0.1:${demo.port}/?mode=${scheme === "light" ? "paper" : "ink"}`);
  await p.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 60_000);
  await p.run(`(__pill.go({ project: ${J(demo.file.project)}, screen: { kind: "deliverable", id: ${J(demo.file.editable)} } }), true)`);
  await p.until(`!!document.querySelector(${J(`${EXPANDED} .dlv-grid td[data-cell="3:2"]`)})`, 30_000);
  await p.run(STILL);
  const ready = await p.until(`(() => { const b = document.querySelector(${J(`${EXPANDED} .dlv-formula input.dlv-input`)}); return !!b && !b.readOnly && !document.querySelector(${J(`${EXPANDED} .dlv-view-only`)}); })()`, 45_000).then(() => true, () => false);
  if (!ready) throw new Error("the Expanded workbook never became editable");
  await p.run(STILL);
  await sleep(600);
}

/**
 * Screenshots for a visual sign-off, Dark and Light (`--shots`): on desktop and ipad the inline editor opened (F2) on
 * a cell scrolled away beside its thread; on tablet and phone the workbook Expanded, a cell in view double-tapped
 * open (F2 where a double tap does not open it). What each shows is read too: where the edited cell sits.
 */
async function shotSteps(browser, view, demo, engine, report) {
  const steps = {};
  for (const scheme of ["dark", "light"]) {
    const p = await openPage(browser, view, scheme);
    const name = (what) => `${engine}-${view.id}-${scheme}-${what}`;
    try {
      if (view.id === "desktop" || view.id === "ipad") {
        await openFile(p, demo, true, demo.file.editable, scheme);
        const sel = `${GRID} td[data-cell="4:3"]`;
        steps[`${scheme}-inline-away`] = await editAway(p, sel, async () => {
          const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
          await p.page.mouse.click(x, y);
        }, name("inline-away"));
      } else {
        await openExpanded(p, demo, scheme);
        const sel = `${EXPANDED} .dlv-grid td[data-cell="3:2"]`;
        const [x, y] = await p.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
        await p.page.mouse.dblclick(x, y);
        let how = "double-tap";
        if (!(await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 3000).then(() => true, () => false))) {
          how = "F2";
          await p.page.mouse.click(x, y);
          await p.page.keyboard.press("F2");
          await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
        }
        await p.run(STILL);
        await sleep(200);
        const at = await p.run(`(() => { const b = document.querySelector(${J(sel)}).getBoundingClientRect(); const R = Math.round; return { cell: [b.top, b.bottom, b.left, b.right].map(R).join(","), window: innerWidth + "x" + innerHeight, inView: b.top >= 0 && b.left >= 0 && b.bottom <= innerHeight && b.right <= innerWidth, focus: document.activeElement?.classList?.contains("dlv-cell-input") ?? false }; })()`);
        steps[`${scheme}-editor-open`] = [`opened=${how}`, `focus=${at.focus}`, `inView=${at.inView}`, `cell=${at.cell}`, `window=${at.window}`];
        if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${name("editor-open")}-${LABEL}.png`) });
        // The same cell's editor once the grid is scrolled to its far corner: it shows in the grid's scroller.
        await p.page.keyboard.press("Escape");
        await p.until(`!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
        await p.run(`(() => { const w = document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)}); w.scrollTo(w.scrollWidth, w.scrollHeight); return true; })()`);
        await p.run(STILL);
        await p.page.keyboard.press("F2");
        await p.until(`!!document.querySelector(${J(sel + " input.dlv-cell-input")})`, 5000);
        await p.run(STILL);
        await sleep(200);
        const away = await p.run(`(() => { const w = document.querySelector(${J(`${EXPANDED} .dlv-grid-wrap`)}), r = w.getBoundingClientRect(), b = document.querySelector(${J(sel)}).getBoundingClientRect(), R = Math.round; const port = [r.top + w.clientTop, r.top + w.clientTop + w.clientHeight, r.left + w.clientLeft, r.left + w.clientLeft + w.clientWidth]; return { cell: [b.top, b.bottom, b.left, b.right].map(R).join(","), port: port.map(R).join(","), scroll: R(w.scrollTop) + "," + R(w.scrollLeft), inView: b.top >= port[0] - 1 && b.bottom <= port[1] + 1 && b.left >= port[2] - 1 && b.right <= port[3] + 1 }; })()`);
        steps[`${scheme}-editor-away`] = [`inView=${away.inView}`, `scroll=${away.scroll}`, `cell=${away.cell}`, `port=${away.port}`, `clear=${await p.run(CLEAR)}`];
        if (SHOTS) await p.page.screenshot({ path: join(resolve(SHOTS), `${name("editor-away")}-${LABEL}.png`) });
      }
    } catch (e) {
      steps[`${scheme}-error`] = [String(e?.message ?? e).slice(0, 300)];
    } finally {
      await p.ctx.close();
    }
  }
  report.dom.push({ label: LABEL, engine, view: `${view.id}/shots`, steps });
  console.log(`${LABEL} ${engine} ${view.id} SHOTS ${J(steps)}`);
  if (Object.keys(steps).some((k) => k.endsWith("-error")) || (STRICT_REVEAL && Object.values(steps).some((v) => v.includes("inView=false")))) report.shotsFailed = (report.shotsFailed ?? 0) + 1;
}

async function diag(browser, view, demo, engine, report) {
  const variants = ["cell-text", "cell-data", "cell-attr", "cell-class", "cell-pad", "hidden-text", "own-box-text", "msgs-text", "col-text"];
  const list = ONLY.length ? ABLATIONS.filter((a) => a.id === "base" || ONLY.includes(a.id)) : ABLATIONS;
  for (const a of list) {
    const p = await openPage(browser, view);
    try {
      await openFile(p, demo);
      const note = await ablate(p, a);
      const raw = await p.run(RAW(a.id === "base" ? variants : ["cell-text", "cell-data", "own-box-text"], 12));
      const row = { label: LABEL, engine, view: view.id, ablation: a.id, note, raw };
      if (a.id === "base") {
        row.shape = await p.run(SHAPE);
        row.bisect = await p.run(BISECT);
        if (engine === "chromium") row.trace = traceSummary(await traced(p, () => p.run(TRACE_STEPS)));
        console.log(`SHAPE ${engine} ${view.id} ${J(row.shape)}`);
        console.log(`BISECT ${engine} ${view.id} ${J(row.bisect)}`);
        if (row.trace) console.log(`TRACE ${engine} ${view.id} ${J(row.trace)}`);
      }
      report.diag.push(row);
      console.log(`DIAG ${engine} ${view.id} ${a.id}${note ? " " + J(note) : ""}: ${Object.entries(raw).map(([k, v]) => `${k} ${v ? `${v.p50}/${v.p95}` : "-"}`).join(" · ")}`);
    } catch (e) {
      report.diag.push({ label: LABEL, engine, view: view.id, ablation: a.id, error: String(e?.message ?? e).slice(0, 500) });
      console.log(`DIAG ${engine} ${view.id} ${a.id}: ERROR ${e?.message ?? e}`);
    } finally {
      await p.ctx.close();
    }
  }
}

function table(report) {
  const head = "| label | engine | view | raw cell p50/p95 | inline block p50/p95/max | inline blocks >16.7 | inline layout p95 | inline LoAF p95 (style+layout) | inline reveal ms p50/p95/max · scrolls | bar block p50/p95/max | bar blocks >16.7 | bar layout p95 | bar reveal ms p50/p95/max · scrolls | move block p50/max | move reveal ms p50/max · scrolls | open block p50/max | open input focus ms p50/p95 · scrolls | shown |";
  const lines = [head, head.replace(/[^|]+/g, "---")];
  for (const s of report.bench) {
    if (s.error) {
      lines.push(`| ${s.label} | ${s.engine} | ${s.view} | ERROR ${s.error.slice(0, 80)} |`);
      continue;
    }
    const c = s.raw["cell-text"];
    const rv = (x) => `${x.revealMsP50}/${x.revealMsP95}/${x.revealMsMax} · ${x.revealScrolls}`;
    lines.push(`| ${s.label} | ${s.engine} | ${s.view} | ${c.p50}/${c.p95} | ${s.inline.busyP50}/${s.inline.busyP95}/${s.inline.busyMax} | ${s.inline.busyOver} | ${s.inline.layP95} | ${s.inline.loafMaxP95} (${s.inline.loafStyleLayoutP95}) | ${rv(s.inline)} | ${s.bar.busyP50}/${s.bar.busyP95}/${s.bar.busyMax} | ${s.bar.busyOver} | ${s.bar.layP95} | ${rv(s.bar)} | ${s.move?.busyP50}/${s.move?.busyMax} | ${s.move?.revealMsP50}/${s.move?.revealMsMax} · ${s.move?.revealScrolls} | ${s.open?.busyP50}/${s.open?.busyMax} | ${s.open?.inputFocusMsP50}/${s.open?.inputFocusMsP95} · ${s.open?.inputFocusScrolls} | ${s.inline.shown}+${s.bar.shown}/${s.inline.n + s.bar.n} |`);
  }
  return lines.join("\n");
}

async function main() {
  const req = createRequire(join(resolve(process.env.PLAYWRIGHT_DIR || "/tmp/pw-webkit"), "package.json"));
  const pw = req("playwright");
  let demo;
  try {
    demo = await startDemo();
  } catch (e) {
    await stopDemo();
    throw e;
  }
  console.log(`demo up (${LABEL}, ${MODE}): file ${J(demo.file && { thread: demo.file.thread, deliverable: demo.file.deliverable })}`);
  const report = { label: LABEL, mode: MODE, started: new Date().toISOString(), browsers: {}, bench: [], diag: [], dom: [] };
  try {
    for (const engine of ENGINES) {
      const browser = await pw[engine].launch();
      report.browsers[engine] = browser.version();
      try {
        for (const view of VIEWS) {
          if (MODE === "diag") await diag(browser, view, demo, engine, report);
          else if (MODE === "dom") {
            await domSteps(browser, view, demo, engine, report);
            if (arg("reveal", "1") !== "0") await revealSteps(browser, view, demo, engine, report);
          } else if (MODE === "reveal") await revealSteps(browser, view, demo, engine, report);
          else if (MODE === "shots") await shotSteps(browser, view, demo, engine, report);
          else await bench(browser, view, demo, engine, report);
          writeFileSync(OUT, J(report, null, 1));
        }
      } finally {
        await browser.close();
      }
    }
  } finally {
    await stopDemo();
  }
  if (MODE === "bench") {
    report.table = table(report);
    console.log("\n" + report.table + "\n");
  }
  writeFileSync(OUT, J(report, null, 1));
  const bad = MODE === "shots" ? !!report.shotsFailed : MODE === "diag" ? report.diag.some((s) => s.error) : MODE === "dom" || MODE === "reveal" ? report.dom.some((s) => s.steps.error) || (STRICT_REVEAL && !!report.revealMissed) : report.bench.some((s) => s.error);
  return bad ? 1 : 0;
}

main().then(
  (code) => process.exit(code),
  (e) => {
    console.error(e);
    process.exit(2);
  },
);
