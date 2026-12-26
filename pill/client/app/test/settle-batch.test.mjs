// Settling many threads at once (#20442): a settle's toast, Option C, and the sweep over the rows.
//
// The toast: one thread says `Settled “<Title>”` with Undo; several (a sweep, a selection, or single settles in a row
// while its toast is up) say `Settled N threads`, `<First> and N-1 more`, Undo all at the right and Details, a row a
// thread with Open and Restore. Restore takes that one back alone and leaves the rest to Undo all.
//
// With a mouse, a row's hover shows its `···` menu and Settle beside it (owner, 2026-12-22: "the settle and drag to
// settle back"): a click on Settle settles that row, nothing lit; pressed and drawn up or down (or onto another row) it
// sweeps, the rows lit with the count and Esc, let go over several they are settled in one toast, brought back to its
// own row that one, Escape, the window's blur or a release far off lets it go, and no release ever settles twice or
// opens a row. Many are settled by a selection's bulk bar too. With a finger (the owner's `reorder_on_hold`: a held row lifts to
// rearrange, #26877), a swiped row's Settle pill: a tap settles that row, held or drawn up or down it sweeps (the list
// does not scroll under it), let go on its own row it settles that one, a second finger lets it go; Select in the row's
// sheet picks it into the bulk bar. Home's threads sweep as the column's.
//
// CHROME=… node --test test/settle-batch.test.mjs (a release pill-hub built: target/release/pill-hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const waitFor = async (what, ok, ms = 10_000) => {
  const end = Date.now() + ms;
  while (!ok()) {
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await sleep(100);
  }
};

const T = await load("shell/settleToast");
const W = await load("shell/swipe");

// ------------------------------------------------------------------------------------------------ the pure parts

test("the toast: one thread, several, a run joined each thread once, a batch kept a batch as its threads are restored", () => {
  const a = { id: "t1", title: "Release notes", project: "p" };
  const b = { id: "t2", title: "Nightly rebuild", project: "p" };
  const c = { id: "t3", title: "Dashboard proxy", project: null };
  assert.deepEqual(T.planSettleToast([a]), { text: "Settled “Release notes”", undo: "Undo" });
  const many = T.planSettleToast([a, b, c]);
  assert.equal(many.text, "Settled 3 threads");
  assert.equal(many.subtitle, "Release notes and 2 more");
  assert.equal(many.undo, "Undo all");
  assert.deepEqual(many.rows.map((r) => r.id), ["t1", "t2", "t3"], "a Details row a thread, in the order settled");
  // Rapid single settles join one run: each once, in the order first settled.
  const run = T.joinRun(T.joinRun(T.joinRun([], [a]), [b]), [a, c]);
  assert.deepEqual(run.map((t) => t.id), ["t1", "t2", "t3"]);
  // Restored one by one from Details: still a batch while any is left (the drawer never folds under the finger).
  const left = T.withoutThread(T.withoutThread(run, "t2"), "t3");
  assert.deepEqual(T.planSettleToast(left, true), { text: "Settled 1 thread", subtitle: "Release notes", undo: "Undo all", rows: [a] });
  assert.equal(T.planSettleToast([], true), null, "none left: no toast");
});
test("a thread restored outside the toast leaves its run, only once it was seen settled", () => {
  const a = { id: "t1", title: "Release notes", project: "p" };
  const b = { id: "t2", title: "Nightly rebuild", project: "p" };
  const states = new Map([["t1", "asleep"], ["t2", "archived"]]);
  const seen = new Set();
  // Settled a moment ago, its row not yet archived on this device: kept, never taken for a restore.
  assert.deepEqual(T.stillSettled([a, b], (id) => states.get(id), seen).map((t) => t.id), ["t1", "t2"]);
  states.set("t1", "archived");
  assert.deepEqual(T.stillSettled([a, b], (id) => states.get(id), seen).map((t) => t.id), ["t1", "t2"]);
  // Then restored from Settled (or its More): out of the run, so Undo all and the next count leave it be.
  states.set("t1", "asleep");
  assert.deepEqual(T.stillSettled([a, b], (id) => states.get(id), seen).map((t) => t.id), ["t2"]);
  // A row not on this device is kept.
  assert.deepEqual(T.stillSettled([a, b], () => undefined, new Set(["t1", "t2"])).map((t) => t.id), ["t1", "t2"]);
});

test("a sweep moves the list near its edges, and let go a little past the list still settles", () => {
  // Edge auto-scroll: within 44px of the top, up; of the foot, down; faster nearer; never past 14px a frame.
  assert.equal(W.edgeStep(400, 100, 800), 0, "mid-list: still");
  assert.ok(W.edgeStep(130, 100, 800) < 0 && W.edgeStep(101, 100, 800) < W.edgeStep(130, 100, 800), "near the top: up, faster nearer");
  assert.ok(W.edgeStep(780, 100, 800) > 0 && W.edgeStep(799, 100, 800) > W.edgeStep(760, 100, 800), "near the foot: down, faster nearer");
  assert.equal(W.edgeStep(2000, 100, 800), 14, "past the foot: the most");
  assert.equal(W.edgeStep(-500, 100, 800), -14);
  assert.equal(W.edgeStep(110, 100, 160), 0, "a list too short to have edges never moves");
  // Let go within the scroller, or a little past it: still settles; far off: let go.
  const box = { left: 0, top: 100, right: 300, bottom: 800 };
  assert.equal(W.within(150, 810, box), true, "just past the last row");
  assert.equal(W.within(310, 400, box), true, "over the scrollbar");
  assert.equal(W.within(900, 400, box), false, "another pane");
});

test("settle.tsx: every settle joins the run whose toast is up; Restore keeps the toast; the kit lets a Details link keep it", () => {
  const src = (p) => readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src", p), "utf8");
  const s = src("shell/settle.tsx");
  assert.match(s, /if \(run && isToastOpen\(run\.id\)\) return run;/, "a settle while the toast is up joins it");
  assert.match(s, /\{ label: "Restore", keepOpen: true, run: \(\) => restoreOne\(r, t\) \}/);
  assert.match(s, /\{ label: "Open", primary: true, run: \(\) => openThread\(t\.id, t\.project, \{ under: null \}\) \}/);
  assert.match(s, /undo: true,\s*align: "right",/, "Undo all at the right");
  assert.match(src("kit/toastModel.ts"), /if \(!a\.keepOpen\) take\(l, false\);\s*a\.run\(\);/);
  // Every restore goes through \`restore\`, which takes the thread out of the open run first.
  assert.match(s, /export const restore = \(thread: string\) => \{\s*forgetSettled\(thread\);\s*return send\("thread\.unarchive"/);
  assert.equal((s.match(/"thread\.unarchive"/g) ?? []).length, 1, "one place sends thread.unarchive");
});

// ------------------------------------------------------------------------------------------------ in a browser

const toastSel = `.u-toast-item:not([data-leaving])[data-toast^="settle:many:"]`;
const toastNow = `(() => { const t = [...document.querySelectorAll(${J(toastSel)})]; if (!t.length) return null; const el = t[0]; return { n: t.length, id: el.dataset.toast, text: el.querySelector('.u-toast-t')?.textContent ?? '', sub: el.querySelector('.u-toast-s')?.textContent ?? '', acts: [...el.querySelectorAll('.u-toast-right > .u-toast-a, .u-toast-foot > button')].map((b) => b.textContent.trim()), rows: [...el.querySelectorAll('.u-toast-det-row:not(.u-toast-det-more)')].map((r) => ({ label: r.querySelector('.u-toast-det-row-l')?.textContent, links: [...r.querySelectorAll('.u-toast-det-link')].map((b) => b.textContent) })), open: el.dataset.open === '1' }; })()`;
const pressToast = (label) => `(() => { const el = document.querySelector(${J(toastSel)}); const b = [...el.querySelectorAll('.u-toast-right > .u-toast-a, .u-toast-foot > button')].find((x) => x.textContent.trim().startsWith(${J(label)})); b.click(); return true; })()`;
const pressRow = (row, link) => `(() => { const el = document.querySelector(${J(toastSel)}); const r = [...el.querySelectorAll('.u-toast-det-row')].find((x) => x.querySelector('.u-toast-det-row-l')?.textContent === ${J(row)}); [...r.querySelectorAll('.u-toast-det-link')].find((b) => b.textContent === ${J(link)}).click(); return true; })()`;
/**
 * A finger's sweep let go on the row it began on settles that one row and waits this long for the click its release may
 * make, to take it (`swallowClick`, shell/sweep.ts): moved away and back, the browser makes none, and the next click
 * anywhere in that time is the one taken. A press on Undo sent inside it never reaches the toast ("not in time:
 * restored", about one run in four when only a 400ms sleep stood between them). Read from the source, never a copy of it.
 */
const SWEEP_CLICK_MS = Number(/window\.addEventListener\("click", stop, true\);\s*setTimeout\(\(\) => window\.removeEventListener\("click", stop, true\), (\d+)\);/.exec(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/shell/sweep.ts"), "utf8"))?.[1]);
assert.ok(SWEEP_CLICK_MS > 0, "how long shell/sweep.ts waits for a release's click");
/** Waits, on the page's own timers (those due before it run first), until a sweep let go before this takes no click any more. */
const pastSweepClick = (app) => app.run(`new Promise((r) => setTimeout(() => r(true), ${SWEEP_CLICK_MS + 50}))`);
// The pill's words are separate spans, so each is read on its own and joined with a space.
const pill = `(() => { const p = document.querySelector('.swp-bar .swp-pill'); return p ? [...p.querySelectorAll('.swp-v, .swp-n, .swp-w, .swp-k')].map((e) => e.textContent.trim()).join(' ') : null; })()`;

/** What a sweep's wait saw when it ran out: the toasts up, the rows lit, the sweep flag (a failure says it). */
const seen = (app) => app.run(`({ toasts: [...document.querySelectorAll('.u-toast-item')].map((t) => [t.dataset.toast, t.dataset.leaving ?? '', t.querySelector('.u-toast-t')?.textContent ?? '']), lit: [...document.querySelectorAll('.swept')].map((l) => l.dataset.rowId), sweeping: document.documentElement.hasAttribute('data-sweeping'), pill: document.querySelector('.swp-pill')?.textContent ?? null })`).catch((e) => String(e));
/** `app.until`, saying what the page held when it ran out. */
const untilSaid = (app, expr, ms) => app.until(expr, ms).catch(async (e) => {
  throw new Error(`${e.message}\nseen: ${J(await seen(app))}`);
});

/** A project of its own with `n` threads that never run a turn: their order holds still under a sweep. */
function seed(app, name, n) {
  const project = madeId(cmd(app.hub, "project.create", { name }));
  assert.ok(project, "a project made");
  // A new project opens with a Project setup discussion of its own: settled first, so the list holds this test's alone.
  const setup = rows(app.hub, "project").find((p) => p.id === project)?.setup_thread;
  if (setup) cmd(app.hub, "thread.archive", { thread: setup });
  const ids = Array.from({ length: n }, (_, i) => madeId(cmd(app.hub, "thread.create", { project, title: `${name} ${i + 1}`, harness: "claude-code" })));
  return { project, ids };
}
const LIST = ".col section[aria-label=Discussions]";
const order = `[...document.querySelectorAll(${J(`${LIST} li.trw[data-thread-id]`)})].map((l) => l.dataset.threadId)`;
const liOf = (id) => `document.querySelector(${J(LIST)} + ' li.trw[data-thread-id="${id}"]')`;
const box = (app, el) => app.run(`(() => { const r = (${el}).getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height, bottom: r.bottom }; })()`);
const mouse = (app, type, x, y, buttons = 0) => app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !buttons ? "none" : "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1 });
const archived = (app, id) => rows(app.hub, "thread").find((t) => t.id === id)?.state === "archived";
const unarchiveAll = (app, ids) => ids.forEach((id) => archived(app, id) && cmd(app.hub, "thread.unarchive", { thread: id }));

/** A mouse click, real input, at an element's centre. */
async function clickAt(app, el, modifiers = 0) {
  const b = await box(app, el);
  const at = [b.x + b.w / 2, b.y + b.h / 2];
  await mouse(app, "mouseMoved", ...at);
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at[0], y: at[1], button: "left", buttons: 1, clickCount: 1, modifiers });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at[0], y: at[1], button: "left", buttons: 0, clickCount: 1, modifiers });
}

/**
 * A row's `···` menu, by real mouse input: the row hovered (its `···` and Settle shown), the `···`
 * clicked, then the item with these words.
 */
async function rowMenuByMouse(app, li, label) {
  const b = await box(app, li);
  await mouse(app, "mouseMoved", b.x + 20, b.y + Math.min(b.h, 32) / 2);
  await app.until(`(() => { const r = (${li})?.querySelector(':scope > .ra'); return !!r && r.querySelector('.row-more')?.checkVisibility() && !!r.querySelector('.stl')?.checkVisibility(); })()`, 3000);
  await clickAt(app, `(${li}).querySelector('.ra .row-more')`);
  const item = `[...document.querySelectorAll('.rmn:popover-open .mi')].find((m) => m.textContent.trim() === ${J(label)})`;
  await app.until(`!!${item}`, 3000);
  await clickAt(app, item);
}

test("desktop: a selection settled from the bulk bar: Undo all, Details, Restore; settles from rows' menus join one toast", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const { project, ids } = seed(app, "Sweep desk", 5);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const drawn = await app.until(`(() => { const o = ${order}; return o.length === 5 && o; })()`, 20_000);
    const title = (id) => rows(app.hub, "thread").find((t) => t.id === id)?.title;

    step("five picked with Ctrl+click and settled from the bulk bar: all five settled, in one toast");
    for (const id of drawn) await clickAt(app, `${liOf(id)}.querySelector('.row')`, 2);
    await app.until(`document.querySelector('.bulk-bar .bulk-n')?.textContent === '5 selected'`, 5000);
    await clickAt(app, `document.querySelector('.bulk-bar [aria-label="Settle 5 selected"]')`);
    await waitFor("all five settled", () => ids.every((id) => archived(app, id)));
    const t5 = await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled 5 threads' && t; })()`, 5000);
    assert.equal(t5.n, 1, "one toast");
    assert.match(t5.sub, / and 4 more$/);
    assert.ok(t5.acts[0].startsWith("Undo all") && t5.acts.at(-1) === "Details", `Undo all, then Details: ${J(t5.acts)}`);
    // Right-aligned Undo all.
    assert.equal(await app.run(`document.querySelector(${J(toastSel)}).querySelector('.u-toast-a[data-undo]').dataset.align`), "right");

    step("Details: a row a thread with Open and Restore; Restore takes one back and the toast stays");
    await app.run(pressToast("Details"));
    const open = await app.until(`(() => { const t = ${toastNow}; return t && t.open && t.rows.length === 5 && t; })()`, 3000);
    assert.ok(open.rows.every((r) => J(r.links) === J(["Open", "Restore"])), J(open.rows));
    await app.run(pressRow(title(drawn[2]), "Restore"));
    await waitFor("the one restored", () => !archived(app, drawn[2]));
    const t4 = await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled 4 threads' && t; })()`, 3000);
    assert.ok(t4.open && !t4.rows.some((r) => r.label === title(drawn[2])), `the drawer stays open, its row gone: ${J(t4)}`);
    assert.ok([0, 1, 3, 4].every((i) => archived(app, drawn[i])), "the rest stay settled");

    step("Undo all takes back the rest; the toast goes");
    await app.run(pressToast("Undo all"));
    await waitFor("all restored", () => ids.every((id) => !archived(app, id)));
    await app.until(`!document.querySelector(${J(toastSel)})`, 3000);

    step("single settles from rows' menus join one toast: Settled “A”, then Settled 2 threads; Undo all takes both back");
    await app.until(`(${order}).length === 5`, 10_000);
    const [a, b] = await app.run(order);
    await rowMenuByMouse(app, liOf(a), "Settle");
    const one = await app.until(`(() => { const t = ${toastNow}; return t && t.text.startsWith('Settled “') && t; })()`, 5000);
    assert.equal(one.text, `Settled “${title(a)}”`);
    assert.ok(one.acts[0].startsWith("Undo") && !one.acts.includes("Details"), J(one.acts));
    await app.until(`!!${liOf(b)}`, 3000);
    await rowMenuByMouse(app, liOf(b), "Settle");
    const two = await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled 2 threads' && t; })()`, 5000);
    assert.equal(two.n, 1, "the same toast, changed in place");
    assert.equal(two.id, one.id);
    assert.equal(two.sub, `${title(a)} and 1 more`);
    await app.run(pressToast("Undo all"));
    await waitFor("both restored", () => !archived(app, a) && !archived(app, b));
  } finally {
    await app.close();
  }
});

test("desktop, real mouse input: Settle in a row's `···` menu settles its row (column, Snoozed fold, Home), and nothing is lit", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const { project, ids } = seed(app, "Tick click", 4);
    // One snoozed: its row stands in the Snoozed fold, with a menu of its own.
    const napper = ids[3];
    cmd(app.hub, "thread.snooze", { thread: napper, until: Date.now() + 3_600_000 });
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const drawn = await app.until(`(() => { const o = ${order}; return o.length === 3 && o; })()`, 20_000);
    const title = (id) => rows(app.hub, "thread").find((t) => t.id === id)?.title;
    const single = (id) => `(() => { const t = document.querySelector('.u-toast-item:not([data-leaving])[data-toast^="settle:many:"]'); return !!t && t.querySelector('.u-toast-t')?.textContent === ${J(`Settled “${title(id)}”`)}; })()`;
    const undoOne = async () => {
      await app.run(`(() => { const t = document.querySelector('.u-toast-item:not([data-leaving])[data-toast^="settle:many:"]'); [...t.querySelectorAll('.u-toast-a')].find((b) => b.textContent.trim().startsWith('Undo')).click(); return true; })()`);
    };

    step("the column: Settle in its row's menu, by real input: that row settled, one toast; no sweep lit");
    await rowMenuByMouse(app, liOf(drawn[0]), "Settle");
    await waitFor("the row settled", () => archived(app, drawn[0]));
    await app.until(single(drawn[0]), 5000);
    await sleep(400);
    assert.ok([1, 2].every((i) => !archived(app, drawn[i])), "that row alone");
    assert.equal(await app.run(`document.querySelectorAll('.col li.trw.swept').length + (document.querySelector('.swp-bar') ? 1 : 0)`), 0, "nothing lit, no sweep's count");
    assert.equal(await app.run(`document.querySelectorAll(${J(toastSel)}).length`), 1, "settled once: one toast, one thread");
    await undoOne();
    await waitFor("restored", () => !archived(app, drawn[0]));
    await app.until(`!document.querySelector(${J(toastSel)})`, 5000);
    await app.until(`(${order}).length === 3`, 10_000);

    step("the Snoozed fold: Settle in its row's menu settles it");
    await app.until(`!!document.querySelector('.col .tfl[aria-label=Snoozed] .fh')`, 10_000);
    await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Snoozed] .fh'); if (f.getAttribute('aria-expanded') !== 'true') f.click(); return true; })()`);
    const foldLi = `document.querySelector('.col .tfl[aria-label=Snoozed] li.trw[data-row-id="${napper}"]')`;
    await app.until(`!!${foldLi}`, 5000);
    await rowMenuByMouse(app, foldLi, "Settle");
    await waitFor("the snoozed row settled", () => archived(app, napper));
    await app.until(single(napper), 5000);
    await undoOne();
    await waitFor("restored", () => !archived(app, napper));
    await app.until(`!document.querySelector(${J(toastSel)})`, 5000);

    step("Home: Settle in a row's menu settles it");
    const solo = madeId(cmd(app.hub, "thread.create", { title: "Home tick click", harness: "claude-code" }));
    cmd(app.hub, "thread.pin", { thread: solo, on: true });
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const homeLi = `document.querySelector('.htl li.swr[data-row-id="${solo}"]')`;
    await app.until(`!!${homeLi}`, 20_000);
    // Home's threads stand under what waits, works and was told: brought in sight, as a hand scrolls to them.
    await app.run(`${homeLi}.scrollIntoView({ block: 'center' }), true`);
    await rowMenuByMouse(app, homeLi, "Settle");
    await waitFor("Home's row settled", () => archived(app, solo));
    await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled “Home tick click”'; })()`, 5000);
  } finally {
    await app.close();
  }
});

/** A row's hover Settle pressed by real mouse input (the row hovered first): where it was pressed. */
async function pressSettle(app, li) {
  const b = await box(app, li);
  await mouse(app, "mouseMoved", b.x + 20, b.y + Math.min(b.h, 32) / 2);
  const stl = `(${li}).querySelector(':scope > .ra > .stl')`;
  await app.until(`!!${stl}?.checkVisibility()`, 3000);
  const t = await box(app, stl);
  const at = [t.x + t.w / 2, t.y + t.h / 2];
  await mouse(app, "mouseMoved", ...at);
  await mouse(app, "mousePressed", ...at, 1);
  return at;
}
/** The pressed mouse drawn to a point, in steps, its button held. */
async function drawTo(app, from, to, steps = 8) {
  for (let i = 1; i <= steps; i++) {
    await mouse(app, "mouseMoved", from[0] + ((to[0] - from[0]) * i) / steps, from[1] + ((to[1] - from[1]) * i) / steps, 1);
    await sleep(16);
  }
}
const faceOf = async (app, li) => {
  const b = await box(app, `(${li}).querySelector(':scope > .row')`);
  return [b.x + Math.min(60, b.w / 3), b.y + b.h / 2];
};
/** What a sweep shows now: rows lit, its count, its Esc, `<html data-sweeping>`. */
const sweepNow = `(() => { const bar = document.querySelector('.swp-bar'); return { lit: document.querySelectorAll('li.swept').length, n: bar?.querySelector('.swp-n')?.textContent ?? null, w: bar?.querySelector('.swp-w')?.textContent ?? null, esc: bar?.querySelector('.swp-k')?.textContent ?? null, sweeping: document.documentElement.hasAttribute('data-sweeping') }; })()`;
const NONE = { lit: 0, n: null, w: null, esc: null, sweeping: false };
const watchSweeps = `(() => { if (window.__swpWatch) return true; window.__swpWatch = true; window.__swpSeen = 0; window.__drags = 0; new MutationObserver(() => { if (document.querySelector('.swp-bar')) window.__swpSeen++; }).observe(document.body, { childList: true, subtree: true }); document.addEventListener('dragstart', () => window.__drags++, true); return true; })()`;

test("desktop, real mouse input: a click on a row's hover Settle settles it alone; drawn across rows it sweeps them (Esc, blur, far, back to its row), never twice, never opening a row", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const { project, ids } = seed(app, "Mouse sweep", 5);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    let drawn = await app.until(`(() => { const o = ${order}; return o.length === 5 && o; })()`, 20_000);
    const title = (id) => rows(app.hub, "thread").find((t) => t.id === id)?.title;
    await app.run(watchSweeps);
    const hash = await app.run(`location.hash`);
    const reset = async () => {
      unarchiveAll(app, ids);
      await app.until(`!document.querySelector(${J(toastSel)})`, 10_000).catch(() => {});
      await app.until(`(${order}).length === 5 && !document.documentElement.hasAttribute('data-sweeping')`, 10_000);
      await mouse(app, "mouseMoved", 1400, 880);
      drawn = await app.run(order);
      await app.run(`(window.__swpSeen = 0, window.__drags = 0, true)`);
    };

    step("a click on Settle: that row settled, one toast; no sweep's count ever shown, nothing lit, no row opened");
    const at0 = await pressSettle(app, liOf(drawn[0]));
    await mouse(app, "mouseReleased", ...at0, 0);
    await waitFor("the row settled", () => archived(app, drawn[0]));
    await app.until(`(() => { const t = ${toastNow}; return t && t.text === ${J(`Settled “${title(drawn[0])}”`)}; })()`, 5000);
    await sleep(400);
    assert.ok(drawn.slice(1).every((id) => !archived(app, id)), "that row alone");
    assert.equal(await app.run(`window.__swpSeen`), 0, "no sweep's count flashed");
    assert.deepEqual(await app.run(sweepNow), NONE);
    assert.equal(await app.run(`document.querySelectorAll(${J(toastSel)}).length`), 1, "one toast");
    assert.equal(await app.run(`location.hash`), hash, "no row opened");
    await reset();

    step("pressed and drawn down over three rows: lit, the count says Settle 3 threads with Esc; the row never drags");
    const s0 = await pressSettle(app, liOf(drawn[0]));
    assert.equal(await app.run(`${liOf(drawn[0])}.draggable`), false, "the row's own drag held off under the press");
    await drawTo(app, s0, await faceOf(app, liOf(drawn[1])));
    await drawTo(app, await faceOf(app, liOf(drawn[1])), await faceOf(app, liOf(drawn[2])));
    const mid = await app.until(`(() => { const v = ${sweepNow}; return v.lit === 3 && v; })()`, 3000);
    assert.deepEqual(mid, { lit: 3, n: "3", w: "threads", esc: "Esc", sweeping: true }, J(mid));
    const count = await app.run(`(() => { const p = document.querySelector('.swp-bar .swp-pill'); return { gap: Math.round((${liOf(drawn[0])}.getBoundingClientRect().top - p.getBoundingClientRect().bottom) * 10) / 10, words: p.querySelector('.swp-v').parentElement.textContent, hand: getComputedStyle(${liOf(drawn[1])}).cursor }; })()`);
    assert.ok(count.gap >= 4, `the count stands clear of the first lit row: ${J(count)}`);
    assert.equal(count.words, "Settle 3 threads", "one run of words");
    assert.equal(count.hand, "pointer", "a lit row is one hand, its check too");
    assert.equal(await app.run(`window.__drags`), 0, "no HTML5 drag began");
    assert.equal(await app.run(`getSelection().toString()`), "", "no words selected under it");
    step("let go over the third: the three settled in one toast, no row opened");
    await mouse(app, "mouseReleased", ...(await faceOf(app, liOf(drawn[2]))), 0);
    await waitFor("three settled", () => [0, 1, 2].every((i) => archived(app, drawn[i])));
    const t3 = await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled 3 threads' && t; })()`, 5000);
    assert.equal(t3.n, 1, "one toast");
    await sleep(400);
    assert.ok([3, 4].every((i) => !archived(app, drawn[i])), "the rest untouched");
    assert.deepEqual(await app.run(sweepNow), NONE, "the sweep let go");
    assert.equal(await app.run(`location.hash`), hash, "the release opened no row");
    await reset();

    step("drawn up from a lower row: the same, the other way round");
    const s3 = await pressSettle(app, liOf(drawn[3]));
    await drawTo(app, s3, await faceOf(app, liOf(drawn[2])));
    await app.until(`(${sweepNow}).lit === 2`, 3000);
    await mouse(app, "mouseReleased", ...(await faceOf(app, liOf(drawn[2]))), 0);
    await waitFor("two settled", () => archived(app, drawn[2]) && archived(app, drawn[3]));
    await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled 2 threads'; })()`, 5000);
    await reset();

    step("drawn down and back to its own row, let go on Settle: that one row, settled once");
    const b0 = await pressSettle(app, liOf(drawn[0]));
    await drawTo(app, b0, await faceOf(app, liOf(drawn[1])));
    await app.until(`(${sweepNow}).lit === 2`, 3000);
    await drawTo(app, await faceOf(app, liOf(drawn[1])), b0);
    await app.until(`(${sweepNow}).lit === 1`, 3000);
    await mouse(app, "mouseReleased", ...b0, 0);
    await waitFor("the row settled", () => archived(app, drawn[0]));
    await app.until(`(() => { const t = ${toastNow}; return t && t.text === ${J(`Settled “${title(drawn[0])}”`)}; })()`, 5000);
    await sleep(500);
    const once = await app.run(toastNow);
    assert.equal(once.text, `Settled “${title(drawn[0])}”`, `settled once, not again by its click: ${J(once)}`);
    assert.ok(drawn.slice(1).every((id) => !archived(app, id)), "that row alone");
    assert.equal(await app.run(`location.hash`), hash, "no row opened");
    await reset();

    step("Escape mid-sweep: let go, nothing lit; the release after it settles nothing and opens nothing");
    const e0 = await pressSettle(app, liOf(drawn[0]));
    await drawTo(app, e0, await faceOf(app, liOf(drawn[2])));
    await app.until(`(${sweepNow}).lit === 3`, 3000);
    const esc = { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...esc });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...esc });
    await app.until(`(() => { const v = ${sweepNow}; return v.lit === 0 && !v.n && !v.sweeping; })()`, 3000);
    await mouse(app, "mouseReleased", ...(await faceOf(app, liOf(drawn[2]))), 0);
    await sleep(600);
    assert.ok(drawn.every((id) => !archived(app, id)), "nothing settled");
    assert.equal(await app.run(`location.hash`), hash, "no row opened");
    assert.equal(await app.run(`${liOf(drawn[0])}.contains(document.activeElement)`), false, "the row it was pressed on keeps no focus, so no fill and no actions");
    step("Escape with the press let go back on Settle: its click is no settle either");
    const e1 = await pressSettle(app, liOf(drawn[0]));
    await drawTo(app, e1, await faceOf(app, liOf(drawn[1])));
    await app.until(`(${sweepNow}).lit === 2`, 3000);
    await drawTo(app, await faceOf(app, liOf(drawn[1])), e1);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...esc });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...esc });
    await app.until(`!(${sweepNow}).sweeping`, 3000);
    await mouse(app, "mouseReleased", ...e1, 0);
    await sleep(600);
    assert.ok(drawn.every((id) => !archived(app, id)), "nothing settled");
    await reset();

    step("drawn sideways along its row: no sweep, and let go off Settle nothing is settled");
    const x0 = await pressSettle(app, liOf(drawn[1]));
    await drawTo(app, x0, [x0[0] - 40, x0[1] + 2]);
    await drawTo(app, [x0[0] - 40, x0[1] + 2], [x0[0] - 40, x0[1] + 10]);
    await sleep(100);
    assert.deepEqual(await app.run(sweepNow), NONE, "no sweep");
    await mouse(app, "mouseReleased", x0[0] - 40, x0[1] + 10, 0);
    await sleep(500);
    assert.ok(drawn.every((id) => !archived(app, id)), "nothing settled");
    await reset();

    step("let go far from the list (the main pane): nothing settled");
    const f0 = await pressSettle(app, liOf(drawn[0]));
    await drawTo(app, f0, await faceOf(app, liOf(drawn[2])));
    await app.until(`(${sweepNow}).lit === 3`, 3000);
    await drawTo(app, await faceOf(app, liOf(drawn[2])), [1100, 450]);
    await mouse(app, "mouseReleased", 1100, 450, 0);
    await sleep(600);
    assert.ok(drawn.every((id) => !archived(app, id)), "nothing settled");
    assert.deepEqual(await app.run(sweepNow), NONE);
    await reset();

    step("the window losing focus mid-sweep: let go, `<html data-sweeping>` gone; the release settles nothing");
    const w0 = await pressSettle(app, liOf(drawn[0]));
    await drawTo(app, w0, await faceOf(app, liOf(drawn[1])));
    await app.until(`(${sweepNow}).lit === 2`, 3000);
    await app.run(`(window.dispatchEvent(new Event('blur')), true)`);
    await app.until(`(() => { const v = ${sweepNow}; return v.lit === 0 && !v.sweeping && !v.n; })()`, 3000);
    await mouse(app, "mouseReleased", ...(await faceOf(app, liOf(drawn[1]))), 0);
    await sleep(500);
    assert.ok(drawn.every((id) => !archived(app, id)), "nothing settled");
    await reset();

    step("the window losing focus mid-sweep, the press then let go back on Settle: its click settles nothing, as Escape's");
    const w1 = await pressSettle(app, liOf(drawn[0]));
    await drawTo(app, w1, await faceOf(app, liOf(drawn[1])));
    await app.until(`(${sweepNow}).lit === 2`, 3000);
    await app.run(`(window.dispatchEvent(new Event('blur')), true)`);
    await app.until(`!(${sweepNow}).sweeping`, 3000);
    await drawTo(app, await faceOf(app, liOf(drawn[1])), w1);
    await mouse(app, "mouseReleased", ...w1, 0);
    await sleep(600);
    assert.ok(drawn.every((id) => !archived(app, id)), "its release back on Settle settled nothing");
    assert.equal(await app.run(`location.hash`), hash, "no row opened");
    step("the next click on Settle after it is a click again: that row settled");
    const w2 = await pressSettle(app, liOf(drawn[0]));
    await mouse(app, "mouseReleased", ...w2, 0);
    await waitFor("the row settled by its next click", () => archived(app, drawn[0]));
    await reset();

    // A click a guard swallows (window, capture) never reaches the document.
    await app.run(`(window.__clicks = 0, document.addEventListener('click', () => window.__clicks++, true), true)`);
    const blur = `(window.dispatchEvent(new Event('blur')), true)`;
    const sweepTwo = async () => {
      const at = await pressSettle(app, liOf(drawn[0]));
      await drawTo(app, at, await faceOf(app, liOf(drawn[1])));
      await app.until(`(${sweepNow}).lit === 2`, 3000);
      await app.run(`(window.__clicks = 0, true)`);
      return at;
    };
    step("the window losing focus twice in one press: let go back on Settle, still no click");
    const w3 = await sweepTwo();
    await app.run(blur);
    await app.until(`!(${sweepNow}).sweeping`, 3000);
    await app.run(blur);
    await drawTo(app, await faceOf(app, liOf(drawn[1])), w3);
    await mouse(app, "mouseReleased", ...w3, 0);
    await sleep(600);
    assert.equal(await app.run(`window.__clicks`), 0, "its release's click swallowed");
    assert.ok(drawn.every((id) => !archived(app, id)), "nothing settled");
    await reset();

    step("Escape, then the window losing focus: let go on the row's own face, no click, no row opened");
    await sweepTwo();
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...esc });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...esc });
    await app.until(`!(${sweepNow}).sweeping`, 3000);
    await app.run(blur);
    await drawTo(app, await faceOf(app, liOf(drawn[1])), await faceOf(app, liOf(drawn[0])));
    await mouse(app, "mouseReleased", ...(await faceOf(app, liOf(drawn[0]))), 0);
    await sleep(600);
    assert.equal(await app.run(`window.__clicks`), 0, "its release's click swallowed");
    assert.equal(await app.run(`location.hash`), hash, "no row opened");
    assert.ok(drawn.every((id) => !archived(app, id)), "nothing settled");
    await reset();

    const backToList = async () => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`location.hash === ${J(hash)}`, 5000);
      await reset();
    };
    step("let go outside the window after a blur (its release never heard): the pointer back with no button, the next click opens its row");
    await sweepTwo();
    await app.run(blur);
    await app.until(`!(${sweepNow}).sweeping`, 3000);
    const back = await faceOf(app, liOf(drawn[2]));
    await mouse(app, "mouseMoved", ...back, 0);
    await mouse(app, "mousePressed", ...back, 1);
    await mouse(app, "mouseReleased", ...back, 0);
    await app.until(`location.hash !== ${J(hash)}`, 5000);
    await backToList();

    step("the same, pressed again with no move heard between: that new press clears it too");
    await sweepTwo();
    await app.run(blur);
    await app.until(`!(${sweepNow}).sweeping`, 3000);
    // Said by events: a real mouse always moves first. The mouse's pointer is the one the sweep held.
    await app.run(`(() => { const el = ${liOf(drawn[2])}.querySelector(':scope > .row'); const o = { bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: 'mouse', isPrimary: true, button: 0 }; el.dispatchEvent(new PointerEvent('pointerdown', { ...o, buttons: 1 })); el.dispatchEvent(new PointerEvent('pointerup', { ...o, buttons: 0 })); el.click(); return true; })()`);
    await app.until(`location.hash !== ${J(hash)}`, 5000);
    await mouse(app, "mouseReleased", 1400, 880, 0);
    await backToList();

    step("a press at Settle's foot jittered under 4px onto the next row: still a press, no sweep; let go on Settle, that row alone");
    {
      const li0 = liOf(drawn[0]);
      const li1 = liOf(drawn[1]);
      const r0 = await box(app, li0);
      await mouse(app, "mouseMoved", r0.x + 20, r0.y + Math.min(r0.h, 32) / 2);
      const stl0 = `(${li0}).querySelector(':scope > .ra > .stl')`;
      await app.until(`!!${stl0}?.checkVisibility({ visibilityProperty: true, opacityProperty: true })`, 3000);
      // Both rows and Settle read in one go, once they have stood still for 200ms: where the press goes in at Settle's
      // foot, where the jitter lands in the next row, and what is under each.
      const at = `(() => { const t = ${stl0}?.getBoundingClientRect(), n = ${li1}?.getBoundingClientRect(); if (!t || !n) return null; const x = t.left + t.width / 2, press = Math.min(t.bottom - 0.5, n.top - 0.5), jitter = n.top + 1; return { x, press, jitter, travel: jitter - press, stl: [t.top, t.bottom], next: n.top, onStl: document.elementFromPoint(x, press)?.closest('.stl') === ${stl0}, onNext: document.elementFromPoint(x, jitter)?.closest('li[data-row-id]') === ${li1} }; })()`;
      const geo = await app.until(`(() => { const g = ${at}; const k = JSON.stringify(g); const w = (window.__still ??= { k: null, t: 0 }); if (w.k !== k) { w.k = k; w.t = performance.now(); } return !!g && performance.now() - w.t >= 200 && g; })()`, 5000);
      // A jitter that cannot reach the next row proves nothing: the row's layout changed, and this step with it.
      assert.ok(geo.onStl && geo.onNext && geo.travel > 0 && geo.travel < 4, `Settle's foot within a jitter (under 4px) of the next row: ${J(geo)}`);
      const press = [geo.x, geo.press];
      const jitter = [geo.x, geo.jitter];
      // What the page is told of the press and the jitter, kept: the step stands only on what truly reached both.
      await app.run(`(() => { window.__jit = []; const on = (e) => { if (e.type === 'pointerdown' || e.buttons === 1) window.__jit.push({ type: e.type, y: e.clientY, stl: e.target.closest?.('.stl') === ${stl0}, row: document.elementFromPoint(e.clientX, e.clientY)?.closest('li[data-row-id]')?.dataset.rowId ?? null }); }; const types = ['pointerdown', 'pointermove']; types.forEach((t) => window.addEventListener(t, on, true)); window.__jitOff = () => types.forEach((t) => window.removeEventListener(t, on, true)); return true; })()`);
      await mouse(app, "mouseMoved", ...press);
      await mouse(app, "mousePressed", ...press, 1);
      await mouse(app, "mouseMoved", ...jitter, 1);
      await sleep(150);
      const told = await app.run(`(window.__jitOff(), window.__jit)`);
      const down = told.find((e) => e.type === "pointerdown");
      const moved = told.filter((e) => e.type === "pointermove").at(-1);
      assert.ok(down?.stl && down.row === drawn[0], `pressed on the first row's Settle: ${J({ told, geo })}`);
      assert.ok(moved?.row === drawn[1] && Math.abs(moved.y - down.y) < 4, `jittered onto the next row, under 4px: ${J({ told, geo })}`);
      assert.deepEqual(await app.run(sweepNow), NONE, `a ${geo.travel}px jitter onto the next row sweeps nothing`);
      await mouse(app, "mouseMoved", ...press, 1);
      await mouse(app, "mouseReleased", ...press, 0);
      await waitFor("the row settled", () => archived(app, drawn[0]));
      await app.until(`(() => { const t = ${toastNow}; return t && t.text === ${J(`Settled “${title(drawn[0])}”`)}; })()`, 5000);
      assert.ok(drawn.slice(1).every((id) => !archived(app, id)), "that row alone, never the next");
      assert.equal(await app.run(`window.__swpSeen`), 0, "no sweep's count flashed");
      await reset();
    }

    step("the Snoozed fold: drawn over its two rows, both settled");
    cmd(app.hub, "thread.snooze", { thread: ids[3], until: Date.now() + 3_600_000 });
    cmd(app.hub, "thread.snooze", { thread: ids[4], until: Date.now() + 3_600_000 });
    await app.until(`!!document.querySelector('.col .tfl[aria-label=Snoozed] .fh')`, 10_000);
    await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Snoozed] .fh'); if (f.getAttribute('aria-expanded') !== 'true') f.click(); return true; })()`);
    const foldRows = await app.until(`(() => { const l = [...document.querySelectorAll('.col .tfl[aria-label=Snoozed] li.trw[data-sweep]')].map((x) => x.dataset.rowId); return l.length === 2 && l; })()`, 10_000);
    const foldLi = (id) => `document.querySelector('.col .tfl[aria-label=Snoozed] li.trw[data-row-id="${id}"]')`;
    const z0 = await pressSettle(app, foldLi(foldRows[0]));
    await drawTo(app, z0, await faceOf(app, foldLi(foldRows[1])));
    await app.until(`(() => { const v = ${sweepNow}; return v.lit === 2 && v.n === '2'; })()`, 3000);
    await mouse(app, "mouseReleased", ...(await faceOf(app, foldLi(foldRows[1]))), 0);
    await waitFor("both snoozed rows settled", () => archived(app, ids[3]) && archived(app, ids[4]));
    await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled 2 threads'; })()`, 5000);

    step("Home: drawn over two rows, both settled");
    const homes = ["Home sweep 1", "Home sweep 2"].map((t) => madeId(cmd(app.hub, "thread.create", { title: t, harness: "claude-code" })));
    for (const h of homes) cmd(app.hub, "thread.pin", { thread: h, on: true });
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const homeLi = (id) => `document.querySelector('.htl li.swr[data-row-id="${id}"]')`;
    await app.until(`!!${homeLi(homes[0])} && !!${homeLi(homes[1])}`, 20_000);
    const h0 = await pressSettle(app, homeLi(homes[0]));
    const hb = await box(app, homeLi(homes[1]));
    await drawTo(app, h0, [hb.x + 60, hb.y + hb.h / 2]);
    await app.until(`(() => { const v = ${sweepNow}; return v.lit === 2 && v.n === '2' && v.esc === 'Esc'; })()`, 3000);
    await mouse(app, "mouseReleased", hb.x + 60, hb.y + hb.h / 2, 0);
    await waitFor("both Home rows settled", () => homes.every((h) => archived(app, h)));
    assert.equal(await app.run(`window.__drags`), 0, "no HTML5 drag began");
  } finally {
    await app.close();
  }
});

/** A finger on the page, as settle-touch.test.mjs has it: put down, moved in steps, held, let go. */
function finger(app) {
  const touch = (type, pts) => app.send("Input.dispatchTouchEvent", { type, touchPoints: pts });
  return {
    async down(x, y) {
      await touch("touchStart", [{ x, y, id: 1 }]);
      let at = [x, y];
      return {
        async to(nx, ny, steps = 10) {
          for (let i = 1; i <= steps; i++) {
            await touch("touchMove", [{ x: at[0] + ((nx - at[0]) * i) / steps, y: at[1] + ((ny - at[1]) * i) / steps, id: 1 }]);
            await sleep(20);
          }
          at = [nx, ny];
        },
        second: () => touch("touchStart", [{ x: at[0], y: at[1], id: 1 }, { x: at[0] + 60, y: at[1] + 4, id: 2 }]),
        lift: () => touch("touchEnd", []),
      };
    },
  };
}

/** A row swiped open by a finger (its two pills shown), and the centre of its Settle pill. */
async function swipeOpen(app, f, li) {
  const b = await box(app, li);
  const y = b.y + b.h / 2;
  const x = b.x + b.w - 24;
  const hand = await f.down(x, y);
  await hand.to(x - 150, y, 10);
  await hand.lift();
  await app.until(`(${li})?.dataset.sw === 'open'`, 3000);
  await sleep(350);
  const t = await box(app, `(${li}).querySelector('.ra .stl')`);
  return [t.x + t.w / 2, t.y + t.h / 2];
}

test("touch (reorder_on_hold): a held row never sweeps; a swiped row's Settle pill taps to settle, held or drawn it sweeps; Select picks", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const { project, ids } = seed(app, "Sweep touch", 6);
    const home = () => app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await home();
    const drawn = await app.until(`(() => { const o = ${order}; return o.length === 6 && o; })()`, 20_000);
    const title = (id) => rows(app.hub, "thread").find((t) => t.id === id)?.title;
    const f = finger(app);
    const midOf = async (id) => {
      const b = await box(app, liOf(id));
      return b.y + b.h / 2;
    };

    step("a finger held still on a row's face: no sweep, nothing settled; the hold opens the row's own menu (Wave N9c), shut again");
    let b0 = await box(app, liOf(drawn[0]));
    let hand = await f.down(b0.x + 24, b0.y + b0.h / 2);
    await sleep(700);
    assert.equal(await app.run(`document.querySelectorAll('.col li.trw.swept').length`), 0, "a held row lit nothing");
    assert.equal(await app.run(`document.documentElement.hasAttribute('data-sweeping')`), false);
    await hand.lift();
    await sleep(500);
    assert.ok(ids.every((id) => !archived(app, id)), "a held row settled nothing");
    // Held 420ms and let go where it was: the row's own menu under the finger (Wave N9c), closed by a tap on its scrim
    // as a person closes it, never by the swipe that follows.
    assert.equal(await app.run(`__pillContextMenu.state()?.touch === true && __pillContextMenu.state()?.target?.id === ${J(drawn[0])}`), true, "the held row's menu");
    // The tap once the hold's own lift and its click are long past (they are the menu's, never a tap on its scrim).
    await sleep(1000);
    // In the larger space over or under the menu and its preview, whichever side the menu took.
    const off = await app.run(`(() => { const rs = [...document.querySelectorAll('.cxm, .cxm-pv')].map((e) => e.getBoundingClientRect()); const top = Math.min(...rs.map((r) => r.top)), room = innerHeight - Math.max(...rs.map((r) => r.bottom)); return { x: Math.round(innerWidth / 2), y: Math.round(top > room ? top / 2 : innerHeight - room / 2), room: Math.max(top, room) }; })()`);
    assert.ok(off.room >= 80, `scrim to tap: ${J(off)}`);
    hand = await f.down(off.x, off.y);
    await hand.lift();
    await app.until(`__pillContextMenu.state() === null && !document.querySelector('.cxm-scrim')`, 3000);
    assert.ok(ids.every((id) => !archived(app, id)), "its menu closed, nothing settled");
    await home();
    await app.until(`(${order}).length === 6`, 10_000);

    step("swiped open, a tap on its Settle pill settles that row alone");
    let now = await app.run(order);
    let at = await swipeOpen(app, f, liOf(now[0]));
    hand = await f.down(...at);
    await hand.lift();
    await waitFor("the tapped row settled", () => archived(app, now[0]));
    await app.until(`(() => { const t = ${toastNow}; return t && t.text === ${J(`Settled “${title(now[0])}”`)}; })()`, 5000);
    await sleep(300);
    assert.ok(now.slice(1).every((id) => !archived(app, id)), "that row alone");
    await app.run(pressToast("Undo"));
    await waitFor("restored", () => !archived(app, now[0]));
    await app.until(`!document.querySelector(${J(toastSel)})`, 5000);
    await app.until(`(${order}).length === 6`, 10_000);

    step("held on the pill, then drawn down over two more: the tray shuts, three lit, the list still, three settled");
    now = await app.run(order);
    at = await swipeOpen(app, f, liOf(now[0]));
    const scrollBefore = await app.run(`document.querySelector('.app > .col').scrollTop`);
    hand = await f.down(...at);
    await sleep(400);
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 1 && !document.querySelector('li[data-sw]')`, 2000);
    assert.equal(await app.run(pill), "Settle 1 thread");
    assert.equal(await app.run(`document.documentElement.hasAttribute('data-sweeping')`), true);
    await hand.to(at[0], await midOf(now[2]));
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 3`, 3000);
    assert.equal(await app.run(pill), "Settle 3 threads");
    assert.equal(await app.run(`document.querySelector('.app > .col').scrollTop`), scrollBefore, "the list never scrolled under the sweep");
    await hand.lift();
    await waitFor("three settled", () => [0, 1, 2].every((i) => archived(app, now[i])));
    await app.until(`(() => { const t = ${toastNow}; return t && t.text === 'Settled 3 threads'; })()`, 5000);
    assert.ok([3, 4, 5].every((i) => !archived(app, now[i])), "only the swept rows");
    await sleep(400);
    assert.equal(await app.run(`!!document.querySelector('.app.side')`), true, "the release opened no thread");
    await app.run(pressToast("Undo all"));
    await waitFor("restored", () => ids.every((id) => !archived(app, id)));
    await app.until(`!document.querySelector(${J(toastSel)})`, 5000);
    await app.until(`(${order}).length === 6`, 10_000);

    step("drawn down from the pill at once (no wait): a sweep too");
    now = await app.run(order);
    at = await swipeOpen(app, f, liOf(now[1]));
    hand = await f.down(...at);
    await hand.to(at[0], await midOf(now[2]), 6);
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 2`, 3000);
    await hand.lift();
    await waitFor("two settled", () => archived(app, now[1]) && archived(app, now[2]));
    await untilSaid(app, `(() => { const t = ${toastNow}; return t && t.text === 'Settled 2 threads'; })()`, 5000);
    await app.run(pressToast("Undo all"));
    await waitFor("restored", () => ids.every((id) => !archived(app, id)));
    await app.until(`!document.querySelector(${J(toastSel)})`, 5000);
    await app.until(`(${order}).length === 6`, 10_000);

    step("held on the pill, drawn away and brought back to its row: that row alone settled");
    now = await app.run(order);
    at = await swipeOpen(app, f, liOf(now[0]));
    hand = await f.down(...at);
    await sleep(400);
    await hand.to(at[0], await midOf(now[2]));
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 3`, 3000);
    await hand.to(at[0], at[1]);
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 1`, 3000);
    await hand.lift();
    await waitFor("its row settled", () => archived(app, now[0]));
    await sleep(400);
    assert.ok(now.slice(1).every((id) => !archived(app, id)), "brought back: its row alone");
    assert.equal(await app.run(`!!document.querySelector('.app.side')`), true, "the release opened no thread");
    await pastSweepClick(app);
    await app.run(pressToast("Undo"));
    await waitFor("restored", () => !archived(app, now[0]));
    await app.until(`!document.querySelector(${J(toastSel)})`, 5000);
    await app.until(`(${order}).length === 6`, 10_000);

    step("a second finger lets a sweep go: nothing settled");
    now = await app.run(order);
    at = await swipeOpen(app, f, liOf(now[0]));
    hand = await f.down(...at);
    await sleep(400);
    await hand.to(at[0], await midOf(now[2]));
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 3`, 3000);
    await hand.second();
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 0`, 3000);
    await hand.lift();
    await sleep(600);
    assert.ok(ids.every((id) => !archived(app, id)), "a second finger settled nothing");

    step("Select in a swiped row's sheet picks it into the bulk bar; a tap then picks another; Clear");
    now = await app.run(order);
    await swipeOpen(app, f, liOf(now[3]));
    await app.run(`${liOf(now[3])}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector('.sw-sheet .sws-sel')`, 3000);
    await app.run(`document.querySelector('.sw-sheet .sws-sel').click()`);
    await app.until(`document.querySelector('.bulk-bar .bulk-n')?.textContent === '1 selected'`, 3000);
    assert.equal(await app.run(`${liOf(now[3])}.dataset.selected`), "true");
    assert.ok(ids.every((id) => !archived(app, id)), "Select settles nothing");
    // The bar stands where the rows do, the picked row's own face included (its focus let go after a finger's Select, so
    // no actions stand beside it: Review 2 Minor 1), never bleeding past the screen's edges.
    await sleep(300);
    const edges = await app.run(`(() => { const b = document.querySelector('.col .bulk-bar').getBoundingClientRect(); const r = ${liOf(now[3])}.querySelector(':scope > .row').getBoundingClientRect(); return { bar: [Math.round(b.left), Math.round(b.right)], row: [Math.round(r.left), Math.round(r.right)], w: innerWidth }; })()`);
    assert.ok(Math.abs(edges.bar[0] - edges.row[0]) <= 1 && Math.abs(edges.bar[1] - edges.row[1]) <= 1 && edges.bar[0] >= 0 && edges.bar[1] <= edges.w, `the bulk bar lines up with the rows: ${J(edges)}`);
    b0 = await box(app, liOf(now[4]));
    hand = await f.down(b0.x + 24, b0.y + b0.h / 2);
    await hand.lift();
    await app.until(`document.querySelector('.bulk-bar .bulk-n')?.textContent === '2 selected'`, 3000);
    await app.run(`document.querySelector('.bulk-bar [aria-label="Clear selection"]').click()`);
    await app.until(`!document.querySelector('.bulk-bar')`, 3000);
  } finally {
    await app.close();
  }
});

test("touch, an overflowing column: a sweep from a Settle pill never scrolls the list; Select deep in it keeps the bar in sight", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const N = 24;
    const { project, ids } = seed(app, "Long list", N);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    // Every row drawn (Show 18 more): the column is longer than the screen.
    await app.until(`(() => { const b = document.querySelector('.col section[aria-label=Discussions] [data-more-toggle=expand]'); if (b) b.click(); return (${order}).length === ${N}; })()`, 20_000);
    const COL = `document.querySelector('.app > .col')`;
    const fit = await app.run(`({ sh: ${COL}.scrollHeight, ch: ${COL}.clientHeight })`);
    assert.ok(fit.sh > fit.ch + 200, `the column overflows: ${J(fit)}`);
    const drawn = await app.run(order);
    const f = finger(app);
    const midOf = async (id) => {
      const b = await box(app, liOf(id));
      return b.y + b.h / 2;
    };

    step("mid-list, held on a swiped row's pill and drawn over three rows: the list never scrolls under it; settled");
    await app.run(`(${liOf(drawn[8])}).scrollIntoView({ block: 'center' })`);
    await sleep(400);
    const top0 = await app.run(`${COL}.scrollTop`);
    assert.ok(top0 > 0, "scrolled into the list");
    const at = await swipeOpen(app, f, liOf(drawn[8]));
    assert.equal(await app.run(`${COL}.scrollTop`), top0);
    const hand = await f.down(...at);
    await sleep(400);
    await hand.to(at[0], await midOf(drawn[10]));
    await app.until(`document.querySelectorAll('.col li.trw.swept').length === 3`, 3000);
    assert.equal(await app.run(`${COL}.scrollTop`), top0, "the list held still under the sweep");
    await hand.lift();
    await waitFor("three settled", () => [8, 9, 10].every((i) => archived(app, drawn[i])));
    await app.run(pressToast("Undo all"));
    await waitFor("restored", () => ids.every((id) => !archived(app, id)));
    await app.until(`!document.querySelector(${J(toastSel)})`, 5000);
    await app.until(`(${order}).length === ${N}`, 10_000);

    step("held still on the Settle pill of a row by the column's foot: the list never moves, that row alone settled");
    {
      const foot = (await app.run(order))[14];
      await app.run(`(() => { const c = ${COL}; const r = ${liOf(foot)}.getBoundingClientRect(); c.scrollTop += (r.top + r.height / 2) - (c.getBoundingClientRect().bottom - 20); return true; })()`);
      await sleep(400);
      const band = await app.run(`(() => { const c = ${COL}.getBoundingClientRect(); const r = ${liOf(foot)}.getBoundingClientRect(); return c.bottom - (r.top + r.height / 2); })()`);
      assert.ok(band > 0 && band < 44, `a row inside the foot's band: ${band}`);
      const pillAt = await swipeOpen(app, f, liOf(foot));
      const top1 = await app.run(`${COL}.scrollTop`);
      const still = await f.down(...pillAt);
      // Held well past the hold, still: a sweep that moved the list by itself would light the rows sliding under it.
      await sleep(1200);
      assert.equal(await app.run(`document.querySelectorAll('.col li.trw.swept').length`), 1, "that row alone lit");
      assert.equal(await app.run(`${COL}.scrollTop`), top1, "the list never moved under a still finger");
      await still.lift();
      await waitFor("that row settled", () => archived(app, foot));
      await sleep(400);
      assert.equal(ids.filter((id) => archived(app, id)).length, 1, "that row alone");
      await pastSweepClick(app);
      await app.run(pressToast("Undo"));
      await waitFor("restored", () => ids.every((id) => !archived(app, id)));
      await app.until(`!document.querySelector(${J(toastSel)})`, 5000);
      await app.until(`(${order}).length === ${N}`, 10_000);
    }

    step("Select deep in the scrolled list: the bar stands in sight, at the column's top, its actions a finger's size");
    const now = await app.run(order);
    const target = now[16];
    await app.run(`(${liOf(target)}).scrollIntoView({ block: 'center' })`);
    await sleep(400);
    await swipeOpen(app, f, liOf(target));
    await app.run(`${liOf(target)}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector('.sw-sheet .sws-sel')`, 3000);
    await app.run(`document.querySelector('.sw-sheet .sws-sel').click()`);
    await app.until(`document.querySelector('.bulk-bar .bulk-n')?.textContent === '1 selected'`, 3000);
    await sleep(400);
    const bar = await app.run(`(() => { const c = ${COL}.getBoundingClientRect(); const b = document.querySelector('.app > .col .bulk-bar')?.getBoundingClientRect(); return b ? { top: Math.round(b.top - c.top), bottom: Math.round(c.bottom - b.bottom), h: Math.round(b.height) } : null; })()`);
    assert.ok(bar && bar.top >= 0 && bar.top <= 16 && bar.bottom > 0 && bar.h > 0, `the bar is in sight: ${J(bar)}`);
    const acts = await app.run(`[...document.querySelectorAll('.app > .col .bulk-bar .bulk-acts .ib')].map((b) => [Math.round(b.getBoundingClientRect().width), Math.round(b.getBoundingClientRect().height)])`);
    assert.ok(acts.length === 3 && acts.every(([w, h]) => w >= 44 && h >= 44), `44px actions: ${J(acts)}`);
    assert.ok(ids.every((id) => !archived(app, id)), "Select settles nothing");
    await app.run(`document.querySelector('.bulk-bar [aria-label="Clear selection"]').click()`);
    await app.until(`!document.querySelector('.bulk-bar')`, 3000);
  } finally {
    await app.close();
  }
});

test("tablet, the column at its narrowest (180px) under a finger: the bulk bar keeps Clear and its 44px actions inside", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    await app.run(`(localStorage.setItem('pill.sidebar.width.v1', '180'), true)`);
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27 > .col')`, 30_000);
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const { project } = seed(app, "Narrow", 4);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`Math.round(document.querySelector('.app.r27 > .col').getBoundingClientRect().width) === 180`, 10_000);
    const drawn = await app.until(`(() => { const o = ${order}; return o.length === 4 && o; })()`, 20_000);
    const f = finger(app);
    await swipeOpen(app, f, liOf(drawn[1]));
    await app.run(`${liOf(drawn[1])}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector('.sw-sheet .sws-sel')`, 3000);
    await app.run(`document.querySelector('.sw-sheet .sws-sel').click()`);
    await app.until(`!!document.querySelector('.col .bulk-bar')`, 3000);
    await sleep(300);
    const g = await app.run(`(() => { const r = (e) => { const b = e.getBoundingClientRect(); return [Math.round(b.left), Math.round(b.right), Math.round(b.width), Math.round(b.height)]; }; const col = document.querySelector('.app.r27 > .col'); const bar = col.querySelector('.bulk-bar'); return { col: r(col), bar: r(bar), acts: [...bar.querySelectorAll('.bulk-acts .ib')].map(r), n: r(bar.querySelector('.bulk-n')), clear: r(bar.querySelector('[aria-label="Clear selection"]')) }; })()`);
    assert.equal(g.acts.length, 3, J(g));
    assert.ok(g.acts.every(([, , w, h]) => w >= 44 && h >= 44), `44px actions at 180px: ${J(g)}`);
    assert.ok(g.clear[1] <= g.bar[1] + 0.5 && g.bar[1] <= g.col[1] + 0.5 && g.bar[0] >= g.col[0] - 0.5, `Clear inside the bar, the bar inside the column: ${J(g)}`);
    assert.ok(g.n[2] >= 0 && g.n[1] <= g.acts[0][0] + 0.5, `the count gives way, never over the actions: ${J(g)}`);
    await app.run(`document.querySelector('.bulk-bar [aria-label="Clear selection"]').click()`);
    await app.until(`!document.querySelector('.bulk-bar')`, 3000);
  } finally {
    await app.close();
  }
});
