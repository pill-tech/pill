// The recursive work cards (thread/v11.html's `.hb` card and its nested `ul.hb-n`; src/thread/SubagentCard.tsx):
// a harness's own subagent read to any depth from its call (`subagentOf`, a loop or a runaway depth cut), and, in a
// real headless Chrome against a real hub, a Pill helper's tree (Discussion, Workhorse, Reviewer, Tester and on) and
// a harness subagent's tree drawn as cards: where each stands (Running with its orbit, Queued, how long ago, Failed
// with its outline fault mark, Stuck with its own), live and newest children first, depth 3 behind Show nested and
// depth 4 flat under "Started by", a long list behind Show N more, a loop never drawn twice, each thread a tap away, on
// a Home thread, a project's Discussion and an Outcome task. In Dark and Light, at 1440, 834 (a mouse, then a finger)
// and 390: no console errors, nothing wider than the screen, 44px targets on a phone or for a finger, no mid-dots, no
// solid status dots, no orange, and every nested list and action starting on its card's icon edge (owner note 64).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_FRAMES, load } from "./ts.mjs";

const { subagentOf, readSubagentRun, read, SUBAGENT_DEPTH } = await load("thread/blocks", SYNC_FRAMES);

// ------------------------------------------------------------------ the parse

const chain = (n, at = 0) => (at >= n ? undefined : { id: `s${at}`, task: `Level ${at}`, steps: at, state: at % 2 ? "done" : "running", ...(at + 1 < n ? { children: [chain(n, at + 1)] } : {}) });
const depthOf = (run) => (run.children?.length ? 1 + Math.max(...run.children.map(depthOf)) : 0);

test("a subagent from before children were said reads exactly as it did", () => {
  assert.deepEqual(subagentOf({ label: "Agent: Fix the docs" }), { task: "Fix the docs", model: null, steps: 0, failed: 0, last: null });
  assert.deepEqual(subagentOf({ label: "Agent: Scan", subagent: { task: "Scan the repo", model: "sonnet", steps: 3, failed: 1, last: "Read a.ts" } }), { task: "Scan the repo", model: "sonnet", steps: 3, failed: 1, last: "Read a.ts" });
  assert.equal(subagentOf({ label: "ls" }), null);
  assert.equal(subagentOf({ label: "Agents of change.md" }), null);
  // An empty list of children, or one of nothing readable, adds nothing.
  assert.deepEqual(subagentOf({ label: "Agent", subagent: { task: "T", children: [] } }), { task: "T", model: null, steps: 0, failed: 0, last: null });
  assert.deepEqual(subagentOf({ label: "Agent", subagent: { task: "T", children: [null, 3, "x", [1]] } }), { task: "T", model: null, steps: 0, failed: 0, last: null });
});

test("a subagent's own subagents are read to any depth: 1, 2, 3 and 4 levels", () => {
  for (const levels of [1, 2, 3, 4]) {
    const run = subagentOf({ label: "Agent: Level 0", subagent: chain(levels) });
    assert.equal(depthOf(run), levels - 1, `${levels} levels`);
    let at = run;
    for (let i = 0; i < levels; i++) {
      assert.equal(at.id, `s${i}`);
      assert.equal(at.task, `Level ${i}`);
      assert.equal(at.steps, i);
      assert.equal(at.state, i % 2 ? "done" : "running");
      at = at.children?.[0];
    }
    assert.equal(at, undefined);
  }
  const wide = subagentOf({ label: "Agent", subagent: { task: "Root", children: [{ task: "A", model: "opus", last: "Reading", failed: 2, steps: 5 }, { task: "B", state: "failed" }] } });
  assert.deepEqual(wide.children, [
    { task: "A", model: "opus", steps: 5, failed: 2, last: "Reading" },
    { task: "B", model: null, steps: 0, failed: 0, last: null, state: "failed" },
  ]);
});

test("a loop or a runaway depth stops: an ancestor's id is never read again, and nothing past the cap", () => {
  const looped = subagentOf({ label: "Agent", subagent: { id: "a", task: "A", children: [{ id: "b", task: "B", children: [{ id: "a", task: "A again" }, { id: "c", task: "C", children: [{ id: "b", task: "B again" }] }] }] } });
  assert.deepEqual(
    looped.children.map((b) => [b.task, b.children.map((c) => [c.task, c.children?.length ?? 0])]),
    [["B", [["C", 0]]]],
  );
  // Siblings may share an id with each other (it is not a loop), never with an ancestor.
  const twins = readSubagentRun({ id: "p", children: [{ id: "x", task: "1" }, { id: "x", task: "2" }] });
  assert.deepEqual(twins.children.map((c) => c.task), ["1", "2"]);
  const deep = subagentOf({ label: "Agent", subagent: chain(40) });
  assert.equal(SUBAGENT_DEPTH, 12);
  assert.equal(depthOf(deep), SUBAGENT_DEPTH, "13 levels read, the 14th on cut");
});

test("a turn's subagent block carries its tree", () => {
  const turn = read([
    { seq: 1, at: 1, block: 1, turn: { mark: "started", harness: "claude-code", model: "opus" } },
    { seq: 2, at: 2, block: 2, open: true, entry: { kind: "action", label: "Agent: Root", state: "running", subagent: chain(3) } },
  ]);
  const b = turn[0].blocks[0];
  assert.equal(b.kind, "agent");
  assert.equal(depthOf(b.run), 2);
  assert.equal(b.run.children[0].children[0].task, "Level 2");
});

// ------------------------------------------------------------------ the page

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const rowId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const shoot = async (app, name) => process.env.PILL_SHOTS && (await app.shot(`${process.env.PILL_SHOTS}/${name}.png`));

/**
 * Stand-ins in the page for what a stand-in node cannot make: a thread's state (running since, queued, its last turn
 * failed) and its latest line laid over its row (`__over`), a member a list holds that loops back up (`__extra`), and
 * the pieces of a turn whose subagent says its own subagents (`__inject`), which the node does not write yet.
 */
const STAND_INS = `(() => {
  const p = __pill.the();
  const over = (window.__over = {}), extra = (window.__extra = {}), inject = (window.__inject = {});
  const wrap = (kind, k, r) => (kind === 'thread' && r && over[k] ? { ...r, ...over[k] } : r);
  const row = p.row.bind(p); p.row = (kind, k) => wrap(kind, k, row(kind, k));
  const watchRow = p.watchRow.bind(p); p.watchRow = (kind, k, fn) => watchRow(kind, k, (r) => fn(wrap(kind, k, r)));
  const more = (s, keys) => { const id = s?.where?.['parent.thread']; return id && extra[id] && keys ? [...keys, ...extra[id]] : keys; };
  const list = p.list.bind(p); p.list = (s) => more(s, list(s));
  const watchList = p.watchList.bind(p); p.watchList = (s, fn) => watchList(s, (keys) => fn(more(s, keys)));
  const add = (w) => (w && inject[w.thread] ? { ...w, pieces: [...w.pieces, ...inject[w.thread]] } : w);
  const thread = p.thread.bind(p); p.thread = (t) => add(thread(t));
  const watchThread = p.watchThread.bind(p); p.watchThread = (t, fn, l) => watchThread(t, (w) => fn(add(w)), l);
  return true;
})()`;

/** The harness subagent's tree: a root with two subagents, one of them three deep, the deepest looping back up. */
const HARNESS_RUN = {
  id: "r0",
  task: "Audit the sync layer",
  model: "claude-sonnet-5-5",
  steps: 7,
  failed: 1,
  last: "Read sync/src/lists.ts",
  state: "running",
  children: [
    {
      id: "a1",
      task: "Map the list specs",
      state: "done",
      steps: 4,
      last: "Every list orders by rank, then by when it was made",
      children: [
        { id: "a2", task: "Check the ordering", state: "running", steps: 2, last: "Comparing two orders", children: [{ id: "a3", task: "Verify the cycle guard", state: "failed", steps: 1, failed: 1, last: "The guard stopped a loop", children: [{ id: "a1", task: "Map the list specs again" }] }] },
      ],
    },
    { id: "b1", task: "Scan the tests", state: "queued" },
  ],
};

/** Every check the owner's rules hold the cards to, in the page. */
const FLOORS = `(() => {
  const out = { overflow: [], small: [], dots: [], mid: [], orange: [], edge: [] };
  const vw = document.documentElement.clientWidth;
  if (document.documentElement.scrollWidth > vw + 1) out.overflow.push('document ' + document.documentElement.scrollWidth + '>' + vw);
  // A phone (the app's own .phn) or a finger: every target 44px.
  const phone = !!document.querySelector('.phn') || matchMedia('(pointer: coarse)').matches;
  const rgb = (c) => (c.match(/rgba?\\(([^)]+)\\)/)?.[1] ?? '').split(',').map((x) => parseFloat(x));
  const orange = (c) => {
    const [r, g, b, a = 1] = rgb(c);
    if (r === undefined || isNaN(r) || a < 0.2) return false;
    const mx = Math.max(r, g, b) / 255, mn = Math.min(r, g, b) / 255, l = (mx + mn) / 2, d = mx - mn;
    if (d < 0.15) return false;
    const s = d / (1 - Math.abs(2 * l - 1));
    let h = mx === r / 255 ? ((g - b) / 255 / d) % 6 : mx === g / 255 ? (b - r) / 255 / d + 2 : (r - g) / 255 / d + 4;
    h = (h * 60 + 360) % 360;
    return h >= 18 && h <= 45 && s > 0.45 && l > 0.25 && l < 0.85;
  };
  for (const card of document.querySelectorAll('.th .crw, .hb.sab, .hb-n.tkn')) {
    const cr = card.getBoundingClientRect();
    if (card.scrollWidth > card.clientWidth + 1) out.overflow.push(card.className + ' scrolls ' + card.scrollWidth + '>' + card.clientWidth);
    if (/[\\u00b7\\u2022]/.test(card.textContent)) out.mid.push(card.textContent.slice(0, 80));
    for (const el of [card, ...card.querySelectorAll('*')]) {
      const r = el.getBoundingClientRect();
      if (r.width === 0 && r.height === 0) continue;
      // A pal is its own drawing (pillpal tests hold it): the card's own parts are what is checked here.
      if (el.closest('.hb-pal, .crw-p')) continue;
      if (r.right > cr.right + 1 || r.right > vw + 1) out.overflow.push((el.className?.baseVal ?? el.className) + ' ' + Math.round(r.right) + '>' + Math.round(Math.min(cr.right, vw)));
      const s = getComputedStyle(el);
      for (const c of [s.color, s.backgroundColor, s.borderTopColor, s.fill === 'none' ? '' : s.fill, s.stroke]) if (c && orange(c)) out.orange.push(el.tagName + '.' + (el.className?.baseVal ?? el.className) + ' ' + c);
      // A solid status dot: small, round, filled. The orbit's own dot (the running mark) is the one moving part allowed.
      if (r.width <= 12 && r.height <= 12 && parseFloat(s.borderTopLeftRadius) >= r.width / 2 - 0.5 && rgb(s.backgroundColor)[3] !== 0 && s.backgroundColor !== 'rgba(0, 0, 0, 0)' && !el.closest('.run')) out.dots.push(el.tagName + '.' + el.className);
    }
    if (phone) for (const b of card.querySelectorAll('button')) {
      const r = b.getBoundingClientRect();
      if (r.height && r.height < 43.5) out.small.push((b.className || b.tagName) + ' ' + b.textContent.trim().slice(0, 30) + ' ' + r.height + ' (min-height ' + getComputedStyle(b).minHeight + ')');
    }
  }
  // Owner note 64: what stands under a card's icon starts on the icon's left edge, its actions and its nested list too.
  // A crew's row keeps what its helper started under its words instead (CrewCard.tsx), so three rows read down one edge.
  for (const row of document.querySelectorAll('.th .crw-r')) {
    const x = row.querySelector('.crw-b').getBoundingClientRect().left;
    for (const el of row.querySelectorAll(':scope > .hb-n > li:first-child > .hb-r')) {
      const l = el.getBoundingClientRect().left;
      if (Math.abs(l - x) > 1) out.edge.push(el.className + ' at ' + Math.round(l) + ', words at ' + Math.round(x));
    }
  }
  for (const card of document.querySelectorAll('.hb.sab')) {
    const mark = card.querySelector(':scope > .pg, :scope > .hbi');
    if (!mark) continue;
    const x = mark.getBoundingClientRect().left;
    for (const el of card.querySelectorAll(':scope > .hb-n, :scope > .hb-n > li:first-child > .hb-r')) {
      const l = el.getBoundingClientRect().left;
      if (Math.abs(l - x) > 1) out.edge.push(el.className + ' at ' + Math.round(l) + ', icon at ' + Math.round(x));
    }
  }
  return out;
})()`;

const card = (sel) => `document.querySelector(${J(sel)})`;
const rowNames = (sel) => `[...document.querySelectorAll(${J(sel)})].map((b) => b.querySelector('.hb-w b')?.textContent)`;

/**
 * A point on `target` (an expression) where the page's own hit test lands: on the target itself (`self`, a card's face,
 * `.mc-hit`, nothing of the card's drawn over it there) or on it or inside it (a row, a fold). Points are tried over a
 * grid, 2px in from its edges, inside the screen; none found says what is on top at its middle instead.
 */
const POINT = (target, self) => `(() => {
  const t = ${target};
  if (!t) return { why: 'no target' };
  const r = t.getBoundingClientRect();
  const own = (el) => el === t || (${self ? "false" : "t.contains(el)"});
  for (let j = 0; j < 7; j++) for (let i = 0; i < 9; i++) {
    const x = Math.round(r.left + 2 + ((r.width - 4) * (i + 0.5)) / 9), y = Math.round(r.top + 2 + ((r.height - 4) * (j + 0.5)) / 7);
    if (x < 1 || y < 1 || x > innerWidth - 2 || y > innerHeight - 2) continue;
    const at = document.elementFromPoint(x, y);
    if (at && own(at)) return { x, y };
  }
  const mx = Math.round(r.left + r.width / 2), my = Math.round(r.top + r.height / 2);
  const at = document.elementFromPoint(Math.min(Math.max(mx, 1), innerWidth - 2), Math.min(Math.max(my, 1), innerHeight - 2));
  return { why: 'covered', top: Math.round(r.top), bottom: Math.round(r.bottom), mx, my, vh: innerHeight, at: at ? at.tagName + '.' + (at.className?.baseVal ?? at.className) : null };
})()`;

/**
 * A press as a person makes one: the target scrolled toward the screen's middle by the mouse's wheel (the thread keeps
 * its place against a script's scroll, never a person's), held still for two frames, then pressed and let go where the
 * page's hit test finds it (CDP's mouse: what is on top is what gets it).
 */
async function press(app, target, { self = false, move = false, touch = false } = {}) {
  let at = null;
  for (let tries = 0; tries < 8; tries++) {
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    const a = await app.run(POINT(target, self));
    await new Promise((r) => setTimeout(r, 80));
    const b = await app.run(POINT(target, self));
    if (a.x !== undefined && b.x === a.x && b.y === a.y) {
      at = b;
      break;
    }
    const w = b.x === undefined ? b : null;
    if (w && w.why === "no target") throw new Error(`nothing to press: ${target}`);
    if (w) {
      // Off the screen's middle band, or under something drawn over it (a sticky head): wheel it to the middle.
      const x = Math.min(Math.max(w.mx, 40), (await app.run("innerWidth")) - 40);
      const y = Math.round(w.vh / 2);
      await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY: Math.round((w.top + w.bottom) / 2 - y) || 40 });
      await new Promise((r) => setTimeout(r, 250));
    }
  }
  assert.ok(at, `a point on ${target}: ${J(await app.run(POINT(target, self)))}`);
  if (touch) {
    // A finger (touch emulated): a tap, which the page gets as one click where its hit test lands.
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    return at;
  }
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y, button: "none" });
  if (move) return at;
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", buttons: 0, clickCount: 1 });
  return at;
}

/** Until every colour easing into a hover or a mode has landed. */
const settled = (app) => app.until(`new Promise((r) => requestAnimationFrame(() => r(!document.getAnimations().some((a) => a instanceof CSSTransition && a.playState === 'running'))))`, 5_000);

/** The card shell's floors on every frame (#31596): no "Open the thread" button, no mode word ("Waiting on it", nor, owner
 * 20 Dec 2026, "In the background" or "Waiting on you": on the face, the foot or the phone's link), no button in a button. */
const SHELL = `(() => ({
  open: document.querySelectorAll('.th .mc-open').length,
  waiting: [...document.querySelectorAll('.th :is(.mc, .crw-r)')].filter((c) => /Waiting on it/.test(c.innerText) || /Waiting on it/.test(c.getAttribute('aria-label') ?? '')).map((c) => c.dataset.kind),
  background: [...document.querySelectorAll('.th :is(.mc, .crw-r)')].filter((c) => /In the background/.test(c.innerText) || /In the background/.test(c.getAttribute('aria-label') ?? '')).map((c) => c.dataset.kind),
  you: [...document.querySelectorAll('.th :is(.mc, .crw-r)')].filter((c) => /Waiting on you/.test(c.innerText) || /Waiting on you/.test(c.getAttribute('aria-label') ?? '')).map((c) => c.dataset.kind),
  modeWord: document.querySelectorAll('.th .mc-m').length,
  old: document.querySelectorAll('.th .hbp, .th .mc:is([data-kind=helper], [data-kind=made])').length,
  nested: document.querySelectorAll('.th button button, .th button a[href], .th a[href] button').length,
}))()`;
const SHELL_OK = { open: 0, waiting: [], background: [], you: [], modeWord: 0, old: 0, nested: 0 };
/** A card's face over its body: its surface (`.hb` or `.run-kid`), what `--control` is there, and what is on top. */
const SURFACE = (body) => `(() => { const b = ${body}; const p = document.createElement('i'); p.style.background = 'var(--control)'; b.parentElement.appendChild(p); const control = getComputedStyle(p).backgroundColor; p.remove(); return { bg: getComputedStyle(b).backgroundColor, control }; })()`;
/**
 * Each card's header on one centre line (the owner's call on centred cards): the vertical middle of its leading mark
 * (a helper's pal, the capsule drawn until its picture is, or the drawn pal; a sub-agent's harness mark), of its words
 * (`.hb-bd`: the name over its latest line) and of its status (`:scope > .hb-t`, the third column), each card by name;
 * and a crew's rows the same (`.crw-p`, `.crw-b`, `.crw-s`).
 */
const CENTRED = `(() => [...document.querySelectorAll('.th .crw-f, .th .hb.sab')].map((c) => {
  const mid = (el) => { if (!el) return null; const r = el.getBoundingClientRect(); return r.height ? Math.round((r.top + r.height / 2) * 10) / 10 : null; };
  const pal = c.querySelector(':scope > .crw-p');
  const cap = pal?.querySelector('.ab-cap:not(.off)') ?? pal?.querySelector('.ab-pal.on') ?? pal?.querySelector('.ab-av') ?? pal;
  const mark = cap ?? c.querySelector(':scope > .pg, :scope > .hbi');
  const bd = c.querySelector(':scope > :is(.hb-bd, .crw-b)'), t = c.querySelector(':scope > .hb-t, :scope > .crw-e > .crw-s');
  return { name: bd?.querySelector('.hb-w b, .crw-n')?.textContent ?? null, kind: c.classList.contains('sab') ? 'sab' : 'row', lines: bd?.querySelector(':scope > :is(.hb-l, .crw-t)') ? 2 : 1, end: t ? Math.round(t.getBoundingClientRect().right * 10) / 10 : null, mark: mid(mark), bd: mid(bd), t: mid(t), col: t ? getComputedStyle(t).gridColumnStart : null };
}))()`;
/**
 * Nothing in a card's words' column (`.hb-bd`: the name, its model, its latest line) reaches into its status's column:
 * each one's painted right edge (its box, its text's rects, cut by every ancestor that clips) ends at or before the
 * status's left edge; and nothing spills past the card. With the thread's content width, to say how narrow the pane was.
 */
const INSIDE = `(() => {
  const out = { th: 0, cards: 0, nested: 0, over: [], spill: [] };
  const th = document.querySelector('.th');
  if (th) { const s = getComputedStyle(th); out.th = Math.round((th.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight)) * 10) / 10; }
  for (const c of document.querySelectorAll('.th .crw-f, .th .hb.sab')) {
    const t = c.querySelector(':scope > .hb-t, :scope > .crw-e');
    if (!t) continue;
    out.cards++;
    const tl = t.getBoundingClientRect().left, cr = c.getBoundingClientRect();
    const painted = (el) => {
      const rg = document.createRange();
      rg.selectNodeContents(el);
      let r = Math.max(el.getBoundingClientRect().right, ...[...rg.getClientRects()].filter((x) => x.width > 0).map((x) => x.right));
      for (let a = el; a && a !== c; a = a.parentElement) if (getComputedStyle(a).overflowX !== 'visible') r = Math.min(r, a.getBoundingClientRect().right);
      return r;
    };
    for (const el of c.querySelectorAll(':scope > .hb-bd :is(b, .hb-m, .q, .hb-l), :scope > .crw-b :is(.crw-n, .crw-m, .crw-t)')) {
      const r = painted(el);
      if (r > tl + 0.5) out.over.push((el.className || el.tagName) + ' "' + el.textContent.slice(0, 40) + '" ends ' + Math.round(r) + ', status at ' + Math.round(tl));
    }
    if (c.scrollWidth > c.clientWidth + 1) out.spill.push(c.className + ' scrolls ' + c.scrollWidth + '>' + c.clientWidth);
    // What a helper started, under its row: each name ends before its own state too.
    for (const row of c.parentElement.querySelectorAll(':scope > .hb-n .hb-r')) {
      const st = row.querySelector(':scope > .rt'), end = st?.getBoundingClientRect().width ? st.getBoundingClientRect().left : row.getBoundingClientRect().right;
      for (const el of row.querySelectorAll('.hb-w > :is(b, .q)')) {
        const r = el.getBoundingClientRect().right;
        if (r > end + 0.5) out.over.push('nested "' + el.textContent.slice(0, 40) + '" ends ' + Math.round(r) + ', state at ' + Math.round(end));
      }
      out.nested++;
    }
    for (const el of c.querySelectorAll('*')) { const r = el.getBoundingClientRect(); if (r.width && r.right > cr.right + 1 && !el.closest('.crw-p')) out.spill.push((el.className?.baseVal ?? el.className) + ' ' + Math.round(r.right) + '>' + Math.round(cr.right)); }
  }
  return out;
})()`;
/** Every thread's card against the column it stands in: its outer box, the column's content box, and the thread's head. */
const COLUMN = `(() => {
  const box = (e) => { const r = e.getBoundingClientRect(); return { left: Math.round(r.left * 10) / 10, right: Math.round(r.right * 10) / 10, w: Math.round(r.width * 10) / 10 }; };
  const inner = (p) => { const s = getComputedStyle(p), r = p.getBoundingClientRect(); return { left: Math.round((r.left + p.clientLeft + parseFloat(s.paddingLeft)) * 10) / 10, w: Math.round((p.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight)) * 10) / 10 }; };
  const head = document.querySelector('.th .thh');
  return { cards: [...document.querySelectorAll('.th .crw, .th .mc[data-kind=subagent]')].filter((c) => c.getClientRects().length).map((c) => ({ kind: c.dataset.kind ?? 'crew', ...box(c), col: inner(c.parentElement) })), head: head ? box(head) : null };
})()`;

for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]]) {
  test(`recursive work cards at ${width}: a helper's tree, a harness subagent's tree and a task's chain, Dark and Light`, async (t) => {
    const { openApp, synced } = await import("./browser.mjs");
    // A mouse that hovers on the desktop and the tablet's first pass (the face's hover is a mouse's, `(hover:hover)`);
    // the tablet's finger is emulated after it, the phone is its own.
    const app = await openApp({ width, height, hover: width > 600, signal: t.signal });
    try {
      await app.listen();
      await app.run(STAND_INS);

      step("a discussion, its Workhorse, and the threads that one started, three deep and six wide");
      const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Slice 3 cards", harness: "claude-code" }).answer`);
      assert.equal(made.ok, true, J(made));
      const D = made.output.row.id;
      const mk = (title, parent) => {
        const out = cmd(app.hub, "thread.create", { project: null, title, harness: "claude-code", parent: { thread: parent, as: "helper" } });
        assert.equal(out.ok, true, `${title}: ${J(out)}`);
        return rowId(out);
      };
      const W = mk("Workhorse", D);
      const R = mk("Reviewer", W);
      const T = mk("Tester", R);
      const U = mk("Fixer", T);
      const P = mk("Patcher", U);
      const Q = mk("Queued helper", W);
      const F = mk("Failing helper", D);
      const S = mk("Stuck helper", D);
      const scouts = [1, 2, 3, 4].map((n) => mk(`Scout ${n}`, W));
      const now = Date.now();
      const over = {
        [W]: { state: "running", running_since: now - 3.5 * 60_000, turn: "trn_x", last_line: "Wiring the recursive cards into the thread" },
        [R]: { state: "warm", last_turn: { turn: "trn_r", how: "done", at: now - 2.2 * 60_000 }, last_line: "Review 1 done with two notes" },
        [T]: { state: "warm", last_turn: { turn: "trn_t", how: "failed", at: now - 60_000, reason: "a check failed" }, last_line: "One check failed on the phone layout" },
        [U]: { state: "running", running_since: now - 1.5 * 60_000, turn: "trn_u", last_line: "Fixing the phone layout" },
        [Q]: { state: "queued", last_line: "" },
        [P]: { state: "warm", last_turn: { turn: "trn_p", how: "done", at: now - 30_000 }, last_line: "Patched the phone layout" },
        [F]: { state: "warm", last_turn: { turn: "trn_f", how: "failed", at: now - 90_000, reason: "a check failed" }, last_line: "The check would not pass" },
        // Stuck: its turn still runs, judged quiet too long.
        [S]: { state: "running", running_since: now - 20 * 60_000, turn: "trn_s", quiet: { turn: "trn_s", nudged_at: now - 8 * 60_000, stuck_at: now - 2 * 60_000 }, last_line: "No progress since the nudge" },
      };
      const at = now - 5 * 60_000;
      const pieces = [
        { seq: 900001, at, block: 900001, turn: { mark: "started", harness: "claude-code", model: "claude-opus-5-5" } },
        { seq: 900002, at, block: 900002, entry: { kind: "helper", thread: W, state: "running" } },
        { seq: 900003, at, block: 900003, entry: { kind: "helper", thread: F, state: "done" } },
        { seq: 900004, at, block: 900004, entry: { kind: "helper", thread: S, state: "running" } },
        { seq: 900005, at, block: 900005, open: true, entry: { kind: "action", label: "Agent: Audit the sync layer", state: "running", subagent: HARNESS_RUN } },
        { seq: 900006, at: at + 1000, block: 900006, turn: { mark: "ended", outcome: "completed" } },
      ];
      // The Tester's list loops back up to the Workhorse and the discussion: never drawn again. The Stuck helper is said
      // to be the Workhorse's too: it has a row of its own in the crew, so it is never drawn a second time under that one.
      await app.run(`(Object.assign(window.__over, ${J(over)}), window.__extra[${J(T)}] = [${J(W)}, ${J(D)}], window.__extra[${J(W)}] = [${J(S)}], window.__inject[${J(D)}] = ${J(pieces)}, true)`);
      await synced(app, scouts[3]);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(D)} } })`);
      // One crew: the three helpers in one card, whatever the screen, a row each and a count of how they stand.
      const crew = `(() => { const all = document.querySelectorAll('.th .crw'); const c = all[0]; return { cards: all.length, label: c?.getAttribute('aria-label'), head: c?.querySelector('.crw-h > b')?.textContent, count: c?.querySelector('.crw-h > span')?.textContent, tally: [...(c?.querySelectorAll('.crw-ty > span') ?? [])].map((x) => x.textContent), rows: [...(c?.querySelectorAll('.crw-l > .crw-r') ?? [])].map((x) => [x.querySelector('.crw-n').textContent, x.dataset.state]) }; })()`;
      const CREW = { cards: 1, label: "Helpers", head: "Helpers", count: "3", tally: ["1 failed", "1 stuck", "1 running"], rows: [["Workhorse", "running"], ["Failing helper", "failed"], ["Stuck helper", "stuck"]] };
      const crewSays = async (tag) => {
        await app.until(`document.querySelectorAll('.th .crw-ty > span').length === 3 && document.querySelectorAll('.th .crw-r').length === 3`, 20_000);
        assert.deepEqual(await app.run(crew), CREW, tag);
      };
      // On the phone a helper's row and a harness sub-agent's card are each one link into their thread, with no tree and no
      // buttons, their Stop inside the thread. The trees are the desktop's and the tablet's (the 1440 and 834 runs).
      if (width <= 600) {
        step("on the phone: each helper and the harness sub-agent is one link into it, a thumb's target, nothing spills");
        await app.until(`!!document.querySelector('#th-title') && !!document.querySelector('.th .crw-hit') && !!document.querySelector('.th .mc.mc-link[data-kind=subagent]')`, 20_000);
        await crewSays("390");
        const links = await app.run(`[...document.querySelectorAll('.th .crw-hit, .th .mc.mc-link')].map((b) => { const r = b.getBoundingClientRect(); const row = b.closest('.crw-r'); return { kind: row ? 'helper' : b.dataset.kind, label: b.getAttribute('aria-label'), h: Math.round(r.height), left: Math.round(r.left), right: Math.round(r.right), vw: document.documentElement.clientWidth, body: !!(row ?? b).querySelector('.hb, .mc-b, .mc-f, .hb-n, .crw-stop') }; })`);
        assert.ok(links.filter((l) => l.kind === "helper").length === 3 && links.some((l) => l.kind === "subagent"), J(links));
        for (const l of links) {
          assert.ok(l.h >= 44, `a thumb's target: ${J(l)}`);
          assert.ok(l.left >= 0 && l.right <= l.vw, `nothing spills: ${J(l)}`);
          assert.equal(l.body, false, `no body, tree or buttons on the phone: ${J(l)}`);
          assert.match(l.label, l.kind === "helper" ? /^Open thread: / : /\. Open thread$/, J(l));
        }
        assert.ok(links.some((l) => l.label === "Open thread: Workhorse. Running 3 min"), J(links));
        assert.ok(links.some((l) => l.label === "Sub-agent: Audit the sync layer, 7 steps, 1 failed. Open thread"), J(links));
        // The sub-agent's link says how far it has got as its card does on a wider screen, orbit and all, and reads down
        // the helpers' edges: the marks on one, the words on another.
        const said = await app.run(`(() => {
          const l = [...document.querySelectorAll('.th .mc-link')].find((x) => x.textContent.includes('Audit the sync layer')), r = document.querySelector('.th .crw-r');
          const x = (e) => (e ? Math.round(e.getBoundingClientRect().left * 10) / 10 : null), end = (e) => Math.round(e.getBoundingClientRect().right * 10) / 10;
          return { status: l.querySelector('.mc-s')?.textContent, orbit: !!l.querySelector('.mc-s .run'), line: l.querySelector('.mc-l')?.textContent, mark: l.querySelector('.mc-i > svg')?.classList.contains('pg'), marks: document.querySelector('.th .crw').hasAttribute('data-marks') ? [x(l.querySelector('.mc-i')), x(r.querySelector('.crw-p > .ab-av'))] : null, words: document.querySelector('.th .crw').hasAttribute('data-marks') ? [x(l.querySelector('.mc-lk')), x(r.querySelector('.crw-b'))] : null, ends: [end(l.querySelector('.mc-s')), end(r.querySelector('.crw-s'))] };
        })()`);
        assert.deepEqual([said.status, said.orbit, said.line, said.mark], ["7 steps, 1 failed", true, "Read sync/src/lists.ts", true], J(said));
        for (const [what, at] of Object.entries({ marks: said.marks, words: said.words, ends: said.ends })) assert.ok(!at || Math.abs(at[0] - at[1]) <= 1, `one edge for the ${what}: ${J(said)}`);
        assert.equal(await app.run(`document.querySelectorAll('.th .crw .hb-n, .th .hb.sab, .th .mc-f').length`), 0, "no trees or card feet on the phone");
        assert.deepEqual(await app.run(SHELL), SHELL_OK, "the phone: no Open the thread button, no Waiting on it, no button in a button");
        for (const l of links) assert.doesNotMatch(l.label, /Waiting on it/, J(l));
        // A finger has Copy ID in the thread's own More, so the row draws none; the state is the time alone beside its mark.
        assert.deepEqual(await app.run(`[...document.querySelectorAll('.th .crw-r')].map((x) => [x.querySelector('.crw-s').textContent, [...x.querySelectorAll('.cpi')].some((c) => c.getClientRects().length > 0)])`), [["3 min", false], ["Failed", false], ["Stuck", false]]);
        for (const mode of ["ink", "paper"]) {
          step(`${mode}: the links on the phone`);
          await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
          await new Promise((r) => setTimeout(r, 150));
          await settled(app);
          assert.ok((await app.run(`document.scrollingElement.scrollWidth - innerWidth`)) <= 1, `${mode}: nothing runs past the screen`);
          await shoot(app, `${width}-${mode}-thread`);
        }
        step("390, the keyboard: Tab lands on a link, tinted one surface up in Dark and Light, no ring, no hover");
        const firstLink = `document.querySelector('.th .crw-hit')`;
        const beforeLink = await app.run(`(() => {
          const link = ${firstLink};
          const all = [...document.querySelectorAll('button, a[href], input, textarea, select, summary, [tabindex]:not([tabindex="-1"])')].filter((e) => !e.disabled && e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden');
          const i = all.indexOf(link);
          if (i < 1) return null;
          all[i - 1].focus();
          return document.activeElement === all[i - 1];
        })()`);
        assert.equal(beforeLink, true, "a control before the first link to Tab from");
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
        for (const mode of ["ink", "paper"]) {
          await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
          await new Promise((r) => setTimeout(r, 150));
          await settled(app);
          const lit = await app.run(`(() => { const l = ${firstLink}; const s = getComputedStyle(l); const t = ${SURFACE(`${firstLink}.closest('.crw-f')`)}; return { on: document.activeElement === l, visible: l.matches(':focus-visible'), hover: l.matches(':hover'), outline: s.outlineStyle, tinted: t.bg === t.control }; })()`);
          assert.deepEqual(lit, { on: true, visible: true, hover: false, outline: "none", tinted: true }, `390 ${mode}: the keyboard's link: ${J(lit)}`);
          await shoot(app, `390-${mode}-link-focus`);
        }
        await app.run(`(document.activeElement?.blur(), true)`);
        // Every link keeps its place in the Tab order (Thread.tsx's reveal never takes a control out of it).
        assert.equal(await app.run(`document.querySelectorAll('.th .crw-hit[tabindex="-1"], .th .mc.mc-link[tabindex="-1"]').length`), 0);
        const phoneColumn = await app.run(COLUMN);
        for (const c of phoneColumn.cards) assert.ok(Math.abs(c.w - c.col.w) <= 2, `390: a link fills its column: ${J(c)}`);
        step("390 with a finger (a phone): the links in Dark and Light");
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "hover", value: "none" }] });
        await app.until(`matchMedia('(pointer: coarse)').matches`);
        for (const mode of ["ink", "paper"]) {
          await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
          await new Promise((r) => setTimeout(r, 150));
          await settled(app);
          assert.deepEqual(await app.run(SHELL), SHELL_OK, `390 coarse ${mode}`);
          await shoot(app, `390-coarse-${mode}-thread`);
        }
        step("390 with a finger: the sub-agent's link opens its run, its own sub-agents a link each, no Waiting on it");
        await press(app, `document.querySelector('.th .mc.mc-link[data-kind=subagent]')`, { touch: true });
        await app.until(`location.hash.includes('/in/') && document.querySelector('.th-run #th-run-title')?.textContent === 'Audit the sync layer'`, 10_000);
        await app.until(`document.querySelectorAll('.th .mc.mc-link[data-kind=subagent]').length >= 2`, 10_000);
        assert.deepEqual(await app.run(SHELL), SHELL_OK, "390 run");
        for (const mode of ["ink", "paper"]) {
          await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
          await new Promise((r) => setTimeout(r, 150));
          await settled(app);
          await shoot(app, `390-coarse-${mode}-run`);
        }
        for (let i = 0; i < 3 && (await app.run("location.hash.includes('/in/')")); i++) {
          await app.run(`document.querySelector('.th-run .bk')?.click()`);
          await new Promise((r) => setTimeout(r, 300));
        }
        await app.until(`!location.hash.includes('/in/') && !!document.querySelector('.th .crw-hit')`, 10_000);
        await app.send("Emulation.setEmulatedMedia", { features: [] });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
        step("390: a card shown from the background group takes the focus and keeps its link in the Tab order");
        // The discussion runs (its turn waits on the sub-agent): the sub-agent is a row of the background group, whose
        // press shows its card (Thread.tsx's showCard), here the phone's one link.
        await app.run(`(window.__over[${J(D)}] = { state: "running", running_since: Date.now() - 60_000, turn: "trn_d" }, true)`);
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(W)} } })`);
        await app.until(`document.querySelector('#th-title')?.textContent?.includes('Workhorse')`, 15_000);
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(D)} } })`);
        const trayDiag = async (e) => {
          throw new Error(`${e.message}\nthe tray: ${J(await app.run(`({ tray: document.querySelector('.tray')?.outerHTML?.slice(0, 1500) ?? null, active: document.activeElement?.outerHTML?.slice(0, 300) ?? null })`))}`);
        };
        await app.until(`!!document.querySelector('.th .mc.mc-link[data-kind=subagent]') && !!document.querySelector('.tray .tray-h')`, 15_000).catch(trayDiag);
        await app.run(`(() => { const h = document.querySelector('.tray .tray-h'); if (h.getAttribute('aria-expanded') !== 'true') h.click(); return true; })()`);
        const trayRow = `[...document.querySelectorAll('.tray .tray-r')].find((r) => r.textContent.includes('Audit the sync layer'))`;
        await app.until(`!!${trayRow}`, 10_000).catch(trayDiag);
        await app.run(`(document.scrollingElement.scrollTop = 0, ${trayRow}.click(), true)`);
        await app.until(`!!document.activeElement?.matches?.('.th .mc.mc-link[data-kind=subagent]')`, 10_000).catch(trayDiag);
        const shown = await app.run(`(() => { const l = document.activeElement; return { attr: l.getAttribute('tabindex'), tabIndex: l.tabIndex }; })()`);
        assert.deepEqual(shown, { attr: null, tabIndex: 0 }, `the shown link stays in the Tab order: ${J(shown)}`);
        await app.run(`(delete window.__over[${J(D)}], document.activeElement?.blur(), true)`);
        step("the Workhorse's row opens its thread");
        await press(app, `document.querySelector('.th .crw-hit[aria-label^="Open thread: Workhorse"]')`);
        await app.until(`document.querySelector('#th-title')?.textContent?.includes('Workhorse')`, 15_000);
        return;
      }
      await app.until(`!!document.querySelector('#th-title') && !!${card(".crw-r")} && !!${card(".hb.sab")}`, 20_000);
      step("one card for the three helpers, a row each, and how they stand counted once in its head");
      await crewSays(`${width}`);

      step("a helper's row: its work, where it stands, its line, the threads it started");
      await app.until(`(${rowNames(".crw-r > .hb-n > li > .hb-r")}).length === 4`, 15_000);
      const helper = await app.run(`(() => { const c = ${card(".crw-r")}; return {
        name: c.querySelector('.crw-n')?.textContent, status: c.querySelector('.crw-s')?.textContent, orbit: !!c.querySelector('.crw-s .run.mv'),
        line: c.querySelector('.crw-t')?.textContent, open: c.querySelector('.crw-hit')?.getAttribute('aria-label'), copy: c.querySelector('.cpi')?.getAttribute('aria-label') ?? null,
        label: c.querySelector(':scope > .hb-n')?.getAttribute('aria-label'), more: c.querySelector(':scope > .hb-n > .hb-mo .hb-f')?.textContent };
      })()`);
      assert.deepEqual(helper, { name: "Workhorse", status: "Running 3 min", orbit: true, line: "Wiring the recursive cards into the thread", open: "Open thread: Workhorse. Running 3 min", copy: "Copy ID for Workhorse", label: "Started by Workhorse", more: "Show 2 more" }, J(helper));
      // #31596: the row opens its thread; it holds no foot, no Open button and no mode word (owner, 20 Dec 2026).
      assert.deepEqual(await app.run(SHELL), SHELL_OK, `${width}: the cards' shell`);
      step("Copy ID waits for the pointer, or the keyboard, and takes no room until then");
      const copyShown = (name) => `(() => { const c = [...document.querySelectorAll('.th .crw-r')].find((x) => x.querySelector('.crw-n').textContent === ${J(name)}).querySelector('.cpi'); return c.getClientRects().length > 0; })()`;
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1, button: "none" });
      await app.until(`!${copyShown("Workhorse")} && !${copyShown("Failing helper")}`);
      await press(app, card(".crw-hit"), { self: true, move: true });
      await app.until(copyShown("Workhorse"));
      assert.equal(await app.run(copyShown("Failing helper")), false, "only the row under the pointer");
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1, button: "none" });
      // The Stuck helper is the Workhorse's too, but has a row of its own: said once in the whole card.
      assert.equal(await app.run(`[...document.querySelectorAll('.th .crw :is(.crw-n, .hb-w b)')].filter((b) => b.textContent === 'Stuck helper').length`), 1, "a helper with a row of its own is never nested again");
      // Live first (the queued one), then the newest: the oldest two (Scout 1, then the Reviewer) wait behind Show 2 more.
      assert.deepEqual(await app.run(rowNames(".crw-r > .hb-n > li > .hb-r")), ["Queued helper", "Scout 4", "Scout 3", "Scout 2"]);
      // A real press on the fold under the row: the fold's own, never the row's.
      const home = await app.run("location.hash");
      await press(app, card(".crw-r > .hb-n > .hb-mo .hb-f"));
      await app.until(`(${rowNames(".crw-r > .hb-n > li > .hb-r")}).length === 6`);
      assert.equal(await app.run("location.hash"), home, "the fold opened nothing");
      assert.deepEqual(await app.run(rowNames(".crw-r > .hb-n > li > .hb-r")), ["Queued helper", "Scout 4", "Scout 3", "Scout 2", "Scout 1", "Reviewer"]);
      assert.equal(await app.run(`${card(".crw-r > .hb-n > .hb-mo .hb-f")}.textContent`), "Show less");

      step("depth 2 open, depth 3 behind Show nested; Queued, how long ago, Failed with its outline mark; the loop never drawn");
      const li = (name, scope = ".crw-r") => `[...document.querySelectorAll(${J(`${scope} .hb-n > li`)})].find((l) => l.querySelector(':scope > .hb-r .hb-w b')?.textContent === ${J(name)})`;
      const said = (name) => `(() => { const l = ${li(name)}; return l && { status: l.querySelector(':scope > .hb-r .rt')?.textContent ?? '', bad: !!l.querySelector(':scope > .hb-r .rt.bad'), mark: l.querySelector(':scope > .hb-r .rt .fi use')?.getAttribute('href') ?? null, orbit: !!l.querySelector(':scope > .hb-r .rt .run.mv'), line: l.querySelector(':scope > .hb-l')?.textContent ?? '', state: l.dataset.state }; })()`;
      // Its title is its name: no line says it again.
      assert.deepEqual(await app.run(said("Queued helper")), { status: "Queued", bad: false, mark: null, orbit: false, line: "", state: "queued" });
      await app.until(`!!${li("Tester")}`, 15_000);
      assert.deepEqual(await app.run(said("Reviewer")), { status: "2 min", bad: false, mark: null, orbit: false, line: "Review 1 done with two notes", state: "done" });
      assert.deepEqual(await app.run(said("Tester")), { status: "Failed", bad: true, mark: "#i-fault", orbit: false, line: "One check failed on the phone layout", state: "failed" });
      assert.equal(await app.run(`${li("Tester")}.closest('ul').dataset.depth`), "2");
      const fold = `${li("Tester")}.querySelector(':scope > .hb-f')`;
      assert.equal(await app.run(`${fold}?.textContent`), "Show nested (1)", "the loop back up is not counted");
      assert.equal(await app.run(`${fold}.getAttribute('aria-expanded')`), "false");
      assert.equal(await app.run(`!!${li("Fixer")}`), false, "depth 3 waits behind its fold");
      await app.run(`${fold}.click()`);
      await app.until(`!!${li("Fixer")}`);
      assert.equal(await app.run(`${fold}.getAttribute('aria-controls') === ${li("Fixer")}.closest('ul').id`), true);
      assert.deepEqual(await app.run(said("Fixer")), { status: "Running 1 min", bad: false, mark: null, orbit: true, line: "Fixing the phone layout", state: "running" });
      assert.equal(await app.run(`${li("Fixer")}.closest('ul').dataset.depth`), "3");
      assert.equal(await app.run(`[...document.querySelectorAll('.crw-r .hb-n .hb-w b')].filter((b) => b.textContent === 'Workhorse' || b.textContent === 'Slice 3 cards').length`), 0, "the loop to the Workhorse and the discussion is cut");
      step("depth 4: behind its own fold, flat under the list above it, named by a line that labels it");
      const fold4 = `${li("Fixer")}.querySelector(':scope > .hb-f')`;
      assert.equal(await app.run(`${fold4}?.textContent`), "Show nested (1)");
      await app.run(`${fold4}.click()`);
      await app.until(`!!${li("Patcher")}`);
      const flat = await app.run(`(() => { const ul = ${li("Patcher")}.closest('ul'); const by = document.getElementById(ul.getAttribute('aria-labelledby') ?? ''); return { depth: ul.dataset.depth, flat: ul.hasAttribute('data-flat'), label: ul.getAttribute('aria-label'), by: by?.textContent?.trim() ?? null, byClass: by?.className ?? null }; })()`);
      assert.deepEqual(flat, { depth: "4", flat: true, label: null, by: "Started by Fixer", byClass: "hb-by" });
      // Stepped in from the list above to depth 3, never more: depth 4 starts where depth 3 does.
      const steps = await app.run(`(() => { const left = (name) => [...document.querySelectorAll('.crw-r .hb-n > li')].find((l) => l.querySelector(':scope > .hb-r .hb-w b')?.textContent === name).querySelector(':scope > .hb-r').getBoundingClientRect().left; return [left('Reviewer'), left('Tester'), left('Fixer'), left('Patcher')]; })()`);
      const stepIn = width <= 600 ? 8 : 12;
      assert.deepEqual([Math.round(steps[1] - steps[0]), Math.round(steps[2] - steps[1]), Math.round(steps[3] - steps[2])], [stepIn, stepIn, 0], J(steps));

      step("a helper that failed, and one that is stuck: each its own mark, and a stuck one never says it finished");
      const top = (name) => `[...document.querySelectorAll('.th .crw-r')].find((c) => c.querySelector('.crw-n')?.textContent === ${J(name)})`;
      const topSaid = (name) => `(() => { const c = ${top(name)}; const s = c?.querySelector('.crw-s'); return c && { status: s?.textContent ?? '', bad: !!s?.classList.contains('bad'), mark: s?.querySelector('.fi use')?.getAttribute('href') ?? null, orbit: !!s?.querySelector('.run.mv'), tag: s?.tagName ?? null, hover: s?.getAttribute('title') ?? '', state: c.dataset.state }; })()`;
      await app.until(`!!${top("Failing helper")} && !!${top("Stuck helper")}`, 15_000);
      const failedCard = await app.run(topSaid("Failing helper"));
      assert.match(failedCard.hover, /^Started .+, finished /, J(failedCard));
      delete failedCard.hover;
      assert.deepEqual(failedCard, { status: "Failed", bad: true, mark: "#i-fault", orbit: false, tag: "TIME", state: "failed" });
      const stuckCard = await app.run(topSaid("Stuck helper"));
      assert.ok(stuckCard.hover && !/finished/.test(stuckCard.hover), J(stuckCard));
      delete stuckCard.hover;
      assert.deepEqual(stuckCard, { status: "Stuck", bad: true, mark: "#i-fail", orbit: false, tag: "TIME", state: "stuck" });

      step("the harness subagent: a work card, its tree to depth 3, the loop cut, its call a tap away");
      const sub = await app.run(`(() => { const c = ${card(".hb.sab")}; return {
        name: c.querySelector(':scope > .hb-bd > .hb-w b')?.textContent, model: c.querySelector(':scope > .hb-bd > .hb-w .q')?.textContent, status: c.querySelector(':scope > .hb-t')?.textContent,
        orbit: !!c.querySelector(':scope > .hb-t .run.mv'), line: c.querySelector(':scope > .hb-bd > .hb-l')?.textContent, mark: c.querySelector(':scope > .pg, :scope > .hbi')?.tagName.toLowerCase(),
        kids: [...c.querySelectorAll(':scope > .hb-n > li > .hb-r .hb-w b')].map((b) => b.textContent), details: c.closest('.mc')?.querySelector(':scope > .mc-b > .mc-hit')?.getAttribute('aria-label'), foot: c.closest('.mc')?.querySelector(':scope > .mc-f')?.innerText.replace(/\\s+/g, ' ').trim() ?? '', mode: c.closest('.mc')?.dataset.mode ?? null };
      })()`);
      assert.match(sub.model, /Sonnet 5\.5$/);
      delete sub.model;
      // No foot in any mode: the card says no mode word (owner, 20 Dec 2026) and its Stop waits for the wire (A7).
      assert.equal(sub.foot, "", `no foot: ${J(sub)}`);
      delete sub.foot;
      delete sub.mode;
      assert.deepEqual(sub, { name: "Audit the sync layer", status: "7 steps, 1 failed", orbit: true, line: "Read sync/src/lists.ts", mark: "svg", kids: ["Map the list specs", "Scan the tests"], details: "Open thread: Audit the sync layer" }, J(sub));
      const run = (name) => `[...document.querySelectorAll('.hb.sab .hb-n > li')].find((l) => l.querySelector(':scope > .hb-r .hb-w b')?.textContent === ${J(name)})`;
      const runSaid = (name) => `(() => { const l = ${run(name)}; return l && { status: l.querySelector(':scope > .hb-r .rt')?.textContent ?? '', bad: !!l.querySelector(':scope > .hb-r .rt.bad'), orbit: !!l.querySelector(':scope > .hb-r .rt .run.mv'), button: l.querySelector(':scope > .hb-r').tagName }; })()`;
      assert.deepEqual(await app.run(runSaid("Map the list specs")), { status: "4 steps", bad: false, orbit: false, button: "BUTTON" });
      assert.deepEqual(await app.run(runSaid("Scan the tests")), { status: "Queued", bad: false, orbit: false, button: "BUTTON" });
      assert.deepEqual(await app.run(runSaid("Check the ordering")), { status: "2 steps", bad: false, orbit: true, button: "BUTTON" });
      const runFold = `${run("Check the ordering")}.querySelector(':scope > .hb-f')`;
      assert.equal(await app.run(`${runFold}?.textContent`), "Show nested (1)");
      await press(app, runFold);
      await app.until(`!!${run("Verify the cycle guard")}`);
      assert.equal(await app.run("location.hash"), home, "the nested fold opened nothing");
      step("a nested run's row is its own control: pressing it opens its own run, never the card's");
      await press(app, `${run("Map the list specs")}.querySelector(':scope > .hb-r')`);
      await app.until(`location.hash.includes('/in/') && document.querySelector('.th-run #th-run-title')?.textContent === 'Map the list specs'`, 10_000).catch(async (e) => {
        throw new Error(`${e.message}\nopened: ${J(await app.run(`({ hash: location.hash, title: document.querySelector('.th-run #th-run-title')?.textContent ?? null })`))}`);
      });
      for (let i = 0; i < 3 && (await app.run("location.hash.includes('/in/')")); i++) {
        await app.run(`document.querySelector('.th-run .bk')?.click()`);
        await new Promise((r) => setTimeout(r, 300));
      }
      await app.until(`!location.hash.includes('/in/') && !!${card(".hb.sab")}`, 10_000);
      if (width > 600) {
        step("hover (a mouse): the face steps up one surface; a control inside it does not");
        assert.equal(await app.run(`matchMedia('(hover: hover)').matches`), true, "a mouse that hovers (openApp's hover)");
        const face = card(".mc[data-kind=subagent] > .mc-b > .mc-hit");
        const body = card(".mc[data-kind=subagent] > .mc-b > .hb.sab");
        for (const mode of ["ink", "paper"]) {
          await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
          await press(app, face, { self: true, move: true });
          await settled(app);
          const on = await app.run(SURFACE(body));
          assert.equal(on.bg, on.control, `${width} ${mode}: the hovered face is --control: ${J(on)}`);
          await shoot(app, `${width}-${mode}-hover`);
          await press(app, `${run("Scan the tests")}.querySelector(':scope > .hb-r')`, { move: true });
          await settled(app);
          const inner = await app.run(SURFACE(body));
          assert.notEqual(inner.bg, inner.control, `${width} ${mode}: over a row inside, the face rests: ${J(inner)}`);
        }
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1, button: "none" });
      }
      assert.deepEqual(await app.run(runSaid("Verify the cycle guard")), { status: "Failed", bad: true, orbit: false, button: "BUTTON" });
      assert.equal(await app.run(`!!${run("Map the list specs again")}`), false, "the loop back to its ancestor is cut");
      // The card's face opens its run as a thread at …/in/<run> (T8): no dialog, and Back returns to the thread. A real
      // press on a point of the face nothing inside covers (#31596).
      await press(app, card(".mc[data-kind=subagent] > .mc-b > .mc-hit"), { self: true });
      await app.until(`location.hash.includes('/in/') && document.querySelector('.th-run #th-run-title')?.textContent === 'Audit the sync layer'`, 10_000);
      assert.equal(await app.run(`!!document.querySelector('.si, .si-w')`), false, "the inspector dialog is retired");
      step("the run's own sub-agents: a card each, 44px at the least, no foot, its face opens its run");
      await app.until(`document.querySelectorAll('.th .mc[data-kind=subagent] .run-kid').length === 2`, 10_000);
      const kids = await app.run(`[...document.querySelectorAll('.th .mc[data-kind=subagent] .run-kid')].map((k) => { const m = k.closest('.mc'); const r = k.getBoundingClientRect(); return { name: k.querySelector('b')?.textContent, h: Math.round(r.height), face: m.querySelector(':scope > .mc-b > .mc-hit')?.getAttribute('aria-label'), foot: !!m.querySelector('.mc-f'), bg: getComputedStyle(k).backgroundColor !== 'rgba(0, 0, 0, 0)' }; })`);
      assert.deepEqual(kids.map((k) => [k.name, k.face, k.foot, k.bg]), [["Map the list specs", "Open thread: Map the list specs", false, true], ["Scan the tests", "Open thread: Scan the tests", false, true]], J(kids));
      for (const k of kids) assert.ok(k.h >= 44, J(k));
      // The run's own sub-agents fill the column too (their shell is a sub-agent card's), never 640px.
      const kidCols = await app.run(`[...document.querySelectorAll('.th .mc[data-kind=subagent] .run-kid')].map((k) => { const p = k.closest('.mc').parentElement, s = getComputedStyle(p); return { name: k.querySelector('b')?.textContent, w: Math.round(k.getBoundingClientRect().width * 10) / 10, col: Math.round((p.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight)) * 10) / 10 }; })`);
      for (const k of kidCols) assert.ok(Math.abs(k.w - k.col) <= 2, `${width}: ${k.name} fills its column: ${J(k)}`);
      if (width === 1440) for (const k of kidCols) assert.ok(k.w > 700, `1440: ${k.name} never capped at 640px: ${J(k)}`);
      assert.deepEqual(await app.run(SHELL), SHELL_OK, `${width}: the run's shell`);
      for (const mode of ["ink", "paper"]) {
        await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
        await new Promise((r) => setTimeout(r, 150));
        await settled(app);
        await shoot(app, `${width}-${mode}-run`);
      }
      await press(app, `[...document.querySelectorAll('.th .mc[data-kind=subagent] .run-kid')].find((k) => k.querySelector('b')?.textContent === 'Map the list specs').closest('.mc-b').querySelector(':scope > .mc-hit')`, { self: true });
      await app.until(`document.querySelector('.th-run #th-run-title')?.textContent === 'Map the list specs'`, 10_000);
      for (let i = 0; i < 2 && (await app.run(`document.querySelector('.th-run #th-run-title')?.textContent !== 'Audit the sync layer'`)); i++) {
        await app.run(`document.querySelector('.th-run .bk')?.click()`);
        await new Promise((r) => setTimeout(r, 300));
      }
      if (!(await app.run(`document.querySelector('.th-run #th-run-title')?.textContent === 'Audit the sync layer'`))) {
        await press(app, card(".mc[data-kind=subagent] > .mc-b > .mc-hit"), { self: true });
        await app.until(`document.querySelector('.th-run #th-run-title')?.textContent === 'Audit the sync layer'`, 10_000);
      }
      // One Back drawn and reachable, not only clickable from a script (P1-4): the run's own, or on a desktop or an iPad
      // with the sidebar beside it, the sidebar's (`.sh-back`), never both (#38479).
      const backs = await app.run(`(() => { const seen = (b) => { const r = b?.getBoundingClientRect(); return !!b && getComputedStyle(b).display !== 'none' && b.offsetParent !== null && !!r && r.width > 0 && r.height > 0; }; return { own: seen(document.querySelector('.th-run .bk')), side: seen(document.querySelector('.app.r27 > .sh > .sh-back')) }; })()`);
      assert.ok(backs.own !== backs.side, `${width}: one Back on the run's screen: ${J(backs)}`);
      assert.match(await app.run(`document.querySelector('.th-run .bk')?.getAttribute('aria-label') ?? ''`), /^Back to /);
      await app.run(`document.querySelector(${J(backs.own ? ".th-run .bk" : ".app.r27 > .sh > .sh-back")}).click()`);
      await app.until(`!location.hash.includes('/in/')`, 10_000);

      for (const mode of ["ink", "paper"]) {
        step(`${mode}: the floors`);
        await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
        await new Promise((r) => setTimeout(r, 150));
        const floors = await app.run(FLOORS);
        assert.deepEqual(floors, { overflow: [], small: [], dots: [], mid: [], orange: [], edge: [] }, `${width} ${mode}: ${J(floors)}`);
        await app.run(`${card(".crw")}.scrollIntoView({ block: 'start' })`);
        await shoot(app, `${width}-${mode}-thread`);
      }
      step("each row's header on one centre line, one edge for the crew's states, and every card the thread column's whole width");
      await app.until(`!!${top("Failing helper")} && !!${top("Stuck helper")} && !!${card(".hb.sab")}`, 15_000);
      const centred = await app.run(CENTRED);
      for (const name of ["Workhorse", "Failing helper", "Stuck helper", "Audit the sync layer"]) assert.ok(centred.some((c) => c.name === name && c.lines === 2), `${width}: a two-line card for ${name}: ${J(centred)}`);
      for (const c of centred) {
        assert.ok(c.mark !== null && c.bd !== null && c.t !== null, `${width}: mark, words and status drawn: ${J(c)}`);
        assert.ok(Math.abs(c.mark - c.bd) <= 2, `${width}: ${c.name}'s mark centred on its words: ${J(c)}`);
        assert.ok(Math.abs(c.t - c.bd) <= 2, `${width}: ${c.name}'s status centred on its words: ${J(c)}`);
        if (c.kind === "sab") assert.equal(c.col, "3", `${width}: ${c.name}'s status in the third column: ${J(c)}`);
      }
      const ends = centred.filter((c) => c.kind === "row").map((c) => c.end);
      assert.ok(ends.length === 3 && ends.every((x) => Math.abs(x - ends[0]) <= 0.5), `${width}: the crew's states end on one edge: ${J(centred)}`);
      // A nested row's latest line stands under its name, never under its mark.
      const nestedLines = await app.run(`[...document.querySelectorAll('.th :is(.crw, .hb) .hb-n > li')].filter((l) => l.querySelector(':scope > .hb-l') && l.querySelector(':scope > .hb-r .hb-w b')).map((l) => { const n = l.querySelector(':scope > .hb-r .hb-w b'), e = l.querySelector(':scope > .hb-l'); return { name: n.textContent, title: Math.round(n.getBoundingClientRect().left * 10) / 10, line: Math.round((e.getBoundingClientRect().left + parseFloat(getComputedStyle(e).paddingInlineStart)) * 10) / 10 }; })`);
      assert.ok(nestedLines.length >= 2, `${width}: nested rows with a line: ${J(nestedLines)}`);
      for (const l of nestedLines) assert.ok(Math.abs(l.line - l.title) <= 1, `${width}: ${l.name}'s line under its name: ${J(l)}`);
      const column = await app.run(COLUMN);
      assert.deepEqual(column.cards.map((c) => c.kind), ["crew", "subagent"], J(column));
      for (const c of column.cards) {
        assert.ok(Math.abs(c.w - c.col.w) <= 2 && Math.abs(c.left - c.col.left) <= 2, `${width}: a ${c.kind} card fills its column: ${J(c)}`);
        assert.ok(Math.abs(c.left - column.cards[0].left) <= 0.5 && Math.abs(c.right - column.cards[0].right) <= 0.5, `${width}: one left and one right edge down the column: ${J(column.cards)}`);
      }
      if (width === 1440) assert.ok(column.cards[0].w > 700, `1440: never capped at 640px: ${J(column)}`);
      console.log(`  ${width} column ${J({ card: column.cards[0], head: column.head })}`);
      if (width === 834) {
        step("834 with a finger (an iPad): every target in the cards is 44px");
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "hover", value: "none" }] });
        await app.until(`matchMedia('(pointer: coarse)').matches`);
        await new Promise((r) => setTimeout(r, 150));
        const coarse = await app.run(FLOORS);
        assert.deepEqual(coarse, { overflow: [], small: [], dots: [], mid: [], orange: [], edge: [] }, `834 coarse: ${J(coarse)}`);
        assert.ok((await app.run(`document.querySelectorAll(':is(.hb, .crw) :is(.hb-r, .hb-f), .crw-hit').length`)) >= 10, "the pass saw the cards' targets");
        for (const mode of ["ink", "paper"]) {
          await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
          await new Promise((r) => setTimeout(r, 150));
          await settled(app);
          assert.deepEqual(await app.run(SHELL), SHELL_OK, `834 coarse ${mode}`);
          await app.run(`${card(".crw")}.scrollIntoView({ block: 'start' })`);
          await shoot(app, `834-coarse-${mode}-thread`);
        }
        await app.send("Emulation.setEmulatedMedia", { features: [] });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
      }

      step("a nested row opens its own thread, never its card's");
      await press(app, `${li("Reviewer")}.querySelector(':scope > .hb-r')`);
      await app.until(`document.querySelector('#th-title')?.textContent?.includes('Reviewer')`, 15_000);

      const backToCards = async () => {
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(D)} } })`);
        await app.until(`document.querySelector('#th-title')?.textContent?.includes('Slice 3 cards') && !!${card(".crw-hit")}`, 15_000);
      };
      const helperFace = card(".crw-hit");
      const opened = (name) => `document.querySelector('#th-title')?.textContent?.includes(${J(name)}) && !document.querySelector('#th-title')?.textContent?.includes('Slice 3 cards')`;

      step("the keyboard: Tab reaches the helper's row, tinted, then its Copy ID; Enter opens its thread");
      await backToCards();
      // From the control just before the face in the page's order, a real Tab (CDP's keyboard), never a script's focus.
      const before = await app.run(`(() => {
        const face = ${helperFace};
        const all = [...document.querySelectorAll('button, a[href], input, textarea, select, summary, [tabindex]:not([tabindex="-1"])')].filter((e) => !e.disabled && e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden');
        const i = all.indexOf(face);
        if (i < 1) return null;
        all[i - 1].focus();
        return document.activeElement === all[i - 1];
      })()`);
      assert.equal(before, true, "a control before the face to Tab from");
      const tab = async () => {
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
      };
      await tab();
      // No ring (the owner's rule, no-focus-outline.css): the face is tinted one surface up, as with a mouse on it.
      const ring = await app.run(`(() => { const f = ${helperFace}; const s = getComputedStyle(f); const t = ${SURFACE(card(".crw-f"))}; return { on: document.activeElement === f, visible: f.matches(':focus-visible'), outline: s.outlineStyle, tinted: t.bg === t.control }; })()`);
      assert.deepEqual(ring, { on: true, visible: true, outline: "none", tinted: true }, `Tab lands on the face, tinted: ${J(ring)}`);
      for (const mode of ["ink", "paper"]) {
        await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
        await settled(app);
        await shoot(app, `${width}-${mode}-focus`);
      }
      await tab();
      assert.equal(await app.run(`document.activeElement?.matches('.cpi') && ${card(".crw-r")}.contains(document.activeElement) && document.activeElement.getClientRects().length > 0`), true, "the next Tab is the row's own Copy ID, drawn for the keyboard");
      await app.run(`${helperFace}.focus({ focusVisible: true })`);
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.until(opened("Workhorse"), 15_000);

      step("the helper's row: says its status's hover, and a real press on its status words opens its thread");
      await backToCards();
      const titles = await app.run(`(() => { const t = ${card(".crw-r")}.querySelector('.crw-s'); return { face: ${helperFace}.getAttribute('title'), status: t?.getAttribute('title') ?? null, tag: t?.tagName ?? null }; })()`);
      assert.ok(titles.tag === "TIME" && titles.status && titles.face === titles.status && /^Started /.test(titles.face), `the face says the status's hover: ${J(titles)}`);
      // Brought to the screen's middle by the wheel (a move on the face), then pressed on the middle of its status words.
      await press(app, helperFace, { self: true, move: true });
      const spotNow = () => app.run(`(() => { const r = ${card(".crw-r")}.querySelector('.crw-s').getBoundingClientRect(); const x = Math.round(r.left + r.width / 2), y = Math.round(r.top + r.height / 2); return { x, y, top: document.elementFromPoint(x, y) === ${helperFace} }; })()`);
      let spot = await spotNow();
      // The row's own middle may stand under the thread's head: wheeled out from under it, as a person would.
      for (let i = 0; i < 8 && !spot.top; i++) {
        await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: spot.x, y: Math.round(height / 2), deltaX: 0, deltaY: spot.y < height / 2 ? -80 : 80 });
        await new Promise((r) => setTimeout(r, 250));
        spot = await spotNow();
      }
      assert.equal(spot.top, true, `the status words let the press through to the row: ${J(spot)}`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: spot.x, y: spot.y, button: "none" });
      await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: spot.x, y: spot.y, button: "left", buttons: 1, clickCount: 1 });
      await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: spot.x, y: spot.y, button: "left", buttons: 0, clickCount: 1 });
      await app.until(opened("Workhorse"), 15_000);

      step("long words in a narrow pane: a long name and an unbroken URL stay in the words' column, never over the status");
      const LONG = "Fix the hub reconnect backoff timer";
      const NESTED = "Compare every reconnect in the last month of logs against the new backoff and write down which ones it would have saved";
      const URL_LINE = "Fetch https://docs.rs/tokio/latest/tokio/sync/struct.Notify.html";
      const longPieces = pieces.map((p) => (p.seq === 900005 ? { ...p, entry: { ...p.entry, subagent: { ...HARNESS_RUN, last: URL_LINE } } } : p));
      await app.run(`(window.__over[${J(W)}] = { ...window.__over[${J(W)}], title: ${J(LONG)} }, window.__over[${J(F)}] = { ...window.__over[${J(F)}], last_line: ${J(URL_LINE)} }, window.__over[${J(Q)}] = { ...window.__over[${J(Q)}], title: ${J(NESTED)}, last_line: ${J(URL_LINE)} }, window.__inject[${J(D)}] = ${J(longPieces)}, true)`);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(D)} } })`);
      await app.until(`!!${top(LONG)} && ${card(".hb.sab")}?.querySelector(':scope > .hb-bd > .hb-l')?.textContent === ${J(URL_LINE)} && !!${top("Failing helper")}`, 15_000).catch(async (e) => {
        throw new Error(`${e.message}\nthe cards show: ${J(await app.run(`[...document.querySelectorAll('.th :is(.hb, .crw-r)')].map((c) => c.textContent.slice(0, 120))`))}`);
      });
      for (const narrow of [false, true]) {
        await app.run(`(() => { document.getElementById('narrow-th')?.remove(); if (${narrow}) { const st = document.createElement('style'); st.id = 'narrow-th'; st.textContent = '.th{max-width:420px !important}'; document.head.appendChild(st); } return true; })()`);
        await new Promise((r) => setTimeout(r, 200));
        const tag = narrow ? `${width} in a 420px pane` : `${width}`;
        const inside = await app.run(INSIDE);
        if (narrow) assert.ok(inside.th <= 420.5, `${tag}: the pane is narrow: ${J(inside)}`);
        assert.ok(inside.cards >= 4 && inside.nested >= 4, `${tag}: ${J(inside)}`);
        assert.deepEqual({ over: inside.over, spill: inside.spill }, { over: [], spill: [] }, `${tag}: ${J(inside)}`);
        const floorsLong = await app.run(FLOORS);
        assert.deepEqual(floorsLong.overflow, [], `${tag}: ${J(floorsLong)}`);
        for (const mode of ["ink", "paper"]) {
          await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
          await new Promise((r) => setTimeout(r, 150));
          await app.run(`${top(LONG)}.scrollIntoView({ block: 'start' })`);
          await shoot(app, `${width}-${narrow ? "narrow" : "long"}-${mode}-cards`);
        }
      }
      await app.run(`(document.getElementById('narrow-th')?.remove(), true)`);

      const item = rows(app.hub, "item").find((i) => i.state === "open" && i.claim?.thread && i.outcome);
      assert.ok(item, "a seeded task a thread claimed");
      const worker = item.claim.thread;
      const proj = item.project;
      const mkIn = (title, parent) => rowId(cmd(app.hub, "thread.create", { project: proj, title, parent: { thread: parent, as: "helper" } }));

      step("a project's Discussion: one helper is a card with no head, named by its work, its role beside it; what it started too");
      const disc = await app.run(`__pill.the().send("thread.create", { project: ${J(proj)}, title: "Slice 3 discussion" }).answer`);
      assert.equal(disc.ok, true, J(disc));
      const DD = disc.output.row.id;
      const DH = mkIn("Discussion helper", DD);
      const DA = mkIn("Planner", DH);
      const DB = mkIn("Checker", DH);
      assert.ok(DH && DA && DB, "the discussion's helpers");
      const discPieces = [
        { seq: 900101, at, block: 900101, turn: { mark: "started", harness: "codex", model: "gpt-6-sol" } },
        { seq: 900102, at, block: 900102, entry: { kind: "helper", thread: DH, state: "running" } },
        { seq: 900103, at, block: 900103, open: true, entry: { kind: "action", label: "Agent: Map the release", state: "done", subagent: { id: "d0", task: "Map the release", steps: 3, state: "done", children: [{ id: "d1", task: "Read the changelog", state: "done", steps: 2 }] } } },
        { seq: 900104, at: at + 1000, block: 900104, turn: { mark: "ended", outcome: "completed" } },
      ];
      await app.run(`(Object.assign(window.__over, ${J({ [DH]: { state: "running", running_since: Date.now() - 2.5 * 60_000, turn: "trn_dh", last_line: "" } })}), window.__inject[${J(DD)}] = ${J(discPieces)}, true)`);
      await synced(app, DB);
      await app.run(`__pill.go({ project: ${J(proj)}, screen: { kind: "thread", id: ${J(DD)} } })`);
      await app.until(`!!document.querySelector('#th-title') && !!${card(".crw-r")} && !!${card(".hb.sab")}`, 20_000);
      await app.until(`(${rowNames(".crw-r > .hb-n > li > .hb-r")}).length === 2`, 15_000).catch(async (e) => {
        const seen = await app.run(`JSON.stringify({ hash: location.hash, cards: [...document.querySelectorAll('.th .crw-r')].map((c) => ({ text: c.textContent.slice(0, 160), state: c.dataset.state, rows: [...c.querySelectorAll(':scope > .hb-n > li > .hb-r')].map((b) => b.textContent.slice(0, 60)) })), kids: (__pill.the().list({ kind: 'thread', where: { 'parent.thread': ${J(DH)} } }) ?? []) })`);
        // The hub's own rows: the page's `row` lost these once `synced` let its watch go.
        const threads = rows(app.hub, "thread");
        const made = [DA, DB].map((k) => ((r) => r && { project: r.project, parent: r.parent, state: r.state })(threads.find((t) => t.id === k)));
        throw new Error(`${e.message}\nthe discussion shows: ${seen}\nthe hub made: ${J(made)}`);
      });
      const discCard = await app.run(`(() => { const c = ${card(".crw-r")}; return { head: !!document.querySelector('.th .crw-h'), label: c.closest('.crw').getAttribute('aria-label'), name: c.querySelector('.crw-n')?.textContent, who: c.querySelector('.crw-m:not(.crw-mo)')?.textContent, status: c.querySelector('.crw-s')?.textContent, line: c.querySelector('.crw-t')?.textContent ?? null, kids: [...c.querySelectorAll(':scope > .hb-n > li > .hb-r .hb-w')].map((w) => [w.querySelector('b').textContent, w.querySelector('.q')?.textContent ?? null]).sort(), harness: ${card(".hb.sab")}.querySelector(':scope > .hb-bd > .hb-w b')?.textContent, nested: [...${card(".hb.sab")}.querySelectorAll(':scope > .hb-n > li > .hb-r .hb-w b')].map((b) => b.textContent), turnMark: ${card(".hb.sab")}.querySelector(':scope > .pg use')?.getAttribute('href') ?? ${card(".hb.sab")}.querySelector(':scope > .pg')?.getAttribute('class') }; })()`);
      // Every one is in the project's Hive role: named by its work, the role beside it, never "Hive" three times.
      assert.deepEqual({ ...discCard, turnMark: undefined }, { head: false, label: "Helper", name: "Discussion helper", who: "Hive", status: "Running 2 min", line: null, kids: [["Checker", "Hive"], ["Planner", "Hive"]], harness: "Map the release", nested: ["Read the changelog"], turnMark: undefined });
      // The harness card wears its turn's harness (Codex here), not the discussion's.
      assert.match(String(discCard.turnMark), /codex/, J(discCard));
      for (const mode of ["ink", "paper"]) {
        await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
        await new Promise((r) => setTimeout(r, 150));
        const floors = await app.run(FLOORS);
        assert.deepEqual(floors, { overflow: [], small: [], dots: [], mid: [], orange: [], edge: [] }, `discussion ${width} ${mode}: ${J(floors)}`);
        await shoot(app, `${width}-${mode}-discussion`);
      }

      step("an Outcome task shows the roles its thread called, and the ones they called, a tap away");
      const tr = mkIn("Task reviewer", worker);
      const tt = mkIn("Task tester", tr);
      assert.ok(tr && tt, "the task's helpers");
      await app.run(`(Object.assign(window.__over, ${J({ [tr]: { state: "running", running_since: Date.now() - 4.5 * 60_000, turn: "trn_tr", last_line: "" } })}), true)`);
      await synced(app, tt);
      await app.run(`__pill.go({ project: ${J(proj)}, screen: { kind: "outcome", id: ${J(item.outcome)}, item: ${J(item.id)} } })`);
      // Wide, the task stands beside the outcome's list; on a phone it is the whole screen.
      const panel = `(document.querySelector('.pn.it') ?? document.querySelector('.main.s10e'))`;
      // U6-T: "Working on it" is a section of its own (`.tkwo`), the chain under its row.
      await app.until(`!!${panel}?.querySelector('.tkwo > .hb-n.tkn')`, 25_000);
      // The seed's worker may have helpers of its own: the chain made here is the reviewer, and the tester under it.
      // Made in a project with no role named, each is its Hive's: the role on its row, its title on the line under.
      const byTitle = (scope, title) => `[...${scope}].find((l) => l.querySelector(':scope > .hb-l')?.textContent === ${J(title)} || l.querySelector(':scope > .hb-r .hb-w b')?.textContent === ${J(title)})`;
      const reviewerLi = byTitle(`${panel}.querySelectorAll('.hb-n.tkn > li')`, "Task reviewer");
      const chainSaid = `(() => { const r = ${reviewerLi}; return r ? [...r.querySelectorAll(':scope > .hb-n > li')].flatMap((l) => [l.querySelector(':scope > .hb-l')?.textContent, l.querySelector(':scope > .hb-r .hb-w b')?.textContent]) : null; })()`;
      await app.until(`(${chainSaid})?.includes('Task tester')`, 15_000).catch(async (e) => {
        throw new Error(`${e.message}\nthe task shows: ${J(await app.run(`[...${panel}.querySelectorAll('.hb-n.tkn li')].map((l) => l.textContent)`))}`);
      });
      assert.equal(await app.run(`${panel}.querySelector('.hb-n.tkn').closest('.tkwo')?.querySelector(':scope > h3')?.textContent`), "Working on it");
      assert.equal(await app.run(`${reviewerLi}.querySelector(':scope > .hb-r .rt')?.textContent`), "Running 4 min");
      // Its state is the row's plain words, never the task screen's tag.
      assert.equal(await app.run(`getComputedStyle(${reviewerLi}.querySelector(':scope > .hb-r .rt')).backgroundColor`), "rgba(0, 0, 0, 0)");
      // The task screen is outside board 9a's scope: its rows still draw as the thread's do, a row of mark, words and state.
      assert.deepEqual(await app.run(`[...${panel}.querySelectorAll('.hb-n.tkn .hb-r')].map((b) => getComputedStyle(b).display + ' ' + getComputedStyle(b).gridTemplateColumns.split(' ').length)`).then((v) => [...new Set(v)]), ["grid 3"]);
      for (const mode of ["ink", "paper"]) {
        await app.run(`(() => { document.querySelector('.pd')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
        await new Promise((r) => setTimeout(r, 150));
        const floors = await app.run(FLOORS);
        assert.deepEqual(floors, { overflow: [], small: [], dots: [], mid: [], orange: [], edge: [] }, `task ${width} ${mode}: ${J(floors)}`);
        await shoot(app, `${width}-${mode}-task`);
      }
      await app.run(`${byTitle(`${panel}.querySelectorAll('.hb-n.tkn li')`, "Task tester")}.querySelector(':scope > .hb-r').click()`);
      await app.until(`document.querySelector('#th-title')?.textContent?.includes('Task tester')`, 15_000);

      const errors = app.said.filter((s) => s.level === "error");
      assert.deepEqual(errors, [], `no console errors: ${J(errors)}`);
    } finally {
      await app.close();
    }
  });
}
