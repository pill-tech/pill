// Structured content never squeezes and never widens its pane: a markdown table scrolls inside its own `.pz-tw` box
// (a real table, compact type, a readable width for sentences, short values whole), a fenced block scrolls inside its
// `pre` (compact mono, line numbers given back on a phone, a 44px Copy there), a file's code and a change keep whole
// lines under a sticky gutter, and the reply `table` block wraps long cells. Measured in a real headless Chrome on the
// surfaces that draw words: a thread (its real reply, and words mounted in it), the wiki (a real page), an ask's
// context (a real ask) and the review drawer (a real page under review), at 1440, 834, 640 and 390, Dark and Light.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { forcedColors } from "./ring.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmdAs = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--as-thread-id", thread, "--data", hub]).toString());
const step = (what) => console.log(`step: ${what}`);

// The four table shapes the owner meets, and a long fenced block.
const KV =
  "| Field | What it means |\n|---|---|\n" +
  "| Owner | The person who answers for this service when it pages at night, and who signs off on every change to it |\n" +
  "| Region | Frankfurt, with a warm standby in Paris that takes over within two minutes of a failed health check |\n";
const WIDE =
  "| # | Finding | Severity | Where | Why it matters | Fix |\n|---|---|---|---|---|---|\n" +
  "| 1 | Retries never back off | P1 | gateway | Every failed call is retried at once, so one slow upstream turns into a storm of requests | Add jittered exponential backoff with a cap |\n" +
  "| 2 | Tokens logged in plain text | P1 | auth | Anyone who can read the request log can replay a session until it expires | Redact the header before the line is written |\n" +
  "| 3 | Cache keys ignore the locale | P2 | web | A page cached for one language is served to readers of another for an hour | Put the locale in the key |\n";
const CODES =
  "| Name | Kind | Port | File |\n|---|---|---|---|\n" +
  "| `pill-hub` | `bin` | `8790` | `crates/hub/src/board/inspector/leases_and_schedules.rs` |\n" +
  "| `pill-sync` | `lib` | `-` | `client/sync/src/transport/websocket_reconnect.ts` |\n";
const PHONE3 = "| Request | Logged before | Logged now |\n|---|---|---|\n| /health | 10.20.4.7 | 83.110.12.9 |\n| /orders/history | 10.20.4.7 | 83.110.12.9 |\n";
const FENCE = "```ts\nexport const route = { path: '/orders/:id/history', handler: listOrderHistory, middleware: [authenticate, rateLimit({ perMinute: 120 }), auditTrail('orders')] };\nconst x = 1;\n```\n";
// A short table (fits its content, never stretched), cells of 23 to 27 characters (never squeezed), long headers over
// short values (they wrap; the table does not scroll for them), and wide characters (counted twice as wide).
const SHORT = "| Env | Status |\n|---|---|\n| dev | up |\n| prod | up |\n";
const MID = "| Service | Note | Team |\n|---|---|---|\n| payments-gateway-v2 | Retries back off now ok | platform-team-east |\n";
const HEADS = "| Path | Logged before the change | Logged after the change |\n|---|---|---|\n| /health | 10.20.4.7 | 83.110.12.9 |\n";
const CJK = "| 名前 | 説明 |\n|---|---|\n| 支払い | 再試行の間隔を少しずつ延ばします |\n";
const QUOTE = "> The owner asked that the rollout waits until the billing fix has been on dev for a full day.\n";
const DOC = `## Tables\n\nA key and its meaning:\n\n${KV}\nAn audit:\n\n${WIDE}\nNames and files:\n\n${CODES}\nRequests:\n\n${PHONE3}\nThe route:\n\n${FENCE}\n- In a list:\n\n  ${PHONE3.split("\n").join("\n  ")}\n\nA short one:\n\n${SHORT}\nMid-length cells:\n\n${MID}\nLong headers:\n\n${HEADS}\nWide characters:\n\n${CJK}\n${QUOTE}`;
/** Tables in DOC. */
const TABLES = 9;

const VIZ = {
  title: "Releases",
  columns: [
    { key: "v", label: "Version" },
    { key: "n", label: "Fixes", kind: "number" },
    { key: "why", label: "Notes" },
    { key: "who", label: "Owner" },
  ],
  rows: [
    { v: "1.4.2", n: 12, why: "Retries back off now, and the gateway no longer storms a slow upstream after a deploy", who: "Ana" },
    { v: "1.4.1", n: 3, why: "Session tokens are redacted from the request log before any line is written", who: "Sam" },
  ],
};

/** In the page: \`contrast(el)\`, its text's contrast ratio over what is drawn behind it, its opacities applied. */
const CONTRAST = `
  const rgba = (c) => { const m = c.match(/[\\d.]+/g).map(Number); return c.startsWith('color(') ? [m[0] * 255, m[1] * 255, m[2] * 255, m[3] ?? 1] : [m[0], m[1], m[2], m[3] ?? 1]; };
  const over = (f, b) => [0, 1, 2].map((i) => f[i] * f[3] + b[i] * (1 - f[3])).concat(1);
  const lum = (c) => { const v = c.slice(0, 3).map((x) => { x /= 255; return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4; }); return 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]; };
  const contrast = (el) => {
    const layers = [];
    for (let e = el; e; e = e.parentElement) { const b = rgba(getComputedStyle(e).backgroundColor); if (b[3] > 0) { layers.push(b); if (b[3] >= 0.99) break; } }
    let bg = [255, 255, 255, 1];
    for (let i = layers.length - 1; i >= 0; i--) bg = over(layers[i], bg);
    let o = 1; for (let e = el; e; e = e.parentElement) o *= parseFloat(getComputedStyle(e).opacity);
    const c = rgba(getComputedStyle(el).color); const fg = over([c[0], c[1], c[2], c[3] * o], bg);
    const a = lum(fg), b = lum(bg);
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  };`;

/** Everything measured about the words under `sel`: their tables, fenced blocks, and how they sit in the pane. */
const MEASURE = (sel) => `(() => {
  const lh = (el) => parseFloat(getComputedStyle(el).lineHeight) || parseFloat(getComputedStyle(el).fontSize) * 1.4;
  const linesOf = (el) => { const r = document.createRange(); r.selectNodeContents(el); const h = r.getBoundingClientRect().height; return Math.max(1, Math.round(h / lh(el))); };
  const roots = [...document.querySelectorAll(${J(sel)})].filter((r) => r.getClientRects().length);
  ${CONTRAST}
  const out = { quotes: [], roots: roots.length, doc: document.documentElement.scrollWidth - document.documentElement.clientWidth, over: -1e9, tables: [], blocks: [], nested: document.querySelectorAll('.pz-tw .pz-tw').length };
  for (const r of roots) {
    const rw = r.getBoundingClientRect().width;
    out.over = Math.max(out.over, rw - r.parentElement.getBoundingClientRect().width, r.scrollWidth - r.clientWidth);
    for (const t of r.querySelectorAll('[data-markdown=table]')) {
      const w = t.parentElement, tds = [...t.querySelectorAll('td')], ths = [...t.querySelectorAll('th')];
      if (!tds.length || !ths.length) continue;
      out.tables.push({
        head: ths.map((h) => h.textContent).join('|'),
        wrapped: w.matches('.pz-tw[data-scroll-x]'),
        display: getComputedStyle(t).display,
        overflowX: getComputedStyle(w).overflowX,
        td: parseFloat(getComputedStyle(tds[0]).fontSize), th: parseFloat(getComputedStyle(ths[0]).fontSize),
        tdWeight: getComputedStyle(tds[0]).fontWeight,
        scrollW: w.scrollWidth, clientW: w.clientWidth, wrapW: Math.round(w.getBoundingClientRect().width), rootW: Math.round(rw),
        prose: tds.filter((d) => d.dataset.cell === 'prose').map((d) => { const words = d.textContent.trim().split(/\\s+/).length, lines = linesOf(d); return { w: Math.round(d.getBoundingClientRect().width), words, lines }; }),
        nowrapBroken: tds.filter((d) => d.dataset.cell === 'nowrap' && linesOf(d) > 1).map((d) => d.textContent),
        codes: [...t.querySelectorAll('code')].map((c) => ({ text: c.textContent, rects: c.getClientRects().length, w: c.getBoundingClientRect().width, cell: c.closest('td').getBoundingClientRect().width })),
        border: getComputedStyle(w).borderTopColor, headColor: getComputedStyle(ths[0]).color,
        cells: tds.map((d) => d.dataset.cell ?? ''),
        focus: { tabindex: w.getAttribute('tabindex'), role: w.getAttribute('role'), label: w.getAttribute('aria-label') },
        inLi: !!w.parentElement.closest('[data-markdown=li]'), marginTop: parseFloat(getComputedStyle(w).marginTop),
      });
    }
    for (const b of r.querySelectorAll('[data-markdown=code-block]')) {
      const pre = b.querySelector('pre'), ln = b.querySelector('[data-markdown=line-numbers]'), btn = b.querySelector('[data-markdown=code-header] button');
      out.blocks.push({ font: parseFloat(getComputedStyle(pre).fontSize), family: getComputedStyle(pre).fontFamily, scroll: pre.scrollWidth - pre.clientWidth, w: b.getBoundingClientRect().width, rootW: rw, ln: ln ? getComputedStyle(ln).display : null, btn: btn ? btn.getBoundingClientRect().height : null, btnInside: btn ? b.getBoundingClientRect().right - Math.max(...[...b.querySelectorAll('[data-markdown=code-header] button')].map((x) => x.getBoundingClientRect().right)) : null, wraps: b.querySelectorAll('[data-markdown=code-header] button.u-wrap').length, copies: b.querySelectorAll('[data-markdown=code-header] button.u-copy').length, renderers: b.querySelectorAll('button[data-code-action]').length });
    }
    for (const q of r.querySelectorAll('[data-markdown=blockquote]')) out.quotes.push(contrast(q));
  }
  return out;
})()`;

let app, project, T, ASK, askThread;
const WIDTHS = [
  [1440, 900],
  [834, 1112],
  [640, 900],
  [390, 844],
];

// The app outlives `before`, whose own `t.signal` node:test never aborts, not even as the hook times out: the launch takes
// this one, aborted by `after`, which runs even then (browser-launch-cleanup.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ width: 1440, height: 900, signal: stop.signal });
  await app.listen();
  project = app.world.projects[0];
  step("a project thread, given a real reply: words with a table and a fenced block");
  const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Gateway", harness: "claude-code" }).answer`);
  assert.equal(made.ok, true, J(made));
  T = made.output.row.id;
  // The copy holds a project's threads once the project is open (Home watches only its own): open the thread, then wait.
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(T)} } })`);
  await app.until(`!!__pill.the().row('thread', ${J(T)}) && !!document.querySelector('#th-title')`, 15_000);
  const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(T)}, text: "Check the gateway logs" }).answer`);
  assert.equal(sent.ok, true, J(sent));
  step("a wiki page holding every shape");
  const w = await app.run(`__pill.the().send("wiki.write", { project: ${J(project)}, slug: "tables", title: "Tables", summary: "Every table shape", body: ${J(DOC)}, expected_version: 0, change_summary: "New page" }).answer`);
  assert.equal(w.ok, true, J(w));
  step("an ask whose context holds tables");
  askThread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
  assert.ok(askThread, "the Weekend plans thread");
  ASK = "Approve the gateway fix";
  const context = `The audit found three things. Approving ships the first fix to dev only.\n\n${WIDE}\n${KV}`;
  const r = cmdAs(app.hub, "ask.raise", { thread: askThread, title: ASK, context, parts: [{ kind: "approve", action: "Ship the fix", does: "Deploys it to dev.", where: "dev", undo: "Roll back the deploy." }] }, askThread);
  assert.ok(r.ok !== false, J(r).slice(0, 400));
});
after(async () => {
  await app?.close();
  stop.abort();
});

/** Words mounted in a surface's own container (`cls`), at most `max` wide, the way that surface lays them out. */
const mount = (text, { cls = "th", max = 720, words = "", live = false } = {}) =>
  app.run(`(() => {
    const host = document.createElement('div');
    host.className = ${J(cls)} + ' sc-host';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground)';
    const col = document.createElement('div');
    col.style.cssText = 'max-width:${max}px;margin:0 auto;display:grid;grid-template-columns:minmax(0,1fr)';
    host.append(col);
    (document.querySelector('.pd') ?? document.body).append(host);
    window.__sc = __pillWords.mount(col, { text: ${J(text)}, live: ${live}, class: ${J(words)}, ${cls === "th" ? `thread: ${J(T)}, messageable: true` : ""} });
    (window.__scAll ??= []).push(window.__sc.stop);
    window.__scHost = host;
    return true;
  })()`);
const unmount = () => app.run(`(() => { window.__sc?.stop(); window.__scHost?.remove(); window.__sc = null; return true; })()`);

async function setSize(width, height) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
  await app.until(`innerWidth === ${width} && document.querySelector('.pd')?.classList.contains('phn') === ${width <= 600}`);
}
/** Dark or Light, as an address asks for it (the page loads again). */
let shownMode = null;
async function setMode(mode) {
  if (shownMode === mode) return;
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
  await app.until(`typeof __pill !== 'undefined' && typeof __pillWords !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  shownMode = mode;
}
/** The thread on screen (on a phone the home drawer hides a thread's column, and words mounted in one). */
const onThread = async () => {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(T)} } })`);
  await app.until(`!!document.querySelector('.th .ag .pz-tw')`, 15_000);
};
/** Nothing a test mounted is left for the next, whatever happened to it. */
const clear = () => app.run(`(() => { for (const s of window.__scAll ?? []) { try { s(); } catch {} } window.__scAll = []; for (const h of document.querySelectorAll('.sc-host')) h.remove(); return true; })()`);

/** The floors every surface holds, at a width. */
function holds(m, where, width, { shapes = true, full = false } = {}) {
  const at = `${where} @${width}`;
  assert.ok(m.roots >= 1, `${at}: words drawn`);
  assert.ok(m.doc <= 0, `${at}: the document scrolls sideways by ${m.doc}px`);
  assert.ok(m.over <= 1, `${at}: the words are ${m.over}px wider than their pane`);
  assert.equal(m.nested, 0, `${at}: a table wrapped twice`);
  assert.ok(m.tables.length >= 1, `${at}: a table`);
  for (const t of m.tables) {
    const tt = `${at} [${t.head}]`;
    assert.equal(t.wrapped, true, `${tt}: in its .pz-tw[data-scroll-x] box`);
    assert.equal(t.display, "table", `${tt}: a real table, not display:${t.display}`);
    assert.equal(t.overflowX, "auto", `${tt}: its box scrolls`);
    // The wiki's reading column sets its tables in the interface type, 13px (U6-W1, wiki.css `[data-markdown=td]`);
    // everywhere else a cell is 12px.
    const cell = at.startsWith("wiki") ? [12.5, 13.5] : [11.5, 12.5];
    assert.ok(t.td <= cell[1] && t.td >= cell[0], `${tt}: cell type ${t.td}px`);
    assert.ok(t.th <= 12.5, `${tt}: header type ${t.th}px`);
    // In the interface type in the wiki (`--u-t-ui`, 500); a cell elsewhere at 400.
    assert.equal(t.tdWeight, at.startsWith("wiki") ? "500" : "400", `${tt}: cells at ${at.startsWith("wiki") ? 500 : 400}`);
    assert.ok(t.wrapW <= t.rootW + 1, `${tt}: its box (${t.wrapW}) inside the words (${t.rootW})`);
    assert.deepEqual(t.nowrapBroken, [], `${tt}: short values broke across lines`);
    assert.ok(t.cells.every((c) => c === "prose" || c === "nowrap"), `${tt}: a cell left unmarked: ${J(t.cells)}`);
    // Wider than its box, it takes the focus to be scrolled from the keyboard, named; one that fits stays out of the tab order.
    const scrolls = t.scrollW > t.clientW + 1;
    if (scrolls) assert.deepEqual(t.focus, { tabindex: "0", role: "region", label: "Scrollable table" }, `${tt}: a scrolling table is focusable`);
    else assert.deepEqual(t.focus, { tabindex: null, role: null, label: null }, `${tt}: a table that fits is not a tab stop`);
    if (t.inLi) assert.ok(t.marginTop >= 10, `${tt}: a table in a list keeps its gap (${t.marginTop}px)`);
    const floor = width <= 600 ? 140 : 160;
    for (const p of t.prose) {
      assert.ok(p.w >= floor, `${tt}: a sentence's cell squeezed to ${p.w}px`);
      // Squeezed reads as a word or two a line, line after line.
      // (A single long token, a path, wraps inside its readable cell instead: that is not squeezing.)
      if (p.lines > 2 && p.words >= 4) assert.ok(p.words / p.lines >= 2, `${tt}: ${p.words} words on ${p.lines} lines (${(p.words / p.lines).toFixed(1)} a line)`);
    }
    for (const c of t.codes) {
      if (c.text.length <= 28) assert.equal(c.rects, 1, `${tt}: short code \`${c.text}\` broke into ${c.rects} pieces`);
      assert.ok(c.w <= c.cell + 1, `${tt}: code \`${c.text}\` (${Math.round(c.w)}) wider than its cell (${Math.round(c.cell)})`);
    }
  }
  if (!shapes) return;
  const kv = m.tables.find((t) => t.head.startsWith("Field"));
  assert.ok(kv, `${at}: the key/value table`);
  assert.ok(kv.scrollW <= kv.clientW + 1, `${at}: the key/value table scrolls (${kv.scrollW} > ${kv.clientW})`);
  const wide = m.tables.find((t) => t.head.startsWith("#|Finding"));
  assert.ok(wide, `${at}: the wide table`);
  // Where its sentences cannot all keep a readable width, it scrolls in its box rather than squeeze them.
  if (width <= 640) assert.ok(wide.scrollW > wide.clientW, `${at}: the wide table scrolls in its box (${wide.scrollW} / ${wide.clientW})`);
  // A key and a long sentence: the sentence wraps at a readable width, and the table never scrolls.
  assert.ok(kv.prose.length === 2 && kv.prose.every((p) => p.lines >= 2 && p.w >= (width <= 600 ? 140 : 160)), `${at}: the key/value sentences wrap: ${J(kv.prose)}`);
  if (!full) return;
  const short = m.tables.find((t) => t.head === "Env|Status");
  assert.ok(short, `${at}: the short table`);
  assert.ok(short.wrapW <= 0.6 * short.rootW, `${at}: a short table fits its content (${short.wrapW} of ${short.rootW})`);
  assert.ok(short.scrollW <= short.clientW + 1, `${at}: a short table never scrolls`);
  const mid = m.tables.find((t) => t.head.startsWith("Service|Note"));
  assert.deepEqual(mid.cells, ["nowrap", "prose", "nowrap"], `${at}: a 23-character cell reads as a sentence`);
  const heads = m.tables.find((t) => t.head.startsWith("Path|Logged before"));
  assert.ok(heads.scrollW <= heads.clientW + 1, `${at}: long headers over short values wrap rather than scroll (${heads.scrollW} / ${heads.clientW})`);
  const cjk = m.tables.find((t) => t.head.startsWith("名前"));
  assert.deepEqual(cjk.cells, ["nowrap", "prose"], `${at}: wide characters count twice`);
  assert.ok(m.quotes.length >= 1, `${at}: a quote`);
  for (const q of m.quotes) assert.ok(q.toFixed(2) >= 4.5, `${at}: a quote's text at ${q.toFixed(2)}:1`);
  for (const b of m.blocks) assert.ok(b.btnInside >= 0, `${at}: Copy runs ${-b.btnInside}px past its block's edge`);
}

function blocksHold(m, where, width) {
  const at = `${where} @${width}`;
  assert.ok(m.blocks.length >= 1, `${at}: a fenced block`);
  for (const b of m.blocks) {
    // Every surface's fenced block: the kit's Wrap and Copy in its header, never the renderer's own.
    assert.deepEqual([b.wraps, b.copies, b.renderers], [1, 1, 0], `${at}: Wrap and Copy, the kit's`);
    // The wiki's reading column sets its code a step up with its words (U6-W1, 13px); elsewhere 11 to 12px.
    const code = where.startsWith("wiki") ? [12.5, 13.5] : [11, 12];
    assert.ok(b.font <= code[1] && b.font >= code[0], `${at}: fenced code at ${b.font}px`);
    assert.match(b.family, /JetBrains Mono/, `${at}: in the brand mono`);
    assert.ok(b.w <= b.rootW + 1, `${at}: the block (${b.w}) wider than its words (${b.rootW})`);
    if (width <= 600) {
      assert.equal(b.ln, "none", `${at}: line numbers hidden on a phone`);
      assert.ok(b.btn >= 44, `${at}: Wrap and Copy are ${b.btn}px tall on a phone`);
    } else assert.notEqual(b.ln, "none", `${at}: line numbers shown`);
  }
  assert.ok(
    m.blocks.some((b) => b.scroll > 0),
    `${at}: the long line scrolls inside its pre`,
  );
}

/** ArrowRight, down and up, sent to the focused element as the keyboard sends it. */
async function pressArrowRight() {
  // Headless, the page may not count as focused, and then a key reaches no element: say it is, as a window in front is.
  await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
  const key = { key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39, nativeVirtualKeyCode: 39 };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...key });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...key });
}

const report = [];

for (const mode of ["ink", "paper"]) {
  for (const [width, height] of WIDTHS) {
    test(`structured content at ${width} in ${mode === "ink" ? "Dark" : "Light"}`, async () => {
      await setMode(mode);
      await setSize(width, height);
      await clear();

      step(`${mode} ${width}: the thread's real reply`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(T)} } })`);
      await app.until(`document.querySelectorAll('.th .ag .pz-tw [data-markdown=td]').length >= 6 && !!document.querySelector('.th .ag [data-markdown=code-block]')`, 30_000);
      const real = await app.run(MEASURE(".th .ag .pz-w"));
      holds(real, "thread reply", width, { shapes: false });
      assert.ok(real.blocks.every((b) => b.font <= 12), `thread reply @${width}: fenced code compact`);

      step(`${mode} ${width}: every shape in a thread's words`);
      await mount(DOC, { cls: "th" });
      await app.until(`!!document.querySelector('.sc-host .pz-tw') && document.querySelectorAll('.sc-host [data-markdown=table]').length === ${TABLES}`, 15_000);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
      const th = await app.run(MEASURE(".sc-host .pz-w"));
      holds(th, "thread words", width, { full: true });
      blocksHold(th, "thread words", width);
      // On a panel (an ask card) a quote holds 4.5:1 as well.
      await app.run(`(window.__scHost.style.background = 'var(--panel)', true)`);
      for (const q of (await app.run(MEASURE(".sc-host .pz-w"))).quotes) assert.ok(q >= 4.5, `thread words on a panel @${width}: a quote at ${q.toFixed(2)}:1`);
      const inList = th.tables.filter((t) => t.head.startsWith("Request"));
      assert.equal(inList.length, 2, "the table in a list is wrapped too");
      if (width === 390) for (const t of inList) assert.ok(t.wrapW <= t.rootW + 1, "a table in a list stays in the pane on a phone");
      await unmount();

      step(`${mode} ${width}: a 600px pane at desktop widths`);
      if (width >= 834) {
        await mount(DOC, { cls: "th", max: 600 });
        await app.until(`document.querySelectorAll('.sc-host [data-markdown=table]').length === ${TABLES}`, 15_000);
        await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
        holds(await app.run(MEASURE(".sc-host .pz-w")), "600px pane", width, { full: true });
        await unmount();
      }

      step(`${mode} ${width}: the wiki`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "wiki", slug: "tables" } })`);
      await app.until(`document.querySelectorAll('.wk .wk-md [data-markdown=table]').length === ${TABLES}`, 30_000);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
      const wk = await app.run(MEASURE(".wk .wk-md"));
      holds(wk, "wiki", width, { full: true });
      blocksHold(wk, "wiki", width);

      step(`${mode} ${width}: an ask's context`);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(askThread)} } })`);
      const card = `[...document.querySelectorAll('article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(ASK)})`;
      await app.until(`!!${card}?.querySelector('.pz-tw [data-markdown=table]')`, 30_000);
      await app.run(`(() => { const b = ${card}.querySelector('.alead-t'); if (b && b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
      await app.until(`!${card}.querySelector('.alead.clip')`, 5_000).catch(() => null);
      const ask = await app.run(MEASURE(`article.ask .alead .pz-w`));
      holds(ask, "ask context", width);

      step(`${mode} ${width}: the review drawer`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(T)} } })`);
      await app.until(`!!document.querySelector('.th .ag .pz-tw')`, 15_000);
      await app.run(`__pill.canvas.review({ kind: "page", name: "Tables", page: "pag_01JD0000000000000000000000", version: 1, content: ${J(DOC)} }, ${J(T)})`);
      await app.until(`document.querySelectorAll('.rvx [data-markdown=table]').length === ${TABLES}`, 15_000);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
      const rv = await app.run(MEASURE(".rvx .pz-w"));
      holds(rv, "review drawer", width, { full: true });
      blocksHold(rv, "review drawer", width);
      await app.run(`document.querySelector('.rvx .rvh button[aria-label=Close]').click()`);
      await app.until(`!document.querySelector('.rvx')`, 5_000);

      const wide = (m) => m.tables.find((t) => t.head.startsWith("#|Finding"));
      report.push({ mode, width, thread: { td: th.tables[0].td, th: th.tables[0].th, wide: `${wide(th).scrollW}/${wide(th).clientW}`, pre: th.blocks[0].font }, wiki: `${wide(wk).scrollW}/${wide(wk).clientW}`, ask: `${wide(ask).scrollW}/${wide(ask).clientW}`, review: `${wide(rv).scrollW}/${wide(rv).clientW}`, prose: Math.min(...th.tables.flatMap((t) => t.prose.map((p) => p.w))) });
      // Both themes draw from the brand's tokens: the box's border and the header's colour change with the mode.
      report.at(-1).colors = { border: th.tables[0].border, head: th.tables[0].headColor };
      const byHead = (h) => th.tables.find((t) => t.head.startsWith(h));
      report.at(-1).fit = { short: `${byHead("Env").wrapW}/${byHead("Env").rootW}`, kv: `${byHead("Field").wrapW}/${byHead("Field").rootW}`, heads: `${byHead("Path").scrollW}/${byHead("Path").clientW}`, quote: Math.min(...th.quotes).toFixed(2) };
    });
  }
}

test("Dark and Light draw tables from their own tokens", () => {
  const at = (mode, width) => report.find((r) => r.mode === mode && r.width === width)?.colors;
  const ink = at("ink", 1440), paper = at("paper", 1440);
  assert.ok(ink && paper, "both measured");
  assert.notEqual(ink.head, paper.head, "the header's colour follows the mode");
  console.log("measured:", J(report));
});

test("a table streams into one box, never wrapped twice", async () => {
  await setMode("ink");
  await setSize(834, 1112);
  await clear();
  await onThread();
  const head = "| Step | State | Notes |\n|---|---|---|\n";
  const row = (i) => `| ${i} | done | The ${i}th step finished and its output was checked against the expected file |\n`;
  await mount(`Working:\n\n${head}${row(1)}`, { cls: "th", live: true });
  await app.until(`!!document.querySelector('.sc-host .pz-tw')`, 15_000);
  for (let i = 2; i <= 6; i++) {
    let text = `Working:\n\n${head}`;
    for (let k = 1; k <= i; k++) text += row(k);
    // Half a row first, as a stream sends it.
    await app.run(`(window.__sc.set({ text: ${J(text.slice(0, -30))} }), true)`);
    await app.run(`new Promise((r) => requestAnimationFrame(r))`);
    assert.equal(await app.run(`document.querySelectorAll('.sc-host .pz-tw').length`), 1, `one box while row ${i} streams`);
    await app.run(`(window.__sc.set({ text: ${J(text)} }), true)`);
    await app.until(`document.querySelectorAll('.sc-host [data-markdown=tbody] [data-markdown=tr], .sc-host tbody tr').length >= ${i}`, 5_000);
    assert.equal(await app.run(`document.querySelectorAll('.sc-host .pz-tw').length`), 1, `one box after row ${i}`);
    assert.equal(await app.run(`document.querySelectorAll('.sc-host .pz-tw .pz-tw, .sc-host .pz-tw > .pz-tw').length`), 0);
  }
  await app.run(`(window.__sc.set({ live: false }), true)`);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const m = await app.run(MEASURE(".sc-host .pz-w"));
  holds(m, "streamed", 834, { shapes: false });
  assert.equal(m.tables[0].prose.length, 6, "each streamed sentence marked");
  await unmount();
});

test("code scrolls under its gutter; writing, and a change asked for approval, wrap to be read whole", async () => {
  await setMode("paper");
  await setSize(390, 844);
  await clear();
  await onThread();
  const long = "export const route = { path: '/orders/:id/history', handler: listOrderHistory, middleware: [authenticate, rateLimit({ perMinute: 120 })] };\n";
  const prose = "The plan: ship the retry fix to dev first, watch the error rate for a full day, then roll it out to every region one at a time, stopping at the first sign of trouble.\n";
  const before = "Deploys wait for one passing check on dev before they go anywhere else.\n";
  const after = "Deploys wait for two passing checks on dev, a full day apart, and the owner's yes before they go anywhere else.\n";
  const FILES = [
    ["route.ts", long + "const x = 1;\n", "scroll"],
    ["data.csv", "region,requests,errors,latency_p95_ms,owner,notes\neu-central-1,1204331,12,184,platform-team-east,retries now back off\n", "scroll"],
    ["plan.md", prose, "wrap"],
    ["run.log", prose, "wrap"],
    ["NOTES", prose, "wrap"],
  ];
  await app.run(`(() => {
    const host = document.createElement('div');
    host.className = 'th sc-host';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground);display:grid;gap:12px;grid-template-columns:minmax(0,1fr);align-content:start';
    (document.querySelector('.pd') ?? document.body).append(host);
    window.__scHost = host;
    const stops = [];
    for (const [name, text] of ${J(FILES)}) { const el = document.createElement('div'); el.dataset.name = name; host.append(el); stops.push(__pillCode.code(el, name, text)); }
    const d = document.createElement('div'); d.dataset.name = 'change.txt'; d.className = 'rs'; host.append(d);
    stops.push(__pillCode.diff(d, 'change.txt', ${J(before)}, ${J(after)}));
    (window.__scAll ??= []).push(...stops);
    return true;
  })()`);
  const pres = `[...document.querySelectorAll('.sc-host > div > .pz-d')].map((h) => h.querySelector('diffs-container')?.shadowRoot?.querySelector('pre[data-overflow]'))`;
  await app.until(`${pres}.filter(Boolean).length === ${FILES.length + 1}`, 20_000);
  const got = await app.run(`(() => [...document.querySelectorAll('.sc-host > div > .pz-d')].map((h) => {
    const root = h.querySelector('diffs-container').shadowRoot, pre = root.querySelector('pre[data-overflow]');
    const code = [...root.querySelectorAll('[data-code]')];
    return {
      name: h.parentElement.dataset.name,
      overflow: pre.getAttribute('data-overflow'),
      scrollX: h.hasAttribute('data-scroll-x'),
      hidden: Math.max(0, ...code.map((c) => c.scrollWidth - c.clientWidth)),
      marks: [...root.querySelectorAll('[data-diff-span]')].map((m) => { const r = m.getBoundingClientRect(), c = h.getBoundingClientRect(); return r.right <= c.right + 1 && r.left >= c.left - 1; }),
      size: getComputedStyle(pre).fontSize,
      wider: Math.round(h.getBoundingClientRect().width - h.parentElement.getBoundingClientRect().width),
      width: Math.round(h.getBoundingClientRect().width),
    };
  }))()`);
  const want = Object.fromEntries([...FILES.map(([n, , o]) => [n, o]), ["change.txt", "wrap"]]);
  for (const g of got) {
    assert.equal(g.overflow, want[g.name], `${g.name}: lines ${want[g.name]}`);
    assert.equal(g.scrollX, g.overflow === "scroll" && g.name !== "change.txt", `${g.name}: data-scroll-x only where it scrolls`);
    if (g.overflow === "wrap") assert.ok(g.hidden <= 1, `${g.name}: ${g.hidden}px of a wrapped line hidden sideways`);
    assert.equal(g.size, "12px", `${g.name}: compact code on a phone`);
    assert.ok(g.wider <= 1 && g.width > 300, `${g.name}: drawn at the pane's width (${g.width}, ${g.wider} over)`);
  }
  const change = got.find((g) => g.name === "change.txt");
  assert.ok(change.marks.length >= 1 && change.marks.every(Boolean), `the changed words are all in view: ${J(change.marks)}`);
  assert.ok(got.find((g) => g.name === "route.ts").hidden > 0, "a long line of code scrolls");
  assert.ok((await app.run(`document.documentElement.scrollWidth - document.documentElement.clientWidth`)) <= 0, "the document never scrolls sideways");
  await clear();
});

test("words read in full keep their measure, a figure's value stays whole, tool output wraps", async () => {
  for (const [width, height] of [
    [1440, 900],
    [390, 844],
  ]) {
    await setMode(width === 390 ? "ink" : "paper");
    await setSize(width, height);
    await clear();
    await onThread();
    // Words in the class of a page or a draft read in full: its 62ch measure is not undone.
    await mount(`${QUOTE}\n${KV}`, { cls: "sc-read", words: "rp-p", max: 1400 });
    await app.until(`!!document.querySelector('.sc-host .rp-p .pz-tw')`, 15_000);
    const rp = await app.run(`(() => { const r = document.querySelector('.sc-host .rp-p'); return { w: r.getBoundingClientRect().width, max: getComputedStyle(r).maxWidth, ch: parseFloat(getComputedStyle(r).fontSize) }; })()`);
    if (width === 1440) assert.ok(rp.max !== "none" && parseFloat(rp.max) < 800 && rp.w <= parseFloat(rp.max) + 1, `the measure holds: ${J(rp)}`);
    await clear();
    // What was measured, in a narrow pane: the note may break; the value never does.
    await app.run(`(() => {
      const host = document.createElement('div');
      host.className = 'sc-host';
      host.style.cssText = 'position:fixed;left:0;top:0;width:300px;z-index:50;padding:16px;background:var(--panel)';
      host.innerHTML = '<table class="fg num"><tbody><tr><th scope="row">Cost this month</th><td class="fv2">$12,345,678.90</td><td class="fn q">https://billing.example.com/reports/2026/12/cost-breakdown-by-region</td></tr></tbody></table>'
        + '<div class="th"><pre class="ald-o">' + 'x'.repeat(40) + ' {"region":"eu-central-1","requests":1204331,"errors":12,"latency_p95_ms":184,"owner":"platform-team-east"}</pre></div>';
      (document.querySelector('.pd') ?? document.body).append(host);
      return true;
    })()`);
    const fg = await app.run(`(() => {
      const v = document.querySelector('.sc-host .fv2'), n = document.querySelector('.sc-host .fn'), o = document.querySelector('.sc-host .ald-o');
      const lines = (el) => { const r = document.createRange(); r.selectNodeContents(el); return Math.round(r.getBoundingClientRect().height / parseFloat(getComputedStyle(el).lineHeight)); };
      return { value: lines(v), ws: getComputedStyle(v).whiteSpace, note: lines(n), table: document.querySelector('.sc-host .fg').getBoundingClientRect().width, out: { ws: getComputedStyle(o).whiteSpace, hidden: o.scrollWidth - o.clientWidth, font: parseFloat(getComputedStyle(o).fontSize) } };
    })()`);
    assert.equal(fg.value, 1, `a figure's value on one line: ${J(fg)}`);
    assert.ok(fg.note > 1, `a long note wraps: ${J(fg)}`);
    assert.ok(fg.table <= 300, `the figures stay in their pane: ${J(fg)}`);
    assert.equal(fg.out.ws, "pre-wrap", "tool output wraps");
    assert.ok(fg.out.hidden <= 1 && fg.out.font === 12, `tool output read whole, compact: ${J(fg.out)}`);
    await clear();
  }
});

test("a reply's table block: compact, scrolling in its own box, long cells wrapped at a readable width", async () => {
  for (const mode of ["ink", "paper"]) {
    await setMode(mode);
    for (const [width, height] of WIDTHS) {
      await setSize(width, height);
      await clear();
      await onThread();
      await app.run(`(() => {
        const host = document.createElement('div');
        host.className = 'th sc-host';
        host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground)';
        const col = document.createElement('div');
        col.style.cssText = 'max-width:720px;margin:0 auto;display:grid;grid-template-columns:minmax(0,1fr)';
        host.append(col);
        (document.querySelector('.pd') ?? document.body).append(host);
        window.__scHost = host;
        window.__scStop = __pillTable.mount(col, ${J(VIZ)});
        (window.__scAll ??= []).push(window.__scStop);
        return true;
      })()`);
      await app.until(`!!document.querySelector('.sc-host .vtbl td')`, 10_000);
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
      const m = await app.run(`(() => {
        const s = document.querySelector('.sc-host .vts'), td = s.querySelector('td'), th = s.querySelector('th');
        const lh = (el) => parseFloat(getComputedStyle(el).lineHeight);
        const lines = (el) => { const r = document.createRange(); r.selectNodeContents(el); return Math.max(1, Math.round(r.getBoundingClientRect().height / lh(el))); };
        const prose = [...s.querySelectorAll('td[data-cell=prose]')].map((d) => ({ w: d.getBoundingClientRect().width, words: d.textContent.split(/\\s+/).length, lines: lines(d) }));
        const short = [...s.querySelectorAll('td:not([data-cell=prose])')].filter((d) => lines(d) > 1).map((d) => d.textContent);
        return { scrollX: s.hasAttribute('data-scroll-x'), td: parseFloat(getComputedStyle(td).fontSize), weight: getComputedStyle(td).fontWeight, th: parseFloat(getComputedStyle(th).fontSize), prose, short, scroll: s.scrollWidth - s.clientWidth, doc: document.documentElement.scrollWidth - document.documentElement.clientWidth, btns: [...s.querySelectorAll('th button')].map((b) => { const r = b.getBoundingClientRect(); return { label: b.textContent.trim(), w: r.width, h: r.height, minW: getComputedStyle(b).minWidth, minH: getComputedStyle(b).minHeight }; }), coarse: matchMedia('(pointer: coarse)').matches, focus: [s.getAttribute('tabindex'), s.getAttribute('role'), s.getAttribute('aria-label')] };
      })()`);
      const at = `viz table ${mode} @${width}`;
      assert.equal(m.scrollX, true, `${at}: data-scroll-x`);
      assert.ok(m.td <= 12.5 && m.td >= 11.5, `${at}: cells at ${m.td}px`);
      assert.equal(m.weight, "400", `${at}: cells at 400`);
      assert.ok(m.th <= 12.5, `${at}: header at ${m.th}px`);
      assert.equal(m.prose.length, 2, `${at}: the notes are marked as sentences`);
      for (const p of m.prose) {
        assert.ok(p.w >= (width <= 600 ? 140 : 160), `${at}: a note squeezed to ${p.w}px`);
        assert.ok(p.lines <= 2 || p.words / p.lines >= 2, `${at}: ${p.words} words on ${p.lines} lines`);
      }
      assert.deepEqual(m.short, [], `${at}: short cells stay on one line`);
      assert.ok(m.doc <= 0, `${at}: the document never scrolls sideways`);
      assert.deepEqual(m.focus, m.scroll > 1 ? ["0", "region", "Scrollable table"] : [null, null, null], `${at}: a tab stop only while it scrolls (${m.scroll}px)`);
      for (const b of m.btns) {
        if (width <= 600 || m.coarse) assert.ok(b.w >= 44 && b.h >= 44, `${at}: the "${b.label}" header's sort button is ${b.w}x${b.h}px to a finger`);
        else assert.ok(b.minW !== "44px" && b.minH !== "44px" && b.h < 44, `${at}: a mouse's "${b.label}" header keeps its own size: ${J(b)}`);
      }
      await app.run(`(() => { window.__scStop(); window.__scHost.remove(); return true; })()`);
    }
  }
});

/** A finger at any width: touch on, and nothing that hovers (as assistant.test.mjs's `coarse`). */
async function coarse(on) {
  await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
}

test("a table block's short headers are whole 44px targets to a finger, numbers kept to the right; a mouse's are untouched", async () => {
  const SHORT_VIZ = {
    title: "Counts",
    columns: [
      { key: "name", label: "name" },
      { key: "value", label: "value", kind: "number" },
      { key: "count", label: "Count", kind: "number" },
      { key: "x", label: "x" },
    ],
    rows: [
      { name: "a", value: 1, count: 2, x: "y" },
      { name: "b", value: 3, count: 4, x: "z" },
    ],
  };
  // Each sort button's box, and where its label's text sits inside it.
  const measure = `(() => {
    const t = document.querySelector('.sc-host .vts');
    return { coarse: matchMedia('(pointer: coarse)').matches, btns: [...t.querySelectorAll('th button')].map((b) => {
      const r = b.getBoundingClientRect(), g = document.createRange();
      g.selectNodeContents(b.firstChild);
      const l = g.getBoundingClientRect();
      return { label: b.textContent.trim(), n: b.parentElement.classList.contains('n'), w: r.width, h: r.height, right: r.right - l.right, left: l.left - r.left };
    }) };
  })()`;
  const mountShort = async () => {
    await clear();
    await onThread();
    await app.run(`(() => {
      const host = document.createElement('div');
      host.className = 'th sc-host';
      host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground)';
      const col = document.createElement('div');
      col.style.cssText = 'max-width:720px;margin:0 auto;display:grid;grid-template-columns:minmax(0,1fr)';
      host.append(col);
      (document.querySelector('.pd') ?? document.body).append(host);
      window.__scHost = host;
      window.__scStop = __pillTable.mount(col, ${J(SHORT_VIZ)});
      (window.__scAll ??= []).push(window.__scStop);
      return true;
    })()`);
    await app.until(`document.querySelectorAll('.sc-host .vtbl th button').length === 4`, 10_000);
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    return app.run(measure);
  };
  const whole = (m, at) => {
    assert.equal(m.btns.length, 4, `${at}: every header drawn`);
    for (const b of m.btns) {
      assert.ok(b.w >= 44 && b.h >= 44, `${at}: the "${b.label}" header's sort button is ${b.w}x${b.h}px`);
      // A number's label ends at its box's right edge, short only of the empty sort mark's 4px gap.
      if (b.n) assert.ok(b.right <= 5, `${at}: the number header "${b.label}" sits at its box's right edge (${b.right}px from it, ${b.left}px in from the left)`);
      else assert.ok(Math.abs(b.left) <= 1, `${at}: the header "${b.label}" sits at its box's left edge (${b.left}px off)`);
    }
  };
  try {
    for (const mode of ["ink", "paper"]) {
      await setMode(mode);
      step(`${mode} 390 phone: short headers`);
      await setSize(390, 844);
      whole(await mountShort(), `short headers ${mode} @390`);
      step(`${mode} 1440 coarse pointer: short headers`);
      await setSize(1440, 900);
      await coarse(true);
      const c = await mountShort();
      assert.equal(c.coarse, true, "the page is a finger's");
      whole(c, `short headers ${mode} @1440 coarse`);
      await coarse(false);
      step(`${mode} 1440 mouse: short headers keep their own size`);
      const f = await mountShort();
      assert.equal(f.coarse, false, "the page is a mouse's");
      assert.ok(f.btns.some((b) => b.w < 44), `a mouse's short headers are not widened: ${J(f.btns)}`);
      for (const b of f.btns) assert.ok(b.h < 44, `short headers ${mode} @1440 mouse: "${b.label}" stays ${b.h}px tall`);
    }
  } finally {
    await coarse(false);
    await clear();
  }
});

test("a reply's wide table block is a named tab stop while it scrolls, and leaves the tab order once it fits", async () => {
  const WIDE_VIZ = {
    title: "Regions",
    columns: [
      { key: "region", label: "Region" },
      { key: "req", label: "Requests", kind: "number" },
      { key: "err", label: "Errors", kind: "number" },
      { key: "p50", label: "p50 ms", kind: "number" },
      { key: "p95", label: "p95 ms", kind: "number" },
      { key: "owner", label: "Owner" },
      { key: "why", label: "What changed" },
      { key: "next", label: "Next step" },
    ],
    rows: [
      { region: "eu-central-1", req: 1204331, err: 12, p50: 41, p95: 184, owner: "platform-east", why: "Retries back off now, so a slow upstream no longer turns into a storm", next: "Watch the error rate for a full day before the next region" },
      { region: "us-east-2", req: 984120, err: 31, p50: 38, p95: 201, owner: "platform-west", why: "Tokens are redacted from the request log before any line is written", next: "Roll the redaction out to the batch workers next" },
    ],
  };
  await setMode("ink");
  await setSize(390, 844);
  await clear();
  await onThread();
  await app.run(`(() => {
    const host = document.createElement('div');
    host.className = 'th sc-host';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground)';
    const col = document.createElement('div');
    col.style.cssText = 'display:grid;grid-template-columns:minmax(0,1fr)';
    host.append(col);
    (document.querySelector('.pd') ?? document.body).append(host);
    window.__scHost = host;
    (window.__scAll ??= []).push(__pillTable.mount(col, ${J(WIDE_VIZ)}));
    return true;
  })()`);
  await app.until(`!!document.querySelector('.sc-host .vtbl td')`, 10_000);
  const state = `(() => { const s = document.querySelector('.sc-host .vts'); return { scroll: s.scrollWidth - s.clientWidth, focus: [s.getAttribute('tabindex'), s.getAttribute('role'), s.getAttribute('aria-label')], doc: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`;
  for (const [width, height] of [
    [390, 844],
    [640, 900],
  ]) {
    await setSize(width, height);
    // The watcher sets it as the box's size settles.
    const m = await app.until(`(() => { const m = ${state}; return m.scroll > 1 && m.focus[0] === '0' && m; })()`, 5_000);
    assert.deepEqual(m.focus, ["0", "region", "Scrollable table"], `@${width}: a wide table block is a named tab stop (${m.scroll}px to scroll)`);
    assert.ok(m.doc <= 0, `@${width}: the document never scrolls sideways`);
    // Focused, the keyboard scrolls it: ArrowRight, pressed as a person presses it (CDP, not a script's scrollLeft).
    await app.run(`(() => { const s = document.querySelector('.sc-host .vts'); s.focus(); s.scrollLeft = 0; return document.activeElement === s; })()`);
    assert.equal(await app.run(`document.activeElement === document.querySelector('.sc-host .vts')`), true, `@${width}: it takes the focus`);
    // A press is sent again (focused again first) if the first lands before the focus has: still the keyboard, never a script.
    let moved = 0;
    for (let i = 0; i < 4 && !moved; i++) {
      await app.run(`(document.querySelector('.sc-host .vts').focus({ preventScroll: true }), true)`);
      await pressArrowRight();
      moved = await app.until(`document.querySelector('.sc-host .vts').scrollLeft > 0 && document.querySelector('.sc-host .vts').scrollLeft`, 1_500).catch(() => 0);
    }
    assert.ok(moved > 0, `@${width}: ArrowRight scrolls the focused table block (${moved}px)`);
    assert.equal(await app.run(`document.documentElement.scrollLeft + document.body.scrollLeft`), 0, `@${width}: the page itself never scrolls sideways`);
  }
  // Widened until it fits, the same box leaves the tab order (the watcher, not a new paint).
  await setSize(1440, 900);
  const fits = await app.until(`(() => { const m = ${state}; return m.scroll <= 1 && m.focus[0] === null && m; })()`, 5_000);
  assert.deepEqual(fits.focus, [null, null, null], `@1440: a table block that fits is not a tab stop (${fits.scroll}px)`);
  await clear();
});

test("a mounted file's code is drawn afresh when its name turns it from code to writing and back", async () => {
  await setMode("paper");
  await setSize(390, 844);
  await clear();
  await onThread();
  const long = "export const route = { path: '/orders/:id/history', handler: listOrderHistory, middleware: [authenticate, rateLimit({ perMinute: 120 })] };\n";
  await app.run(`(() => {
    const host = document.createElement('div');
    host.className = 'th sc-host';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground);display:grid;grid-template-columns:minmax(0,1fr);align-content:start';
    (document.querySelector('.pd') ?? document.body).append(host);
    window.__scHost = host;
    const el = document.createElement('div');
    host.append(el);
    window.__scCode = __pillCode.live(el, 'route.ts', ${J(long)});
    (window.__scAll ??= []).push(window.__scCode.stop);
    return true;
  })()`);
  const state = `(() => {
    const h = document.querySelector('.sc-host .pz-d'), cs = h ? [...h.querySelectorAll('diffs-container')] : [];
    const pre = cs[0]?.shadowRoot?.querySelector('pre[data-overflow]');
    const code = [...(cs[0]?.shadowRoot?.querySelectorAll('[data-code]') ?? [])];
    const focus = code.filter((c) => c.closest('pre')).map((c) => [c.getAttribute('tabindex'), c.getAttribute('role'), c.getAttribute('aria-label')]);
    return pre ? { overflow: pre.getAttribute('data-overflow'), scrollX: h.hasAttribute('data-scroll-x'), views: cs.length, hidden: Math.max(0, ...code.map((c) => c.scrollWidth - c.clientWidth)), focus, host: [h.getAttribute('tabindex'), h.getAttribute('role'), h.getAttribute('aria-label')] } : null;
  })()`;
  const when = (overflow) => app.until(`(() => { const s = ${state}; return s && s.overflow === ${J(overflow)} && s; })()`, 15_000);
  for (const [name, overflow] of [
    ["route.ts", "scroll"],
    ["plan.md", "wrap"],
    ["route.ts", "scroll"],
  ]) {
    await app.run(`(window.__scCode.set(${J(name)}), true)`);
    const s = await when(overflow);
    assert.equal(s.views, 1, `${name}: one view in the box, the old one cleaned up (${s.views})`);
    assert.equal(s.scrollX, overflow === "scroll", `${name}: data-scroll-x only while it scrolls`);
    if (overflow === "wrap") assert.ok(s.hidden <= 1, `${name}: ${s.hidden}px of a wrapped line hidden sideways`);
    else assert.ok(s.hidden > 0, `${name}: the long line of code scrolls`);
    // Keyboard reach follows the name: code's scroller is the named tab stop; writing's box is.
    assert.ok(s.focus.length >= 1, `${name}: its code is drawn`);
    if (overflow === "scroll") {
      assert.deepEqual(s.focus, s.focus.map(() => ["0", "group", name]), `${name}: the scroller is a named tab stop: ${J(s.focus)}`);
      assert.deepEqual(s.host, [null, null, null], `${name}: the box is not a second stop, nor a second name`);
    } else {
      assert.deepEqual(s.focus, s.focus.map(() => [null, null, null]), `${name}: a wrapped view's code is no stop: ${J(s.focus)}`);
      assert.deepEqual(s.host, ["0", "group", name], `${name}: the box is the named stop`);
    }
  }
  assert.ok((await app.run(`document.documentElement.scrollWidth - document.documentElement.clientWidth`)) <= 0, "the document never scrolls sideways");
  await clear();
});

test("a keyboard on a file's box goes with the stop when its code's scroller takes it, never falling to the page", async () => {
  await setMode("ink");
  await setSize(390, 844);
  await clear();
  await onThread();
  const long = "export const route = { path: '/orders/:id/history', handler: listOrderHistory, middleware: [authenticate, rateLimit({ perMinute: 120 })] };\n";
  await app.run(`(() => {
    const host = document.createElement('div');
    host.className = 'th sc-host';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground);display:grid;grid-template-columns:minmax(0,1fr);align-content:start';
    (document.querySelector('.pd') ?? document.body).append(host);
    window.__scHost = host;
    const el = document.createElement('div');
    host.append(el);
    window.__scCode = __pillCode.live(el, 'plan.md', ${J(long)});
    (window.__scAll ??= []).push(window.__scCode.stop);
    return true;
  })()`);
  // Writing wraps: the box is the stop, and the keyboard is on it.
  const BOX = `document.querySelector('.sc-host .pz-c')`;
  await app.until(`${BOX}?.getAttribute('tabindex') === '0' && !!${BOX}.querySelector('diffs-container')?.shadowRoot?.querySelector('pre[data-overflow=wrap]')`, 15_000);
  await app.run(`(${BOX}.focus(), true)`);
  assert.equal(await app.run(`document.activeElement === ${BOX}`), true, "the box holds the keyboard");
  // Its name turns it to code: the scroller is made the stop, the box gives its stop up, and the keyboard moves along.
  await app.run(`(window.__scCode.set('route.ts'), true)`);
  const SC = `${BOX}.querySelector('diffs-container')?.shadowRoot?.querySelector('pre[data-overflow=scroll] > [data-code][tabindex="0"]')`;
  await app.until(`!!${SC} && !${BOX}.hasAttribute('tabindex')`, 15_000);
  const at = await app.run(`(() => { const sc = ${SC}, a = document.activeElement; return { onScroller: sc.getRootNode().activeElement === sc, page: a === document.body || a === null, active: a?.tagName ?? null }; })()`);
  assert.equal(at.page, false, `the keyboard fell to the page: ${J(at)}`);
  assert.equal(at.onScroller, true, `the keyboard is on the code's scroller: ${J(at)}`);
  await clear();
});

test("a code file's sideways scroller is reached with Tab, draws no focus ring, and scrolls with ArrowRight", async () => {
  const long = "export const route = { path: '/orders/:id/history', handler: listOrderHistory, middleware: [authenticate, rateLimit({ perMinute: 120 }), auditTrail('orders')] };\n";
  for (const mode of ["ink", "paper"]) {
    await setMode(mode);
    await setSize(390, 844);
    await clear();
    await onThread();
    await app.run(`(() => {
      const host = document.createElement('div');
      host.className = 'th sc-host';
      host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground);display:grid;gap:12px;grid-template-columns:minmax(0,1fr);align-content:start';
      (document.querySelector('.pd') ?? document.body).append(host);
      window.__scHost = host;
      const before = document.createElement('button'); before.type = 'button'; before.className = 'sc-before'; before.textContent = 'Before'; host.append(before);
      const el = document.createElement('div'); host.append(el);
      (window.__scAll ??= []).push(__pillCode.code(el, 'route.ts', ${J(long + "const x = 1;\n")}));
      return true;
    })()`);
    const SC = `document.querySelector('.sc-host .pz-c diffs-container')?.shadowRoot?.querySelector('pre [data-code][tabindex="0"]')`;
    await app.until(`!!${SC} && ${SC}.scrollWidth - ${SC}.clientWidth > 0`, 20_000);
    // Tab from the button before it, as a person presses it: the next stop is the scroller inside diffs' shadow root.
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const tab = { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9 };
    let reached = false;
    for (let i = 0; i < 4 && !reached; i++) {
      await app.run(`(document.querySelector('.sc-host .sc-before').focus(), true)`);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...tab });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...tab });
      reached = await app.until(`(() => { const sc = ${SC}; return !!sc && sc.getRootNode().activeElement === sc; })()`, 1_500).catch(() => false);
    }
    assert.equal(reached, true, `${mode}: Tab reaches the code's scroller`);
    const ring = await app.run(`(() => {
      const sc = ${SC};
      return { visible: sc.matches(':focus-visible'), name: sc.getAttribute('aria-label'), role: sc.getAttribute('role') };
    })()`);
    assert.equal(ring.visible, true, `${mode}: the keyboard's focus is visible`);
    assert.equal(ring.name, "route.ts", `${mode}: the stop is named by its file`);
    assert.equal(ring.role, "group", `${mode}: and has a role to carry the name`);
    // No ring round it (no-focus-outline.css, and the sheet md/Code.tsx adopts into diffs' shadow root, which the page's
    // CSS never reaches): not on the scroller, not on its `pre` or that `pre`'s ::after, in Windows' forced colors too.
    const noRing = `(() => { const sc = ${SC}, pre = sc.parentElement, out = {}; for (const [k, s] of [['scroller', getComputedStyle(sc)], ['pre', getComputedStyle(pre)], ['pre::after', getComputedStyle(pre, '::after')]]) out[k] = [s.outlineStyle, s.outlineWidth]; return out; })()`;
    for (const forced of [false, true]) {
      await forcedColors(app, forced);
      try {
        assert.equal(await app.run(`(() => { const sc = ${SC}; return sc.getRootNode().activeElement === sc && sc.matches(':focus-visible'); })()`), true, `${mode}: the scroller keeps the keyboard's focus`);
        const rings = await app.run(noRing);
        for (const [k, [style, width]] of Object.entries(rings)) assert.ok(style === "none" || width === "0px", `${mode}${forced ? ", forced colors" : ""}: no ring on the ${k}: ${J(rings)}`);
      } finally {
        await forcedColors(app, false);
      }
    }
    // Focused, ArrowRight scrolls the long line (CDP, not a script's scrollLeft).
    let moved = 0;
    for (let i = 0; i < 4 && !moved; i++) {
      await app.run(`(${SC}.focus({ preventScroll: true }), true)`);
      await pressArrowRight();
      moved = await app.until(`${SC}.scrollLeft > 0 && ${SC}.scrollLeft`, 1_500).catch(() => 0);
    }
    assert.ok(moved > 0, `${mode}: ArrowRight scrolls the focused code (${moved}px)`);
    assert.ok((await app.run(`document.documentElement.scrollWidth - document.documentElement.clientWidth`)) <= 0, `${mode}: the document never scrolls sideways`);
  }
  await clear();
});

test("CJK headers wrap, a bare link wraps in a reply table's sentence, and a table growing in a full box becomes a tab stop", async () => {
  await setMode("ink");
  await setSize(390, 844);
  await clear();
  await onThread();

  step("a long CJK header over short values wraps between its characters");
  const CJK_HEAD = "| 再試行の間隔と上限の設定についての説明 | 値 |\n|---|---|\n| 初回 | 1秒 |\n| 上限 | 30秒 |\n";
  await mount(CJK_HEAD, { cls: "th", max: 200 });
  await app.until(`!!document.querySelector('.sc-host .pz-tw th')`, 15_000);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const cjk = await app.run(`(() => {
    const w = document.querySelector('.sc-host .pz-tw'), th = w.querySelector('th');
    const r = document.createRange(); r.selectNodeContents(th);
    return { scroll: w.scrollWidth - w.clientWidth, lines: Math.round(r.getBoundingClientRect().height / parseFloat(getComputedStyle(th).lineHeight)), wb: getComputedStyle(th).wordBreak };
  })()`);
  assert.equal(cjk.wb, "normal", `headers break as the language does: ${J(cjk)}`);
  assert.ok(cjk.lines >= 2, `the CJK header wraps: ${J(cjk)}`);
  assert.ok(cjk.scroll <= 1, `the table does not scroll for its header: ${J(cjk)}`);
  await unmount();

  step("a reply table's sentence cell holding a bare link breaks inside it rather than widen the table");
  const LINK = {
    title: "Links",
    columns: [
      { key: "name", label: "Name" },
      { key: "url", label: "Where" },
    ],
    rows: [{ name: "Report", url: "https://billing.example.com/reports/2026/12/cost-breakdown-by-region-and-service-for-the-platform-team-east" }],
  };
  await app.run(`(() => {
    const host = document.createElement('div');
    host.className = 'th sc-host';
    host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground)';
    const col = document.createElement('div');
    col.style.cssText = 'display:grid;grid-template-columns:minmax(0,1fr)';
    host.append(col);
    (document.querySelector('.pd') ?? document.body).append(host);
    window.__scHost = host;
    (window.__scAll ??= []).push(__pillTable.mount(col, ${J(LINK)}));
    return true;
  })()`);
  await app.until(`!!document.querySelector('.sc-host .vtbl td[data-cell=prose]')`, 10_000);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const link = await app.run(`(() => { const s = document.querySelector('.sc-host .vts'), td = s.querySelector('td[data-cell=prose]'); return { scroll: s.scrollWidth - s.clientWidth, wrap: getComputedStyle(td).overflowWrap, w: td.getBoundingClientRect().width }; })()`);
  assert.equal(link.wrap, "anywhere", `a sentence cell breaks a bare link: ${J(link)}`);
  assert.ok(link.scroll <= 1, `the link does not widen the table: ${J(link)}`);
  assert.ok(link.w >= 140, `the cell keeps its readable width: ${J(link)}`);
  await clear();

  step("a table that grows inside a box already at the pane's width takes the focus without a new paint");
  // At a desktop width its sentences may run to 480px, so in a 360px pane the box is surely at the pane's width.
  await setSize(834, 1112);
  await mount(KV, { cls: "th", max: 360 });
  await app.until(`!!document.querySelector('.sc-host .pz-tw > [data-markdown=table]')`, 15_000);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const box = `document.querySelector('.sc-host .pz-tw')`;
  const fits = await app.run(`(() => { const w = ${box}; return { scroll: w.scrollWidth - w.clientWidth, tab: w.getAttribute('tabindex'), full: Math.abs(w.getBoundingClientRect().width - w.parentElement.getBoundingClientRect().width) <= 1 }; })()`);
  assert.ok(fits.scroll <= 1 && fits.tab === null && fits.full, `the key/value table fills its box and fits: ${J(fits)}`);
  // The box's own size is held: its height pinned (the table's sentences take fewer lines once it widens) and no
  // scrollbar to take room from it. Only the table changes size, so only watching the table can see it.
  await app.run(`(() => { const w = ${box}; w.style.height = w.offsetHeight + 'px'; w.style.scrollbarWidth = 'none'; return true; })()`);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
  const size = `(() => { const w = ${box}; return [w.clientWidth, w.clientHeight]; })()`;
  const held = await app.run(size);
  await app.run(`(${box}.querySelector('[data-markdown=table]').style.minWidth = '900px', true)`);
  const grew = await app.until(`(() => { const w = ${box}; return w.scrollWidth - w.clientWidth > 1 && w.getAttribute('tabindex') === '0' && [w.getAttribute('tabindex'), w.getAttribute('role'), w.getAttribute('aria-label')]; })()`, 5_000);
  assert.deepEqual(grew, ["0", "region", "Scrollable table"], "the grown table's box is a named tab stop");
  assert.deepEqual(await app.run(size), held, "the box itself never changed size: only the table's watcher saw it grow");
  await app.run(`(${box}.querySelector('[data-markdown=table]').style.minWidth = '', true)`);
  const back = await app.until(`(() => { const w = ${box}; return w.scrollWidth - w.clientWidth <= 1 && w.getAttribute('tabindex') === null && 'fits'; })()`, 5_000);
  assert.equal(back, "fits", "shrunk back, it leaves the tab order");
  assert.deepEqual(await app.run(size), held, "shrunk back, the box still never changed size");
  await unmount();
  await clear();
});

test("a turn's changes: a long line of code scrolls under its gutter in a pane-wide card, and a comment waiting in the draft is drawn in the page's own colours, never orange", async () => {
  const thread = app.world.threads[0];
  // A comment on the changed line (line 4 of the new gateway.yaml), holding a long link that must break inside it.
  const NOTE = "Check this range against the edge: https://wiki.example.com/runbooks/gateway/trusted-proxy-ranges-for-the-edge-load-balancers-and-the-ingress";
  for (const mode of ["ink", "paper"]) {
    await setMode(mode);
    await setSize(390, 844);
    await clear();
    await app.run(`__pill.drafts.note(${J(thread)}, ${J(NOTE)}, { path: "gateway/gateway.yaml", line: 4 })`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await app.until(`document.querySelectorAll('.th .chg .pzfl > .pz-d').length === 3`, 20_000);
    const row = `document.querySelector('.th .chg .pzfl > .pz-d:first-child')`;
    await app.run(`(() => { const b = ${row}.querySelector('.cfx'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
    // The real comment: the library slots it into the patch's host (light DOM), never into its shadow tree.
    const note = `${row}.querySelector('diffs-container [data-annotation-slot] .pzn.mine')`;
    await app.until(`!!${note} && !!${row}.querySelector('diffs-container')?.shadowRoot?.querySelector('pre[data-overflow] [data-line]')`, 15_000);
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    const SCROLLER = `[...${row}.querySelector('diffs-container').shadowRoot.querySelectorAll('[data-code]')].sort((a, b) => (b.scrollWidth - b.clientWidth) - (a.scrollWidth - a.clientWidth))[0]`;
    const VIEW = `(() => { const n = ${note}, h = ${row}.querySelector('diffs-container').parentElement, a = n.getBoundingClientRect(), b = h.getBoundingClientRect(); return a.width > 0 && a.left >= b.left - 1 && a.right <= b.right + 1; })()`;
    const got = await app.run(`(() => {
      const r = ${row}, d = r.querySelector('diffs-container'), host = d.parentElement, n = ${note}, chg = r.closest('.chg'), sc = ${SCROLLER};
      const cs = getComputedStyle(n), span = n.querySelector('span');
      const ref = document.createElement('span'); ref.style.cssText = 'color:var(--text-2);font:var(--t-ui)'; host.append(ref);
      const want = { color: getComputedStyle(ref).color, family: getComputedStyle(ref).fontFamily, size: getComputedStyle(ref).fontSize }; ref.remove();
      const lines = (el) => { const g = document.createRange(); g.selectNodeContents(el); return Math.round(g.getBoundingClientRect().height / parseFloat(getComputedStyle(el).lineHeight)); };
      const rr = r.getBoundingClientRect(), cr = chg.getBoundingClientRect();
      return {
        title: r.querySelector('[data-title]')?.textContent,
        overflow: d.shadowRoot.querySelector('pre[data-overflow]').getAttribute('data-overflow'),
        scrollX: host.hasAttribute('data-scroll-x'),
        hidden: sc.scrollWidth - sc.clientWidth,
        inShadow: !!d.shadowRoot.querySelector('.pzn'),
        border: { color: cs.borderInlineStartColor, width: cs.borderInlineStartWidth, style: cs.borderInlineStartStyle },
        display: cs.display, font: { family: cs.fontFamily, size: cs.fontSize },
        want,
        wraps: { lines: lines(span), over: n.scrollWidth - n.clientWidth },
        card: { left: Math.round(rr.left - cr.left), right: Math.round(cr.right - rr.right), cardRight: Math.round(cr.right), vw: innerWidth },
        inView: ${VIEW},
        doc: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        focus: [sc.getAttribute('tabindex'), sc.getAttribute('role'), sc.getAttribute('aria-label')],
      };
    })()`);
    const at = `changes ${mode}`;
    assert.deepEqual(got.focus, ["0", "group", "gateway/gateway.yaml"], `${at}: the patch's scroller is a named tab stop`);
    assert.equal(got.title, "gateway/gateway.yaml", `${at}: the yaml file opened`);
    assert.equal(got.overflow, "scroll", `${at}: a code file's lines stay whole and scroll, as in Files`);
    assert.equal(got.scrollX, true, `${at}: data-scroll-x on the patch's host while it scrolls`);
    assert.ok(got.hidden > 0, `${at}: the long line scrolls sideways inside its code (${got.hidden}px hidden)`);
    assert.ok(got.card.left >= -1 && got.card.right >= -1 && got.card.cardRight <= got.card.vw, `${at}: the file runs edge to edge on a card that keeps the pane's width: ${J(got.card)}`);
    assert.ok(got.doc <= 0, `${at}: the document never scrolls sideways (${got.doc}px)`);
    assert.equal(got.inShadow, false, `${at}: the comment is slotted into the page, not drawn in the shadow tree`);
    assert.equal(got.display, "flex", `${at}: the page's own rules reach the comment: ${J(got)}`);
    assert.equal(got.border.width, "2px", `${at}: a waiting comment's mark is drawn: ${J(got.border)}`);
    assert.equal(got.border.style, "solid", `${at}: a waiting comment's mark is drawn: ${J(got.border)}`);
    assert.equal(got.border.color, got.want.color, `${at}: the mark is the brand's secondary text colour: ${J(got)}`);
    assert.notEqual(got.border.color, "rgb(255, 64, 25)", `${at}: no orange outside the logo`);
    assert.deepEqual(got.font, { family: got.want.family, size: got.want.size }, `${at}: the comment reads in the interface type, not the code's`);
    assert.ok(got.wraps.lines >= 2 && got.wraps.over <= 1, `${at}: the long link breaks inside the comment: ${J(got.wraps)}`);
    assert.equal(got.inView, true, `${at}: the comment is in view`);
    // Scrolled to the end of the long line, the comment stays where it is read.
    const scrolled = await app.run(`(() => { const sc = ${SCROLLER}; sc.scrollLeft = sc.scrollWidth; return sc.scrollLeft; })()`);
    assert.ok(scrolled > 0, `${at}: the code scrolled (${scrolled}px)`);
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    assert.equal(await app.run(VIEW), true, `${at}: the comment stays in view while the line is scrolled`);
    // Its Remove takes it off the draft.
    await app.run(`(${note}.querySelector('button').click(), true)`);
    await app.until(`!${note}`, 5_000);
    // Redrawn without the comment, the scroller keeps its stop.
    const FOCUS = `(() => { const sc = ${SCROLLER}; return [sc.getAttribute('tabindex'), sc.getAttribute('role'), sc.getAttribute('aria-label')]; })()`;
    assert.deepEqual(await app.run(FOCUS), ["0", "group", "gateway/gateway.yaml"], `${at}: the stop holds after the patch redraws`);
    // Add comments draws the patch afresh (a new view): its scroller is a stop again; the toggle says its state by
    // aria-pressed alone.
    const toggle = `document.querySelector('.th .chg .chc')`;
    await app.run(`(${toggle}.click(), true)`);
    await app.until(`${toggle}.getAttribute('aria-pressed') === 'true' && !!${row}.querySelector('diffs-container')?.shadowRoot?.querySelector('pre [data-code][tabindex="0"]')`, 15_000);
    assert.deepEqual(await app.run(FOCUS), ["0", "group", "gateway/gateway.yaml"], `${at}: commenting's fresh view is a named stop too`);
    assert.deepEqual(await app.run(`[...${toggle}.classList]`), ["lk", "chc"], `${at}: no unused on class`);
    const ml = await app.run(`parseFloat(getComputedStyle(${toggle}).marginLeft)`);
    assert.ok(ml > 0, `${at}: the toggle is pushed to the row's end (margin-left ${ml}px), not reset by the channel fieldset's .chc`);
    await app.run(`(${toggle}.click(), true)`);
    await app.until(`${toggle}.getAttribute('aria-pressed') === 'false'`, 5_000);
  }
});
