// Long and many-lined outcomes and tasks (B70): an outcome title written over two lines and long enough to wrap, a
// 4,500-character Markdown statement with a long unbroken ID and address in it, and tasks whose titles wrap and break
// lines beside their repo, part, who has them or what they wait on, and how many wait behind them, with a
// 5,000-character brief. On a wide screen, an iPad by touch (split view and portrait) and a phone (touch), none of it
// widens the page, no part of a row covers another, headers keep their controls on the first line, and long words fold
// under Show more.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const must = (hub, name, args) => {
  const r = cmd(hub, name, args);
  assert.ok(r.ok !== false && !r.error, `${name}: ${J(r).slice(0, 400)}`);
  return r;
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** `get()` once `done` holds of it, or the last value seen after `timeoutMs`, so an assertion on it still shows what was there. */
async function settle(get, done, timeoutMs = 10_000) {
  const end = Date.now() + timeoutMs;
  for (;;) {
    const v = await get();
    if (done(v) || Date.now() >= end) return v;
    await new Promise((r) => setTimeout(r, 75));
  }
}
/** The outcome's title on the hub once it reads `expected`: the page draws a rename before the hub has it. */
const waitForHubTitle = (hub, id, expected, timeoutMs) => settle(() => rows(hub, "outcome").find((o) => o.id === id)?.title, (t) => t === expected, timeoutMs);

const TOKEN = "out_01M98ZQXW4K7T2B9F3H6J8N0P5R7V9X1Z3B5D7F9H1K3M5Q7S9U1W3Y5A7C9E1G3";
const LINK = "https://example.com/a/very/long/path/that/never/breaks/on/its/own/because/it/has/no/spaces/anywhere/in/it/at/all";
const TITLE = "Ship the multi-line outcome layout so every long title, statement and task reads cleanly on every screen\nSecond line of the title: nothing overflows";
const LATER = "A parked outcome with a long name that wraps onto a second line in the one outcome list, its Later tag beside it";
const EMPTY = "A parked outcome with no open tasks and a long title that wraps\nSecond line of its title, with its statement open below";
const T1 = "Make every task row read cleanly when its title is far longer than the row is wide, as real agents write them\nand when it breaks onto a second line";
const T2 = `Stuck task with a long unbroken token ${TOKEN} in its title`;
const T3 = "Waits on the long task above, so its second line names that long title";
const REASON = `The staging hub refuses the migration because the snapshot it restores from was taken before the schema change; ${TOKEN} needs a fresh snapshot first.`;

function statement() {
  const parts = ["## Goal", `Every outcome, task and statement reads cleanly at any length. The tracking ID is ${TOKEN} and the spec is at ${LINK}.`, "**Priority:** high", ""];
  let i = 1;
  while (parts.join("\n").length < 4500) {
    parts.push(`### Part ${i}`, `- A point about \`grid-template-columns: minmax(0, 1fr)\` and why it matters, number ${i}.`, `- Another point, with **bold** words and a link to ${LINK}.`, `Paragraph ${i}: long descriptions push tasks below the fold unless they fold, so this one goes on for a while to be sure it is long.`, "");
    i++;
  }
  return parts.join("\n");
}
const BODY = (() => {
  const parts = ["## What to do", `Fix the rows. Reference: ${TOKEN}.`, ""];
  for (let i = 1; parts.join("\n").length < 5000; i++) parts.push(`${i}. Step ${i}: check \`.ar\` at 390, 768 and 1440 wide, with a long address ${LINK}.`, "");
  return parts.join("\n");
})();

/** The torture fixtures, in the lean seed's project. */
function seed(app) {
  const base = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
  assert.ok(base, "the lean seed's outcome");
  const project = base.project;
  must(app.hub, "outcome.create", { project, title: TITLE });
  const outcome = rows(app.hub, "outcome").find((o) => o.title === TITLE);
  must(app.hub, "outcome.state", { outcome: outcome.id, text: statement() });
  // Another outcome's long statement: moving to it shows its own folded.
  must(app.hub, "outcome.state", { outcome: base.id, text: statement() });
  must(app.hub, "outcome.create", { project, parent: outcome.id, title: "A part with a long name for its tag on the row" });
  const part = rows(app.hub, "outcome").find((o) => o.parent === outcome.id);
  // The part's own long statement: opened, its header (the outcome it is in, over its title) stays clear of it.
  must(app.hub, "outcome.state", { outcome: part.id, text: statement() });
  must(app.hub, "outcome.create", { project, title: LATER });
  const later = rows(app.hub, "outcome").find((o) => o.title === LATER);
  must(app.hub, "outcome.park", { outcome: later.id, wake: Date.now() + 7 * 24 * 3600_000 });
  // Parked, no tasks at all: no counts to show, a two-line title over a long statement.
  must(app.hub, "outcome.create", { project, title: EMPTY });
  const empty = rows(app.hub, "outcome").find((o) => o.title === EMPTY);
  must(app.hub, "outcome.state", { outcome: empty.id, text: statement() });
  must(app.hub, "outcome.park", { outcome: empty.id, wake: Date.now() + 7 * 24 * 3600_000 });
  // A repository for the task's repo badge, through a Git account signed in on the stand-in node.
  const node = rows(app.hub, "node").find((n) => !n.revoked);
  must(app.hub, "git_account.add", { forge: "github", host: "github.com", login: "lint", sign_in: { kind: "cli", node: node.id, program: "gh" } });
  const account = rows(app.hub, "git_account")[0];
  const REPO = "pill-tech/a-repository-with-a-long-name";
  must(app.hub, "project.set_repos", { project, repos: [{ repo: REPO, git_account: account.id }] });
  const file = (title, extra = {}) => must(app.hub, "item.file", { project, outcome: outcome.id, title, closes_on: { kind: "manual" }, ...extra }).result.output.item;
  const t1 = file(T1, { outcome: part.id, body: BODY, repo: REPO, holder: { kind: "agent" } });
  const t2 = file(T2);
  must(app.hub, "item.stuck", { item: t2, reason: REASON });
  const t3 = file(T3);
  must(app.hub, "item.wait", { item: t3, on: [{ on: { kind: "item", item: t1 } }] });
  return { project, outcome: outcome.id, base: base.id, part: part.id, empty: empty.id, t1, t2, t3 };
}

// ------------------------------------------------------------------ page code

/** Opens a menu by its trigger and picks the item with these words. */
/**
 * Clicks a menu's trigger, then its item with these words: true, or the menu's words when the item never shows. Waited
 * on from here, never by a loop awaiting in the page (the protocol drops a page promise it collects: "Promise was
 * collected").
 */
async function pick(app, trigger, words) {
  await app.run(`(document.querySelector(${J(trigger)}).click(), true)`);
  const item = `[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === ${J(words)})`;
  const ok = await app.until(`(() => { const mi = ${item}; if (!mi) return false; mi.click(); return true; })()`, 5_000).then(() => true, () => false);
  return ok || app.run(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].map((m) => m.textContent.trim())`);
}

/** Nothing on the page is wider than the window, and the main column never scrolls sideways. */
const fits = `(() => {
  const m = document.querySelector('.main');
  return { page: document.documentElement.scrollWidth <= innerWidth + 0.5, main: m.scrollWidth <= m.clientWidth + 0.5 };
})()`;

/** Every group open, every waiting kind too. */
const openAll = `(async () => {
  for (const b of document.querySelectorAll('.main .gp .fw[aria-expanded=false], .main .wg > .fold[aria-expanded=false]')) { b.click(); await new Promise((r) => setTimeout(r, 30)); }
  return document.querySelectorAll('.main .ar.ot').length;
})()`;

/** Each task row: what overlaps what, the title's share of the row, and whether the row scrolls sideways. */
const taskRows = `(() => {
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; };
  const hit = (a, b) => Math.min(a.r, b.r) - Math.max(a.l, b.l) > 0.5 && Math.min(a.b, b.b) - Math.max(a.t, b.t) > 0.5;
  return [...document.querySelectorAll('.main .al > li.cpw')].filter((li) => li.querySelector(':scope > .ar.ot')).map((li) => {
    const ar = li.querySelector(':scope > .ar');
    const parts = ['.l1', '.l2', '.bn', '.trepo', '.ptg', '.exl-c'].flatMap((s) => [...ar.querySelectorAll(s)].map((e) => [s, e]));
    const cp = li.querySelector(':scope > .cpr');
    if (cp) parts.push(['.cpr', cp]);
    const shown = parts.map(([s, e]) => [s, box(e)]).filter(([, b]) => b.w > 0.5 && b.h > 0.5);
    const over = [];
    for (let i = 0; i < shown.length; i++) for (let j = i + 1; j < shown.length; j++) if (hit(shown[i][1], shown[j][1])) over.push(shown[i][0] + ' x ' + shown[j][0]);
    const row = box(li), a = box(ar), l1 = box(ar.querySelector('.l1'));
    const l2 = ar.querySelector('.l2');
    // A phone hides a row's copy (display none, no box): the header and More copy there.
    const cpb = cp && box(cp).w > 0.5 ? box(cp) : null;
    return {
      title: ar.querySelector('.l1').textContent,
      over,
      share: l1.w / row.w,
      l1h: l1.h,
      l2h: l2 ? box(l2).h : 0,
      lh: l2 ? parseFloat(getComputedStyle(l2).lineHeight) : 0,
      sideways: ar.scrollWidth > ar.clientWidth + 0.5,
      inside: a.l >= row.l - 0.5 && a.r <= row.r + 0.5,
      copyTop: cpb ? cpb.t - row.t : null,
      shown: shown.map(([s]) => s),
      // Where each part sits in the row (start, top, width), for a failure to say.
      at: shown.map(([s, b]) => [s, Math.round(b.l - row.l), Math.round(b.t - row.t), Math.round(b.w)]).concat([['row', Math.round(row.w), Math.round(row.h)]]),
    };
  });
})()`;

/**
 * A header's controls: each one's top against the title's, its middle against the middle of the title's first line
 * (`mids`: a finger's 44px button is drawn 6px past the 32px line above and below, tablet-touch.css, so its top sits
 * above the title's while its middle stays on that line), and whether any overlaps the title.
 */
const header = (sel, title, controls) => `(() => {
  const h = document.querySelector(${J(sel)});
  if (!h) return null;
  const te = h.querySelector(${J(title)});
  const t = te.getBoundingClientRect();
  const ts = getComputedStyle(te);
  const lh = parseFloat(ts.lineHeight) || parseFloat(ts.fontSize) * 1.2;
  const mid = t.top + parseFloat(ts.borderTopWidth) + parseFloat(ts.paddingTop) + lh / 2;
  const cs = [...h.querySelectorAll(${J(controls)})].map((e) => e.getBoundingClientRect()).filter((r) => r.width > 0.5 && r.height > 0.5);
  return {
    lines: Math.round(t.height),
    tops: cs.map((r) => Math.round(r.top - t.top)),
    mids: cs.map((r) => Math.round((r.top + r.height / 2 - mid) * 10) / 10),
    over: cs.some((r) => Math.min(r.right, t.right) - Math.max(r.left, t.left) > 0.5 && Math.min(r.bottom, t.bottom) - Math.max(r.top, t.top) > 0.5),
    sideways: h.scrollWidth > h.clientWidth + 0.5,
    out: cs.some((r) => r.right > innerWidth + 0.5),
  };
})()`;

/** A folding text (`.stm`, `.ibd`): long or not, open or not, the height it shows, and its toggle. */
const fold = (sel) => `(() => {
  const f = document.querySelector(${J(sel)});
  if (!f) return null;
  const b = f.querySelector(':scope > .ltxm');
  return {
    long: f.hasAttribute('data-long'),
    open: f.hasAttribute('data-open'),
    shown: Math.round(f.querySelector('.ltxb').getBoundingClientRect().height),
    md: !!f.querySelector('.pz-w [data-markdown=li]') && !!f.querySelector('.pz-w :is([data-markdown=h2],[data-markdown=h3])'),
    toggle: b ? { words: b.textContent, expanded: b.getAttribute('aria-expanded'), h: Math.round(b.getBoundingClientRect().height) } : null,
    sideways: f.scrollWidth > f.clientWidth + 0.5,
  };
})()`;

/** The project page's outcome rows: counts in one column and on the first line, the copy clear of them. */
const projectRows = `(() => {
  const ol = [...document.querySelectorAll('.main .gl-ro')].map((li) => {
    const or = li.querySelector(':scope > .gl-oc');
    const on = or.querySelector('.gl-on').getBoundingClientRect();
    const cells = [...or.querySelectorAll(':scope > :is(.gl-of,.gl-st)')].map((c) => c.getBoundingClientRect());
    const box = li.querySelector(':scope > .cpr')?.getBoundingClientRect(), cp = box && box.width > 0 ? box : null;
    const hit = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 0.5 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 0.5;
    const t = or.querySelector('.gl-t').getBoundingClientRect();
    const tag = or.querySelector('.gl-tag')?.getBoundingClientRect() ?? null;
    return {
      name: or.querySelector('.gl-t').textContent,
      tag: or.querySelector('.gl-tag')?.textContent ?? null,
      // The quiet tag on the name's first line, clear of the name, the counts and the copy.
      tagClear: !tag || (!hit(tag, t) && !cells.some((c) => c.width > 0 && hit(tag, c)) && !(cp && hit(tag, cp)) && Math.abs(tag.top - t.top) <= 4),
      lines: Math.round(on.height / 20),
      // One with nothing open says no count.
      count: cells[0]?.left ?? null,
      under: cells[0] ? cells[0].top >= on.bottom : null,
      // Beside the name, on its first line; in a narrow pane (under 440px) the count goes under the name instead.
      firstLine: cells.map((c) => (c.top >= on.bottom ? 0 : Math.abs(c.top - on.top))),
      covered: !!cp && (cells.some((c) => c.width > 0 && hit(c, cp)) || hit(on, cp)),
      copyTop: cp ? Math.round(cp.top - li.getBoundingClientRect().top) : null,
    };
  });
  return { ol, fold: document.querySelectorAll('.main .gl .fold, #pj-later').length };
})()`;

/**
 * The outcome's header over its open statement, where the statement makes `.main` scroll: a scrolling grid of definite
 * height sizes an `auto` row whose item has a `min-height` to that min-height (CSS Grid §11.5), so the header stayed
 * 32px tall and its wrapped title and counts drew over the statement's first heading. `head` is the header (`.mh.omh`
 * wide, `.pgh` on a phone, where the counts sit below it in `.main`), `up` the trail over the title.
 */
const clearance = (head) => `(() => {
  const m = document.querySelector('.main');
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return r.width > 0.5 && r.height > 0.5 ? { t: r.top, b: r.bottom } : null; };
  // What a box holds past its own edge (a collapsed row shrinks the box, not what is in it).
  const spills = (e) => !!e && e.scrollHeight > e.clientHeight + 0.5;
  const h = document.querySelector(${J(head)});
  const c = document.querySelector('.main .cnt');
  const stm = document.querySelector('.main .stm');
  const first = stm.querySelector('.pz-w :is([data-markdown=h2],[data-markdown=h3],p,ul,ol)');
  return {
    scrolls: m.scrollHeight > m.clientHeight + 0.5,
    head: box(h),
    h1: box(h.querySelector('h1')),
    headSpill: spills(h),
    cnt: box(c),
    cntSpill: spills(c),
    cntLast: box(c?.querySelector(':scope > li:last-child')),
    cntIn: !!h.querySelector(':scope > .cnt'),
    up: box(document.querySelector('.main nav.u-cr')),
    stm: box(stm),
    first: box(first),
  };
})()`;

/** The header holds its title (and, wide, its counts), and the statement and its first heading start 8px or more below all of it. */
function clear(g, at) {
  const ok = (cond, why) => assert.ok(cond, `${why}: ${J(g)} ${at}`);
  ok(g.scrolls, "the open statement makes the page scroll");
  ok(g.head && g.h1 && g.stm && g.first, "header, title, statement and its first block drawn");
  ok(g.head.b >= g.h1.b - 0.5, "the header keeps its wrapped title inside it");
  ok(!g.headSpill && !g.cntSpill, "nothing spills out of the header or the counts");
  if (g.cnt && g.cntLast) ok(g.cnt.b >= g.cntLast.b - 0.5, "the counts hold their last count");
  if (g.cnt && g.cntIn) ok(g.head.b >= g.cnt.b - 0.5, "the header keeps its counts inside it");
  if (g.up) ok(g.up.b <= g.h1.t + 0.5, "the trail over the title");
  const above = Math.max(g.head.b, g.h1.b, g.cnt?.b ?? -Infinity, g.cntLast?.b ?? -Infinity);
  ok(g.stm.t >= above + 8, "the statement starts clear below the title and counts");
  ok(g.first.t >= above + 8, "its first heading starts clear below the title and counts");
  for (const k of ["head", "h1", "cnt", "up"]) if (g[k]) ok(Math.min(g[k].b, g.stm.b) - Math.max(g[k].t, g.stm.t) <= 0, `nothing of ${k} over the statement`);
}

// ------------------------------------------------------------------ the run, per screen

async function projectPage(app, s, go, at) {
  await go({ kind: "none" });
  await app.until(`[...document.querySelectorAll('.main .gl-ro .gl-on')].some((e) => e.textContent.startsWith('Ship the multi-line'))`, 15_000);
  await app.until(`!!document.querySelector('.main .gl-ro .gl-tag')`);
  assert.deepEqual(await app.run(fits), { page: true, main: true }, `project page fits: ${at}`);
  const pr = await app.run(projectRows);
  const mine = pr.ol.find((r) => r.name.startsWith("Ship the multi-line"));
  assert.ok(mine, J(pr));
  assert.ok(mine.name.includes("\n"), "the title's own line break is kept");
  assert.ok(mine.lines >= 2 && mine.lines <= 4, `a long name in two to four lines: ${J(mine)} ${at}`);
  const [counted] = pr.ol.filter((r) => r.count !== null);
  assert.ok(counted, `an outcome with a count: ${J(pr.ol)} ${at}`);
  for (const r of pr.ol) {
    // Beside the names the counts stand in one column; under them (a narrow pane) every row's are.
    if (r.count !== null) assert.equal(r.under, counted.under, `every count beside its name, or every one under it: ${J(r)} ${at}`);
    if (r.count !== null && !r.under) assert.ok(Math.abs(r.count - counted.count) <= 1, `the counts in one column: ${J(r)} ${at}`);
    assert.ok(r.firstLine.every((d) => d <= 2), `counts on the name's first line, or under it: ${J(r)} ${at}`);
    assert.equal(r.covered, false, `the row's copy covers nothing: ${J(r)} ${at}`);
    if (r.copyTop !== null) assert.ok(r.copyTop <= 4, `the copy on the first line: ${J(r)} ${at}`);
  }
  // Later's outcomes are rows of the same list: counts in the same column, a quiet tag clear of all of it.
  const later = pr.ol.filter((r) => r.tag === "Later");
  assert.equal(pr.fold, 0, `no Later fold: ${at}`);
  assert.ok(later.length >= 1 && later.some((r) => r.name === LATER || r.name.startsWith("A parked outcome with a long name")), `the parked outcomes in the one list: ${J(pr.ol)} ${at}`);
  for (const r of later) assert.ok(r.tagClear, `Later's tag clear of its name, counts and copy: ${J(r)} ${at}`);
}

async function check(app, w, { phone = false } = {}) {
  const at = `${w}px`;
  const s = seed(app);
  const go = (screen) => app.run(`__pill.go({ project: ${J(s.project)}, screen: ${J(screen)} })`);

  // The project page: the long name in full (two to four lines), its count on its first line. A
  // phone never draws it (screen `none` opens the drawer, App.tsx), so it is measured wide and on an iPad by touch.
  if (!phone) await projectPage(app, s, go, at);

  // The outcome: its header, its statement folded, its tasks in sight.
  await go({ kind: "outcome", id: s.outcome });
  await app.until(`(document.querySelector('.main h1')?.textContent ?? '').startsWith('Ship the multi-line')`, 15_000);
  await app.until(`document.querySelector('.main .stm')?.hasAttribute('data-long')`);
  const head = phone ? await app.run(header(".main .pgh", "h1", ":scope > :is(.ib,.cpi,.omb)")) : await app.run(header(".main .mh.omh", "h1", ":scope > :is(.ib,.cpi,.omb,.srch)"));
  assert.ok(head && head.lines >= 2 * 26 - 1, `the title wraps in its own column: ${J(head)} ${at}`);
  assert.equal(head.over, false, `no control over the title: ${J(head)} ${at}`);
  assert.equal(head.sideways || head.out, false, `the header fits: ${J(head)} ${at}`);
  // On the title's first line: those that start by it (Find, under 480px of pane, takes a row of its own below), each
  // centred on that line, as a finger's 44px button is too though it starts 6px above the title.
  const first = head.tops.map((t, i) => [t, head.mids[i]]).filter(([t]) => t < 40);
  // A phone's stand on the row over the title, with the trail: on its middle.
  const row = phone ? await app.run(`(() => { const m = (e) => { const r = e.getBoundingClientRect(); return (r.top + r.bottom) / 2; }; const h = document.querySelector('.main .pgh'), up = h.querySelector('nav.u-cr'); return up && { up: m(up), title: h.querySelector('h1').getBoundingClientRect().top, tools: [...h.querySelectorAll(':scope > :is(.ib,.cpi,.omb)')].filter((e) => e.getClientRects().length).map(m) }; })()`) : null;
  if (phone) assert.ok(row && row.tools.length >= 2 && row.tools.every((y) => Math.abs(y - row.up) <= 2 && y < row.title), `the controls on the trail's line, over the title: ${J(row)} ${at}`);
  else assert.ok(first.length >= 2 && first.every(([, m]) => Math.abs(m) <= 2), `controls on the title's first line: ${J(head)} ${at}`);
  let st = await app.run(fold(".main .stm"));
  assert.deepEqual({ long: st.long, open: st.open, md: st.md, sideways: st.sideways }, { long: true, open: false, md: true, sideways: false }, `statement: ${J(st)} ${at}`);
  assert.ok(st.shown <= 145, `folded to a few lines: ${J(st)} ${at}`);
  assert.deepEqual([st.toggle?.words, st.toggle?.expanded], ["Show more", "false"]);
  if (phone) assert.ok(st.toggle.h >= 44, `a 44px toggle on a phone: ${J(st)}`);
  // The tasks come in their own page, after the header and statement are drawn.
  await app.until(`!!document.querySelector('.main .ng')`, 15_000);
  assert.ok(await app.run(`document.querySelector('.main .ng').getBoundingClientRect().top < innerHeight`), `the tasks start above the fold: ${at}`);
  assert.deepEqual(await app.run(fits), { page: true, main: true }, `outcome page fits: ${at}`);
  await app.run(`document.querySelector('.main .stm > .ltxm').click()`);
  await app.until(`document.querySelector('.main .stm')?.hasAttribute('data-open')`);
  st = await app.run(fold(".main .stm"));
  assert.ok(st.shown > 400 && st.toggle.words === "Show less" && st.toggle.expanded === "true", `open: ${J(st)} ${at}`);
  const headSel = phone ? ".main .pgh" : ".main .mh.omh";
  const g = await app.run(clearance(headSel));
  assert.ok(g.cnt, `this outcome shows its counts: ${J(g)} ${at}`);
  clear(g, `open statement ${at}`);
  assert.deepEqual(await app.run(fits), { page: true, main: true }, `the whole statement fits too: ${at}`);
  await app.run(`document.querySelector('.main .stm > .ltxm').click()`);
  await app.until(`!document.querySelector('.main .stm')?.hasAttribute('data-open')`);
  assert.ok((await app.run(fold(".main .stm"))).shown <= 145, `folded again: ${at}`);

  // Its task rows: nothing over anything, the title with room, its copy on the first line (none on a phone).
  const shown = await settle(() => app.run(openAll), (n) => n >= 3, 15_000);
  assert.ok(shown >= 3, `all three tasks shown: ${shown} ${at}`);
  await app.until(`[...document.querySelectorAll('.main .ar.ot .trepo')].length > 0 && [...document.querySelectorAll('.main .ar.ot .ptg')].length > 0 && [...document.querySelectorAll('.main .ar.ot .bn')].length > 0`);
  const tr = await app.run(taskRows);
  for (const r of tr) {
    assert.deepEqual(r.over, [], `nothing in a row covers anything: ${J(r)} ${at}`);
    assert.equal(r.sideways, false, `a row never scrolls sideways: ${J(r)} ${at}`);
    assert.equal(r.inside, true, J(r));
    if (phone) assert.equal(r.copyTop, null, `a phone's task row has no copy of its own: ${J(r)} ${at}`);
    else assert.ok(r.copyTop !== null && r.copyTop <= 8, `the copy on the first line: ${J(r)} ${at}`);
    if (w <= 600) assert.ok(r.share >= 0.6, `the title keeps most of the row: ${J(r)} ${at}`);
  }
  const long = tr.find((r) => r.title.startsWith("Make every task row"));
  assert.ok(long && long.l1h >= 39, `the long title wraps: ${J(long)}`);
  assert.ok(long.shown.includes(".trepo") && long.shown.includes(".ptg") && long.shown.includes(".bn"), `its repo, part and count show: ${J(long)}`);
  const waits = tr.find((r) => r.title === T3);
  assert.ok(waits?.shown.includes(".l2"), `what it waits on shows: ${J(waits)} ${at}`);
  const stuck = tr.find((r) => r.title.startsWith("Stuck task"));
  assert.ok(stuck?.shown.includes(".l2"), `why it is stuck shows: ${J(stuck)} ${at}`);
  assert.ok(stuck.lh > 0 && stuck.l2h >= 2 * stuck.lh - 1, `a long reason wraps under its clamp, not one clipped line: ${J(stuck)} ${at}`);
  assert.deepEqual(await app.run(fits), { page: true, main: true }, `task rows fit: ${at}`);

  // The long task, open: its title wraps beside its controls, its brief folds, and folds again for another task.
  await go({ kind: "outcome", id: s.outcome, item: s.t1 });
  await app.until(`!!document.querySelector('.main .ibd[data-long]')`, 15_000);
  if (phone) {
    // The bar names the screen ("Task", 7.10) and keeps its controls on its line; the task's own title wraps under it.
    assert.equal(await app.run(`document.querySelector('.main .pgh .who h1')?.textContent`), "Task");
    const bar = await app.run(header(".main .pgh", ".who h1", ":scope > :is(.ib,.cpi,.mw)"));
    assert.ok(!bar.over && !bar.sideways && !bar.out, `the task's bar: ${J(bar)} ${at}`);
    assert.ok(bar.tops.filter((t) => t < 40).length >= 2 && bar.tops.filter((t) => t < 40).every((t) => Math.abs(t) <= 4), `controls on its first line: ${J(bar)} ${at}`);
    const th = await app.run(header(".main .itm .ih", ".itt", ":scope > :is(.ib,.cpi,.mw)"));
    assert.ok(th.lines >= 2 * 20 - 1 && !th.over && !th.sideways && !th.out, `the task's title: ${J(th)} ${at}`);
  } else {
    const wide = await app.run(`getComputedStyle(document.querySelector('.sp > .ls')).display !== 'none'`);
    const th = wide ? await app.run(header(".main .itm .ih", ".itt", ":scope > :is(.ib,.cpi,.mw)")) : await app.run(header(".main .mh.omh", "h1", ":scope > :is(.ib,.cpi,.omb)"));
    assert.ok(th.lines >= 2 * 20 - 1 && !th.over && !th.sideways && !th.out, `the task's header: ${J(th)} ${at}`);
    assert.ok(th.tops.filter((t) => t < 40).every((t) => Math.abs(t) <= 8), `controls on its first line: ${J(th)} ${at}`);
  }
  let bd = await app.run(fold(".main .ibd"));
  assert.ok(bd.long && !bd.open && bd.md && !bd.sideways && bd.shown <= 145 && bd.toggle?.words === "Show more", `brief folded: ${J(bd)} ${at}`);
  await app.run(`document.querySelector('.main .ibd > .ltxm').click()`);
  await app.until(`document.querySelector('.main .ibd')?.hasAttribute('data-open')`);
  bd = await app.run(fold(".main .ibd"));
  assert.ok(bd.shown > 400 && bd.toggle.words === "Show less", `brief open: ${J(bd)} ${at}`);
  assert.deepEqual(await app.run(fits), { page: true, main: true }, `the open task fits: ${at}`);
  await go({ kind: "outcome", id: s.outcome, item: s.t2 });
  await app.until(`!!document.querySelector('.main .itm .why')`, 15_000);
  assert.deepEqual(await app.run(fits), { page: true, main: true }, `the stuck task fits: ${at}`);
  await go({ kind: "outcome", id: s.outcome, item: s.t1 });
  await app.until(`!!document.querySelector('.main .ibd[data-long]')`, 15_000);
  assert.equal((await app.run(fold(".main .ibd"))).open, false, `another task and back: folded again ${at}`);

  // Another outcome's statement starts folded, though the last one was opened.
  await go({ kind: "outcome", id: s.outcome });
  await app.until(`document.querySelector('.main .stm')?.hasAttribute('data-long')`, 15_000);
  await app.run(`document.querySelector('.main .stm > .ltxm').click()`);
  await app.until(`document.querySelector('.main .stm')?.hasAttribute('data-open')`);
  await go({ kind: "outcome", id: s.base });
  await app.until(`document.querySelector('.main h1')?.textContent === 'Companion app v1' && document.querySelector('.main .stm')?.hasAttribute('data-long')`, 15_000);
  assert.equal((await app.run(fold(".main .stm"))).open, false, `another outcome: folded ${at}`);

  // A parked outcome with no tasks: no empty counts list, and its two-line title clear of its open statement.
  await go({ kind: "outcome", id: s.empty });
  await app.until(`(document.querySelector('.main h1')?.textContent ?? '').startsWith('A parked outcome with no open tasks') && document.querySelector('.main .stm')?.hasAttribute('data-long')`, 15_000);
  assert.equal(await app.run(`document.querySelectorAll('.main .cnt').length`), 0, `no counts list without open tasks: ${at}`);
  await app.run(`document.querySelector('.main .stm > .ltxm').click()`);
  await app.until(`document.querySelector('.main .stm')?.hasAttribute('data-open')`);
  const ge = await app.run(clearance(headSel));
  assert.ok(ge.h1 && ge.h1.b - ge.h1.t >= 2 * 20 - 1, `its title wraps to two lines: ${J(ge)} ${at}`);
  clear(ge, `no tasks, open statement ${at}`);

  // A part of an outcome: the outcome it is in (its trail) and counts, then its open statement, clear of each other.
  await go({ kind: "outcome", id: s.part });
  await app.until(`(document.querySelector('.main h1')?.textContent ?? '').startsWith('A part with a long name') && document.querySelector('.main .stm')?.hasAttribute('data-long') && !!document.querySelector('.main nav.u-cr') && !!document.querySelector('.main .cnt li')`, 15_000);
  await app.run(`document.querySelector('.main .stm > .ltxm').click()`);
  await app.until(`document.querySelector('.main .stm')?.hasAttribute('data-open')`);
  const gp = await app.run(clearance(headSel));
  assert.ok(gp.up && gp.cnt, `a part shows what it is part of and its counts: ${J(gp)} ${at}`);
  clear(gp, `a part, open statement ${at}`);

  // Rename: the title's two lines in a two-row box, saved with Ctrl+Enter as two lines, never run together.
  await go({ kind: "outcome", id: s.outcome });
  await app.until(`(document.querySelector('.main h1')?.textContent ?? '').startsWith('Ship the multi-line')`, 15_000);
  const rename = async () => {
    assert.equal(await pick(app, ".main .omb", "Rename"), true, `Rename in the menu: ${at}`);
    await app.until(`!!document.querySelector('.main .omf textarea.omt')`);
  };
  await rename();
  const box = await app.run(`(() => { const t = document.querySelector('.main .omf textarea.omt'); return { value: t.value, rows: t.rows, h: t.getBoundingClientRect().height, label: t.getAttribute('aria-label'), wide: document.documentElement.scrollWidth <= innerWidth + 0.5 }; })()`);
  assert.deepEqual([box.value, box.rows, box.label, box.wide], [TITLE, 2, "Rename outcome", true], `the box holds both lines: ${J(box)} ${at}`);
  assert.ok(box.h >= 56 - 0.5, `two lines tall at least: ${J(box)} ${at}`);
  const RENAMED = "Renamed first line of a long outcome title\nand its second line";
  await app.run(`(() => {
    const t = document.querySelector('.main .omf textarea.omt');
    t.value = '  Renamed first line of a long outcome title  \\n\\n  and its second line ';
    t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }));
  })()`);
  await app.until(`!document.querySelector('.main .omf')`);
  await app.until(`(document.querySelector('.main h1')?.textContent ?? '').startsWith('Renamed first line')`, 15_000);
  assert.equal(await waitForHubTitle(app.hub, s.outcome, RENAMED), RENAMED, `saved as two trimmed lines: ${at}`);
  assert.ok(await app.run(`(document.querySelector('.main h1').textContent).includes('title\\nand its')`), `drawn as two lines: ${at}`);
  await rename();
  await app.run(`document.querySelector('.main .omf textarea.omt').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`);
  await app.until(`!document.querySelector('.main .omf')`);
  assert.equal(rows(app.hub, "outcome").find((o) => o.id === s.outcome).title, RENAMED, `Escape keeps the title: ${at}`);
}

test("long and many-lined outcomes and tasks on a wide screen (1440)", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await check(app, 1440);
  } finally {
    await app.close();
  }
});

test("long and many-lined outcomes and tasks on an iPad split view (768, touch)", async (t) => {
  const app = await openApp({ width: 768, height: 1024, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await check(app, 768);
  } finally {
    await app.close();
  }
});

test("long and many-lined outcomes and tasks on an iPad in portrait (834, touch)", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await check(app, 834);
  } finally {
    await app.close();
  }
});

test("long and many-lined outcomes and tasks on a phone (390, touch)", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await check(app, 390, { phone: true });
  } finally {
    await app.close();
  }
});
