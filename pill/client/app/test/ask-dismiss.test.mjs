// Dismiss an ask (Needs you, notes/spec/needs.md): a member ends an open ask with no answer. "More" on the open ask,
// then "Dismiss ask", asks first: the focus on "Keep ask", Escape keeps it and sends nothing. "Dismiss ask" sends
// `ask.withdraw` with the note (never `ask.answer`): the hub has it withdrawn with no answer on any part; with a note
// its thread is told the note and woken, with none it is not woken. A toast says "Ask dismissed" with no Undo, and it
// leaves Needs you. Read later, it says who dismissed it
// and quotes the note. The card in a thread dismisses the same way. Archiving a thread withdraws its open asks,
// blocking or not, and they leave Needs you, read later as settled, never as dismissed. With no line to the hub it
// sends nothing and the window still closes; with the line open the window closes, and the toast says so, before the
// hub answers, and a line lost under the dismissal changes nothing on screen. From the list's order the next ask opens with its title focused; one
// withdrawn meanwhile says so. A Settled row's More is a thumb's target that never swipes, and the keyboard moves to
// the next row; a hidden Hive worker's Settled row says the unsettled case. A kept card answered meanwhile stays, the
// keyboard on it. The toast a dismissal leaves is one line at the next ask's foot, in its answer bar or, with that below
// the fold, a pill over the page (kit/toastFoot.ts): over nothing of the ask's head, still as the ask scrolls, and
// stepping aside for More's menu where they meet, at 1440, 1194, 834 and 390 (a finger's
// pointer but at 1440). Under a toast that stays (an update), the deck keeps its place under the bar and the
// ask starts 12px under it, with a dismissal's toast up at its foot or not, at 1440, 834 and 390 and on a wide desktop; a
// short toast in front of a tall one never lifts it over the stack's top. The question at 1440 and 390, in Dark and in Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { bareControls } from "./controls.mjs";
import { hubEvents } from "./hub-events.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** A command as the member, or as `thread` when named; refused, what the hub said, as `{ ok: false, said }`. */
const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, said: `${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1500) };
  }
};
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const waitFor = async (what, get, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(120);
  }
};

const CONTEXT = "The spring launch needs a venue and a name before Friday, when the events team closes bookings.";
/** Long enough that the ask scrolls in every window here. */
const TALL = Array.from({ length: 24 }, (_, i) => `Venue ${i + 1}: ${CONTEXT}`).join("\n\n");

/** A discussion of the project's, the member's own. */
function discussion(hub, project, title) {
  const made = cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  assert.ok(made.ok !== false, J(made).slice(0, 400));
  const id = rows(hub, "thread").find((t) => t.project === project && t.title === title)?.id;
  assert.ok(id, `${title} made`);
  return id;
}
/** An ask raised in `thread`, by its title: its id once the hub has it. */
function raise(hub, thread, title, blocking, context = CONTEXT) {
  const out = cmd(hub, "ask.raise", {
    thread,
    title,
    context,
    blocking,
    parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }],
  });
  assert.ok(out.ok !== false, J(out).slice(0, 400));
  const ask = rows(hub, "ask").find((a) => a.title === title);
  assert.ok(ask, `${title} raised`);
  return ask.id;
}
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
/** The hub's events of `thread` that wake it with a message: one queued for its next turn, or one steered into its turn. */
const wakes = (hub, thread) =>
  hubEvents(hub).filter((e) => (e.kind === "thread.message_queued" || e.kind === "thread.steered") && e.row?.id === thread);
const threadRow = (hub, id) => rows(hub, "thread").find((t) => t.id === id);

/** In Needs you: the copy's open asks are what its list draws (a group shows its first few until "Show all"). */
const listed = (id) => `!!__pill.the().row("ask", ${J(id)})`;
const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const MORE = (scope) => `${scope}?.querySelector('.akd-more')`;
const ITEM = `[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Dismiss ask')`;
const DIALOG = `document.querySelector('.akd')`;
const dialogOpen = `(() => { const d = ${DIALOG}; return !!d && !!d.querySelector('.akd-keep') && d.getBoundingClientRect().height > 0; })()`;
const noOverflow = `(() => { const d = document.documentElement; return d.scrollWidth <= innerWidth + 1; })()`;
/** Every command the page sends, by name (`window.__sent`), let through. */
const SPY = `(() => { const t = __pill.the(); if (t.__dismissSpy) return true; const o = t.send.bind(t); t.__dismissSpy = true; window.__sent = []; t.send = (n, a, x) => { window.__sent.push([n, a]); return o(n, a, x); }; return true; })()`;
const sent = (app) => app.run(`window.__sent.map(([n]) => n)`);
const pageErrors = (app) => app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::/i.test(s.text));

const centre = (el) => `(() => { const e = ${el}; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`;
/** The point `centre` gives once the element holds still three frames running and a press there lands on it. */
const settledCentre = (el) => `(async () => {
  const frame = () => new Promise((r) => { requestAnimationFrame(() => r()); setTimeout(r, 50); });
  const end = performance.now() + 5000;
  let last = '', same = 0;
  for (;;) {
    const e = ${el};
    if (e) {
      e.scrollIntoView({ block: 'nearest' });
      const r = e.getBoundingClientRect();
      const p = [r.left + Math.min(40, r.width / 2), r.top + r.height / 2];
      const hit = document.elementFromPoint(p[0], p[1]);
      const at = p.join(',');
      same = hit && e.contains(hit) && at === last ? same + 1 : 0;
      last = at;
      if (same >= 2) return p;
    }
    if (performance.now() > end) {
      // What it was doing instead: where it was, and what a press there would have landed on.
      const e = ${el};
      const r = e?.getBoundingClientRect();
      const hit = r ? document.elementFromPoint(r.left + Math.min(40, r.width / 2), r.top + r.height / 2) : null;
      const name = (x) => x ? x.tagName + '.' + String(x.className).slice(0, 60) + (x.id ? '#' + x.id : '') : null;
      throw new Error('never came to rest: ' + ${J(el)} + ' ' + JSON.stringify({ found: !!e, rect: r ? [r.left, r.top, r.width, r.height].map(Math.round) : null, last, same, hit: name(hit), hitIn: hit ? name(hit.closest('[class]')?.parentElement) : null, inert: [...document.querySelectorAll('[inert]')].map(name), active: name(document.activeElement), toasts: [...document.querySelectorAll('.u-toast-item')].map((t) => (t.dataset.toast || '') + ':' + t.textContent.trim().slice(0, 80)) }));
    }
    await frame();
  }
})()`;
const NOW = () => Date.now() / 1000;
async function click(app, [x, y]) {
  const at = NOW();
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, timestamp: at });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1, timestamp: at });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1, timestamp: at + 0.008 });
}
/** A finger's tap (touch emulation on): down and up where it lands. */
async function tap(app, [x, y]) {
  const at = NOW();
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }], timestamp: at });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [], timestamp: at + 0.06 });
}
async function key(app, k) {
  const codes = { Escape: 27, Enter: 13 };
  const base = { key: k, code: k, windowsVirtualKeyCode: codes[k], nativeVirtualKeyCode: codes[k] };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
}

/**
 * More, then Dismiss ask: the question, open, with the focus on Keep ask. `press` is a mouse's click or a finger's tap.
 * `byKey`: More opened from the keyboard.
 */
async function askToDismiss(app, scope, press = click, { menuOpen = null, byKey = false } = {}) {
  await app.until(`!!${MORE(scope)}`, 20_000);
  // As a person would: after the ask has opened and its title has taken the focus.
  if (scope.includes(".main.akv")) {
    await app.until(`!!document.activeElement?.closest?.('.main.akv')`, 10_000).catch(async (e) => {
      // Where the focus is instead, and what else is up: a toast, the pointer the page has.
      const at = await app.run(`(() => { const a = document.activeElement; const name = (x) => x ? x.tagName + '.' + String(x.className).slice(0, 60) + (x.id ? '#' + x.id : '') : null; return { active: name(a), in: name(a?.closest?.('main, aside, nav, [role=dialog], .u-toasts')), hash: location.hash, view: !!document.querySelector('.main.akv'), toasts: [...document.querySelectorAll('.u-toast-item')].map((t) => (t.dataset.toast || '') + ':' + t.textContent.trim().slice(0, 80)), hover: matchMedia('(any-hover: hover)').matches, coarse: matchMedia('(pointer: coarse)').matches }; })()`).catch((x) => String(x));
      throw new Error(`${e.message}: ${J(at)}`);
    });
  }
  if (byKey) {
    await app.run(`(${MORE(scope)}.focus(), true)`);
    const enter = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "\r", ...enter });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...enter });
  } else await press(app, await app.run(settledCentre(MORE(scope))));
  await app.until(`!!${ITEM}`, 10_000).catch(async (e) => {
    // What kept the menu shut: what is inert, what the trigger says, what menus and windows are on the page.
    const why = await app.run(`(() => { const t = ${MORE(scope)}; const r = t?.getBoundingClientRect(); const hit = r ? document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) : null; const name = (el) => el ? el.tagName + '.' + String(el.className).slice(0, 60) : null; return {
      inert: [...document.querySelectorAll('[inert]')].map(name),
      trigger: t ? { expanded: t.getAttribute('aria-expanded'), html: t.outerHTML.slice(0, 300) } : null,
      menus: [...document.querySelectorAll('[role=menu]')].map((m) => ({ el: name(m), hidden: m.hidden, open: m.matches(':popover-open'), parent: name(m.parentElement), html: m.outerHTML.slice(0, 200) })),
      dialogs: [...document.querySelectorAll('dialog')].map((d) => ({ el: name(d), open: d.open })),
      active: name(document.activeElement),
      hit: name(hit),
      body: document.body.getAttribute('style'),
    }; })()`).catch((x) => String(x));
    throw new Error(`${e.message}: ${J(why)}`);
  });
  // Its menu open, before Dismiss ask is pressed: what the caller checks of it then.
  if (menuOpen) await menuOpen();
  await press(app, await app.run(settledCentre(ITEM)));
  await app.until(dialogOpen, 10_000);
  await app.until(`document.activeElement?.classList.contains('akd-keep')`, 10_000);
}

/**
 * A card in a thread opens Dismiss ask from its row's own Dismiss (U2-A's thread card: no More there, its Dismiss the
 * last button of its row), into the same window as More's.
 */
const DISMISS_IN_THREAD = (scope) => `${scope}?.querySelector('.ask-dms')`;
async function dismissInThread(app, scope) {
  await app.until(`!!${DISMISS_IN_THREAD(scope)}`, 20_000);
  await click(app, await app.run(settledCentre(DISMISS_IN_THREAD(scope))));
  await app.until(dialogOpen, 10_000);
  await app.until(`document.activeElement?.classList.contains('akd-keep')`, 10_000);
}

/** The toast a dismissal leaves (`asks-undo`, its actions' seven seconds), up and not on its way out. */
const TOAST = `document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving])')`;
const TOAST_UP = `(() => { const t = ${TOAST}; return !!t && t.getBoundingClientRect().height > 0; })()`;
/**
 * The dismissal's toast while an ask is open: one line at that ask's foot (`foot`: in its answer bar, over the bar's own
 * buttons, or with the bar below the fold a pill in the pane's last 80px), over nothing of the ask's head (`over`: what of
 * it is under the toast), with whether a press at More's centre lands on More (`hit`), and where each is.
 */
const TOAST_FOOT = (scope) => `(() => {
  const v = ${scope}; const m = ${MORE(scope)}; const t = ${TOAST}; const card = t?.querySelector('.u-toast-card') ?? null;
  const vis = (e) => e.getClientRects().length > 0;
  const mr = m.getBoundingClientRect(); const tr = card ? card.getBoundingClientRect() : null; const vr = v.getBoundingClientRect();
  const bar = v.querySelector(':scope > .akv-a > .akb'); const br = bar?.getBoundingClientRect(); const row = [...(bar?.querySelectorAll('.akb-acts > *, .akf-r') ?? [])].filter(vis).map((e) => e.getBoundingClientRect());
  const meets = (r) => !!tr && tr.left < r.right && r.left < tr.right && tr.top < r.bottom && r.top < tr.bottom;
  const at = document.elementFromPoint(mr.left + mr.width / 2, mr.top + mr.height / 2);
  const box = (r) => r ? [r.left, r.top, r.width, r.height].map(Math.round) : null;
  const dock = t?.dataset.dock ?? null;
  const inBar = !!tr && !!br && tr.top >= br.top - 0.5 && row.length > 0 && row.every((r) => tr.bottom <= r.top + 0.5) && br.bottom <= vr.bottom + 2;
  const pill = !!tr && tr.bottom <= vr.bottom && tr.bottom >= vr.bottom - 80 && !(br && meets(br));
  const over = [...v.querySelectorAll('.u-cr, .akv-nav > *, .akv-t, .akv-m, .akv-acts > *')].filter(vis).filter((e) => meets(e.getBoundingClientRect())).map((e) => String(e.className).slice(0, 40));
  return { foot: dock === 'bar' ? inBar : dock === 'page' && pill, dock, over, hit: !!at && m.contains(at), toast: box(tr), bar: box(br), more: box(mr), pad: getComputedStyle(v.querySelector('.akv-a')).paddingTop, at: at ? at.tagName + '.' + String(at.className).slice(0, 60) : null };
})()`;
/** At the ask's foot, over nothing of its head, and More pressed. */
const inFoot = (r) => r.foot && r.over.length === 0 && r.hit;
/** `TOAST_FOOT` once it holds, else what it last said. */
async function untilFoot(app, scope, ms = 3000) {
  const end = Date.now() + ms;
  for (;;) {
    const r = await app.run(TOAST_FOOT(scope));
    if (inFoot(r) || Date.now() > end) return r;
    await sleep(60);
  }
}
/**
 * The dismissal's toast and More's open menu: a press on Dismiss ask lands (`hit`), and where the menu meets the deck
 * (`meets`) the deck has stepped aside for it (`yield`).
 */
const TOAST_AND_MENU = `(() => {
  const i = ${ITEM}; const m = i?.closest('[role=menu]'); const card = ${TOAST}?.querySelector('.u-toast-card');
  const mr = m?.getBoundingClientRect(); const tr = card?.getBoundingClientRect(); const ir = i?.getBoundingClientRect();
  const at = ir ? document.elementFromPoint(ir.left + ir.width / 2, ir.top + ir.height / 2) : null;
  const box = (r) => r ? [r.left, r.top, r.width, r.height].map(Math.round) : null;
  return { meets: !!mr && !!tr && tr.left < mr.right && mr.left < tr.right && tr.top < mr.bottom && mr.top < tr.bottom, yield: document.querySelector('.u-toast-stack')?.dataset.yield ?? null, hit: !!at && !!i && i.contains(at), menu: box(mr), toast: box(tr) };
})()`;
const menuFirst = (r) => r.hit && (!r.meets || r.yield === "1");
/** The dismissal's toast at rest: come in whole, nothing of it moving. */
const TOAST_RESTS = `(() => { const t = ${TOAST}; return !!t && t.dataset.entering === undefined && !t.getAnimations({ subtree: true }).length; })()`;
/** The toast's top and left on every frame while the ask under it scrolls away and back, and how far the ask went. */
const SCROLLED_UNDER = (scope) => `(async () => {
  const head = ${scope}.querySelector('.akv-a > .akv-h'); const card = ${TOAST}?.querySelector('.u-toast-card');
  let box = head;
  while (box && !(box.scrollHeight > box.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
  if (!box || !card) return { box: !!box, card: !!card };
  const from = head.getBoundingClientRect().top; const tops = [], lefts = [];
  const look = async (n) => { for (let i = 0; i < n; i++) { await new Promise((r) => requestAnimationFrame(r)); const c = card.getBoundingClientRect(); tops.push(c.top); lefts.push(c.left); } };
  for (let y = 40; y <= 320; y += 40) { box.scrollTop = y; await look(1); }
  await look(12);
  const moved = Math.round(from - head.getBoundingClientRect().top);
  box.scrollTop = 0;
  await look(12);
  const span = (a) => Math.round((Math.max(...a) - Math.min(...a)) * 10) / 10;
  return { box: true, card: true, moved, down: span(tops), across: span(lefts), frames: tops.length };
})()`;

test("what Dismiss says: who asked, its case, and the hub's refusals", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const D = "__pillDismiss";
    assert.equal(await app.run(`${D}.askerName({ project: "prj_x" }, { name: "workhorse" })`), "Workhorse");
    assert.equal(await app.run(`${D}.askerName({ project: "prj_x" }, null)`), "Hive");
    assert.equal(await app.run(`${D}.askerName(null, null)`), "The assistant");
    assert.equal(
      await app.run(`${D}.dismissLine({ asker: "Workhorse", blocking: false, settled: false })`),
      "It leaves your Inbox with no answer. This cannot be undone.",
    );
    assert.equal(
      await app.run(`${D}.dismissLine({ asker: "The assistant", blocking: false, settled: false })`),
      "It leaves your Inbox with no answer. This cannot be undone.",
    );
    assert.equal(
      await app.run(`${D}.dismissLine({ asker: "Workhorse", blocking: true, settled: false })`),
      "Workhorse is waiting on this. Dismissing ends the wait with no answer. This cannot be undone.",
    );
    assert.equal(
      await app.run(`${D}.dismissLine({ asker: "Workhorse", blocking: true, settled: true })`),
      "Its thread was settled. If the thread is restored, this ask does not come back. This cannot be undone.",
    );
    // Raised for a running agent in the middle of its turn: it carries on, a permission not given.
    assert.equal(
      await app.run(`${D}.dismissLine({ asker: "Workhorse", blocking: true, settled: false, midTurn: true })`),
      "Workhorse is working and waiting on this. Dismissing lets it carry on with no answer: a permission counts as not given. This cannot be undone.",
    );
    // What a note does is the hint's to say, per case; the line never says it too.
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: false, settled: false })`), "Add a note to wake Workhorse, or leave blank to dismiss quietly.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "The assistant", blocking: false, settled: false })`), "Add a note to wake the assistant, or leave blank to dismiss quietly.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: true, settled: false })`), "Add a note to wake the thread with instructions, or leave blank to dismiss quietly.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: true, settled: false, midTurn: true })`), "Add a note to steer the running turn, or leave blank to dismiss quietly.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: true, settled: true })`), "Kept with the ask.");
    // Once there is a note (words, a file or a reference), what it does: never that blank dismisses quietly.
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: false, settled: false }, true)`), "Wakes Workhorse with this note.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "The assistant", blocking: false, settled: false }, true)`), "Wakes the assistant with this note.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: true, settled: false }, true)`), "Wakes the thread with this note.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: true, settled: false, midTurn: true }, true)`), "Steers the running turn.");
    assert.equal(await app.run(`${D}.dismissHint({ asker: "Workhorse", blocking: true, settled: true }, true)`), "Kept with the ask.");
    // Settled for Dismiss: archived, but never a hidden Hive worker, whose note still reaches its check-in.
    assert.equal(await app.run(`${D}.isSettledAskThread({ state: "archived" })`), true, "an archived thread");
    assert.equal(await app.run(`${D}.isSettledAskThread({ state: "active" })`), false, "a live thread");
    assert.equal(await app.run(`${D}.isSettledAskThread({ state: "archived", origin: { kind: "hub", hidden: true } })`), false, "an archived hidden worker");
    assert.equal(await app.run(`${D}.isSettledAskThread(null)`), false, "no thread");
    // A Settled row (the Inbox's Settled fold, NeedsYou and MobileInbox) is settled, but never for a hidden worker.
    const worker = J({ state: "archived", origin: { kind: "hub", hidden: true } });
    assert.equal(await app.run(`${D}.isSettledAskThread({ state: "active" }, true)`), true, "a Settled row");
    assert.equal(await app.run(`${D}.isSettledAskThread(null, true)`), true, "a Settled row whose thread is not known");
    assert.equal(await app.run(`${D}.isSettledAskThread(${worker}, true)`), false, "a hidden worker on a Settled row");
    assert.equal(await app.run(`${D}.isSettledAskThread({ state: "active", origin: { kind: "hub", hidden: true } }, true)`), false, "a live hidden worker on a Settled row");
    // So a hidden worker's Settled row says the unsettled case: its note still wakes the worker's check-in.
    const workerFacts = `{ asker: "Hive", blocking: true, settled: ${D}.isSettledAskThread(${worker}, true) }`;
    assert.equal(await app.run(`${D}.dismissLine(${workerFacts})`), "Hive is waiting on this. Dismissing ends the wait with no answer. This cannot be undone.");
    assert.equal(await app.run(`${D}.dismissHint(${workerFacts})`), "Add a note to wake the thread with instructions, or leave blank to dismiss quietly.");
    // What More on a Settled row tells the window, built as AskMoreMenu builds it: a hidden worker's is not settled, a
    // settled thread's is; its landing goes with it.
    const askOf = J({ id: "ask_x", state: "open", blocking: true, title: "Pick the day", thread: "thr_w", project: "prj_x", raised: { by: { kind: "thread", thread: "thr_w" } } });
    const menu = (thread) => app.run(`(() => { const land = () => null; const d = ${D}.dismissMenuArgs({ ask: ${askOf}, thread: ${thread}, role: null, settled: true, landing: land }, null); return { ask: d.ask, asker: d.asker, blocking: d.blocking, settled: d.settled, midTurn: d.midTurn, landing: d.landing === land, from: d.from, line: ${D}.dismissLine(d), hint: ${D}.dismissHint(d) }; })()`);
    assert.deepEqual(await menu(J({ id: "thr_w", project: "prj_x", state: "archived", origin: { kind: "hub", hidden: true } })), {
      ask: "ask_x", asker: "Hive", blocking: true, settled: false, midTurn: false, landing: true, from: null,
      line: "Hive is waiting on this. Dismissing ends the wait with no answer. This cannot be undone.",
      hint: "Add a note to wake the thread with instructions, or leave blank to dismiss quietly.",
    }, "an archived hidden worker on a Settled row");
    assert.deepEqual(await menu(J({ id: "thr_w", project: "prj_x", state: "archived" })), {
      ask: "ask_x", asker: "Hive", blocking: true, settled: true, midTurn: false, landing: true, from: null,
      line: "Its thread was settled. If the thread is restored, this ask does not come back. This cannot be undone.",
      hint: "Kept with the ask.",
    }, "an archived thread on a Settled row");
    assert.equal(await app.run(`${D}.inTurn({ thread: "thr_a", turn: "turn-1", raised: { by: { kind: "hub" } } }, { state: "active" })`), true, "the hub's, in a turn");
    assert.equal(await app.run(`${D}.inTurn({ thread: "thr_a", turn: "turn-1", raised: { by: { kind: "hub" } } }, { state: "archived" })`), false, "its thread settled");
    assert.equal(await app.run(`${D}.inTurn({ thread: "thr_a", turn: "turn-1", raised: { by: { kind: "thread", thread: "thr_a" } } }, null)`), false, "an agent's own ask");
    assert.equal(await app.run(`${D}.inTurn({ thread: "thr_a", raised: { by: { kind: "hub" } } }, null)`), false, "in no turn");
    assert.equal(await app.run(`${D}.noteMost`), undefined, "no ceiling on a dismissal's note");
    const longNote = Array.from({ length: 800 }, (_, i) => `Paragraph ${i}: why this is dismissed.`).join("\n\n");
    assert.equal(await app.run(`${D}.noteToSend(${J(`  ${longNote}  `)})`), longNote, "trimmed, never cut");
    assert.deepEqual(await app.run(`${D}.dismissRefusal("conflict: the ask is answered")`), { closed: true, words: "This was already answered." });
    assert.deepEqual(await app.run(`${D}.dismissRefusal("conflict: the ask is withdrawn")`), { closed: true, words: "This ask was already withdrawn." });
    assert.deepEqual(await app.run(`${D}.dismissRefusal("connection lost")`), { closed: false, words: "The ask was not dismissed. Check the connection and try again." });
    const name = `(m) => (m === "mem_sam" ? "Sam" : "")`;
    const NOW = 1_800_000_000_000;
    const words = (w) => app.run(`${D}.withdrawnWords(${J(w)}, "mem_me", ${name}, ${NOW})`);
    // Its own command, by a member: a dismissal, said with when, and the note under whose it is.
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_me" }, at: NOW - 2 * 60_000, note: " Not needed ", explicit: true }), { who: "You dismissed this ask 2 min ago", note: "Not needed", label: "Your note" });
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_sam" }, at: NOW - 5_000, note: "", explicit: true }), { who: "Sam dismissed this ask just now", note: "", label: "Sam\u2019s note" });
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_sam" }, note: "Later.", explicit: true }), { who: "Sam dismissed this ask", note: "Later.", label: "Sam\u2019s note" }, "no time recorded: none said");
    // Past a week a bare date, said "on".
    const old = await words({ by: { kind: "member", member: "mem_me" }, at: NOW - 9 * 86_400_000, note: "", explicit: true });
    assert.match(old.who, /^You dismissed this ask on \S/, J(old));
    // A thread withdrew it, or nothing is known of it.
    assert.deepEqual(await words({ by: { kind: "thread", thread: "thr_x" }, note: "The venue includes one.", explicit: true }), { who: "", note: "The venue includes one.", label: "" });
    assert.deepEqual(await app.run(`${D}.withdrawnWords(null, "mem_me", ${name})`), { who: "", note: "", label: "" });
    // The record withdrew it as a member acted on something else: never a dismissal.
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_me" }, note: "its thread was archived" }), { who: "", note: "Its thread was settled, so this ask was withdrawn.", label: "" }, "settled with its thread");
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_me" }, note: "the message it followed was edited" }), { who: "", note: "the message it followed was edited", label: "" }, "an edit");
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_me" }, note: "a rule answers it", rule: "rul_x" }), { who: "", note: "a rule answers it", label: "" }, "a rule");
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_me" }, note: "a rule answers it", rule: "rul_x", explicit: true }), { who: "", note: "a rule answers it", label: "" }, "a rule, whatever else it says");
    assert.deepEqual(await words({ by: { kind: "member", member: "mem_me" }, note: "" }), { who: "", note: "", label: "" }, "recorded before dismissals were marked");
    // One state on the wire, two words on screen.
    const word = (a) => app.run(`${D}.stateWord(${J(a)})`);
    assert.equal(await word({ state: "withdrawn", withdrawn: { by: { kind: "member", member: "mem_me" }, explicit: true } }), "Dismissed");
    assert.equal(await word({ state: "withdrawn", withdrawn: { by: { kind: "thread", thread: "thr_x" }, explicit: true } }), "Withdrawn", "its asker withdrew it");
    assert.equal(await word({ state: "withdrawn", withdrawn: { by: { kind: "member", member: "mem_me" }, note: "its thread was archived" } }), "Withdrawn", "settled with its thread");
    assert.equal(await word({ state: "answered" }), "Answered");
    assert.equal(await word({ state: "open" }), "");
    // The send's own refusals and limit live beside the answer's (refusal.ts, withdrawAsk.ts): the same words.
    assert.equal(await app.run(`${D}.dismissRefusal("conflict: the ask is answered or withdrawn").words`), "This was already answered.");
    // Only the conflict closes the question: a refusal that merely names a withdrawal (who may withdraw) does not.
    assert.deepEqual(
      await app.run(`${D}.dismissRefusal("not allowed: an ask is withdrawn by the thread that raised it, or a member")`),
      { closed: false, words: "The ask was not dismissed. Check the connection and try again." },
    );
    // The note as it is sent: its ends trimmed, never cut.
    assert.equal(await app.run(`${D}.noteToSend("  Not needed  \\n")`), "Not needed");
    assert.equal(await app.run(`${D}.noteToSend("   ")`), "");
    assert.equal(await app.run(`${D}.noteToSend(" " + "y".repeat(30_000) + " ")`), "y".repeat(30_000));
  } finally {
    await app.close();
  }
});

test("an open blocking ask: Escape keeps it; Dismiss ask withdraws it with its note, answers nothing, and it leaves Needs you", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  // A mouse, said rather than left to headless Chrome's own pointer: More is a mouse's 32px here (a finger's is 44).
  try {
    await app.listen();
    const project = app.world.projects[0];
    const thread = discussion(app.hub, project, "Launch planning (dismiss)");
    const blocking = raise(app.hub, thread, "Pick the release day (blocking)", true);
    const other = raise(app.hub, thread, "Pick the release day (ordinary)", false);
    assert.equal(askRow(app.hub, blocking).blocking, true);
    const before = threadRow(app.hub, thread);

    step("Needs you lists both");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`${listed(blocking)} && ${listed(other)}`, 20_000);
    await app.run(SPY);

    step("opened by its address: More ends the head row; its menu holds Dismiss ask");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${blocking}`)}; true`);
    await app.until(`!!${view(blocking)}?.querySelector('.akv-a .aop')`, 20_000);
    const head = await app.run(`(() => { const m = ${view(blocking)}.querySelector('.akv-acts'); const b = m.querySelector('.akd-more'); const r = b.getBoundingClientRect(); return { label: b.getAttribute('aria-label'), last: [...m.querySelectorAll('button')].at(-1) === b, size: [Math.round(r.width), Math.round(r.height)], inside: r.right <= m.getBoundingClientRect().right + 1 }; })()`);
    assert.deepEqual(head, { label: "More", last: true, size: [32, 32], inside: true }, J(head));
    assert.deepEqual(await app.run(bareControls), [], "a bare control on the ask's screen");

    step("Dismiss ask asks first: the focus on Keep ask, the blocking case said");
    await askToDismiss(app, view(blocking));
    const q = await app.run(`(() => { const d = ${DIALOG}; return { title: d.querySelector('.akd-t')?.textContent.trim(), line: d.querySelector('.akd-q')?.textContent.trim(), label: d.querySelector('.akd-l')?.textContent.trim(), max: d.querySelector('textarea')?.maxLength, hint: d.querySelector('.akd-h')?.textContent.trim(), buttons: [...d.querySelectorAll('.akd-b button')].map((b) => b.textContent.trim()) }; })()`);
    assert.equal(q.title, "Dismiss this ask?");
    assert.ok(q.line.includes("is waiting on this. Dismissing ends the wait with no answer.") && q.line.endsWith("This cannot be undone.") && !q.line.includes("note"), q.line);
    assert.equal(q.label, "Note (optional)");
    assert.equal(q.max, -1, "no maxlength: a note of any length");
    assert.equal(q.hint, "Add a note to wake the thread with instructions, or leave blank to dismiss quietly.");
    assert.deepEqual(q.buttons, ["Keep ask", "Dismiss ask"]);
    assert.deepEqual(await app.run(bareControls), [], "a bare control in the question");
    if (SHOTS) await app.shot(join(SHOTS, "dismiss-ask-1440-ink.png"));

    step("Escape keeps the ask: nothing sent, the focus back on More");
    await key(app, "Escape");
    await app.until(`!${dialogOpen}`, 10_000);
    await app.until(`document.activeElement?.classList.contains('akd-more')`, 10_000);
    await sleep(300);
    assert.deepEqual(await sent(app), [], "nothing sent");
    assert.equal(askRow(app.hub, blocking).state, "open");

    step("the note takes any length: 25,000+ characters scroll inside the field, no counter, the buttons in reach");
    await askToDismiss(app, view(blocking));
    assert.equal(await app.run(`!!${DIALOG}.querySelector('.akd-c')`), false, "no counter");
    assert.equal(await app.run(`${DIALOG}.querySelector('textarea').getAttribute('aria-describedby')`), "akd-h", "the hint is read with the field");
    await click(app, await app.run(centre(`${DIALOG}.querySelector('textarea')`)));
    const LONG = Array.from({ length: 300 }, (_, i) => `Paragraph ${i}: the venue moved, so this question no longer applies; https://example.com/${"v".repeat(60)}`).join("\n\n");
    assert.ok(LONG.length > 25_000, String(LONG.length));
    await app.send("Input.insertText", { text: LONG });
    await app.until(`${DIALOG}.querySelector('textarea').value.length === ${LONG.length}`, 15_000);
    const fit = await app.run(`(() => { const d = ${DIALOG}, t = d.querySelector('textarea'), r = t.getBoundingClientRect(), b = [...d.querySelectorAll('.akd-b button')].map((x) => x.getBoundingClientRect()); return { inner: t.scrollHeight > t.clientHeight, wide: t.scrollWidth <= t.clientWidth + 1, tall: r.height <= innerHeight * 0.5, dialog: d.scrollWidth <= d.clientWidth + 1, reach: b.every((x) => x.bottom <= innerHeight + 1 && x.top >= 0) }; })()`);
    assert.deepEqual(fit, { inner: true, wide: true, tall: true, dialog: true, reach: true }, J(fit));
    assert.ok(await app.run(noOverflow), "no sideways scroll");
    if (SHOTS) await app.shot(join(SHOTS, "dismiss-ask-long-note-1440-ink.png"));
    await key(app, "Escape");
    await app.until(`!${dialogOpen}`, 10_000);
    assert.deepEqual(await sent(app), [], "kept: nothing sent");

    step("Dismiss ask with a note: ask.withdraw alone");
    await askToDismiss(app, view(blocking));
    assert.equal(await app.run(`${DIALOG}.querySelector('textarea').value`), "", "asked again, the note starts empty");
    await click(app, await app.run(centre(`${DIALOG}.querySelector('textarea')`)));
    // A note of many paragraphs past 25,000 characters: sent and kept whole.
    const SAID = `We ship whenever the venue is ready.\n\n${LONG}`;
    await app.send("Input.insertText", { text: SAID });
    await app.until(`${DIALOG}.querySelector('textarea').value === ${J(SAID)}`, 15_000);
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await waitFor("the ask withdrawn", () => askRow(app.hub, blocking)?.state === "withdrawn");
    const row = askRow(app.hub, blocking);
    assert.equal(row.withdrawn.note, SAID, "kept whole");
    assert.equal(row.withdrawn.by.kind, "member");
    assert.ok(row.parts.every((p) => !p.answer), "no part answered");
    const names = await sent(app);
    assert.ok(names.includes("ask.withdraw"), J(names));
    assert.ok(!names.some((n) => n.startsWith("ask.answer")), `never an answer: ${J(names)}`);
    assert.deepEqual(await app.run(`window.__sent.find(([n]) => n === 'ask.withdraw')[1]`), { ask: blocking, note: SAID });

    step("the toast says so, with no Undo; the screen goes where Back goes; it leaves Needs you");
    await app.until(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim().startsWith('Dismissed “')`, 10_000);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]')`), false, "no Undo: it is final (Option C: Open thread and View, never a fake Undo)");
    await app.until(`!${view(blocking)} && !${dialogOpen}`, 15_000);
    await app.until(`!${listed(blocking)} && ${listed(other)}`, 20_000);
    assert.equal(askRow(app.hub, other).state, "open", "the other ask stays");

    step("the next ask at once, the toast still up: More is reached; answered meanwhile, the question closes and says so");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${other}`)}; true`);
    await app.until(`!!${view(other)}?.querySelector('.akv-a .aop')`, 20_000);
    // The first dismissal's toast (its actions' 7 seconds) is at the next ask's foot: More is reached with it still up, and
    // its menu's rows are pressed, never the toast.
    await app.until(`!!${view(other)}?.querySelector('.akd-more')`, 20_000);
    assert.equal(await app.run(TOAST_UP), true, "the first dismissal's toast is still up");
    const foot = await untilFoot(app, view(other));
    assert.ok(inFoot(foot), `the toast at the ask's foot, its head clear: ${J(foot)}`);
    await askToDismiss(app, view(other), click, { byKey: true });
    const answered = cmd(app.hub, "ask.answer", { ask: other, part: "day", value: { kind: "chosen", options: ["mon"] } });
    assert.ok(answered.ok !== false, J(answered).slice(0, 400));
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`!${dialogOpen} && document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim() === 'This was already answered.'`, 15_000);
    assert.equal(askRow(app.hub, other).state, "answered");

    step("with a note, its thread is told the note and woken");
    // The dismissal's own wakes, by its command: the other ask's answer above wakes the thread too, in a message of its
    // own, as the member's direct word is never joined to a note that carries none.
    const woken = await waitFor("its thread woken with the note", () => {
      const by = hubEvents(app.hub).find((e) => e.kind === "ask.withdrawn" && e.row?.id === blocking)?.cause?.id;
      const now = by ? wakes(app.hub, thread).filter((e) => e.cause?.id === by) : [];
      return now.length ? now : null;
    });
    assert.equal(woken.length, 1, `told once: ${J(woken).slice(0, 600)}`);
    // Told as a message queued for its next turn: read while it still waits there (a turn may take it at once).
    const [told, ...again] = (threadRow(app.hub, thread).queued ?? []).filter((m) => (m.text ?? "").includes("We ship whenever the venue is ready."));
    assert.deepEqual(again, [], "the note in one message alone");
    if (told) {
      assert.ok(told.text.includes("Pick the release day (blocking)") && told.text.includes(blocking), told.text);
      assert.ok(told.text.includes("Dismissing is not an answer"), told.text);
      assert.ok(told.text.includes("Paragraph 299:"), "the long note told whole");
      assert.equal(told.by.kind, "hub", J(told));
    }
    assert.ok(askRow(app.hub, blocking).parts.every((p) => !p.answer), "still no part answered");

    step("read later: Dismissed, who dismissed it and when, the note under Your note; no More, no answer bar, nothing to pick");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${blocking}`)}; true`);
    await app.until(`${view(blocking)}?.dataset.state === 'withdrawn'`, 20_000);
    const read = await app.run(`(() => { const v = ${view(blocking)}; return { badge: v.querySelector('.akv-st')?.textContent.trim(), by: v.querySelector('.akv-wd .akd-by')?.textContent.trim(), label: v.querySelector('.akv-wd .akd-nl')?.textContent.trim(), wd: v.querySelector('.akv-wd')?.textContent ?? '', named: v.querySelector('.akv-wd')?.getAttribute('aria-label'), more: !!v.querySelector('.akd-more'), bar: !!v.querySelector('.akb'), inputs: v.querySelectorAll('.akv-a input:not([disabled])').length, pos: !!v.querySelector('.akv-pos') }; })()`);
    assert.equal(read.badge, "Dismissed");
    assert.match(read.by, /^You dismissed this ask (just now|\d+ min ago)$/, J(read));
    assert.equal(read.label, "Your note");
    assert.equal(read.named, "Dismissed");
    assert.ok(read.wd.includes("We ship whenever the venue is ready.") && read.wd.includes("Paragraph 299:"), "the long note shown whole");
    assert.ok(await app.run(noOverflow), "a long note read later: no sideways scroll");
    assert.ok(await app.run(`(() => { const w = ${view(blocking)}.querySelector('.akv-wd'); return w.scrollWidth <= w.clientWidth + 1; })()`), "the note wraps");
    assert.equal(read.more, false);
    assert.equal(read.bar, false, "no answer bar");
    assert.equal(read.inputs, 0, "nothing can be chosen");
    assert.equal(read.pos, false, "in no order");

    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("the card in a thread: its Dismiss, Dismiss ask, and it is withdrawn with nothing answered", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  // A mouse, said rather than left to headless Chrome's own pointer: More is a mouse's 32px here (a finger's is 44).
  try {
    await app.listen();
    const project = app.world.projects[0];
    const thread = discussion(app.hub, project, "Launch planning (card)");
    const title = "Pick the release day (card)";
    const id = raise(app.hub, thread, title, false);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    const card = `document.querySelector(${J(`.th article.ask[aria-label="${title}"]`)})`;
    await app.until(`!!${card}`, 30_000);
    await app.run(SPY);
    assert.equal(await app.run(`${DISMISS_IN_THREAD(card)}.getAttribute('aria-label')`), "Dismiss this ask");
    assert.equal(await app.run(`!!${MORE(card)}`), false, "no More on a card in a thread");

    const before = threadRow(app.hub, thread);
    const wokenBefore = wakes(app.hub, thread).length;
    await dismissInThread(app, card);
    assert.equal(await app.run(`${DIALOG}.querySelector('.akd-q').textContent.trim()`), "It leaves your Inbox with no answer. This cannot be undone.");
    assert.equal(await app.run(`${DIALOG}.querySelector('.akd-h').textContent.trim()`), "Add a note to wake Hive, or leave blank to dismiss quietly.");
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await waitFor("the card's ask withdrawn", () => askRow(app.hub, id)?.state === "withdrawn");
    const row = askRow(app.hub, id);
    assert.equal(row.withdrawn.note, "");
    assert.ok(row.parts.every((p) => !p.answer), "no part answered");
    const names = await sent(app);
    assert.ok(names.includes("ask.withdraw") && !names.some((n) => n.startsWith("ask.answer")), J(names));
    step("with no note, its thread is not woken");
    await sleep(500);
    const after = threadRow(app.hub, thread);
    assert.equal(after.state, before.state, "its thread is not woken");
    assert.equal((after.queued ?? []).length, (before.queued ?? []).length, "nothing written into its thread");
    assert.equal(wakes(app.hub, thread).length, wokenBefore, "no message queued or steered for it");
    await app.until(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim().startsWith('Dismissed “')`, 10_000);
    await app.until(`!${dialogOpen}`, 10_000);
    assert.equal(await app.run(`__pillDismiss.done()`), false, "a thread places no focus of its own: the window sends it back as it would");

    step("a card its thread keeps by id (a discussion of the ask) stays where it is and repaints as dismissed, the keyboard on what says so");
    // A loose card in a thread is drawn from the open asks, so its host lets it go once withdrawn (thread/Thread.tsx,
    // outside this slice); a card the screen keeps by id (a turn's ask block, a discussion's ask) stays and repaints.
    const kept = raise(app.hub, thread, "Pick the release day (kept card)", false);
    const made = cmd(app.hub, "thread.create", { project, title: "Discussing the release day", harness: "claude-code", ask: kept });
    assert.ok(made.ok !== false, J(made).slice(0, 400));
    const about = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Discussing the release day")?.id;
    assert.ok(about, "the discussion made");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(about)} } })`);
    const keptCard = `document.querySelector('.th .th-ask article.ask')`;
    await app.until(`${keptCard}?.getAttribute('aria-label') === ${J("Pick the release day (kept card)")} && !!${DISMISS_IN_THREAD(keptCard)}`, 30_000);
    await dismissInThread(app, keptCard);
    // From the press until it repaints, the card never leaves the page: the same element, connected every frame.
    await app.run(`(() => { const el = ${keptCard}; window.__kept = el; window.__keptLost = 0; const watch = () => { if (!el.isConnected) window.__keptLost++; if (window.__keptWatch) requestAnimationFrame(watch); }; window.__keptWatch = true; requestAnimationFrame(watch); return true; })()`);
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await waitFor("the kept card's ask withdrawn", () => askRow(app.hub, kept)?.state === "withdrawn");
    await app.until(`!!${keptCard}?.querySelector(${J(`#ask-${kept}-wd`)})`, 15_000);
    const painted = await app.run(`(() => { const c = ${keptCard}; return { word: [...c.querySelectorAll(':scope > p.q')].map((p) => p.textContent.trim()), by: c.querySelector('.akd-by')?.textContent.trim(), more: !!c.querySelector('.akd-more'), inputs: c.querySelectorAll('input:not([disabled])').length, gap: (() => { const w = c.querySelector(':scope > .akd-wd'); return Math.round(w.getBoundingClientRect().top - w.previousElementSibling.getBoundingClientRect().bottom); })() }; })()`);
    assert.ok(painted.gap >= 12, `who dismissed it stands off what the ask says: ${J(painted)}`);
    assert.ok(!painted.word.includes("Dismissed"), `said once, by who dismissed it: ${J(painted)}`);
    assert.match(painted.by ?? "", /^You dismissed this ask/, J(painted));
    assert.equal(painted.more, false, "no More on a dismissed ask");
    assert.equal(painted.inputs, 0, "nothing to answer");
    await app.until(`document.activeElement?.id === ${J(`ask-${kept}-wd`)}`, 10_000).catch(async (e) => {
      const at = await app.run(`(() => { const a = document.activeElement; return { active: a ? a.tagName + '.' + String(a.className) + (a.id ? '#' + a.id : '') : null, label: a?.getAttribute?.('aria-label') ?? null, where: a?.parentElement ? String(a.parentElement.className).slice(0, 60) + ' < ' + String(a.closest('article, header, section')?.className ?? '').slice(0, 60) : null, wd: !!document.getElementById(${J(`ask-${kept}-wd`)}), dialog: ${dialogOpen} }; })()`).catch((x) => String(x));
      throw new Error(`${e.message}: ${J(at)}`);
    });
    const stayed = await app.run(`(() => { window.__keptWatch = false; return { lost: window.__keptLost, same: window.__kept === ${keptCard}, connected: window.__kept.isConnected }; })()`);
    assert.deepEqual(stayed, { lost: 0, same: true, connected: true }, "the card stayed where it was");

    step("a kept card answered meanwhile: it stays, shown answered, and the keyboard stays on it, never the composer");
    const late = raise(app.hub, thread, "Pick the release day (answered meanwhile)", false);
    const made2 = cmd(app.hub, "thread.create", { project, title: "Discussing the late release day", harness: "claude-code", ask: late });
    assert.ok(made2.ok !== false, J(made2).slice(0, 400));
    const about2 = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Discussing the late release day")?.id;
    assert.ok(about2, "the second discussion made");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(about2)} } })`);
    await app.until(`${keptCard}?.getAttribute('aria-label') === ${J("Pick the release day (answered meanwhile)")} && !!${DISMISS_IN_THREAD(keptCard)}`, 30_000);
    await dismissInThread(app, keptCard);
    await app.run(`(() => { window.__late = ${keptCard}; return true; })()`);
    const answeredLate = cmd(app.hub, "ask.answer", { ask: late, part: "day", value: { kind: "chosen", options: ["mon"] } });
    assert.ok(answeredLate.ok !== false, J(answeredLate).slice(0, 400));
    // Under the open question the card holds its ask, then shows how it ended: answered, its Dismiss gone.
    await app.until(`window.__late.isConnected && !${DISMISS_IN_THREAD("window.__late")} && ${dialogOpen}`, 15_000).catch(async (e) => {
      const why = await app.run(`({ connected: window.__late.isConnected, dismiss: !!${DISMISS_IN_THREAD("window.__late")}, dialog: ${dialogOpen}, card: ${keptCard}?.getAttribute('aria-label') ?? null })`).catch((x) => String(x));
      throw new Error(`${e.message}: ${J(why)}`);
    });
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`!${dialogOpen} && document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim() === 'This was already answered.'`, 15_000);
    assert.equal(askRow(app.hub, late).state, "answered");
    await app.until(`document.activeElement === window.__late`, 10_000).catch(async (e) => {
      const at = await app.run(`(() => { const a = document.activeElement; return { active: a ? a.tagName + '.' + String(a.className).slice(0, 60) : null, label: a?.getAttribute?.('aria-label') ?? null, composer: !!a?.closest?.('.cmp'), card: window.__late.isConnected, wd: !!document.getElementById(${J(`ask-${late}-wd`)}) }; })()`).catch((x) => String(x));
      throw new Error(`${e.message}: ${J(at)}`);
    });
    const landed = await app.run(`(() => { const a = document.activeElement; return { composer: !!a.closest('.cmp'), tabindex: a.getAttribute('tabindex'), same: a === ${keptCard}, dismiss: !!a.querySelector('.ask-dms') }; })()`);
    assert.deepEqual(landed, { composer: false, tabindex: "-1", same: true, dismiss: false }, `the keyboard on the card: ${J(landed)}`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("archiving a thread withdraws its open asks, blocking or not, and they leave Needs you", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const thread = discussion(app.hub, project, "Launch planning (archive)");
    const blocking = raise(app.hub, thread, "Pick the release day (archived, blocking)", true);
    const other = raise(app.hub, thread, "Pick the release day (archived)", false);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`${listed(blocking)} && ${listed(other)}`, 20_000);

    const archived = cmd(app.hub, "thread.archive", { thread });
    assert.ok(archived.ok !== false, J(archived).slice(0, 400));
    assert.equal(threadRow(app.hub, thread).state, "archived");
    for (const id of [blocking, other]) {
      const row = askRow(app.hub, id);
      assert.equal(row.state, "withdrawn", J(row).slice(0, 400));
      assert.equal(row.withdrawn.note, "its thread was archived");
    }
    await app.until(`!${listed(blocking)} && !${listed(other)}`, 20_000);

    step("restoring the thread does not bring them back");
    const back = cmd(app.hub, "thread.unarchive", { thread });
    assert.ok(back.ok !== false, J(back).slice(0, 400));
    for (const id of [blocking, other]) assert.equal(askRow(app.hub, id).state, "withdrawn");
    assert.ok(!askRow(app.hub, blocking).withdrawn.explicit, "the record's own withdrawal, not a dismissal");

    step("read later: it says its thread was settled, never that the member dismissed it");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${blocking}`)}; true`);
    await app.until(`${view(blocking)}?.dataset.state === 'withdrawn'`, 20_000);
    const read = await app.run(`(() => { const v = ${view(blocking)}; return { badge: v.querySelector('.akv-st')?.textContent.trim(), by: !!v.querySelector('.akv-wd .akd-by'), wd: v.querySelector('.akv-wd')?.textContent ?? '' }; })()`);
    assert.equal(read.badge, "Withdrawn");
    assert.equal(read.by, false, J(read));
    assert.ok(read.wd.includes("Its thread was settled, so this ask was withdrawn.") && !read.wd.includes("dismissed"), J(read));
  } finally {
    await app.close();
  }
});

/** A project of its own, so Needs you lists only the asks a test raised there. */
function freshProject(hub, name) {
  const out = cmd(hub, "project.create", { name });
  assert.ok(out.ok !== false, J(out).slice(0, 400));
  const id = rows(hub, "project").find((p) => p.name === name)?.id;
  assert.ok(id, `${name} made`);
  return id;
}
/** Every group of the list unfolded and shown whole: Settled is folded at first, and a group shows its first few. */
const openGroups = `(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`;
const li = (id) => `document.querySelector(${J(`.main.akn li[data-ask-id="${id}"]`)})`;
/** The page's view of its line to the hub, as the engine says it: `offline` with no line, else what it is. */
const lineSays = (line) => `(() => { const p = __pill.the(); for (const fn of p.statusListeners) fn(${line ? `{ ...p.status, line: ${J(line)} }` : "p.status"}); return true; })()`;

test("with no line to the hub, Dismiss sends nothing, keeps the note, says so, and the window still closes", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const thread = discussion(app.hub, project, "Launch planning (offline)");
    const id = raise(app.hub, thread, "Pick the release day (offline)", true);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
    await app.until(`!!${view(id)}?.querySelector('.akv-a .aop')`, 20_000);
    await app.run(SPY);
    await askToDismiss(app, view(id));
    await click(app, await app.run(centre(`${DIALOG}.querySelector('textarea')`)));
    await app.send("Input.insertText", { text: "Not needed any more." });
    await app.run(lineSays("offline"));
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`${DIALOG}?.querySelector('.akd-er[role=alert]')?.textContent.trim() === 'The ask was not dismissed. Check the connection and try again.'`, 10_000);
    const look = await app.run(`(() => { const d = ${DIALOG}; return { note: d.querySelector('textarea').value, keep: d.querySelector('.akd-keep').disabled, go: d.querySelector('.akd-go').textContent.trim() }; })()`);
    assert.deepEqual(look, { note: "Not needed any more.", keep: false, go: "Dismiss ask" }, "the note kept, nothing held");
    await sleep(300);
    assert.deepEqual((await sent(app)).filter((n) => n.startsWith("ask.")), [], "nothing sent, nothing waiting to be");
    assert.equal(askRow(app.hub, id).state, "open");
    await key(app, "Escape");
    await app.until(`!${dialogOpen}`, 10_000);
    await app.run(lineSays(null));
    assert.equal(askRow(app.hub, id).state, "open", "kept");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

/**
 * The page told it has no line until `UNDROP`, whatever the engine says meanwhile: the hub's own answer to the held
 * command moves the engine's status on, and would say the line is open again.
 */
const DROP = `(() => { const p = __pill.the(); const real = [...p.statusListeners]; window.__realListeners = real; p.statusListeners.clear(); const sticky = (s) => { for (const fn of real) fn({ ...s, line: 'offline' }); }; p.statusListeners.add(sticky); sticky(p.status); return true; })()`;
const UNDROP = `(() => { const p = __pill.the(); p.statusListeners.clear(); for (const fn of window.__realListeners) { p.statusListeners.add(fn); fn(p.status); } return true; })()`;
/**
 * Every command the page sends let through, but `ask.withdraw`'s answer held until `window.__letGo()`: the dismissal
 * is on its way (made, drawn ahead) and the line can drop under it.
 */
const HOLD = `(() => { const t = __pill.the(); const o = t.send.bind(t); window.__sent = []; t.send = (n, a, x) => { window.__sent.push([n, a]); const s = o(n, a, x); if (n !== 'ask.withdraw') return s; const answer = new Promise((res, rej) => { window.__letGo = () => s.answer.then(res, rej); }); return { id: s.id, answer }; }; return true; })()`;

test("the line lost with the dismissal on its way: the window closed at once, and the late answer changes nothing on screen", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const thread = discussion(app.hub, project, "Launch planning (mid-flight)");
    const id = raise(app.hub, thread, "Pick the release day (mid-flight)", true);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${id}`)}; true`);
    await app.until(`!!${view(id)}?.querySelector('.akv-a .aop')`, 20_000);
    await app.run(HOLD);
    await askToDismiss(app, view(id));

    step("sent with the line open: the window closes and the toast says so before the hub answers");
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`!${dialogOpen} && document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim().startsWith('Dismissed “')`, 10_000);
    assert.equal(await app.run(`typeof window.__letGo`), "function", "its answer still held");
    assert.deepEqual((await sent(app)).filter((n) => n.startsWith("ask.")), ["ask.withdraw"]);

    step("the line drops and comes back; the answer comes in: withdrawn, and nothing more is said");
    await app.run(DROP);
    await sleep(300);
    assert.equal(await app.run(dialogOpen), false, "nothing holds the member in a window");
    await app.run(UNDROP);
    await app.run(`window.__letGo(); true`);
    await waitFor("the ask withdrawn", () => askRow(app.hub, id)?.state === "withdrawn");
    await sleep(300);
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item[data-toast="asks-undo"][data-tone="fault"]:not([data-leaving])')`), false, "no fault for a dismissal taken");
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-a[data-undo]')`), false, "no Undo: it is final (Option C: Open thread and View, never a fake Undo)");
    assert.deepEqual((await sent(app)).filter((n) => n.startsWith("ask.")), ["ask.withdraw"], "sent once, never again");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("opened from the list's order, a dismissed ask gives way to the next, its title focused; one already withdrawn says so", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Dismiss in order");
    const thread = discussion(app.hub, project, "Launch planning (order)");
    // The list is newest first: the one raised last is listed first, and the one raised before it comes next.
    const second = raise(app.hub, thread, "Pick the release day (second)", false);
    const first = raise(app.hub, thread, "Pick the release day (first)", false);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!${li(first)} && !!${li(second)}`, 20_000);
    await app.run(openGroups);
    await click(app, await app.run(settledCentre(`${li(first)}.querySelector(':scope > button.ar')`)));
    await app.until(`!!${view(first)}?.querySelector('.akv-a .aop') && __pillFocus.openedFromList() === ${J(first)}`, 20_000);

    step("dismissed: the next ask opens, the keyboard on its title");
    await askToDismiss(app, view(first));
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await waitFor("the first dismissed", () => askRow(app.hub, first)?.state === "withdrawn");
    await app.until(`!!${view(second)}?.querySelector('.akv-a .aop') && document.activeElement?.id === ${J(`akv-${second}-h`)}`, 15_000);
    assert.match(await app.run(`document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim()`), /^Dismissed “/);
    assert.equal(await app.run(`__pillDismiss.done()`), true, "the next ask places the focus: the window leaves it alone");

    step("withdrawn by someone else while the question was open: it closes and says so");
    // The first dismissal's toast is still up, at the ask's foot: More from the keyboard.
    await askToDismiss(app, view(second), click, { byKey: true });
    const gone = cmd(app.hub, "ask.withdraw", { ask: second, note: "Handled elsewhere." });
    assert.ok(gone.ok !== false, J(gone).slice(0, 400));
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`!${dialogOpen} && document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-t')?.textContent.trim() === 'This ask was already withdrawn.'`, 15_000);
    assert.equal(askRow(app.hub, second).withdrawn.note, "Handled elsewhere.", "the first withdrawal stands");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("a Settled row's Restore thread sends thread.unarchive alone, and the keyboard lands on a real control", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Restore settled");
    const thread = discussion(app.hub, project, "Launch planning (restore)");
    const out = cmd(app.hub, "outcome.propose", { title: "Venue booked" }, thread);
    assert.ok(out.ok !== false, J(out).slice(0, 400));
    const ask = rows(app.hub, "ask").find((a) => a.thread === thread && a.state === "open")?.id;
    assert.ok(ask, "a proposal");
    const settled = cmd(app.hub, "thread.archive", { thread });
    assert.ok(settled.ok !== false, J(settled).slice(0, 400));
    assert.equal(askRow(app.hub, ask).state, "open", "a proposal stays when its thread is settled");

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.main.akn')`, 20_000);
    await app.until(`(${openGroups}, !!${li(ask)}?.querySelector('.akd-more'))`, 20_000);
    await app.run(SPY);

    step("More, then Restore thread: thread.unarchive { thread } and nothing else");
    await click(app, await app.run(settledCentre(`${li(ask)}.querySelector('.akd-more')`)));
    const RESTORE = `[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Restore thread')`;
    await app.until(`!!${RESTORE}`, 10_000);
    await click(app, await app.run(settledCentre(RESTORE)));
    await waitFor("the thread restored", () => threadRow(app.hub, thread)?.state !== "archived");
    assert.deepEqual(await app.run(`window.__sent.filter(([n]) => /^(thread|ask)\\./.test(n))`), [["thread.unarchive", { thread }]], "Restore sends thread.unarchive alone");
    assert.equal(askRow(app.hub, ask).state, "open", "the ask is still open, not dismissed");

    step("the row leaves Settled, and the keyboard is on a real control, never the page");
    await app.until(`!document.querySelector(${J(`.main.akn li.akd-st[data-ask-id="${ask}"]`)})`, 15_000);
    await app.until(`(() => { const a = document.activeElement; return !!a && a !== document.body && a.isConnected && !!a.closest('.main.akn') && a.matches('button, h1, [tabindex]'); })()`, 10_000).catch(async (e) => {
      const at = await app.run(`(() => { const a = document.activeElement; return a ? a.tagName + '.' + String(a.className) : null; })()`);
      throw new Error(`${e.message}: the keyboard is on ${at}`);
    });
    const on = await app.run(`(() => { const a = document.activeElement; return { row: a.closest('li')?.dataset.askId ?? null, ar: a.matches('button.ar'), h1: a.matches('h1') }; })()`);
    assert.ok((on.row === ask && on.ar) || on.h1, `the restored ask's row, else the heading: ${J(on)}`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("a Settled row: More is a thumb's target and never starts a swipe; Dismiss ask says the thread was settled, and the keyboard moves on", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Dismiss settled");
    const thread = discussion(app.hub, project, "Launch planning (settled)");
    // Proposals the record applies by itself on a yes: settling the thread keeps them, under Settled.
    for (const title of ["Press kit ready", "Photos ready"]) {
      const out = cmd(app.hub, "outcome.propose", { title }, thread);
      assert.ok(out.ok !== false, J(out).slice(0, 400));
    }
    const asks = rows(app.hub, "ask").filter((a) => a.thread === thread && a.state === "open").sort((a, b) => a.raised.at - b.raised.at).map((a) => a.id);
    assert.equal(asks.length, 2, "two proposals");
    const settled = cmd(app.hub, "thread.archive", { thread });
    assert.ok(settled.ok !== false, J(settled).slice(0, 400));
    for (const id of asks) assert.equal(askRow(app.hub, id).state, "open", "a proposal stays when its thread is settled");

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.main.akn')`, 20_000);
    // Settled is folded at first, and drawn only once its rows are known: unfolded as soon as it is there.
    await app.until(`(${openGroups}, !!${li(asks[0])}?.querySelector('.akd-more') && !!${li(asks[1])}?.querySelector('.akd-more'))`, 20_000).catch(async (e) => {
      const why = await app.run(`({ groups: [...document.querySelectorAll('.main .gp h2')].map((h) => h.textContent.trim()), rows: [...document.querySelectorAll('.main.akn li[data-ask-id]')].map((l) => l.dataset.askId + ':' + l.className), copy: ${J(asks)}.map((id) => !!__pill.the().row("ask", id)) })`).catch((x) => String(x));
      throw new Error(`${e.message}: ${J(why)}`);
    });
    const rowOrder = await app.run(`[...document.querySelectorAll('.main.akn li.akd-st')].map((l) => l.dataset.askId)`);
    assert.deepEqual([...rowOrder].sort(), [...asks].sort(), "both under Settled");
    const [x, y] = rowOrder;
    step("a Settled row names its thread, and its More holds Restore thread, Copy ID, a rule, Dismiss ask");
    assert.equal(await app.run(`${li(x)}.querySelector('.akr-an')?.textContent.trim()`), "In Launch planning (settled)");
    assert.equal(await app.run(`${li(x)}.querySelector('.akd-more').getAttribute('aria-haspopup')`), "menu");
    await click(app, await app.run(settledCentre(`${li(x)}.querySelector('.akd-more')`)));
    await app.until(`!!${ITEM}`, 10_000);
    const menu = await app.run(`[...document.querySelectorAll('[role=menuitem]')].map((m) => ({ t: m.textContent.trim(), rule: m.classList.contains('sep') }))`);
    assert.deepEqual(menu, [{ t: "Restore thread", rule: false }, { t: "Copy ID", rule: false }, { t: "Dismiss ask", rule: true }], J(menu));
    await key(app, "Escape");
    await app.until(`!${ITEM} && document.activeElement?.classList.contains('akd-more')`, 10_000);
    const target = await app.run(`(() => { const r = ${li(x)}.querySelector('.akd-more').getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })()`);
    assert.ok(target[0] >= 44 && target[1] >= 44, `a thumb's target: ${J(target)}`);

    step("a finger's drag that starts on More is not a swipe");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
    const drag = async (el) => {
      const [sx, sy] = await app.run(centre(el));
      const at = Date.now() / 1000;
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: sx, y: sy, id: 1 }], timestamp: at });
      for (let i = 1; i <= 8; i++) await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: sx - i * 20, y: sy, id: 1 }], timestamp: at + i * 0.016 });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [], timestamp: at + 0.2 });
      await sleep(400);
    };
    await drag(`${li(x)}.querySelector('.akd-more')`);
    assert.equal(await app.run(`${li(x)}.dataset.sw ?? null`), null, "the row did not swipe open");
    assert.equal(await app.run(`!!${ITEM}`), false, "nor did its menu open");
    assert.equal(threadRow(app.hub, thread).state, "archived", "nor did a long swipe restore its thread");
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await sleep(200);

    step("dismissed: the next Settled row's More takes the keyboard; the last, the screen's heading");
    await app.run(SPY);
    await askToDismiss(app, li(x));
    assert.ok((await app.run(`${DIALOG}.querySelector('.akd-q').textContent`)).startsWith("Its thread was settled."), "the settled case");
    assert.equal(await app.run(`${DIALOG}.querySelector('.akd-h').textContent.trim()`), "Kept with the ask.", "a settled thread is not woken");
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await waitFor("the first settled ask dismissed", () => askRow(app.hub, x)?.state === "withdrawn");
    await app.until(`!${li(x)} && document.activeElement?.closest('li')?.dataset.askId === ${J(y)} && document.activeElement.classList.contains('akd-more')`, 15_000);
    await askToDismiss(app, li(y));
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await waitFor("the second settled ask dismissed", () => askRow(app.hub, y)?.state === "withdrawn");
    await app.until(`!${li(y)} && document.activeElement?.matches('.main.akn h1')`, 15_000);
    const names = await sent(app);
    assert.ok(names.filter((n) => n === "ask.withdraw").length === 2 && !names.some((n) => n.startsWith("ask.answer")), J(names));
    assert.ok(!askRow(app.hub, x).parts.some((p) => p.answer), "nothing answered: no outcome made");
    assert.ok(askRow(app.hub, x).withdrawn.explicit, "a dismissal");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

test("a hidden Hive worker's Settled row: Dismiss ask says the unsettled case, never that its thread was settled", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = freshProject(app.hub, "Dismiss hidden worker");
    // A task said stuck tells the project's Hive: the hub opens a hidden check-in worker for it.
    const filed = cmd(app.hub, "item.file", { project, title: "Book the venue", closes_on: { kind: "manual" } });
    assert.ok(filed.ok !== false, J(filed).slice(0, 400));
    const item = filed?.result?.output?.item ?? rows(app.hub, "item").find((i) => i.project === project && i.title === "Book the venue")?.id;
    assert.ok(item, `the task filed: ${J(filed).slice(0, 300)}`);
    const stuck = cmd(app.hub, "item.stuck", { item, reason: "The venue has not answered." });
    assert.ok(stuck.ok !== false, J(stuck).slice(0, 400));
    const worker = await waitFor("a hidden Hive worker", () => rows(app.hub, "thread").find((t) => t.project === project && t.origin?.kind === "hub" && t.origin?.hidden), 30_000);
    const id = raise(app.hub, worker.id, "Pick the venue day (worker)", true);
    const settled = cmd(app.hub, "thread.archive", { thread: worker.id });
    assert.ok(settled.ok !== false, J(settled).slice(0, 400));
    assert.equal(threadRow(app.hub, worker.id).state, "archived");
    assert.equal(askRow(app.hub, id).state, "open", "a worker archived since it asked keeps its asks");

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.main.akn')`, 20_000);
    await app.until(`(${openGroups}, !!${li(id)}?.querySelector('.akd-more'))`, 20_000).catch(async (e) => {
      const why = await app.run(`({ groups: [...document.querySelectorAll('.main .gp h2')].map((h) => h.textContent.trim()), rows: [...document.querySelectorAll('.main.akn li[data-ask-id]')].map((l) => l.dataset.askId + ':' + l.className), copy: !!__pill.the().row("ask", ${J(id)}), thread: __pill.the().row("thread", ${J(worker.id)}) })`).catch((x) => String(x));
      throw new Error(`${e.message}: ${J(why)}`);
    });
    assert.equal(await app.run(`${li(id)}.classList.contains('akd-st')`), true, "under Settled");
    await app.run(SPY);
    await askToDismiss(app, li(id));
    const q = await app.run(`(() => { const d = ${DIALOG}; return { line: d.querySelector('.akd-q')?.textContent.trim(), hint: d.querySelector('.akd-h')?.textContent.trim() }; })()`);
    assert.match(q.line, / is waiting on this\. Dismissing ends the wait with no answer\. This cannot be undone\.$/, J(q));
    assert.ok(!q.line.includes("Its thread was settled"), J(q));
    assert.equal(q.hint, "Add a note to wake the thread with instructions, or leave blank to dismiss quietly.");
    await key(app, "Escape");
    await app.until(`!${dialogOpen}`, 10_000);
    assert.deepEqual((await sent(app)).filter((n) => n.startsWith("ask.")), [], "kept: nothing sent");
    assert.equal(askRow(app.hub, id).state, "open");
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

/** A toast that stays, as the update's is drawn (shell/Update.tsx): its version under its title, the download icon, Reload. */
const UPDATE_READY = `(__pill.toast({ id: "update-ready", text: "Update ready", subtitle: "Version 0.1.1-redpill.30", icon: "i-dl", duration: 0, silent: true, data: { update: "ready" }, action: { label: "Reload", primary: true, keepOpen: true, run: () => {} } }), true)`;
/**
 * An open ask against the deck at rest (a dismissal's toast is no card of it: it is at the ask's foot), its pane scrolled to the top: how far the head row starts under the deck's foot
 * (`gap`) and how far the column ends left of the deck (`side`), whether a press at More's centre lands on More (`hit`),
 * with where each is.
 */
const DECK_CLEAR = (scope) => `(() => {
  const v = ${scope}; v.scrollTop = 0;
  const a = v.querySelector('.akv-a'); const h = a.querySelector(':scope > .akv-h'); const m = v.querySelector('.akd-more');
  const s = document.querySelector('.u-toast-stack'); const sr = s.getBoundingClientRect();
  const cards = [...s.querySelectorAll('.u-toast-item:not([data-leaving], [data-tucked], [data-dock]) .u-toast-card')].map((c) => c.getBoundingClientRect());
  const bottom = Math.max(...cards.map((c) => c.bottom)); const left = Math.min(...cards.map((c) => c.left));
  const hr = h.getBoundingClientRect(); const mr = m.getBoundingClientRect();
  const at = document.elementFromPoint(mr.left + mr.width / 2, mr.top + mr.height / 2);
  const r = (x) => Math.round(x * 10) / 10;
  return { gap: r(hr.top - bottom), side: r(left - hr.right), hit: !!at && m.contains(at), persistent: s.dataset.persistent ?? null, expanded: s.dataset.expanded, deck: [r(sr.top), r(bottom), r(left)], rest: getComputedStyle(document.documentElement).getPropertyValue('--u-toast-persistent-h').trim(), head: [r(hr.top), r(hr.right)], more: [r(mr.top), r(mr.bottom)], pad: getComputedStyle(a).paddingTop, pane: Math.round(v.getBoundingClientRect().width), scroll: v.scrollTop, at: at ? at.tagName + '.' + String(at.className).slice(0, 60) : null };
})()`;
/** The deck at rest is held to its own box: no card, cut or not, above the stack's top or past the front card's foot and its peeks. */
const DECK_BOUNDS = `(() => {
  const s = document.querySelector('.u-toast-stack'); const top = s.getBoundingClientRect().top;
  const items = [...s.querySelectorAll('.u-toast-item:not([data-leaving], [data-tucked], [data-dock])')];
  const front = items.find((i) => i.dataset.index === '0')?.querySelector('.u-toast-card').getBoundingClientRect().height ?? 0;
  const cards = items.map((i) => {
    const n = Math.min(Number(i.dataset.index), 3); const ir = i.getBoundingClientRect(); const c = i.querySelector('.u-toast-card'); const cr = c.getBoundingClientRect();
    const inner = i.querySelector('.u-toast-in');
    return { id: i.dataset.toast, n, capped: i.dataset.capped ?? null, cap: i.style.getPropertyValue('--u-toast-cap') || null, natural: inner ? inner.offsetHeight + c.offsetHeight - c.clientHeight : null, drawn: c.offsetHeight, top: Math.round((Math.min(ir.top, cr.top) - top) * 10) / 10, bottom: Math.round((Math.max(ir.bottom, cr.bottom) - top) * 10) / 10, most: Math.round((front + n * 10) * 10) / 10 };
  });
  return { expanded: s.dataset.expanded, front: Math.round(front), ok: cards.length > 0 && cards.every((c) => c.top >= -0.5 && c.bottom <= c.most + 1), cards };
})()`;
/** What `expr` says once it holds still three reads running and `ok` holds of it (the deck, the stack's top and the ask's room move on transitions), else what it last said. */
async function settled(app, expr, ok, ms = 4000) {
  const end = Date.now() + ms;
  let last = null;
  let same = 0;
  for (;;) {
    const r = await app.run(expr);
    const k = J(r);
    same = k === last ? same + 1 : 0;
    last = k;
    if ((same >= 2 && ok(r)) || Date.now() > end) return r;
    await sleep(80);
  }
}
/** The head row starts 12px under the deck at rest (within a press's rounding), and never more than 36px under it. */
const underDeck = (r) => r.gap >= 11.5 && r.gap <= 36.5 && r.hit;
/** The pointer off the deck, so it rests (never fanned out) and holds no toast's time. */
const pointerAway = (app, height) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 8, y: height - 20, timestamp: NOW() });

test("a toast that stays (an update): the deck keeps its place under the bar and the ask starts under it, a dismissal's toast up at its foot or not; a short toast in front of it cuts it to the deck", async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.listen();
    const project = app.world.projects[0];
    const thread = discussion(app.hub, project, "Launch planning (toast that stays)");
    const first = raise(app.hub, thread, "Pick the release day (stays, first)", true);
    const next = raise(app.hub, thread, "Pick the release day (stays, next)", true);

    step("an update's toast is up and stays: the ask starts under it, More pressed at once");
    await app.run(UPDATE_READY);
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${first}`)}; true`);
    await app.until(`!!${view(first)}?.querySelector('.akv-a .aop') && document.querySelector('.u-toast-stack')?.dataset.persistent === '1'`, 20_000);
    await app.run(`document.fonts.ready.then(() => true)`);
    await pointerAway(app, 900);
    const alone = await settled(app, DECK_CLEAR(view(first)), underDeck);
    assert.equal(alone.persistent, "1", J(alone));
    assert.ok(underDeck(alone), `the head row 12px to 36px under the deck, More pressed directly: ${J(alone)}`);
    const floor = alone.deck[0];
    // Dismissed as a person would: More pressed where it is drawn, never asked from a script.
    await askToDismiss(app, view(first));
    await click(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
    await app.until(`${TOAST}?.querySelector('.u-toast-t')?.textContent.trim().startsWith('Dismissed “')`, 15_000);
    await app.until(`!${dialogOpen}`, 15_000);

    step("the next ask opens with both up: the deck at its floor and the ask under it, the dismissal's at the ask's foot");
    await app.run(`location.hash = ${J(`#/p/${project}/needs/${next}`)}; true`);
    await app.until(`!!${view(next)}?.querySelector('.akv-a .aop') && !!${MORE(view(next))}`, 20_000);
    await app.until(`document.querySelector('.u-toast-stack')?.dataset.persistent === '1' && ${TOAST_UP}`, 5_000);
    await pointerAway(app, 900);
    const both = await settled(app, DECK_CLEAR(view(next)), (r) => underDeck(r) && Math.abs(r.deck[0] - floor) <= 1);
    assert.ok(Math.abs(both.deck[0] - floor) <= 1, `the deck keeps its place under the bar (${floor}), never under the head row: ${J(both)}`);
    assert.ok(underDeck(both), `the head row 12px to 36px under the deck, More pressed directly: ${J(both)}`);
    const said = await untilFoot(app, view(next));
    assert.ok(inFoot(said), `the dismissal's at the ask's foot, never in the deck: ${J(said)}`);
    const bounds = await app.run(DECK_BOUNDS);
    assert.equal(bounds.expanded, "0", J(bounds));
    assert.ok(bounds.ok, `every card within the deck at rest: ${J(bounds)}`);
    await askToDismiss(app, view(next));
    await key(app, "Escape");
    await app.until(`!${dialogOpen}`, 10_000);
    assert.equal(askRow(app.hub, next).state, "open", "kept");

    step("the dismissal's toast gone: the update's keeps its place, and so does the ask");
    await pointerAway(app, 900);
    await app.until(`!${TOAST}`, 15_000);
    const after = await settled(app, DECK_CLEAR(view(next)), (r) => underDeck(r) && Math.abs(r.deck[0] - floor) <= 1);
    assert.equal(after.persistent, "1", J(after));
    assert.ok(Math.abs(after.deck[0] - floor) <= 1, `under the bar, where it always was (${floor}): ${J(after)}`);
    assert.ok(underDeck(after), `the head row 12px to 36px under the deck again, More pressed directly: ${J(after)}`);
    assert.ok(Math.abs(after.head[0] - both.head[0]) <= 1 && Math.abs(after.deck[1] - both.deck[1]) <= 1, `neither moved for it: ${J({ both, after })}`);

    step("a short toast in front of the tall update: the update stands at the stack's top, cut to the deck, and the ask holds still");
    // The head row, every frame for 700ms after `act`: the room over the ask never shrinks for the short toast (N1).
    const STEADY = (act) => `(async () => {
      const h = ${view(next)}.querySelector('.akv-a > .akv-h'); const tops = [];
      ${act};
      const end = performance.now() + 700;
      while (performance.now() < end) { tops.push(h.getBoundingClientRect().top); await new Promise((r) => requestAnimationFrame(r)); }
      return { min: Math.round(Math.min(...tops) * 10) / 10, max: Math.round(Math.max(...tops) * 10) / 10, frames: tops.length };
    })()`;
    const arrive = await app.run(STEADY(`__pill.toast({ id: "short-front", text: "Link copied", duration: 60000 })`));
    assert.ok(arrive.max - arrive.min <= 1 && Math.abs(arrive.min - after.head[0]) <= 1, `the ask holds still as the short toast arrives (${after.head[0]}): ${J(arrive)}`);
    await pointerAway(app, 900);
    const cut = await settled(app, DECK_BOUNDS, (r) => r.ok && r.cards.some((c) => c.id === "update-ready" && c.capped === "1"));
    assert.equal(cut.expanded, "0", J(cut));
    const update = cut.cards.find((c) => c.id === "update-ready");
    assert.equal(cut.cards.find((c) => c.n === 0)?.id, "short-front", J(cut));
    assert.equal(update?.capped, "1", `the taller card behind is cut: ${J(cut)}`);
    assert.ok(update.natural > update.drawn, `its whole height is still what is measured (.u-toast-in): ${J(cut)}`);
    assert.ok(cut.ok, `nothing above the stack's top or past the deck's foot: ${J(cut)}`);
    const short = await settled(app, DECK_CLEAR(view(next)), (r) => r.hit && r.gap >= 11.5);
    assert.ok(short.hit && short.gap >= 11.5, `the ask still 12px or more under the deck it makes: ${J(short)}`);
    assert.ok(Math.abs(short.head[0] - after.head[0]) <= 1, `the ask where it was under the update alone (${after.head[0]}): ${J(short)}`);
    if (SHOTS) await app.shot(join(SHOTS, "ask-deck-short-in-front-of-tall-desktop-1440x900-dark.png"));
    // Fanned out (the pointer over it), every card stands whole; let go, it is cut again.
    const deck = await app.run(`(() => { const r = document.querySelector('.u-toast-item[data-index="0"]').getBoundingClientRect(); return [r.left + 20, r.top + r.height / 2]; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: deck[0], y: deck[1], timestamp: NOW() });
    const fanned = await settled(app, DECK_BOUNDS, (r) => r.expanded === "1" && r.cards.every((c) => c.capped === null));
    assert.equal(fanned.expanded, "1", J(fanned));
    assert.ok(fanned.cards.every((c) => c.capped === null && c.cap === null), `fanned out, nothing is cut: ${J(fanned)}`);
    await pointerAway(app, 900);
    const again = await settled(app, DECK_BOUNDS, (r) => r.ok && r.expanded === "0" && r.cards.some((c) => c.capped === "1"));
    assert.ok(again.ok && again.cards.find((c) => c.id === "update-ready")?.capped === "1", `at rest, cut again: ${J(again)}`);
    // The short toast taken down: the update's alone again, and the ask never moved.
    const leave = await app.run(STEADY(`document.querySelector('.u-toast-item[data-toast="short-front"]:not([data-leaving]) .u-toast-x').click()`));
    assert.ok(leave.max - leave.min <= 1 && Math.abs(leave.min - after.head[0]) <= 1, `the ask holds still as the short toast leaves (${after.head[0]}): ${J(leave)}`);
    assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
  } finally {
    await app.close();
  }
});

for (const [surface, width, height, finger] of [
  ["desktop", 1440, 900, false],
  ["phone", 390, 844, true],
]) {
  test(`the update's toast leaves while a dismissal's is up at ${width}x${height}${finger ? " (coarse)" : ""}: the ask's room goes and the dismissal's toast keeps the ask's foot (P2-1)`, async (t) => {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    const press = finger ? tap : click;
    try {
      await app.listen();
      if (finger) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      const project = app.world.projects[0];
      const thread = discussion(app.hub, project, `Launch planning (update leaves ${surface})`);
      const first = raise(app.hub, thread, `Pick the release day (update leaves ${surface}, first)`, true);
      const next = raise(app.hub, thread, `Pick the release day (update leaves ${surface}, next)`, true);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/p/${project}/needs/${first}` });
      await app.until(`typeof __pill !== 'undefined' && !!${view(first)}?.querySelector('.akv-a .aop') && !!${MORE(view(first))}`, 30_000);
      await app.run(UPDATE_READY);
      await app.until(`document.querySelector('.u-toast-stack')?.dataset.persistent === '1'`, 5_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      if (!finger) await pointerAway(app, height);
      await settled(app, DECK_CLEAR(view(first)), underDeck);
      await askToDismiss(app, view(first), press);
      await press(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
      await app.until(`${TOAST}?.querySelector('.u-toast-t')?.textContent.trim().startsWith('Dismissed “')`, 15_000);
      await app.until(`!${view(first)} && !${dialogOpen}`, 15_000);
      await app.run(`location.hash = ${J(`#/p/${project}/needs/${next}`)}; true`);
      await app.until(`!!${view(next)}?.querySelector('.akv-a .aop') && !!${MORE(view(next))}`, 20_000);
      if (!finger) await pointerAway(app, height);
      const both = await settled(app, DECK_CLEAR(view(next)), underDeck);
      assert.ok(underDeck(both), `both up: the ask under the deck: ${J(both)}`);

      step(`${surface}: the update's toast goes, the dismissal's stays`);
      // Shown again by its id with a short time of its own: it leaves by itself, as an update applied would.
      await app.run(`(__pill.toast({ id: "update-ready", text: "Update ready", subtitle: "Version 0.1.1-redpill.30", icon: "i-dl", duration: 300, silent: true }), true)`);
      await app.until(`!document.querySelector('.u-toast-item[data-toast="update-ready"]') && document.querySelector('.u-toast-stack')?.dataset.persistent === undefined`, 5_000);
      const back = await settled(app, TOAST_FOOT(view(next)), (r) => inFoot(r) && r.pad === "0px", 3000);
      assert.equal(await app.run(TOAST_UP), true, "the dismissal's toast is still up");
      assert.equal(back.pad, "0px", `the ask's room is gone: ${J(back)}`);
      assert.ok(inFoot(back), `the dismissal's toast at the ask's foot, as with the update's up: ${J(back)}`);
      assert.deepEqual(pageErrors(app), [], "nothing went wrong on the page");
    } finally {
      await app.close();
    }
  });
}

/** Desktop (a mouse), Tablet and Phone (a finger's pointer, as the UI gate shoots them), and the wide desktop. */
const STAYS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
for (const [surface, width, height, finger] of STAYS) {
  test(`a toast that stays at ${width}x${height}${finger ? " (coarse)" : ""}, in Dark and in Light: the ask starts under the deck, alone and with a dismissal's toast in front, More pressed at once`, async (t) => {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    const press = finger ? tap : click;
    const tag = `${surface}-${width}x${height}${finger ? "-coarse" : ""}`;
    try {
      await app.listen();
      if (finger) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      const project = app.world.projects[0];
      const thread = discussion(app.hub, project, `Launch planning (stays ${surface})`);
      for (const mode of ["ink", "paper"]) {
        const theme = mode === "ink" ? "dark" : "light";
        step(`${surface} ${mode}: the update's toast alone`);
        const first = raise(app.hub, thread, `Pick the release day (stays ${surface} ${mode}, first)`, true);
        const next = raise(app.hub, thread, `Pick the release day (stays ${surface} ${mode}, next)`, true);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/p/${project}/needs/${first}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await app.until(`!!${view(first)}?.querySelector('.akv-a .aop') && !!${MORE(view(first))}`, 20_000);
        await app.run(UPDATE_READY);
        await app.until(`document.querySelector('.u-toast-stack')?.dataset.persistent === '1'`, 5_000);
        await app.run(`document.fonts.ready.then(() => true)`);
        if (!finger) await pointerAway(app, height);
        const alone = await settled(app, DECK_CLEAR(view(first)), underDeck);
        assert.ok(underDeck(alone), `${surface} ${mode}: the head row 12px to 36px under the deck, More pressed directly: ${J(alone)}`);
        assert.ok(await app.run(noOverflow), "nothing runs off the side");
        if (SHOTS) await app.shot(join(SHOTS, `ask-persistent-only-${tag}-${theme}.png`));

        step(`${surface} ${mode}: dismissed from More, pressed where it is drawn`);
        await askToDismiss(app, view(first), press);
        await press(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
        await app.until(`${TOAST}?.querySelector('.u-toast-t')?.textContent.trim().startsWith('Dismissed “')`, 15_000);
        await app.until(`!${view(first)} && !${dialogOpen}`, 15_000);
        await app.run(`location.hash = ${J(`#/p/${project}/needs/${next}`)}; true`);
        await app.until(`!!${view(next)}?.querySelector('.akv-a .aop') && !!${MORE(view(next))}`, 20_000);
        if (!finger) await pointerAway(app, height);
        const both = await settled(app, DECK_CLEAR(view(next)), (r) => underDeck(r) && Math.abs(r.deck[0] - alone.deck[0]) <= 1);
        assert.equal(await app.run(TOAST_UP), true, "the dismissal's toast is still up");
        assert.ok(Math.abs(both.deck[0] - alone.deck[0]) <= 1, `the deck keeps its place under the bar (${alone.deck[0]}): ${J(both)}`);
        assert.ok(underDeck(both), `${surface} ${mode}: the head row 12px to 36px under the deeper deck, More pressed directly: ${J(both)}`);
        const bounds = await app.run(DECK_BOUNDS);
        assert.ok(bounds.ok, `every card within the deck at rest: ${J(bounds)}`);
        assert.ok(await app.run(noOverflow), "nothing runs off the side");
        if (SHOTS) await app.shot(join(SHOTS, `ask-persistent-undo-${tag}-${theme}.png`));
        await askToDismiss(app, view(next), press);
        await key(app, "Escape");
        await app.until(`!${dialogOpen}`, 10_000);
        assert.equal(askRow(app.hub, next).state, "open", "kept");
      }
      assert.deepEqual(pageErrors(app), [], `nothing went wrong on the page at ${width}`);
    } finally {
      await app.close();
    }
  });
}

for (const [width, height] of [
  [1920, 1080],
  [2560, 1440],
]) {
  test(`a toast that stays on a wide desktop (${width}x${height}): the pane decides, the ask moves only where the deck can meet its column`, async (t) => {
    const app = await openApp({ width, height, hover: true, signal: t.signal });
    try {
      await app.listen();
      const project = app.world.projects[0];
      const thread = discussion(app.hub, project, `Launch planning (stays ${width})`);
      const id = raise(app.hub, thread, `Pick the release day (stays ${width})`, true);
      for (const mode of ["ink", "paper"]) {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/p/${project}/needs/${id}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await app.until(`!!${view(id)}?.querySelector('.akv-a .aop') && !!${MORE(view(id))}`, 20_000);
        await app.run(UPDATE_READY);
        await app.until(`document.querySelector('.u-toast-stack')?.dataset.persistent === '1'`, 5_000);
        await app.run(`document.fonts.ready.then(() => true)`);
        await pointerAway(app, height);
        // A pane of 1520px or more: the column clears the toast's side by 12px and keeps its top.
        const wide = (r) => r.pane >= 1520;
        const clear = (r) => r.hit && (wide(r) ? r.pad === "0px" && r.side >= 11.5 : underDeck(r));
        const r = await settled(app, DECK_CLEAR(view(id)), clear);
        assert.ok(clear(r), `${width} ${mode}: ${wide(r) ? "beside the deck, its top kept" : "under the deck"}: ${J(r)}`);
        if (width >= 2560) assert.ok(wide(r), `a 2560 window leaves a pane past 1520px: ${J(r)}`);
        assert.ok(await app.run(noOverflow), "nothing runs off the side");
        if (SHOTS) await app.shot(join(SHOTS, `ask-persistent-only-wide-${width}x${height}-${mode === "ink" ? "dark" : "light"}.png`));
      }
      assert.deepEqual(pageErrors(app), [], `nothing went wrong on the page at ${width}`);
    } finally {
      await app.close();
    }
  });
}

/** Desktop (a mouse), Tablet and Phone (a finger's pointer, as the UI gate shoots them). */
const SURFACES = [
  ["desktop", 1440, 900, false],
  ["ipad-landscape", 1194, 834, true],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];
for (const [surface, width, height, finger] of SURFACES) {
  test(`the toast a dismissal leaves is at the next ask's foot, over nothing of its head, at ${width}x${height}${finger ? " (coarse)" : ""}, in Dark and in Light: still as the ask scrolls, aside for More's menu`, async (t) => {
    const app = await openApp({ width, height, hover: !finger, signal: t.signal });
    // A finger, as the UI gate's tablet and phone shots have it: touch, and its taps.
    const press = finger ? tap : click;
    try {
      await app.listen();
      if (finger) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      const project = app.world.projects[0];
      const thread = discussion(app.hub, project, `Launch planning (toast ${surface})`);
      for (const mode of ["ink", "paper"]) {
        step(`${surface} ${mode}`);
        const first = raise(app.hub, thread, `Pick the release day (toast ${surface} ${mode}, first)`, true);
        const next = raise(app.hub, thread, `Pick the release day (toast ${surface} ${mode}, next)`, true, TALL);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/p/${project}/needs/${first}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        const pointer = await app.run(`['(any-hover: hover)', '(any-hover: none)', '(pointer: fine)', '(pointer: coarse)'].filter((q) => matchMedia(q).matches).join(' ')`);
        assert.equal(await app.run(`matchMedia(${J(finger ? "(any-hover: none)" : "(any-hover: hover)")}).matches`), true, `${finger ? "a finger" : "a mouse"}: ${pointer}`);
        await app.until(`!!${view(first)}?.querySelector('.akv-a .aop')`, 20_000);
        await askToDismiss(app, view(first), press);
        await press(app, await app.run(centre(`${DIALOG}.querySelector('.akd-go')`)));
        await app.until(`${TOAST}?.querySelector('.u-toast-t')?.textContent.trim().startsWith('Dismissed “')`, 15_000);
        await app.until(`!${view(first)} && !${dialogOpen}`, 15_000);

        step(`${surface} ${mode}: the next ask, the toast still up`);
        await app.run(`location.hash = ${J(`#/p/${project}/needs/${next}`)}; true`);
        await app.until(`!!${view(next)}?.querySelector('.akv-a .aop') && !!${MORE(view(next))}`, 20_000);
        await app.run(`document.fonts.ready.then(() => true)`);
        const foot = await untilFoot(app, view(next));
        assert.equal(await app.run(TOAST_UP), true, "the dismissal's toast is still up");
        console.log(`  foot ${J(foot)}`);
        assert.ok(foot.foot, `the toast at the ask's foot: ${J(foot)}`);
        assert.deepEqual(foot.over, [], `nothing of the ask's head under it: ${J(foot)}`);
        assert.ok(foot.hit, `More takes its press: ${J(foot)}`);
        assert.ok(await app.run(noOverflow), "nothing runs off the side");
        if (SHOTS) await app.shot(join(SHOTS, `ask-toast-foot-${surface}-${width}x${height}${finger ? "-coarse" : ""}-${mode === "ink" ? "dark" : "light"}.png`));
        await app.until(TOAST_RESTS, 3000);
        const under = await app.run(SCROLLED_UNDER(view(next)));
        console.log(`  scrolled ${J(under)}`);
        assert.ok(under.moved > 100, `the ask scrolled under it: ${J(under)}`);
        assert.ok(under.down <= 0.5 && under.across <= 0.5, `the toast holds still as the ask scrolls: ${J(under)}`);
        // More's menu opens, the toast still up: where they meet the deck steps aside, never over Dismiss ask.
        await askToDismiss(app, view(next), press, {
          menuOpen: async () => {
            assert.equal(await app.run(TOAST_UP), true, "the toast is still up with More's menu open");
            const menu = await app.until(`(() => { const r = ${TOAST_AND_MENU}; return r.hit && (!r.meets || r.yield === "1") ? r : null; })()`, 3000).catch(() => app.run(TOAST_AND_MENU));
            console.log(`  menu ${J(menu)}`);
            assert.ok(menuFirst(menu), `More's menu over the toast, Dismiss ask pressed directly: ${J(menu)}`);
          },
        });
        await key(app, "Escape");
        await app.until(`!${dialogOpen}`, 10_000);
        assert.equal(askRow(app.hub, next).state, "open", "kept");
      }
      assert.deepEqual(pageErrors(app), [], `nothing went wrong on the page at ${width}`);
    } finally {
      await app.close();
    }
  });
}

for (const [width, height] of [
  [1440, 900],
  [390, 844],
]) {
  test(`the question at ${width}, in Dark and in Light: in the window, nothing overlapping`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await app.listen();
      const project = app.world.projects[0];
      const thread = discussion(app.hub, project, `Launch planning (${width})`);
      const id = raise(app.hub, thread, `Pick the release day (${width})`, true);
      for (const mode of ["ink", "paper"]) {
        step(`${width} ${mode}`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/p/${project}/needs/${id}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await app.until(`!!${view(id)}?.querySelector('.akv-a .aop')`, 20_000);
        const more = await app.run(`(() => { const r = ${MORE(view(id))}.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })()`);
        if (width <= 600) assert.ok(more[0] >= 44 && more[1] >= 44, `a phone's target: ${J(more)}`);
        await askToDismiss(app, view(id));
        const look = await app.run(`(() => { const d = ${DIALOG}; const r = d.getBoundingClientRect(); const k = d.querySelector('.akd-keep').getBoundingClientRect(); const g = d.querySelector('.akd-go').getBoundingClientRect(); return {
          inside: r.left >= -1 && r.right <= innerWidth + 1 && r.top >= -1 && r.bottom <= innerHeight + 1,
          width: Math.round(r.width),
          keep: [Math.round(k.width), Math.round(k.height), Math.round(k.top)],
          go: [Math.round(g.width), Math.round(g.height), Math.round(g.top)],
          overlap: !(k.right <= g.left || g.right <= k.left || k.bottom <= g.top || g.bottom <= k.top),
          fault: getComputedStyle(d.querySelector('.akd-go')).backgroundColor !== getComputedStyle(d.querySelector('.akd-keep')).backgroundColor,
        }; })()`);
        assert.ok(look.inside, `in the window: ${J(look)}`);
        assert.equal(look.overlap, false, `the buttons apart: ${J(look)}`);
        assert.ok(look.fault, "Dismiss ask stands apart from Keep ask");
        if (width <= 600) {
          assert.ok(look.keep[1] >= 44 && look.go[1] >= 44, `44px tall on a phone: ${J(look)}`);
          assert.ok(look.keep[0] >= look.width - 40 && look.go[0] >= look.width - 40, `each the sheet's width: ${J(look)}`);
          assert.ok(look.keep[2] > look.go[2], `Keep ask the lower: ${J(look)}`);
        } else {
          assert.ok(look.width <= 480, `a window 480 wide at most: ${J(look)}`);
          assert.ok(look.keep[2] === look.go[2], `side by side: ${J(look)}`);
        }
        assert.ok(await app.run(noOverflow), "nothing runs off the side");
        assert.deepEqual(await app.run(bareControls), [], "a bare control in the question");
        if (SHOTS) await app.shot(join(SHOTS, `dismiss-ask-${width}-${mode}.png`));
        await key(app, "Escape");
        await app.until(`!${dialogOpen}`, 10_000);
        assert.equal(askRow(app.hub, id).state, "open", "kept");
      }
      assert.deepEqual(pageErrors(app), [], `nothing went wrong on the page at ${width}`);
    } finally {
      await app.close();
    }
  });
}
