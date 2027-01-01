// A thread or discussion renamed where it is named: a double-click, a double-tap or F2 on its row in the sidebar (Home's
// threads, a project's discussions, Snoozed and Settled), or a tap on its title in the thread's header (or More's
// Rename). Enter or leaving the field saves through `thread.rename`; Escape, an empty name or the same name sends
// nothing. On a phone a tap opens its thread at once, in the tap's own turn, so no double-tap renames there: a swiped
// row's More, a held row's menu and the thread's own title do.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------------------------------------ the pure pieces

const sent = [];
globalThis.__renameSend = (name, args) => {
  sent.push({ name, args });
  const title = String(args.title);
  return { answer: title === "refuse" ? Promise.resolve({ ok: false, reason: "the member named this thread; only the member renames it" }) : title === "raw" ? Promise.resolve({ ok: false, reason: "thr_01M9B4MHH1STZQ13ARPZQXGEZ7 not found: Error at reduce/run.rs:781" }) : Promise.resolve({ ok: true }) };
};
const R = await load("shell/inlineRename", { "../sync": "const send = (...a) => globalThis.__renameSend(...a);" });

test("what a rename typed comes to: trimmed, never empty, never the name it has", () => {
  assert.equal(R.renamed("  Lisbon trip  ", "Old"), "Lisbon trip");
  assert.equal(R.renamed("", "Old"), null);
  assert.equal(R.renamed("   \t ", "Old"), null);
  assert.equal(R.renamed("Old", "Old"), null);
  assert.equal(R.renamed("  Old ", "Old"), null, "the same name, spaced, is no change");
  assert.equal(R.renamed("Old", " Old  "), null);
  assert.equal(R.renamed("old", "Old"), "old", "a change of case is a change");
  assert.equal(R.renamed("A name", ""), "A name", "an untitled thread takes its first name");
  assert.equal(R.composing({ isComposing: true, keyCode: 13 }), true);
  assert.equal(R.composing({ isComposing: false, keyCode: 229 }), true);
  assert.equal(R.composing({ isComposing: false, keyCode: 13 }), false);
});

test("a double-tap: one row, a finger or a pen, close in time and place; a mouse is the browser's dblclick, once", () => {
  const t = R.doubleTaps();
  const tap = (key, at, x = 10, y = 10, pointer = "touch") => t.tap({ key, pointer, x, y, at });
  assert.equal(tap("a", 0), false);
  assert.equal(tap("a", 200), true, "two taps 200ms apart");
  assert.equal(tap("a", 300), false, "a third tap starts again");
  assert.equal(tap("a", 1000), false);
  assert.equal(tap("a", 1000 + R.DOUBLE_TAP_MS + 1), false, "too slow");
  assert.equal(tap("a", 1000 + 2 * R.DOUBLE_TAP_MS), true, "the slow one is a first tap of its own");
  assert.equal(tap("a", 5000, 10, 10), false);
  assert.equal(tap("b", 5100, 10, 60), false, "another row, a row away");
  assert.equal(tap("b", 5200, 10, 60), true);
  assert.equal(tap("c", 6000, 10, 10), false);
  assert.equal(tap("c", 6100, 10 + R.DOUBLE_TAP_PX + 1, 10), false, "too far");
  assert.equal(tap("d", 7000, 10, 10), false);
  assert.equal(tap("d", 7100, 10 + 20, 10 + 20), false, "20px each way is 28px away");
  assert.equal(tap("e", 8000, 10, 10), false);
  assert.equal(tap("e", 8100, 26, 22), true, "20px away");
  // A pen and a finger are not one gesture; a mouse never taps here.
  assert.equal(tap("f", 9000, 10, 10, "pen"), false);
  assert.equal(tap("f", 9100, 10, 10, "touch"), false);
  assert.equal(tap("g", 9500, 10, 10, "mouse"), false);
  assert.equal(tap("g", 9600, 10, 10, "mouse"), false);
  // Reset (a swipe, a sweep, an action pressed between): the next tap is a first one.
  assert.equal(tap("h", 10_000), false);
  t.reset();
  assert.equal(tap("h", 10_100), false);
  // The browser's own dblclick after a double-tap it also saw is the same gesture: one rename.
  assert.equal(tap("i", 20_000), false);
  assert.equal(tap("i", 20_150), true);
  assert.equal(t.dblclick("i", 20_160), false, "the dblclick of that double-tap");
  assert.equal(t.dblclick("i", 20_170), true, "echoed once: a mouse's own double-click right after is its own");
  assert.equal(t.dblclick("i", 20_200), true, "a mouse's double-clicks are never held back by each other");
  assert.equal(tap("j", 21_000), false);
  assert.equal(tap("j", 21_100), true);
  assert.equal(t.dblclick("k", 21_110), true, "another row's");
  assert.equal(tap("l", 30_000), false);
  assert.equal(tap("l", 30_100), true);
  assert.equal(t.dblclick("l", 30_100 + 601), true, "too late to be that double-tap's echo");
});

test("a double-tap renames the row its first tap was on, whatever lies under the second (the list moved)", () => {
  const t = R.doubleTaps();
  const second = (key, at, x = 10, y = 10, pointer = "touch") => t.second({ key, pointer, x, y, at });
  assert.equal(second("a", 0), null);
  assert.equal(second("b", 150)?.key, "a", "a draft row or a moved row under the second: still the first's row");
  assert.equal(second(null, 1000), null, "a first tap off any row starts nothing");
  assert.equal(second("c", 1100), null, "nor is it the first of two");
  assert.equal(second("c", 1200)?.key, "c");
  assert.equal(second("d", 2000), null);
  assert.equal(second(null, 2100)?.key, "d", "the second off any row (the row gone while it was drawn anew)");
  assert.equal(second("e", 3000, 10, 10, "pen"), null);
  assert.equal(second("e", 3100, 10, 10, "touch"), null, "a pen then a finger");
  assert.equal(second("f", 4000, 10, 10, "mouse"), null, "a mouse never taps");
  assert.equal(second("f", 4100, 10, 10, "mouse"), null);
  // The events' own times: a second tap stamped before the first (a page busy between) is no double-tap.
  assert.equal(second("g", 5000), null);
  assert.equal(second("g", 4990), null);
});

/** A field as bindRename sees it: its value, its document's focus, and its events. */
class Field extends EventTarget {
  constructor(value, focused = true) {
    super();
    this.value = value;
    this.ownerDocument = { hasFocus: () => this.focused };
    this.focused = focused;
  }
  key(key, more = {}) {
    const e = Object.assign(new Event("keydown", { cancelable: true }), { key, isComposing: false, keyCode: key === "Enter" ? 13 : key === "Escape" ? 27 : 0, ...more });
    this.dispatchEvent(e);
    return e;
  }
  blur() {
    this.dispatchEvent(new Event("blur"));
  }
}

test("the field's keys and blur: Enter saves once, Escape keeps the name, composing counts for nothing, a window blur waits", () => {
  const ends = [];
  // Enter saves, and the blur that follows (the field taken away) is not a second end.
  let f = new Field("Lisbon trip");
  R.bindRename(f, () => "Old", (how) => ends.push(how));
  const enter = f.key("Enter");
  assert.equal(enter.defaultPrevented, true);
  f.blur();
  assert.deepEqual(ends, [{ title: "Lisbon trip", focus: true }], "one end for Enter then blur");
  // Escape: nothing to send, the focus goes back; a blur after it ends nothing more.
  ends.length = 0;
  f = new Field("Not this");
  R.bindRename(f, () => "Old", (how) => ends.push(how));
  f.key("Escape");
  f.blur();
  assert.deepEqual(ends, [{ title: null, focus: true }]);
  // A word being composed (an input method): neither Enter nor Escape is the field's; then Enter is.
  ends.length = 0;
  f = new Field("東京");
  R.bindRename(f, () => "Old", (how) => ends.push(how));
  f.key("Enter", { isComposing: true });
  f.key("Escape", { isComposing: true });
  f.key("Enter", { keyCode: 229 });
  f.key("Escape", { keyCode: 229 });
  assert.deepEqual(ends, [], "composing: no end");
  f.key("Enter");
  assert.deepEqual(ends, [{ title: "東京", focus: true }]);
  // Leaving the field saves; empty or the same name saves nothing, but still ends.
  ends.length = 0;
  f = new Field("  Old  ");
  R.bindRename(f, () => "Old", (how) => ends.push(how));
  f.blur();
  assert.deepEqual(ends, [{ title: null, focus: false }]);
  // The window or the tab losing the focus: the field stays open with what was typed; leaving it later saves.
  ends.length = 0;
  f = new Field("Half typ", false);
  R.bindRename(f, () => "Old", (how) => ends.push(how));
  f.blur();
  assert.deepEqual(ends, [], "another app or tab took the focus: nothing saved, nothing closed");
  f.focused = true;
  f.value = "Half typed, then done";
  f.blur();
  assert.deepEqual(ends, [{ title: "Half typed, then done", focus: false }]);
  // Every key stays in the field: nothing above it hears one.
  const k = f.key("ArrowDown", { altKey: true });
  assert.equal(k.cancelBubble, true, "propagation stopped");
  // Unbound: nothing ends.
  ends.length = 0;
  f = new Field("x");
  const unbind = R.bindRename(f, () => "Old", (how) => ends.push(how));
  unbind();
  f.key("Enter");
  f.blur();
  assert.deepEqual(ends, []);
});

test("a rename sent: done, or refused in plain words", async () => {
  sent.length = 0;
  assert.equal(await R.sendRename("thr_1", "Fine"), null);
  assert.deepEqual(sent, [{ name: "thread.rename", args: { thread: "thr_1", title: "Fine" } }]);
  assert.equal(await R.sendRename("thr_1", "refuse"), "The member named this thread; only the member renames it");
  assert.equal(await R.sendRename("thr_1", "raw"), R.renameRefused(), "no id, no path, no stack on screen");
});

test("the click after a rename's second press: swallowed once, never the next press's, a key's or a script's", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  // A mouse's double-click whose release makes its click: that one alone.
  let c = R.trailingClick();
  c.pointerDown();
  c.mouseDown();
  c.expect(1000);
  c.mouseUp(1010);
  assert.equal(c.click(2), true, "the double-click's own click");
  assert.equal(c.click(1), false, "once");
  // Its release makes no click (the row gave way to its field), and the page is too busy for the timer: the next press
  // clicks, whether the page hears its pointerdown, its mousedown or both.
  for (const press of [["pointerDown", "mouseDown"], ["pointerDown"], ["mouseDown"]]) {
    c.expect(2000);
    c.mouseUp(2010);
    for (const on of press) c[on]();
    c.mouseUp(2020);
    assert.equal(c.click(1), false, `a new press (${press}) keeps its click`);
  }
  // The release never came (let go outside the window): a new press waits for nothing either.
  c.expect(3000);
  c.pointerDown();
  c.mouseDown();
  c.mouseUp(3010);
  assert.equal(c.click(1), false, "the press before was never let go");
  // A finger's: told at its pointerup, and the browser makes that tap's mousedown, mouseup and click after it.
  c.pointerDown();
  c.expect(4000);
  c.mouseDown();
  c.mouseUp(4001);
  assert.equal(c.click(1), true, "the second tap's own click, its mousedown before it");
  c.pointerDown();
  c.mouseDown();
  c.mouseUp(4100);
  assert.equal(c.click(1), false, "the next tap's");
  // A key's or a script's click is no pointer's: let through, and the one waited for is still swallowed.
  c.expect(5000);
  c.mouseUp(5001);
  assert.equal(c.click(0), false, "a click with no pointer");
  assert.equal(c.click(2), true, "the release's own, after it");
  // Over on its own: at the end of the release's task, or when the release comes too late.
  c.expect(6000);
  c.mouseUp(6001);
  t.mock.timers.tick(0);
  assert.equal(c.click(1), false, "the task is over");
  c.expect(7000);
  c.mouseUp(7501);
  assert.equal(c.click(1), false, "let go too late");
  // The timer of a wait already over never ends the one after it, though both are due: it is let go of first.
  t.mock.timers.reset();
  const due = [];
  const real = [globalThis.setTimeout, globalThis.clearTimeout];
  globalThis.setTimeout = () => due.push({ live: true }) - 1;
  globalThis.clearTimeout = (i) => due[i] && (due[i].live = false);
  try {
    c = R.trailingClick();
    for (const at of [8000, 8010]) {
      c.expect(at);
      c.mouseUp(at + 1);
    }
    assert.deepEqual(due.map((d) => d.live), [false, true]);
    assert.equal(c.click(2), true, "the second's own click");
    assert.deepEqual(due.map((d) => d.live), [false, false], "no timer left behind");
  } finally {
    [globalThis.setTimeout, globalThis.clearTimeout] = real;
  }
});

// ------------------------------------------------------------------------------------------------ in the page

const live = !!process.env.CHROME;
const { openApp } = live ? await import("./browser.mjs") : {};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args, by) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(by ? ["--as-thread-id", by] : []), "--data", hub]).toString());
const titleOf = (hub, id) => rows(hub, "thread").find((t) => t.id === id)?.title;
async function eventually(f, what, ms = 10_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await sleep(100);
  }
}

const LI = (id) => `document.querySelector('.col li.trw[data-thread-id="${id}"]')`;
/** A row by its name in the column (Snoozed and Settled rows carry no thread id). */
const ROW_NAMED = (name) => `[...document.querySelectorAll('.col li.trw')].find((l) => l.querySelector(':scope>.row .one')?.textContent === ${J(name)})`;
const FIELD = `document.querySelector('.col li.trw>input.row-rn')`;
const centre = (el) => `(() => { const e = ${el}; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.left + Math.min(40, r.width / 2), r.top + r.height / 2]; })()`;
/**
 * The point `centre` gives, once the element has come to rest: no animation or transition running on it or around it,
 * the same point three frames running, and the element the one a press there lands on. A menu opening is placed again
 * each frame (ui-sdk's positioning) until it holds still; a click at where its item was a frame ago lands on nothing.
 */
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
      const moving = document.getAnimations().some((a) => a.playState === 'running' && a.effect?.target instanceof Element && (a.effect.target.contains(e) || e.contains(a.effect.target)));
      const hit = document.elementFromPoint(p[0], p[1]);
      const at = p.join(',');
      same = !moving && hit && e.contains(hit) && at === last ? same + 1 : 0;
      last = at;
      if (same >= 2) return p;
    }
    if (performance.now() > end) throw new Error('never came to rest: ' + ${J(el)});
    await frame();
  }
})()`;

/** Counts the renames the page sends (and lets them through). */
const SPY = `(() => { if (window.__renames) return true; const t = __pill.the(); const send = t.send.bind(t); window.__renames = []; t.send = (n, a, o) => { if (n === 'thread.rename') __renames.push(a); return send(n, a, o); }; return true; })()`;
const renames = (app) => app.run(`window.__renames.length`);

/**
 * Input is stamped with when a person made it (`timestamp`, seconds), as a real device stamps it: the page reads
 * `timeStamp`, and a page busy opening a thread (seconds, in a headless browser drawing in software) handles a press
 * long after it was made. Sent without a stamp, each would be stamped when the busy page got to it.
 */
const NOW = () => Date.now() / 1000;
/** The mouse: one click (`count` 2 makes the second of a double-click), with modifiers (`8` Shift), made at `at`. */
async function click(app, [x, y], { count = 1, modifiers = 0, at = NOW() } = {}) {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, modifiers, timestamp: at });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: count, modifiers, timestamp: at });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: count, modifiers, timestamp: at + 0.008 });
}
/** A person's double-click: the second click 120ms after the first (opening a thread redraws the list's rows). */
async function dblclick(app, at, opts = {}) {
  const t = NOW();
  await click(app, at, { ...opts, count: 1, at: t });
  await click(app, at, { ...opts, count: 2, at: t + 0.12 });
}
const KEYS = { Enter: 13, Escape: 27, F2: 113, Tab: 9, ArrowDown: 40 };
async function key(app, k, modifiers = 0) {
  const base = { key: k, code: k, windowsVirtualKeyCode: KEYS[k], nativeVirtualKeyCode: KEYS[k], modifiers };
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base, ...(k === "Enter" ? { text: "\r", unmodifiedText: "\r" } : {}) });
  if (k === "Enter") await app.send("Input.dispatchKeyEvent", { type: "char", ...base, text: "\r", unmodifiedText: "\r" });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
}
const type = (app, text) => app.send("Input.insertText", { text });
/** The field focused, holding `value`, all of it selected. */
const fieldReady = (field, value) => `(() => { const f = ${field}; return !!f && document.activeElement === f && f.value === ${J(value)} && f.selectionStart === 0 && f.selectionEnd === f.value.length; })()`;

/** A finger: a tap at a point (touch emulation on), made at `at`. */
async function tap(app, [x, y], at = NOW()) {
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }], timestamp: at });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [], timestamp: at + 0.03 });
}
/** A person's double-tap: the second tap 150ms after the first. */
async function doubleTap(app, at) {
  const t = NOW();
  await tap(app, at, t);
  await tap(app, at, t + 0.15);
}
async function touchScreen(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}

/**
 * How long a tap may take to open what it opened: seconds on a page drawing in software beside other suites (four at
 * once flaked a 3s wait). A bound on the wait alone, never what is checked.
 */
const OPENS_MS = 15_000;

test("the sidebar: double-click, F2, Enter, Escape, blur, an empty or unchanged name, Shift and the row's actions", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const [a, b, c, d] = ["Rename me A", "Rename me B", "Rename me C", "Nothing in it yet"].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI(a)} && !!${LI(b)} && !!${LI(c)} && !!${LI(d)}`, 15_000);
    await app.run(SPY);

    // A double-click: the field in the row's place, the name in it selected, no actions or time beside it.
    const before = await app.run(`${LI(a)}.querySelector(':scope>.row').getBoundingClientRect().height`);
    await dblclick(app, await app.run(centre(`${LI(a)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, "Rename me A"));
    const look = await app.run(`(() => { const li = ${FIELD}.closest('li'); const f = li.querySelector('input'); const ra = li.querySelector(':scope>.ra'); const at = li.querySelector(':scope>.tr-at'); return { h: f.getBoundingClientRect().height, editing: li.dataset.editing, draggable: li.getAttribute('draggable'), ra: ra ? getComputedStyle(ra).display : 'none', at: at ? getComputedStyle(at).display : 'none', label: f.getAttribute('aria-label'), font: getComputedStyle(f).fontSize, row: li.querySelector(':scope>.row') }; })()`);
    assert.equal(look.h, before, "the field is the row's height");
    assert.equal(look.editing, "true");
    assert.equal(look.draggable, "false", "selecting words is never a drag");
    assert.equal(look.ra, "none");
    assert.equal(look.at, "none");
    assert.equal(look.label, "Rename thread");
    assert.equal(look.row, null, "the row's button gives way to the field");
    // Enter saves: the record, the row, and the focus back on the row.
    await type(app, "Renamed by double-click");
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, a) === "Renamed by double-click", "the record renamed");
    await app.until(`${LI(a)}?.querySelector(':scope>.row .one')?.textContent === 'Renamed by double-click' && document.activeElement === ${LI(a)}.querySelector(':scope>.row')`);
    assert.equal(await renames(app), 1);
    // A thread with nothing in it drawn after the rename is over (the one the first press opened, its turns read late
    // on a busy page): its composer, which takes the focus on its own, leaves it on the row Enter gave it back to.
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(d)} } })`);
    await app.until(`location.hash.includes(${J(d)}) && !!document.querySelector('.th .cmp #msg')`, 15_000);
    await sleep(1_500);
    assert.equal(await app.run(`document.activeElement === ${LI(a)}.querySelector(':scope>.row')`), true, `the focus stays on the renamed row, not ${await app.run(`document.activeElement?.className ?? null`)}`);
    assert.equal(rows(app.hub, "thread").find((t) => t.id === a)?.named_by, "member");
    // The first click opened the thread, whose composer takes the focus on its own as it is drawn (a thread with nothing
    // in it yet): however late it is drawn, or told to, the focus the rename gave back to the row stays there.
    await sleep(2_500);
    assert.equal(await app.run(`document.activeElement === ${LI(a)}.querySelector(':scope>.row')`), true, "the focus stays on the renamed row, never the composer's");

    // Escape: nothing sent, the name as it was, the focus back on the row.
    await dblclick(app, await app.run(centre(`${LI(b)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, "Rename me B"));
    await type(app, "Not this");
    await key(app, "Escape");
    await app.until(`!${FIELD} && ${LI(b)}.querySelector(':scope>.row .one')?.textContent === 'Rename me B' && document.activeElement === ${LI(b)}.querySelector(':scope>.row')`);
    // Empty, or only spaces: nothing sent. The same name: nothing sent.
    await dblclick(app, await app.run(centre(`${LI(b)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, "Rename me B"));
    await type(app, "   ");
    await key(app, "Enter");
    await app.until(`!${FIELD} && ${LI(b)}.querySelector(':scope>.row .one')?.textContent === 'Rename me B'`);
    await dblclick(app, await app.run(centre(`${LI(b)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, "Rename me B"));
    await key(app, "Enter");
    await app.until(`!${FIELD}`);
    await sleep(300);
    assert.equal(await renames(app), 1, "Escape, spaces and the same name send nothing");
    assert.equal(titleOf(app.hub, b), "Rename me B");

    // Shift (a range) and Cmd (a selection) never rename; neither does a double-click on the row's own actions.
    await dblclick(app, await app.run(centre(`${LI(c)}.querySelector(':scope>.row')`)), { modifiers: 8 });
    await sleep(250);
    assert.equal(await app.run(`!!${FIELD}`), false, "Shift+double-click");
    await app.run(`document.querySelector('.col .bulk-bar [aria-label="Clear selection"]')?.click()`);
    await app.run(`(() => { const ra = ${LI(c)}.querySelector(':scope>.ra'); ra.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2 })); ra.querySelector('button').dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2 })); })()`);
    await sleep(250);
    assert.equal(await app.run(`!!${FIELD}`), false, "a double-click on the row's actions");

    // F2 on the focused row; then leaving the field saves what it says.
    await app.run(`${LI(c)}.querySelector(':scope>.row').focus()`);
    await key(app, "F2");
    await app.until(fieldReady(FIELD, "Rename me C"));
    // Typing is the field's: Alt+arrows move the caret, never the thread in the list.
    const order = await app.run(`[...document.querySelectorAll('.col section[aria-label=Threads] li.trw[data-thread-id]')].map((l) => l.dataset.threadId).join()`);
    await key(app, "ArrowDown", 1);
    await sleep(300);
    assert.equal(await app.run(fieldReady(FIELD, "Rename me C").replace("f.selectionStart === 0 && ", "")), true, "the field keeps the key");
    assert.equal(await app.run(`[...document.querySelectorAll('.col section[aria-label=Threads] li.trw[data-thread-id]')].map((l) => l.dataset.threadId).join()`), order);
    assert.doesNotMatch(await app.run(`document.querySelector('[data-announcer=polite]')?.textContent ?? ''`), /moved to/, "no move said");
    await app.run(`${FIELD}.select()`);
    await type(app, "Renamed on blur");
    await app.run(`document.activeElement.blur()`);
    await eventually(() => titleOf(app.hub, c) === "Renamed on blur", "saved on blur");
    await app.until(`!${FIELD} && ${LI(c)}?.querySelector(':scope>.row .one')?.textContent === 'Renamed on blur'`);
    assert.equal(await renames(app), 2);

    // An open thread: the sidebar's rename shows in its header too; a click on the row still opens at once.
    await click(app, await app.run(centre(`${LI(b)}.querySelector(':scope>.row')`)));
    await app.until(`location.hash.includes(${J(b)}) && document.querySelector('#th-title')?.textContent === 'Rename me B' && !!${LI(b)}`, 2_000);
    await dblclick(app, await app.run(centre(`${LI(b)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, "Rename me B"));
    await type(app, "Open and renamed");
    await key(app, "Enter");
    await app.until(`document.querySelector('#th-title')?.textContent === 'Open and renamed'`);
    await eventually(() => titleOf(app.hub, b) === "Open and renamed", "the open thread renamed");

    // Snoozed and Settled rows rename the same way.
    cmd(app.hub, "thread.snooze", { thread: a, until: Date.now() + 86_400_000 });
    cmd(app.hub, "thread.archive", { thread: c });
    // Opened at once, the row maybe still in the list: the fold stays open all the same (settled-fold-race.test.mjs).
    for (const fold of ["Snoozed", "Settled"]) {
      await app.until(`!!document.querySelector('.col .tfl[aria-label=${fold}] .fh')`);
      await app.run(`(() => { const h = document.querySelector('.col .tfl[aria-label=${fold}] .fh'); if (h.getAttribute('aria-expanded') !== 'true') h.click(); })()`);
      await app.until(`document.querySelector('.col .tfl[aria-label=${fold}] .fh')?.getAttribute('aria-expanded') === 'true'`);
    }
    for (const [id, was, to] of [[a, "Renamed by double-click", "Snoozed, renamed"], [c, "Renamed on blur", "Settled, renamed"]]) {
      await app.until(`!!${ROW_NAMED(was)}`);
      // At rest first: the rows snoozed and settled just now leave the list above as the folds open, moving these up.
      await dblclick(app, await app.run(settledCentre(`${ROW_NAMED(was)}?.querySelector(':scope>.row')`)));
      await app.until(fieldReady(FIELD, was));
      await type(app, to);
      await key(app, "Enter");
      await eventually(() => titleOf(app.hub, id) === to, `${to} in the record`);
      await app.until(`!!${ROW_NAMED(to)}`);
    }
  } finally {
    await app.close();
  }
});

test("a project's discussions rename from the sidebar, and a refusal is said in plain words", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const SEC = `.col section[aria-label="Discussions"]`;
    const id = await app.until(`document.querySelector(${J(`${SEC} li.trw[data-thread-id]`)})?.dataset.threadId`, 20_000);
    const was = titleOf(app.hub, id) ?? "";
    await app.run(SPY);
    await dblclick(app, await app.run(centre(`${LI(id)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, was));
    assert.equal(await app.run(`${FIELD}.getAttribute('aria-label')`), "Rename discussion");
    await type(app, "A discussion, renamed");
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, id) === "A discussion, renamed", "the discussion renamed");
    await app.until(`${LI(id)}?.querySelector(':scope>.row .one')?.textContent === 'A discussion, renamed'`);

    // The hub's refusal, a real one: the name sent is drawn ahead (blank, which a row says as "New thread"), the hub
    // refuses it, and the row goes back to its name on screen; the sidebar says why, without an id or a stack.
    await app.run(`(() => { const t = __pill.the(); const send = t.send.bind(t); window.__drawn = []; t.send = (n, a, o) => n === 'thread.rename' ? send(n, { ...a, title: '   ' }, o) : send(n, a, o); new MutationObserver(() => { const one = document.querySelector('.col li.trw[data-row-id=${J(id)}] .row .one'); if (one) __drawn.push(one.textContent); }).observe(document.querySelector('.col'), { subtree: true, childList: true, characterData: true }); })()`);
    await dblclick(app, await app.run(centre(`${LI(id)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, "A discussion, renamed"));
    await type(app, "Refused");
    await key(app, "Enter");
    const said = await app.until(`document.querySelector('.col .rn-why')?.textContent`);
    // Said at once by the app's announcer; the column itself holds no live region.
    assert.equal(await app.until(`document.querySelector('[data-announcer=urgent]')?.textContent`), said);
    assert.equal(await app.run(`document.querySelector('.col .rn-why').getAttribute('role')`), null);
    assert.doesNotMatch(said, /thr_|\.rs|\bat\b/);
    assert.match(said, /empty/i);
    await app.until(`${LI(id)}?.querySelector(':scope>.row .one')?.textContent === 'A discussion, renamed'`);
    assert.ok((await app.run(`__drawn`)).includes("New thread"), "the refused name was drawn ahead, then taken back");
    await sleep(300);
    assert.equal(await app.run(`${LI(id)}.querySelector(':scope>.row .one').textContent`), "A discussion, renamed", "the row shows its name again");
    assert.equal(titleOf(app.hub, id), "A discussion, renamed");
  } finally {
    await app.close();
  }
});

test("the thread's title: a click edits it in place, Enter and blur save, Escape keeps it, More has Rename", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const [a, b] = ["Header title A", "Header title B"].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
    const TITLE = `document.querySelector('#th-title')`;
    const BTN = `document.querySelector('#th-title>.th-title-btn')`;
    const IN = `document.querySelector('#th-title>.th-title-in')`;
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(a)} } })`);
    await app.until(`${TITLE}?.textContent === 'Header title A' && !!${BTN}`, 15_000);
    await app.run(SPY);
    // The heading is the title's button alone: no drag grip beside it, at rest or under the pointer.
    assert.equal(await app.run(`document.querySelectorAll('.thh .dgr').length + ${TITLE}.childElementCount`), 1, "the title's button alone, no grip");

    // A click: the field in the title's place and type, its name selected, still no grip, the header no taller.
    const head = await app.run(`document.querySelector('.thh').getBoundingClientRect().height`);
    await click(app, await app.run(centre(BTN)));
    await app.until(fieldReady(IN, "Header title A"));
    const look = await app.run(`({ grip: !!${TITLE}.querySelector('.dgr'), head: document.querySelector('.thh').getBoundingClientRect().height, font: getComputedStyle(${IN}).fontSize === getComputedStyle(${TITLE}).fontSize, id: ${IN}.parentElement.id })`);
    assert.deepEqual(look, { grip: false, head, font: true, id: "th-title" });
    await type(app, "Header renamed by Enter");
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, a) === "Header renamed by Enter", "renamed by Enter");
    await app.until(`${TITLE}.textContent === 'Header renamed by Enter' && document.activeElement === ${BTN}`);
    await app.until(`!!${LI(a)} && ${LI(a)}.querySelector(':scope>.row .one')?.textContent === 'Header renamed by Enter'`);

    // Keyboard: Enter on the focused title opens it; Escape keeps the name and gives the focus back.
    await key(app, "Enter");
    await app.until(fieldReady(IN, "Header renamed by Enter"));
    await type(app, "Not saved");
    await key(app, "Escape");
    await app.until(`!${IN} && ${TITLE}.textContent === 'Header renamed by Enter' && document.activeElement === ${BTN}`);
    // Leaving the field saves.
    await click(app, await app.run(centre(BTN)));
    await app.until(fieldReady(IN, "Header renamed by Enter"));
    await type(app, "Header renamed on blur");
    await app.run(`document.activeElement.blur()`);
    await eventually(() => titleOf(app.hub, a) === "Header renamed on blur", "renamed on blur");
    assert.equal(await renames(app), 2);

    // More, Rename: the same field, and it keeps the focus the menu gives back as it closes.
    const ITEM = `[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Rename')`;
    await click(app, await app.run(centre(`document.querySelector('.thh [aria-label=More]')`)));
    await app.until(`!!${ITEM}`);
    await click(app, await app.run(settledCentre(ITEM)));
    await app.until(fieldReady(IN, "Header renamed on blur"));
    await sleep(500);
    assert.equal(await app.run(fieldReady(IN, "Header renamed on blur")), true, "still open, focused and selected");
    await key(app, "Escape");
    await app.until(`!${IN}`);

    // Another thread opened while the field is open: the edit is dropped, never saved onto the one opened.
    await click(app, await app.run(centre(BTN)));
    await app.until(fieldReady(IN, "Header renamed on blur"));
    await type(app, "Stale words");
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(b)} } })`);
    await app.until(`location.hash.includes(${J(b)}) && ${TITLE}?.textContent === 'Header title B' && !${IN}`);
    await sleep(500);
    assert.equal(titleOf(app.hub, b), "Header title B", "the thread opened keeps its name");
    assert.equal(titleOf(app.hub, a), "Header renamed on blur", "the stale words are dropped");
    assert.equal(await app.run(`${TITLE}.textContent`), "Header title B");

    // A project's discussion: its title renames the same way.
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const d = await app.until(`document.querySelector('.col section[aria-label="Discussions"] li.trw[data-thread-id]')?.dataset.threadId`, 20_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(d)} } })`);
    const was = titleOf(app.hub, d) || "New thread";
    await app.until(`${TITLE}?.textContent === ${J(was)} && !!${BTN}`, 15_000);
    await click(app, await app.run(centre(BTN)));
    await app.until(`!!${IN} && document.activeElement === ${IN}`);
    assert.equal(await app.run(`${IN}.getAttribute('aria-label')`), "Rename discussion");
    await app.run(`${IN}.select()`);
    await type(app, "Discussion renamed in its header");
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, d) === "Discussion renamed in its header", "the discussion renamed");
    await app.until(`${TITLE}.textContent === 'Discussion renamed in its header'`);

    // The hub's refusal, from the title (a blank name sent): drawn under it with no live region (the pane goes inert
    // whole behind a modal), and said at once by the app's announcer.
    await app.run(`(() => { const t = __pill.the(); const send = t.send.bind(t); t.send = (n, a, o) => (n === 'thread.rename' ? send(n, { ...a, title: '   ' }, o) : send(n, a, o)); return true; })()`);
    await click(app, await app.run(centre(BTN)));
    await app.until(`!!${IN} && document.activeElement === ${IN}`);
    await app.run(`${IN}.select()`);
    await type(app, "Refused in its header");
    await key(app, "Enter");
    const why = await app.until(`document.querySelector('.th-mvw')?.textContent`, 10_000);
    assert.match(why, /empty/i);
    assert.equal(await app.run(`document.querySelector('.th-mvw').getAttribute('role')`), null);
    assert.equal(await app.until(`document.querySelector('[data-announcer=urgent]')?.textContent`), why);
    assert.equal(titleOf(app.hub, d), "Discussion renamed in its header");
  } finally {
    await app.close();
  }
});

/**
 * What each click a person made did in its own turn, once every handler of the page had run: whether the address had
 * already moved (`went`), and the clicks that reached the page at all (one swallowed at the window never does).
 */
const TURNS = `(() => { if (!window.__turns) { let was = location.hash; addEventListener('click', (e) => { if (e.isTrusted) was = location.hash; }, true); document.addEventListener('click', (e) => { if (e.isTrusted) __reached.push(e.target?.closest?.('.col') ? 'list' : 'elsewhere'); }, true); addEventListener('click', (e) => { if (e.isTrusted) __turns.push({ went: location.hash !== was, hash: location.hash }); }); } window.__turns = []; window.__reached = []; return true; })()`;

test("by touch: a double-tap renames on an iPad, where one tap still opens at once", { skip: !live && "CHROME is not set" }, async (t) => {
  const [width, height] = [834, 1194];
  const app = await openApp({ width, height, signal: t.signal });
  try {
    await touchScreen(app);
    const [a, b] = [`Tap me ${width} A`, `Tap me ${width} B`].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI(a)} && !!${LI(b)}`, 15_000);
    await app.run(SPY);

    // A double-tap: the field, in the row.
    await doubleTap(app, await app.run(centre(`${LI(a)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, `Tap me ${width} A`));
    const h = await app.run(`${FIELD}.getBoundingClientRect().height`);
    assert.ok(h >= 44, `a finger's field is 44px (${h})`);
    await type(app, `Tapped ${width}`);
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, a) === `Tapped ${width}`, "renamed by a double-tap");
    assert.equal(await renames(app), 1, "one gesture, one rename");

    // One tap opens the thread in its own turn, as always.
    await app.run(TURNS);
    await tap(app, await app.run(centre(`${LI(b)}.querySelector(':scope>.row')`)));
    await app.until(`location.hash.includes(${J(b)}) && document.querySelector('#th-title')?.textContent === ${J(`Tap me ${width} B`)}`, 3_000);
    assert.equal((await app.run(`__turns`))[0]?.went, true, "no wait for a second tap");
    assert.equal(await app.run(`!!${FIELD}`), false);
  } finally {
    await app.close();
  }
});

/** Every release of each kind of pointer, by its own `timeStamp`, and every click a person made, since the last call. */
const SEEN = `(() => { if (!window.__seen) { addEventListener('pointerup', (e) => (__seen[e.pointerType] ??= []).push(e.timeStamp), true); addEventListener('click', (e) => { if (e.isTrusted) __seen.clicks++; }, true); } window.__seen = { clicks: 0 }; return true; })()`;
/**
 * What iOS WebKit sends for quick taps when the window listens for dblclick (its double-tap-for-double-click): at the
 * last tap's point, with no pointer events, a press and a release with `detail` 2, the click they make, then the
 * dblclick, all in one task, each stamped when the page gets to it. Sent once the page has handled the taps (`n`
 * releases of `pointer` and as many clicks since `SEEN`) and a row lies at the point (rows drawn anew are waited for);
 * `busyMs` first holds the page as a busy one is held (a thread opening, a turn streaming), so all four come that much
 * later. The row they landed on, whether the page took the dblclick, and how long after the last release it came.
 */
const WEBKIT_TAPS = ([x, y], pointer, n, busyMs = 0) => `(async () => {
  const tick = () => new Promise((r) => setTimeout(r, 16));
  for (const until = performance.now() + 10000; (__seen[${J(pointer)}]?.length ?? 0) < ${n} || __seen.clicks < ${n}; await tick())
    if (performance.now() > until) throw new Error(${J(`the page never got to ${n} ${pointer} taps`)});
  let li = null;
  for (const until = performance.now() + 400; !(li = document.elementFromPoint(${x}, ${y})?.closest('.col li.trw')) && performance.now() < until; ) await tick();
  if (!li) return { row: null, taken: false, late: null };
  for (const until = performance.now() + ${busyMs}; performance.now() < until; );
  const at = document.elementFromPoint(${x}, ${y});
  const send = (type) => { const e = new MouseEvent(type, { bubbles: true, cancelable: true, composed: true, detail: 2, button: 0, buttons: type === 'mousedown' ? 1 : 0, clientX: ${x}, clientY: ${y}, view: window }); at.dispatchEvent(e); return e; };
  send('mousedown');
  send('mouseup');
  send('click');
  const dbl = send('dblclick');
  return { row: li.dataset.threadId ?? null, taken: dbl.defaultPrevented, late: Math.round(dbl.timeStamp - __seen[${J(pointer)}][${n - 1}]) };
})()`;
/** A dblclick alone, as assistive tools send it: no press, no click. The row it landed on, and whether the page took it. */
const DBLCLICK_ALONE = ([x, y]) => `(() => {
  const at = document.elementFromPoint(${x}, ${y});
  const li = at?.closest('.col li.trw');
  if (!li) return { row: null, taken: false };
  return { row: li.dataset.threadId ?? null, taken: !at.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, composed: true, detail: 2, clientX: ${x}, clientY: ${y}, view: window })) };
})()`;

test("a dblclick the browser makes of a finger's or a pen's taps never renames, however busy the page; a mouse's, and one alone, still do", { skip: !live && "CHROME is not set" }, async (t) => {
  for (const [width, height, phone] of [[834, 1194, false], [390, 844, true]]) {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (phone) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await touchScreen(app);
      const [a, b] = [`Made up ${width} A`, `Made up ${width} B`].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
      await app.run(SPY);
      const ROW = (id) => `${LI(id)}.querySelector(':scope>.row')`;
      const home = async () => {
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
        await app.until(`!!${LI(a)} && ${LI(a)}.checkVisibility() && !!${LI(b)} && ${LI(b)}.checkVisibility() && !location.hash.includes('/t/')`, 15_000);
      };

      // A tap on A, then on B 150ms later (a row apart: no double-tap), then what WebKit makes of the two, at once and
      // on a page busy for 900ms (long past any window after the taps): never a rename, and B opens as one tap opens it.
      // On a phone A is open by then and its list gone: a tap on A alone, and what WebKit makes of it has no row under it.
      for (const busyMs of phone ? [0, 900] : []) {
        await home();
        const pa = await app.run(centre(ROW(a)));
        await app.run(SEEN);
        await tap(app, pa);
        const got = await app.run(WEBKIT_TAPS(pa, "touch", 1, busyMs));
        assert.deepEqual({ row: got.row, taken: got.taken }, { row: null, taken: false }, `no row under WebKit's dblclick at ${width}, ${busyMs}ms busy`);
        await app.until(`location.hash.includes(${J(a)})`, 3_000);
        await sleep(300);
        assert.equal(await app.run(`!!${FIELD}`), false, `no rename after tapping A at ${width}, ${busyMs}ms busy`);
      }
      for (const busyMs of phone ? [] : [0, 900]) {
        await home();
        const [pa, pb] = [await app.run(centre(ROW(a))), await app.run(centre(ROW(b)))];
        await app.run(SEEN);
        const t = NOW();
        await tap(app, pa, t);
        await tap(app, pb, t + 0.15);
        const got = await app.run(WEBKIT_TAPS(pb, "touch", 2, busyMs));
        assert.deepEqual({ row: got.row, taken: got.taken }, { row: b, taken: false }, `WebKit's dblclick of A then B is not taken at ${width}, ${busyMs}ms busy (${got.late}ms after the release)`);
        if (busyMs) assert.ok(got.late > 600, `it came long after the taps (${got.late}ms)`);
        await app.until(`location.hash.includes(${J(b)})`, OPENS_MS);
        await sleep(300);
        assert.equal(await app.run(`!!${FIELD}`), false, `no rename after tapping A then B at ${width}, ${busyMs}ms busy`);
      }

      // A pen: a tap on A, then what WebKit makes of it on a busy page.
      await home();
      const p = await app.run(centre(ROW(a)));
      const pen = (type, [x, y], at) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, pointerType: "pen", timestamp: at });
      await app.run(SEEN);
      const u = NOW();
      await pen("mousePressed", p, u);
      await pen("mouseReleased", p, u + 0.03);
      const got = await app.run(WEBKIT_TAPS(p, "pen", 1, 900));
      assert.deepEqual({ row: got.row, taken: got.taken }, { row: phone ? null : a, taken: false }, `WebKit's dblclick of a pen's tap is not taken at ${width} (${got.late}ms after the release)`);
      await sleep(400);
      assert.equal(await app.run(`!!${FIELD}`), false, `no rename after a pen's tap at ${width}`);
      assert.equal(await renames(app), 0);

      // Long after the last tap, a dblclick alone (as assistive tools send) renames the row it is on.
      await sleep(800);
      await home();
      assert.deepEqual(await app.run(DBLCLICK_ALONE(await app.run(centre(ROW(b))))), { row: b, taken: true }, `a dblclick alone is taken at ${width}`);
      await app.until(fieldReady(FIELD, `Made up ${width} B`));
      await key(app, "Escape");
      await app.until(`!${FIELD}`);
    } finally {
      await app.close();
    }
  }
  // A mouse: a double-click renames; a click, then a dblclick alone at once (a mouse's press and release mark nothing),
  // renames too.
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const [a, b] = ["Mouse made A", "Mouse made B"].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI(a)} && !!${LI(b)}`, 15_000);
    const ROW = (id) => `${LI(id)}.querySelector(':scope>.row')`;
    await dblclick(app, await app.run(centre(ROW(a))));
    await app.until(fieldReady(FIELD, "Mouse made A"));
    await key(app, "Escape");
    await app.until(`!${FIELD}`);
    await sleep(800);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI(b)}`, 15_000);
    const q = await app.run(centre(ROW(b)));
    await app.run(SEEN);
    await click(app, q);
    await app.until(`(__seen.mouse?.length ?? 0) >= 1 && __seen.clicks >= 1`);
    assert.deepEqual(await app.run(DBLCLICK_ALONE(q)), { row: b, taken: true }, "a dblclick right after a mouse's click is taken");
    await app.until(fieldReady(FIELD, "Mouse made B"));
    await key(app, "Escape");
  } finally {
    await app.close();
  }
});

test("a phone: a tap opens its thread in the tap's own turn, with no wait for a second; a second on top of it presses nothing; a cancelled press keeps it shut", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await touchScreen(app);
    const a = cmd(app.hub, "thread.create", { title: "Tap once A", harness: "claude-code" }).result.output.row.id;
    const ROW = `${LI(a)}.querySelector(':scope>.row')`;
    const home = async () => {
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await app.until(`!!${LI(a)} && ${LI(a)}.checkVisibility() && location.hash === "#/"`, 15_000);
    };
    await home();
    await app.run(SPY);
    const opened = `location.hash.includes(${J(a)}) && document.querySelector('#th-title')?.textContent === 'Tap once A'`;

    // One tap: gone to before the click's own turn is over.
    await app.run(TURNS);
    await tap(app, await app.run(centre(ROW)));
    await app.until(opened, 3_000);
    const [turn] = await app.run(`__turns`);
    assert.ok(turn?.went && turn.hash.includes(a), `opened at 0ms: ${J(turn)}`);

    // Tapped twice out of habit: open all the same, never a rename, and the second tap presses nothing on the thread.
    await home();
    await app.run(TURNS);
    await doubleTap(app, await app.run(centre(ROW)));
    await app.until(opened, 3_000);
    await sleep(500);
    assert.deepEqual(await app.run(`__reached`), ["list"], "the second tap's click is swallowed");
    assert.equal(await app.run(`!!${FIELD}`), false, "no rename");
    assert.equal(await renames(app), 0);
    assert.ok(await app.run(opened), "the thread stays");

    // The next tap, on its own, is a press as any other.
    await app.run(TURNS);
    await tap(app, [195, 300]);
    await app.until(`__reached.length === 1`, 3_000);

    // A press the browser takes back (a scroll, a long-press callout): no tap, and the list stays.
    await home();
    const p = await app.run(centre(ROW));
    const t = NOW();
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: p[0], y: p[1], id: 1 }], timestamp: t });
    await app.send("Input.dispatchTouchEvent", { type: "touchCancel", touchPoints: [], timestamp: t + 0.03 });
    await sleep(600);
    assert.equal(await app.run(`location.hash`), "#/", "the list stays");
  } finally {
    await app.close();
  }
});

/** The Threads list's head (Home's, a project's Discussions): one press folds it. */
const HEAD = `document.querySelector('.col .hh[data-half=discussions] .hf')`;
/** How long a fold may take under load. Shorter than `OPENS_MS`: a lost press waits all of it, up to 30 rounds a test. */
const FOLDS_MS = 5_000;
const headIs = (app, open) => app.until(`${HEAD}?.getAttribute('aria-expanded') === '${open}'`, FOLDS_MS).then(() => true, () => false);
/**
 * Each press and click of the page, as the window hears it (`heard`: type, trusted, detail), the clicks that got past it
 * (`got`: on the head, a row or elsewhere) and whether a rename was open as each press on the head began (`open`).
 */
const PRESSES = `(() => { if (!window.__p) { for (const type of ['mousedown', 'mouseup', 'click']) addEventListener(type, (e) => { __p.heard.push([e.type, e.isTrusted, e.detail]); if (type === 'mousedown' && e.target?.closest?.('.hf')) __p.open.push(!!${FIELD}); }, true); document.addEventListener('click', (e) => __p.got.push(e.target?.closest?.('.hf') ? 'head' : e.target?.closest?.('.col') ? 'row' : 'elsewhere'), true); } window.__p = { heard: [], got: [], open: [] }; return true; })()`;
/** The list open again after a round, its row drawn at rest: a field drawn anew with it is left with Escape. */
async function rowBack(app, id) {
  await app.until(`!!${FIELD} || !!${LI(id)}?.querySelector(':scope>.row')`);
  if (await app.run(`!!${FIELD}`)) await key(app, "Escape");
  await app.until(`!${FIELD} && !!${LI(id)}?.querySelector(':scope>.row')`);
}

test("the press right after a double-click opened a rename is never lost: a mouse's, a script's and a key's on the list's head", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const a = cmd(app.hub, "thread.create", { title: "Press after me", harness: "claude-code" }).result.output.row.id;
    const ROW = `${LI(a)}.querySelector(':scope>.row')`;
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(a)} } })`);
    await app.until(`!!${LI(a)} && !!${HEAD} && document.querySelector('#th-title')?.textContent === 'Press after me'`, 15_000);
    await app.run(settledCentre(ROW));

    // A mouse: the head pressed as soon as the double-click is let go, no wait between.
    const N = 30;
    let lost = 0;
    await app.run(PRESSES);
    for (let i = 0; i < N; i++) {
      const [row, head] = [await app.run(centre(ROW)), await app.run(centre(HEAD))];
      const t = NOW();
      await click(app, row, { at: t });
      await click(app, row, { count: 2, at: t + 0.12 });
      await click(app, head, { at: t + 0.2 });
      if (!(await headIs(app, false))) lost++;
      else {
        await click(app, await app.run(centre(HEAD)));
        assert.ok(await headIs(app, true), `round ${i}: a second press opens the list again`);
      }
      await rowBack(app, a);
    }
    assert.equal(lost, 0, `${lost}/${N} presses lost`);
    const open = await app.run(`__p.open`);
    assert.equal(open.filter(Boolean).length, N, "a rename was open at each round's press on the head");

    // A script's click on the head in the very turn of the double-click's release, before any timer can run.
    await app.run(`(() => { window.__press = false; addEventListener('mouseup', (e) => { if (__press && e.detail === 2) queueMicrotask(() => ${HEAD}.click()); }, true); return true; })()`);
    for (let i = 0; i < N; i++) {
      const row = await app.run(centre(ROW));
      await app.run(`(window.__press = true)`);
      await dblclick(app, row);
      await app.run(`(window.__press = false, true)`);
      if (!(await headIs(app, false))) lost++;
      else {
        await app.run(`(${HEAD}.click(), true)`);
        assert.ok(await headIs(app, true), `round ${i}: a second click opens the list again`);
      }
      await rowBack(app, a);
    }
    assert.equal(lost, 0, `${lost}/${N} scripted clicks lost`);

    // A key's click: `detail` 0, as a script's, though it is a person's.
    await app.run(PRESSES);
    await app.run(`(${HEAD}.focus(), true)`);
    await key(app, "Enter");
    assert.ok(await headIs(app, false), "Enter folds the list");
    assert.deepEqual(await app.run(`__p.heard`), [["click", true, 0]]);
  } finally {
    await app.close();
  }
});

test("by touch: a double-tap's own click is swallowed and the very next tap is not, on an iPad and a phone", { skip: !live && "CHROME is not set" }, async (t) => {
  // The mouse events a browser makes of one tap: a real press, its click's `detail` never 0.
  const TAP = [["mousedown", true, 1], ["mouseup", true, 1], ["click", true, 1]];
  const kinds = (heard) => heard.map(([type, trusted, detail]) => [type, trusted, Math.min(detail, 1)]);
  const ipad = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await touchScreen(ipad);
    const a = cmd(ipad.hub, "thread.create", { title: "Tap after me", harness: "claude-code" }).result.output.row.id;
    const ROW = `${LI(a)}.querySelector(':scope>.row')`;
    await ipad.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(a)} } })`);
    await ipad.until(`!!${LI(a)} && !!${HEAD} && document.querySelector('#th-title')?.textContent === 'Tap after me'`, 15_000);
    await ipad.run(settledCentre(ROW));
    for (let i = 0; i < 10; i++) {
      const [row, head] = [await ipad.run(centre(ROW)), await ipad.run(centre(HEAD))];
      await ipad.run(PRESSES);
      const t = NOW();
      await tap(ipad, row, t);
      await tap(ipad, row, t + 0.15);
      await tap(ipad, head, t + 0.3);
      assert.ok(await headIs(ipad, false), `round ${i}: the tap after the double-tap folds the list`);
      const p = await ipad.run(`__p`);
      assert.deepEqual(kinds(p.heard), [...TAP, ...TAP, ...TAP], `round ${i}: ${J(p.heard)}`);
      assert.deepEqual(p.got, ["row", "head"], `round ${i}: the double-tap's own click goes nowhere`);
      assert.deepEqual(p.open, [true], `round ${i}: the rename was open`);
      await tap(ipad, await ipad.run(centre(HEAD)));
      assert.ok(await headIs(ipad, true), `round ${i}: a tap opens the list again`);
      await rowBack(ipad, a);
    }
  } finally {
    await ipad.close();
  }
  const phone = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await phone.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await touchScreen(phone);
    const a = cmd(phone.hub, "thread.create", { title: "Tap after me", harness: "claude-code" }).result.output.row.id;
    const ROW = `${LI(a)}.querySelector(':scope>.row')`;
    for (let i = 0; i < 5; i++) {
      await phone.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await phone.until(`!!${LI(a)} && ${LI(a)}.checkVisibility() && location.hash === "#/"`, 15_000);
      const row = await phone.run(centre(ROW));
      await phone.run(PRESSES);
      const t = NOW();
      await tap(phone, row, t);
      await tap(phone, row, t + 0.15);
      await tap(phone, [195, 300], t + 0.3);
      await phone.until(`__p.got.length >= 2`, 3_000);
      const p = await phone.run(`__p`);
      assert.deepEqual(kinds(p.heard), [...TAP, ...TAP, ...TAP], `round ${i}: ${J(p.heard)}`);
      assert.deepEqual(p.got, ["row", "elsewhere"], `round ${i}: the second tap presses nothing, the next one does`);
      assert.equal(await phone.run(`!!${FIELD}`), false, "no rename");
    }
  } finally {
    await phone.close();
  }
});

test("a rename begun on a row whose thread is gone ends: the next rename still opens", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const a = cmd(app.hub, "thread.create", { title: "Rename after a ghost", harness: "claude-code" }).result.output.row.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI(a)}`, 15_000);
    // A row the list no longer draws by the time its rename begins (its thread gone between the presses): a
    // double-click on it, as assistive tools send one, and the row gone.
    await app.run(`(() => { const ul = document.createElement('ul'); ul.id = 'ghost'; ul.innerHTML = '<li class="trw" data-row-id="thr_gone"><button type="button" class="row"><span class="one">Gone</span></button></li>'; document.querySelector('.col').append(ul); ul.querySelector('.row').dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2 })); ul.remove(); return true; })()`);
    assert.equal(await app.run(`!!${FIELD}`), false, "no field for a thread that is gone");
    // Past the wait for a row drawn anew: the rename is over, and another row renames by a double-click.
    await sleep(2_000);
    await app.run(`${LI(a)}.querySelector(':scope>.row').dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, detail: 2 }))`);
    await app.until(fieldReady(FIELD, "Rename after a ghost"), 3_000);
    await key(app, "Escape");
    await app.until(`!${FIELD}`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------------ the list moving

/** The Threads list's row ids, in order, and where a row's top is. */
const ORDER = `[...document.querySelectorAll('.col section[aria-label=Threads] li.trw[data-thread-id]')].map((l) => l.dataset.threadId)`;
const TOP = (id) => `Math.round(document.querySelector('.col li.trw[data-row-id="${id}"]').getBoundingClientRect().top)`;
/** The row whose rename field is open: its thread. */
const EDITING = `document.querySelector('.col li.trw[data-editing]')?.dataset.rowId ?? null`;

test("a double-click renames the row it began on when the list moves under it: a draft row shown, a selection cleared, a thread switched; Cmd, Ctrl and Alt never rename", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const made = ["Shift me 1", "Shift me 2", "Shift me 3", "Shift me 4"].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`${J(made)}.every((id) => !!document.querySelector('.col li.trw[data-row-id="' + id + '"]'))`, 15_000);
    await app.run(SPY);
    const order = (await app.run(ORDER)).filter((id) => made.includes(id));
    const [r1, r2, r3, r4] = order;

    // (a) A new thread's draft left unsent: on Home its composer is on screen, so its row is not in the list. Opening a
    // thread shows it at the top, which moves every row down under the double-click's second press.
    await app.run(`__pill.drafts.ref('new:home', { kind: 'thread', id: ${J(r4)}, title: 'Shift me 4' })`);
    await sleep(200);
    assert.equal(await app.run(`!!document.querySelector('.col li.ndr')`), false, "no draft row while Home's composer is on screen");
    const before = await app.run(TOP(r2));
    await dblclick(app, await app.run(centre(`${LI(r2)}.querySelector(':scope>.row')`)));
    await app.until(`(${EDITING}) === ${J(r2)} && document.activeElement?.matches('input.row-rn')`);
    assert.ok(await app.run(`!!document.querySelector('.col li.ndr')`), "the draft row came in above");
    assert.notEqual(await app.run(TOP(r2)), before, "the list moved under the double-click");
    // A thread opens once its window is in (`useShown`, at most a moment): waited for, then read.
    const opened = await app.until(`location.hash.includes(${J(r2)}) && location.hash`, 3000).catch(() => null);
    assert.ok(opened, `the thread pressed opened, never the draft: ${await app.run(`location.hash`)}`);
    await key(app, "Escape");
    await app.until(`!${FIELD}`);

    // (b) A selection (Shift+click) shows its bar above the list; a plain double-click clears it on its first click,
    // which moves every row up under the second press.
    await click(app, await app.run(centre(`${LI(r1)}.querySelector(':scope>.row')`)), { modifiers: 8 });
    await app.until(`!!document.querySelector('.col .bulk-bar')`);
    const sel = await app.run(TOP(r3));
    await dblclick(app, await app.run(centre(`${LI(r3)}.querySelector(':scope>.row')`)));
    await app.until(`(${EDITING}) === ${J(r3)} && document.activeElement?.matches('input.row-rn')`);
    assert.equal(await app.run(`!!document.querySelector('.col .bulk-bar')`), false, "the selection cleared");
    assert.notEqual(await app.run(TOP(r3)), sel, "the list moved under the double-click");
    await key(app, "Escape");
    await app.until(`!${FIELD}`);

    // (c) A thread open (r3): a double-click on another opens it (the rows are drawn anew) and renames it.
    await app.until(`location.hash.includes(${J(r3)})`);
    await sleep(300);
    await dblclick(app, await app.run(centre(`${LI(r1)}.querySelector(':scope>.row')`)));
    // Newest first: the list's first of these is the last made.
    await app.until(fieldReady(FIELD, titleOf(app.hub, r1)));
    assert.equal(await app.run(EDITING), r1);
    await type(app, "Switched and renamed");
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, r1) === "Switched and renamed", "renamed after a thread switch");
    assert.equal(await renames(app), 1, "one rename, of the row the double-click began on");
    for (const id of [r2, r3, r4]) assert.match(titleOf(app.hub, id), /^Shift me/, "no other row renamed");

    // Cmd, Ctrl and Alt (and Shift, in the sidebar test): a selection or a move, never a rename.
    for (const [mods, name] of [[4, "Cmd"], [2, "Ctrl"], [1, "Alt"]]) {
      await app.until(`!!${LI(r2)}`);
      await dblclick(app, await app.run(centre(`${LI(r2)}.querySelector(':scope>.row')`)), { modifiers: mods });
      await sleep(300);
      assert.equal(await app.run(`!!${FIELD}`), false, `${name}+double-click`);
      await app.run(`document.querySelector('.col .bulk-bar [aria-label="Clear selection"]')?.click()`);
      await sleep(150);
    }
    assert.equal(await renames(app), 1);
  } finally {
    await app.close();
  }
});

test("an iPad with a thread open: a double-tap on another row renames it, though the first tap opens it and the rows are drawn anew", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await touchScreen(app);
    const [a, b] = ["iPad open A", "iPad open B"].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI(a)} && !!${LI(b)}`, 15_000);
    await tap(app, await app.run(centre(`${LI(a)}.querySelector(':scope>.row')`)));
    await app.until(`location.hash.includes(${J(a)}) && !!${LI(b)}`, 5_000);
    await sleep(400);
    await app.run(SPY);
    const at = await app.run(centre(`${LI(b)}.querySelector(':scope>.row')`));
    await doubleTap(app, at);
    await app.until(fieldReady(FIELD, "iPad open B"));
    assert.equal(await app.run(EDITING), b);
    await type(app, "Tapped while A was open");
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, b) === "Tapped while A was open", "renamed");
    assert.equal(titleOf(app.hub, a), "iPad open A");
    assert.equal(await renames(app), 1);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------------ the header, polished

const TITLE = `document.querySelector('#th-title')`;
const BTN = `document.querySelector('#th-title>.th-title-btn')`;
const IN = `document.querySelector('#th-title>.th-title-in')`;
const ITEM = `[...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Rename')`;
/**
 * A rename field's surface: a capsule a tone deeper than the ground and than the row on screen (`--control-g`), with no
 * line round it (no outline, shadow or border), room beside its words, and its ends clear of the window's edges.
 */
const SURFACE = (el) => `(() => { const e = ${el}, s = getComputedStyle(e), r = e.getBoundingClientRect(); const tone = (v) => { const p = document.createElement('i'); p.style.background = 'var(' + v + ')'; e.parentElement.append(p); const c = getComputedStyle(p).backgroundColor; p.remove(); return c; }; const own = tone('--control'); return { line: [s.outlineStyle, s.boxShadow, s.borderTopWidth].join(' '), tone: s.backgroundColor === own && own !== tone('--ground') && own !== tone('--control-g'), capsule: parseFloat(s.borderTopLeftRadius) >= r.height / 2, room: Math.min(parseFloat(s.paddingLeft), parseFloat(s.paddingRight)) >= 8, clear: r.left >= 8 && r.right <= innerWidth - 8 }; })()`;
const CAPSULE = { line: "none none 0px", tone: true, capsule: true, room: true, clear: true };
/** Every box from the title out to the header that would cut what is drawn past it. */
const CLIPS = `(() => { const out = []; for (let e = ${BTN}?.parentElement; e && !e.matches('.thh'); e = e.parentElement) { const s = getComputedStyle(e); if (s.overflowX !== 'visible' || s.overflowY !== 'visible') out.push(e.id || e.className); } return out; })()`;

test("the header on a phone: a tap edits the title, More's Rename keeps its focus once the menu has closed", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await touchScreen(app);
    const id = cmd(app.hub, "thread.create", { title: "Phone header title", harness: "claude-code" }).result.output.row.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
    await app.until(`!!${BTN} && ${TITLE}.textContent === 'Phone header title'`, 15_000);
    const box = await app.run(`(() => { const r = ${BTN}.getBoundingClientRect(); return { h: r.height, head: document.querySelector('.thh').getBoundingClientRect().height }; })()`);
    assert.ok(box.h >= 44, `a finger's title is 44px (${box.h})`);
    assert.equal(await app.run(`document.querySelectorAll('.thh .dgr').length + ${TITLE}.childElementCount`), 1, "the title's button alone on a phone, no grip");
    await tap(app, await app.run(centre(BTN)));
    await app.until(fieldReady(IN, "Phone header title"));
    assert.equal(await app.run(`document.querySelector('.thh').getBoundingClientRect().height`), box.head, "the header keeps its height");
    // The trail over it keeps the whole of its 44px target while the title is renamed: the field is never over it.
    const back = await app.run(`(() => { const b = document.querySelector('.thh>.u-cr .u-cr-it[data-parent]>.u-cr-a'), r = b.getBoundingClientRect(), f = ${IN}.getBoundingClientRect(); return { h: Math.round(r.height), hit: document.elementFromPoint(r.left + r.width / 2, r.bottom - 1)?.closest('.u-cr-a') === b, reach: Math.round(r.bottom - f.top) }; })()`);
    assert.equal(back.h, 44, "a crumb is a finger's 44px");
    assert.equal(back.hit, true, `a press on the crumb's last pixel lands on it, the field reaching ${back.reach}px over it`);
    await type(app, "Phone title, renamed");
    await key(app, "Enter");
    await eventually(() => titleOf(app.hub, id) === "Phone title, renamed", "renamed on a phone");

    // More, Rename: the field takes the focus within the choice, and keeps it after the menu has closed.
    await tap(app, await app.run(centre(`document.querySelector('.thh [aria-label=More]')`)));
    await app.until(`!!${ITEM}`);
    await tap(app, await app.run(settledCentre(ITEM)));
    await app.until(fieldReady(IN, "Phone title, renamed"));
    await app.until(`!document.querySelector('[data-slot=menu-content]')`, 3_000);
    await sleep(400);
    assert.equal(await app.run(fieldReady(IN, "Phone title, renamed")), true, "focused and selected, the menu gone");
    await key(app, "Escape");
    await app.until(`!${IN} && document.activeElement === ${BTN}`);
    // Focused again, it draws no ring (no-focus-outline.css), and nothing between it and the header cuts it.
    assert.equal(await app.run(`getComputedStyle(${BTN}).outlineStyle`), "none");
    assert.deepEqual(await app.run(CLIPS), [], "no box cuts the title");
  } finally {
    await app.close();
  }
});

test("a long title wraps with no grip beside it; a keyboard's focus with no ring and More's Rename on a desktop", { skip: !live && "CHROME is not set" }, async (t) => {
  for (const width of [1440, 834]) {
    const app = await openApp({ width, height: 900, signal: t.signal });
    try {
      // Past the full-width header's room at 1440 (the pane less its 16px gutters and the head's actions): two lines.
      const LONG = "A very long thread title that keeps going well past the header's width so that it has to wrap onto further lines, even now that the thread's header spans the whole pane on a wide desktop window";
      const id = cmd(app.hub, "thread.create", { title: LONG, harness: "claude-code" }).result.output.row.id;
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
      await app.until(`!!${BTN} && ${TITLE}.textContent === ${J(LONG)}`, 15_000);
      const g = await app.run(`(() => { const b = ${BTN}.getBoundingClientRect(), h = ${TITLE}.getBoundingClientRect(); return { lines: Math.round(b.height / 26), bh: Math.round(b.height), hh: Math.round(h.height), thh: Math.round(${TITLE}.closest('.thh').getBoundingClientRect().height), grips: document.querySelectorAll('.thh .dgr').length, kids: ${TITLE}.childElementCount }; })()`);
      assert.ok(g.lines >= 2, `the title wraps at ${width} (${g.bh}px)`);
      assert.equal(g.hh, g.bh, `the heading is the title's own height at ${width}`);
      assert.deepEqual({ grips: g.grips, kids: g.kids }, { grips: 0, kids: 1 }, `no drag grip in the header at ${width}`);

      // The field is a tone-stepped capsule with no line round it, and the title it gives the focus back to draws no
      // ring (no-focus-outline.css); nothing cuts either.
      await click(app, await app.run(centre(BTN)));
      await app.until(`document.activeElement?.matches('.th-title-in')`);
      assert.deepEqual(await app.run(SURFACE(IN)), CAPSULE, `the field's surface at ${width}`);
      assert.deepEqual(await app.run(CLIPS.replace(BTN, IN)), [], `no box cuts the field at ${width}`);
      // Two lines of title, one line of field: the heading keeps the title's height, so nothing under it moves.
      assert.equal(await app.run(`Math.round(${TITLE}.getBoundingClientRect().height)`), g.hh, `the heading keeps its two lines' height at ${width}`);
      assert.equal(await app.run(`Math.round(${TITLE}.closest('.thh').getBoundingClientRect().height)`), g.thh, `the header keeps its height at ${width}`);
      await key(app, "Escape");
      await app.until(`document.activeElement === ${BTN}`);
      assert.equal(await app.run(`${TITLE}.style.minHeight`), "", `the height it held is let go at ${width}`);
      assert.equal(await app.run(`${BTN}.matches(':focus-visible') && getComputedStyle(${BTN}).outlineStyle`), "none");
      assert.deepEqual(await app.run(CLIPS), [], `no box cuts the title at ${width}`);

      // More, Rename: within the choice, and still there once the menu has gone.
      await click(app, await app.run(centre(`document.querySelector('.thh [aria-label=More]')`)));
      await app.until(`!!${ITEM}`);
      await click(app, await app.run(settledCentre(ITEM)));
      await app.until(`document.activeElement?.matches('.th-title-in')`, 2_000);
      await app.until(`!document.querySelector('[data-slot=menu-content]')`, 3_000);
      await sleep(400);
      assert.equal(await app.run(`document.activeElement?.matches('.th-title-in') && document.activeElement.selectionEnd === document.activeElement.value.length`), true);
      await key(app, "Escape");
    } finally {
      await app.close();
    }
  }
});

/**
 * How far a title and its field stand from the pane's sides, each from the side the page reads from (`start`) and the one it
 * reads to (`end`): the title's row, the field while there is one, and the first words' start (a field's text edge). `tool`: the
 * room between the field and the nearest glyph of a button on its line, if one is.
 */
const SIDES = `(() => { const r2 = (n) => Math.round(n * 10) / 10, rtl = getComputedStyle(document.documentElement).direction === 'rtl', th = ${TITLE}.closest('.th'), x = th.getBoundingClientRect().left + th.clientLeft, p = { left: x, right: x + th.clientWidth }; const of = (r) => (rtl ? [p.right - r.right, r.left - p.left] : [r.left - p.left, p.right - r.right]).map(r2); const f = ${IN}, row = ${TITLE}.getBoundingClientRect(); let words; if (f) words = of(f.getBoundingClientRect())[0] + parseFloat(getComputedStyle(f).paddingInlineStart); else { const g = document.createRange(); g.selectNodeContents(${BTN}.querySelector('.th-title-tx')); words = of(g.getBoundingClientRect())[0]; } const fr = f?.getBoundingClientRect(), gaps = f ? [...${TITLE}.closest('.thh').querySelectorAll('button svg')].map((e) => e.getBoundingClientRect()).filter((g) => g.width && g.top < fr.bottom && g.bottom > fr.top).map((g) => (rtl ? fr.left - g.right : g.left - fr.right)) : []; return { rtl, tool: gaps.length ? r2(Math.min(...gaps)) : null, row: of(row), field: f && of(f.getBoundingClientRect()), words: r2(words), head: ${TITLE}.closest('.thh').getBoundingClientRect().height }; })()`;

test("a finger's title field stands as clear of one side of the pane as of the other, or of the buttons beside it, a short name's where its words were: two phones and an iPad, left to right and right to left", { skip: !live && "CHROME is not set" }, async (t) => {
  const FULL = "Compare the autumn pricing pages with last quarter's, agree the tiers for every region and write the announcement before the rollout starts";
  const SHORT = "Venue deposit";
  // On an iPad a thread under another has its trail on the buttons' row and its title on one of its own, as a phone's always
  // has; one the sidebar beside it lists has no trail, and its title shares the buttons' row (`beside`).
  for (const [width, height, phone, under] of [[390, 844, true, false], [360, 780, true, false], [834, 1194, false, true], [834, 1194, false, false]]) {
    const beside = !phone && !under;
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (phone) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await touchScreen(app);
      const project = under ? app.world.projects[0] : null;
      const make = (title, more, by) => (cmd(app.hub, "thread.create", { title, harness: "claude-code", ...more }, by), rows(app.hub, "thread").find((t) => t.title === title).id);
      const up = under ? make("Autumn pricing", { project }) : null;
      const ids = [FULL, SHORT].map((title) => (up ? make(title, { project, parent: { thread: up, as: "helper" } }, up) : make(title)));
      for (const rtl of [false, true]) {
        await app.run(`(${rtl ? "document.documentElement.dir = 'rtl'" : "document.documentElement.removeAttribute('dir')"}, true)`);
        for (const [i, title] of [FULL, SHORT].entries()) {
          const at = `${width}px${under ? " under another thread" : ""}, ${rtl ? "right to left" : "left to right"}, ${i ? "a short title" : "a title past its line"}`;
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[i])} } })`);
          await app.until(`!!${BTN} && ${TITLE}.textContent === ${J(title)}`, 15_000);
          await app.until(`(${TITLE}.closest('.thh').dataset.trail ?? null) === ${J(beside ? null : "stacked")}`, 15_000);
          const press = await app.run(settledCentre(BTN));
          const rest = await app.run(SIDES);
          await tap(app, press);
          await app.until(fieldReady(IN, title));
          const now = await app.run(SIDES);
          const said = `${at}: ${J({ rest, now })}`;
          assert.equal(now.rtl, rtl, said);
          assert.ok(Math.abs(rest.row[0] - 16) <= 1, `the title's row starts on the 16px gutter, ${said}`);
          if (!beside) assert.ok(Math.abs(rest.row[1] - 16) <= 1, `and ends on the other, ${said}`);
          assert.ok(Math.abs(now.field[0] - 8) <= 1, `the field starts 8px from its side, ${said}`);
          if (i) assert.ok(now.field[1] > 40, `a short name's field is as wide as its words, ${said}`);
          else if (beside) assert.ok(now.tool >= 8, `and ends clear of the first button's glyph, ${said}`);
          else assert.ok(Math.abs(now.field[1] - now.field[0]) <= 1, `and ends as far from the other, ${said}`);
          assert.ok(Math.abs(now.words - rest.words) <= 1, `the words stay where they were, ${said}`);
          assert.deepEqual([now.row, now.head], [rest.row, rest.head], `and so do the row and the header, ${said}`);
          await key(app, "Escape");
          await app.until(`!${IN}`);
        }
      }
    } finally {
      await app.close();
    }
  }
});

// ------------------------------------------------------------------------------------------------ a finger's type

// An iPad matches a coarse pointer even with a trackpad. No sheet sets a field's type there, so a rename keeps the type of
// the name it renames (a 13px row's, an 18px title's); index.html's `maximum-scale=1` is what keeps iOS from zooming.
const DESIGN = resolve(dirname(fileURLToPath(import.meta.url)), "../src/design");
const sheet = (f) => readFileSync(resolve(DESIGN, f), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
/** Every `@media (pointer:coarse){…}` block's rules in a sheet, joined. */
const coarseOf = (src) => [...src.matchAll(/@media \(pointer:coarse\)\{((?:[^{}]|\{[^{}]*\})*)\}/g)].map((m) => m[1]).join("\n");
/** A rule's declarations by its exact selector, in a block. */
const ruleOf = (block, sel) => [...block.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => m[1].trim() === sel).map((m) => m[2]).join(";");

test("a finger's rename fields keep their own type, and iOS is kept from zooming", () => {
  assert.doesNotMatch(sheet("app.css"), /font-size:16px !important/, "app.css raises no field to 16px under a finger");
  const rename = coarseOf(sheet("inline-rename.css"));
  const row = ruleOf(rename, ".bd .app .col li.trw>.row-rn");
  assert.match(row, /height:calc\(44px \+ var\(--row-grow,0px\)\)/, "44, and as much taller as the row's line is at a larger text size");
  assert.doesNotMatch(row, /font/, "the row's field keeps the row's type");
  assert.doesNotMatch(ruleOf(rename, ".bd .thh #th-title>.th-title-in"), /font/, "the title's field keeps the title's size");
  assert.doesNotMatch(ruleOf(coarseOf(sheet("split-pane.css")), ".bd .thh #th-title-split>.th-title-in"), /font/, "the second pane's title field too");
  assert.match(ruleOf(sheet("r5a-assistant.css"), ".bd .arn>.arn-in"), /font:var\(--t-name\)/, "the name of a person in a group keeps its row's type too");
  const contact = ruleOf(sheet("r5a-assistant.css"), ".bd .adh .arn>.arn-in");
  assert.match(contact, /font:var\(--t-title\)/, "and a contact's own name its page's title's");
  assert.match(ruleOf(coarseOf(sheet("r5a-assistant.css")), ".asx .arn>.arn-in"), /min-height:44px/, "a finger's height in the Assistant's two panes too, not its stacked page alone");
  // Its capsule's room on the start edge is taken back, so the name stays where the heading had it (RTL too).
  const room = contact.match(/padding-inline:(\d+)px/)?.[1];
  assert.ok(room, "the contact's field says its room beside its words");
  assert.match(contact, new RegExp(`margin-inline-start:-${room}px`), "and takes the same room back on its start edge");
  const viewport = readFileSync(resolve(DESIGN, "../../index.html"), "utf8").match(/<meta name="viewport" content="([^"]*)"/)?.[1] ?? "";
  assert.match(viewport, /(^|,)\s*maximum-scale=1\s*(,|$)/, "no focus zoom into a field under 16px");
  // A Deliverable open over the app lifts that (allowZoom); closed, it is put back.
  const fixed = readFileSync(resolve(DESIGN, "../shell/viewport.ts"), "utf8").match(/^const FIXED = "([^"]*)";$/m)?.[1] ?? "";
  assert.match(fixed, /(^|,)\s*maximum-scale=1\s*(,|$)/, "and put back once a Deliverable has closed");
});

// The row's field draws its name in the row's own weight, the one that says how much of the thread is read
// (mobile-composer-fixes.css). inline-rename.css says each weight again over its field's whole `font`; Running's 500
// is `--t-ui`'s own and needs no rule. A weight changed in one sheet and not the other fails here.
test("a row's field keeps the row's weight in every reading state: inline-rename.css and mobile-composer-fixes.css agree", () => {
  const weights = (css, tail) => Object.fromEntries([...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(new RegExp(String.raw`li\.trw(?::is\(\[data-reading=read\],:not\(\[data-reading\]\)\)|\[data-reading=([a-z-]+)\])>${tail}\{[^}]*?font-weight:(\d+)`, "g"))].map((m) => [m[1] ?? "read", Number(m[2])]));
  const row = weights(sheet("mobile-composer-fixes.css"), String.raw`\.row>\.one`);
  const field = weights(sheet("inline-rename.css"), String.raw`\.row-rn`);
  assert.deepEqual(row, { read: 400, running: 500, "running-new": 600, new: 700 }, "the row's weights");
  assert.deepEqual(field, { read: 400, "running-new": 600, new: 700 }, "the field's, Running left to --t-ui");
  for (const [state, w] of Object.entries(field)) assert.equal(w, row[state], `${state}: the field's weight is the row's`);
  for (const board of ["board9a.css", "board9c.css"]) {
    const ui = Number(sheet(board).match(/--t-ui:(\d+) /)?.[1]);
    assert.equal(ui, row.running, `${board}: --t-ui's weight is Running's, so a Running row's field needs no rule`);
  }
});

const FONT = (el) => `getComputedStyle(${el}).fontSize`;
// The page's own scale as this Chromium draws it. Chromium never zooms into a focused field, so a 1 here says only that
// nothing else scaled the page: what keeps iOS from zooming is the viewport's `maximum-scale=1`, checked above.
const SCALE = `window.visualViewport ? visualViewport.scale : 1`;
/** Where an element's words start, and how heavy they are: at rest the words' own ink, in a field its text's edge. */
const WORDS = (el) => `(() => { const e = ${el}, s = getComputedStyle(e); if (e instanceof HTMLInputElement) return { x: Math.round(e.getBoundingClientRect().left + parseFloat(s.borderLeftWidth) + parseFloat(s.paddingLeft)), weight: s.fontWeight }; const r = document.createRange(); r.selectNodeContents(e); return { x: Math.round(r.getBoundingClientRect().left), weight: s.fontWeight }; })()`;
const HEAD_H = (el) => `${el}.closest('.thh').getBoundingClientRect().height`;
const SPLIT_TITLE = `document.querySelector('#th-title-split')`;
const SPLIT_BTN = `document.querySelector('#th-title-split>.th-title-btn')`;
const SPLIT_IN = `document.querySelector('#th-title-split>.th-title-in')`;

test("a rename field is the size of the words it renames: desktop, an iPad and a phone; the second pane's title too", { skip: !live && "CHROME is not set" }, async (t) => {
  const VIEWS = [
    { name: "desktop", width: 1440, height: 900, touch: false },
    { name: "tablet", width: 834, height: 1194, touch: true },
    { name: "phone", width: 390, height: 844, touch: true, phone: true },
    { name: "tablet-landscape", width: 1194, height: 834, touch: true, split: true },
  ];
  for (const v of VIEWS) {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.touch, signal: t.signal });
    try {
      if (v.phone) await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: true });
      if (v.touch) await touchScreen(app);
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), v.touch, `${v.name}: the pointer`);
      const open = (at) => (v.touch ? tap(app, at) : click(app, at));
      const [a, b] = [`Sized ${v.name} A`, `Sized ${v.name} B`].map((title) => cmd(app.hub, "thread.create", { title, harness: "claude-code" }).result.output.row.id);

      if (!v.split) {
        // The sidebar's row (the drawer's, on a phone): the field in the row's own 13px, never 16px.
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
        // Both rows drawn (B, the newer, above A) before A is found: A moves down as B arrives.
        await app.until(`!!${LI(a)} && !!${LI(b)}`, 15_000);
        const rest = await app.run(FONT(`${LI(a)}.querySelector(':scope>.row .one')`));
        assert.equal(rest, "13px", `${v.name}: the row's words`);
        const rename = async (row, what) => {
          const at = await app.run(settledCentre(`${row}.querySelector(':scope>.row')`));
          const words = await app.run(WORDS(`${row}.querySelector(':scope>.row .one')`));
          // A phone's tap opens the thread at once: its row is renamed by F2 here, as its More does.
          if (v.phone) {
            await app.run(`(${row}.querySelector(':scope>.row').focus(), true)`);
            await key(app, "F2");
          } else await (v.touch ? doubleTap(app, at) : dblclick(app, at));
          await app.until(fieldReady(FIELD, `Sized ${v.name} A`));
          assert.deepEqual(await app.run(WORDS(FIELD)), words, `${v.name}: ${what}'s words neither move nor change weight`);
          assert.deepEqual(await app.run(SURFACE(FIELD)), CAPSULE, `${v.name}: ${what}'s field, its surface`);
        };
        await rename(LI(a), "the row");
        assert.equal(await app.run(FONT(FIELD)), rest, `${v.name}: the row's field keeps the row's size`);
        assert.equal(await app.run(SCALE), 1, `${v.name}: the page keeps its scale with the row's field focused`);
        await key(app, "Escape");
        await app.until(`!${FIELD}`);

        // The thread's title: the field in the title's own 18px.
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(a)} } })`);
        await app.until(`!!${BTN} && ${TITLE}.textContent === ${J(`Sized ${v.name} A`)}`, 15_000);
        const title = await app.run(FONT(TITLE));
        assert.equal(title, "18px", `${v.name}: the title's words`);
        const [words, head] = [await app.run(WORDS(BTN)), await app.run(HEAD_H(BTN))];
        await open(await app.run(settledCentre(BTN)));
        await app.until(fieldReady(IN, `Sized ${v.name} A`));
        assert.equal(await app.run(FONT(IN)), title, `${v.name}: the title's field keeps the title's size`);
        assert.deepEqual(await app.run(WORDS(IN)), words, `${v.name}: the title's words neither move nor change weight`);
        assert.equal(await app.run(HEAD_H(IN)), head, `${v.name}: the header keeps its height`);
        assert.deepEqual(await app.run(SURFACE(IN)), CAPSULE, `${v.name}: the title's field, its surface`);
        assert.equal(await app.run(SCALE), 1, `${v.name}: the page keeps its scale with the title's field focused`);
        await key(app, "Escape");
        await app.until(`!${IN}`);

        // Settled, the row hangs on its fold's rail, its words 8px in: the field's stand there too.
        await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
        await app.until(`!!${LI(a)}`, 15_000);
        cmd(app.hub, "thread.archive", { thread: a });
        const fold = `document.querySelector('.col .tfl[aria-label=Settled] .fh')`;
        await app.until(`!${LI(a)} && !!${fold}`, 15_000);
        await app.run(`${fold}.getAttribute('aria-expanded') === 'true' || ${fold}.click()`);
        await app.until(`!!${ROW_NAMED(`Sized ${v.name} A`)}?.closest('.tfl-body')`);
        await rename(ROW_NAMED(`Sized ${v.name} A`), "a settled row");
        await key(app, "Escape");
        await app.until(`!${FIELD}`);
      } else {
        // An iPad held sideways, two panes: the second pane's title renames in its own size too.
        await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(a)} } })`);
        await app.until(`!!${BTN}`, 15_000);
        await app.run(`__pill.split.open(${J(b)}, null)`);
        await app.until(`!!${SPLIT_BTN} && ${SPLIT_TITLE}.textContent === ${J(`Sized ${v.name} B`)}`, 20_000);
        const title = await app.run(FONT(SPLIT_TITLE));
        assert.equal(title, "18px", `${v.name}: the second pane's title`);
        const [words, head] = [await app.run(WORDS(SPLIT_BTN)), await app.run(HEAD_H(SPLIT_BTN))];
        await open(await app.run(settledCentre(SPLIT_BTN)));
        await app.until(fieldReady(SPLIT_IN, `Sized ${v.name} B`));
        assert.equal(await app.run(FONT(SPLIT_IN)), title, `${v.name}: the second pane's title field keeps its size`);
        assert.deepEqual(await app.run(WORDS(SPLIT_IN)), words, `${v.name}: the second pane's title neither moves nor changes weight`);
        assert.equal(await app.run(HEAD_H(SPLIT_IN)), head, `${v.name}: the second pane's header keeps its height`);
        assert.deepEqual(await app.run(SURFACE(SPLIT_IN)), CAPSULE, `${v.name}: the second pane's title field, its surface`);
        assert.equal(await app.run(SCALE), 1, `${v.name}: the page keeps its scale with the second pane's title field focused`);
        await key(app, "Escape");
        await app.until(`!${SPLIT_IN}`);
      }
    } finally {
      await app.close();
    }
  }
});

// ------------------------------------------------------------------------------------------------ nothing moves

const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
/** The Assistant stand-in's family group (`__pill.assistant.fixture()`): a contact's page with its own name heading. */
const FAMILY = asId("ctc", 4);
const CONTACT_H2 = `document.querySelector('.asx .adp .adh h2.arn-n')`;
const CONTACT_PENCIL = `document.querySelector('.asx .adp .adh button.arn-b')`;
const CONTACT_IN = `document.querySelector('.asx .adp .adh input.arn-in')`;
const BOX = (el) => `(() => { const r = ${el}.getBoundingClientRect(); return { top: Math.round(r.top), h: Math.round(r.height) }; })()`;

/** The contact's head, its field, its picture and its pencil as drawn now. */
const HEAD_NOW = `(() => { const q = (x) => document.querySelector('.asx .adp .adh ' + x)?.getBoundingClientRect(); const box = (r) => r && { l: r.left, r: r.right, t: r.top, b: r.bottom, h: r.height }; return { h: Math.round(document.querySelector('.asx .adp .adh').getBoundingClientRect().height), pic: box(q('.apic')), name: box(q('h2')), pencil: box(q('.arn-b')), field: box(q('.arn-in')), cancel: box(q('.arn-x')) }; })()`;
/** Whether a rename field in the Assistant has the tone and the soft selection a row's and a title's have. */
const LIKE_ROWS = (el) => `(() => { const e = ${el}; const as = (v) => { const p = document.createElement('i'); p.style.background = v; e.parentElement.append(p); const c = getComputedStyle(p).backgroundColor; p.remove(); return c; }; return { tone: getComputedStyle(e).backgroundColor === as('var(--control)'), selection: getComputedStyle(e, '::selection').backgroundColor === as('color-mix(in srgb,var(--text) 28%,transparent)') }; })()`;
const ESCAPE = (el) => `${el}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`;
/** The Assistant's model as a member sets it, through the hub: its chip as wide as a real one ("Opus 5.6 High"). */
function setAssistantModel(hub) {
  cmd(hub, "model.add", { name: "Opus 5.6", names: { harnesses: [{ harness: "claude-code", name: "claude-opus-5-6" }] }, efforts: ["Low", "Medium", "High", "Max"] });
  cmd(hub, "workspace.set_assistant_model", { model: "Opus 5.6", harness: "claude-code", effort: "High" });
}
const MODEL_CHIP = `document.querySelector('.asx .amh .amm .u-mp-chip')`;
const MODEL_SET = `${MODEL_CHIP}?.querySelector('.u-mp-chip-n')?.textContent === 'Opus 5.6' && ${MODEL_CHIP}.querySelector('.u-mp-chip-e')?.textContent === 'High'`;
/** The phone's bar over what is open: its height, its name, whether the name is cut and stands beside its trail, whether
 *  Pre-approve is right after the model on the same row, and whether its box ends on the screen's edge (its plus on the
 *  16px one: the bar's end and `--phx` more). Read either way round. */
const BAR = `(() => { const b = document.querySelector('.asx .amh'), t = b.querySelector('.amt'), s = getComputedStyle(b), rtl = s.direction === 'rtl'; const at = (e) => { const r = e.getBoundingClientRect(); return { start: rtl ? -r.right : r.left, end: rtl ? -r.left : r.right, mid: (r.top + r.bottom) / 2 }; }; const [back, name, model, plus, bar] = [b.querySelector('nav.u-cr .u-cr-it[data-parent]>.u-cr-a'), t, b.querySelector('.amm'), b.querySelector('.ib.apreb'), b].map(at); const near = (x, y) => Math.abs(x - y) <= 1; return { h: Math.round(b.getBoundingClientRect().height), name: t.textContent, cut: t.scrollWidth > t.clientWidth, beside: name.start >= back.end && near(name.mid, back.mid), paired: near(plus.mid, model.mid) && near(plus.start - model.end, 8), atEnd: near(plus.end, bar.end - parseFloat(s.paddingInlineEnd) + parseFloat(s.getPropertyValue('--phx'))) && near(plus.end, rtl ? 0 : innerWidth) }; })()`;
/** How wide the page is, the window, and what the Assistant's pane holds past its own width. */
const WIDTHS = `({ page: document.documentElement.scrollWidth, view: innerWidth, pane: document.querySelector('.asx').scrollWidth - document.querySelector('.asx').clientWidth })`;
/** 79 characters: two lines or more in every head that shows it. */
const LONG_CONTACT = "Family group for the Lisbon summer holiday, the flights and the house by the sea";

test("a two-line row keeps its box while renamed, and a contact's head keeps its height and its words, a long name's too: desktop, two iPads and a phone", { skip: !live && "CHROME is not set" }, async (t) => {
  const VIEWS = [
    { name: "desktop", width: 1440, height: 900, touch: false },
    { name: "tablet", width: 834, height: 1194, touch: true },
    { name: "tablet-landscape", width: 1194, height: 834, touch: true },
    // Wide enough for the Assistant's two panes (1194 is a pixel short, the sidebar at its width): none of its stacked
    // page's own 44px rules reach it.
    { name: "tablet-13", width: 1366, height: 1024, touch: true, panes: true },
    { name: "phone", width: 390, height: 844, touch: true, phone: true },
  ];
  for (const v of VIEWS) {
    const app = await openApp({ width: v.width, height: v.height, hover: !v.touch, signal: t.signal });
    try {
      if (v.phone) await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: true });
      if (v.touch) await touchScreen(app);
      // A name long enough to wrap the row to its two lines, and one under it.
      const LONG = `Wrapped ${v.name}: a thread named at such length that its row in the sidebar takes two lines`;
      const under = cmd(app.hub, "thread.create", { title: `Under ${v.name}`, harness: "claude-code" }).result.output.row.id;
      const id = cmd(app.hub, "thread.create", { title: LONG, harness: "claude-code" }).result.output.row.id;
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await app.until(`!!${LI(id)} && !!${LI(under)}`, 15_000);
      const row = await app.run(BOX(LI(id)));
      const next = await app.run(BOX(LI(under)));
      assert.ok(row.h >= 40, `${v.name}: the row wraps to two lines (${row.h}px)`);
      const at = await app.run(settledCentre(`${LI(id)}.querySelector(':scope>.row')`));
      // A phone's tap opens the thread at once: its row is renamed by F2 here, as its More does.
      if (v.phone) {
        await app.run(`(${LI(id)}.querySelector(':scope>.row').focus(), true)`);
        await key(app, "F2");
      } else await (v.touch ? doubleTap(app, at) : dblclick(app, at));
      await app.until(fieldReady(FIELD, LONG));
      assert.deepEqual(await app.run(BOX(LI(id))), row, `${v.name}: the row keeps its box with its field open`);
      assert.deepEqual(await app.run(BOX(LI(under))), next, `${v.name}: the row under it stays put`);
      assert.deepEqual(await app.run(SURFACE(FIELD)), CAPSULE, `${v.name}: the field is the same capsule`);
      await key(app, "Escape");
      await app.until(`!${FIELD}`);
      assert.equal(await app.run(`${LI(id)}.style.minHeight`), "", `${v.name}: the height it held is let go`);

      // A contact's own name: its field's words where the heading's were. On a phone the name is the bar's and the heading
      // is a screen reader's alone (assistant.css): the field takes the place of what is said beside the picture.
      if (v.phone) setAssistantModel(app.hub);
      await app.until(`!!__pill.assistant`, 15_000);
      await app.run(`__pill.assistant.fixture({})`);
      await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ${J(FAMILY)} } })`);
      await app.until(`!!${CONTACT_H2} && !!${CONTACT_PENCIL}`, 15_000);
      if (v.phone) await app.until(MODEL_SET, 15_000);
      if (v.panes) assert.equal(await app.run(`document.querySelector('.asx').matches('.astk')`), false, `${v.name}: the Assistant's two panes`);
      const openContact = async (what) => {
        const start = v.phone ? await app.run(`Math.round(document.querySelector('.asx .adp .adh .ameta').getBoundingClientRect().left)`) : (await app.run(WORDS(CONTACT_H2))).x;
        const rest = await app.run(HEAD_NOW);
        await app.run(`${CONTACT_PENCIL}.click()`);
        await app.until(`!!${CONTACT_IN} && document.activeElement === ${CONTACT_IN}`);
        const now = await app.run(HEAD_NOW);
        const x = (await app.run(WORDS(CONTACT_IN))).x;
        assert.ok(Math.abs(x - start) <= 1, `${v.name}, ${what}: the field's words are where they belong (${start} -> ${x})`);
        assert.equal(now.h, rest.h, `${v.name}, ${what}: the head keeps its height, so nothing under it moves`);
        assert.ok(now.field.l - now.pic.r >= 4, `${v.name}, ${what}: the capsule stands clear of the picture (${now.field.l - now.pic.r}px)`);
        assert.ok(now.cancel.l >= now.field.r && now.cancel.r <= v.width, `${v.name}, ${what}: Cancel stands after the field, on the screen (${J(now)})`);
        assert.equal(Math.round(now.field.h), v.touch ? 44 : 32, `${v.name}, ${what}: the field's height`);
        assert.deepEqual(await app.run(LIKE_ROWS(CONTACT_IN)), { tone: true, selection: true }, `${v.name}, ${what}: the field's tone and selection are a row's`);
        return rest;
      };
      const shut = async () => {
        await app.run(ESCAPE(CONTACT_IN));
        await app.until(`!${CONTACT_IN} && !!${CONTACT_PENCIL}`);
        assert.equal(await app.run(`document.querySelector('.asx .adp .adh .arn').style.minHeight`), "", `${v.name}: the head's held height is let go`);
      };
      await openContact("a short name");
      // Too wide to stand beside the model and Pre-approve: whole on its trail's row (44px), the two of them 8px under it (44px).
      if (v.phone) {
        const bar = { h: 96, name: "Family group", cut: false, beside: true, paired: true, atEnd: true };
        assert.deepEqual(await app.run(BAR), bar, "phone: an ordinary name is whole in the bar, the model and the plus together under it");
        await app.run(`(document.documentElement.dir = 'rtl', true)`);
        assert.deepEqual(await app.run(BAR), bar, "phone, right to left: the same");
        await app.run(`(document.documentElement.dir = 'ltr', true)`);
      }

      // A long one, saved from the field: its pencil stays beside it, its field opens on its first words, and the page is
      // no wider than the screen.
      await app.run(`(${CONTACT_IN}.value = ${J(LONG_CONTACT)}, ${CONTACT_IN}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })))`);
      await app.until(`!${CONTACT_IN} && ${CONTACT_H2}?.textContent === ${J(LONG_CONTACT)}`);
      const long = await openContact("a long name");
      if (!v.phone) assert.ok(long.pencil.l >= long.name.r - 1 && long.pencil.t < long.name.b && long.pencil.b > long.name.t, `${v.name}: the pencil is beside the long name, not under it (${J(long)})`);
      assert.equal(await app.run(`${CONTACT_IN}.scrollLeft`), 0, `${v.name}: the field opens on the name's first words`);
      assert.deepEqual(await app.run(WIDTHS), { page: v.width, view: v.width, pane: 0 }, `${v.name}: a long name never widens the page`);
      if (v.phone) {
        assert.deepEqual(await app.run(BAR), { h: 96, name: LONG_CONTACT, cut: true, beside: true, paired: true, atEnd: true }, "phone: a long one ends in an ellipsis, beside Back");
        assert.equal(await app.run(`getComputedStyle(document.querySelector('.asx .amh .amt')).textOverflow`), "ellipsis");
      }
      await shut();

      // Right to left: the field is beside the picture there too.
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      await app.run(`${CONTACT_PENCIL}.click()`);
      await app.until(`!!${CONTACT_IN} && document.activeElement === ${CONTACT_IN}`);
      const rtl = await app.run(HEAD_NOW);
      assert.ok(rtl.pic.l - rtl.field.r >= 4 && rtl.pic.l - rtl.field.r <= 12, `${v.name}, right to left: the field is beside the picture (${J(rtl)})`);
      await shut();
      await app.run(`(document.documentElement.dir = 'ltr', true)`);

      // A short name: whole beside its trail, the model and Pre-approve under it as under a longer one (the row never
      // changes with the name's length).
      if (v.phone) {
        await app.run(`${CONTACT_PENCIL}.click()`);
        await app.until(`!!${CONTACT_IN} && document.activeElement === ${CONTACT_IN}`);
        await app.run(`(${CONTACT_IN}.value = 'Sam', ${CONTACT_IN}.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })))`);
        await app.until(`!${CONTACT_IN} && document.querySelector('.asx .amh .amt')?.textContent === 'Sam'`);
        assert.deepEqual(await app.run(BAR), { h: 96, name: "Sam", cut: false, beside: true, paired: true, atEnd: true }, "phone: a short name, the same two rows");
      }

      // A person in the group: the same field, the same finger's height.
      await app.run(`document.querySelector('.asx .adp [data-sec=people] .amems button.amemb').click()`);
      const MEMBER = `document.querySelector('.asx .adp [data-sec=people] input.arn-in')`;
      await app.until(`!!${MEMBER} && document.activeElement === ${MEMBER}`);
      assert.deepEqual(await app.run(LIKE_ROWS(MEMBER)), { tone: true, selection: true }, `${v.name}: a person's field too`);
      if (v.touch) assert.ok((await app.run(`${MEMBER}.getBoundingClientRect().height`)) >= 44, `${v.name}: a person's field is a finger's height`);
      await app.run(ESCAPE(MEMBER));
    } finally {
      await app.close();
    }
  }
});

test("a phone's request from a sender with no name says their whole number above Approve and Block, the Assistant's model set", { skip: !live && "CHROME is not set" }, async (t) => {
  // The stand-in's first request: no name, so the bar is the one place on the page that says who is asking.
  const [REQUEST, NUMBER] = [asId("arq", 1), "+44 7700 900418"];
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await touchScreen(app);
    setAssistantModel(app.hub);
    await app.until(`!!__pill.assistant`, 15_000);
    await app.run(`__pill.assistant.fixture({})`);
    // At 430px the model alone would still fit beside the number, and Pre-approve would not.
    const SIZES = [[390, 844], [360, 780], [430, 932]];
    for (const [dir, width, height] of ["ltr", "rtl"].flatMap((d) => SIZES.map((s) => [d, ...s]))) {
      const at = `${width}px ${dir}`;
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "requests", sel: ${J(REQUEST)} } })`);
      const button = (words) => `[...document.querySelectorAll('.asx .arqf button')].find((b) => b.textContent.trim().startsWith(${J(words)}))`;
      await app.until(`innerWidth === ${width} && ${MODEL_SET} && !!${button("Approve")} && !!${button("Block")}`, 15_000);
      const bar = await app.run(BAR);
      assert.deepEqual(bar, { h: 96, name: NUMBER, cut: false, beside: true, paired: true, atEnd: true }, `${at}: the whole number beside its trail, the model and the plus together`);
      assert.deepEqual(await app.run(WIDTHS), { page: width, view: width, pane: 0 }, `${at}: the page is no wider than the screen`);
      const y = await app.run(`(() => { const y = (e) => { const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom }; }; return { name: y(document.querySelector('.asx .amh .amt')), approve: y(${button("Approve")}), block: y(${button("Block")}) }; })()`);
      assert.ok(y.name.top >= 0 && y.name.bottom <= y.approve.top && y.name.bottom <= y.block.top && Math.max(y.approve.bottom, y.block.bottom) <= height, `${at}: the number above Approve and Block, all on the screen (${J(y)})`);
    }
  } finally {
    await app.close();
  }
});

test("a two-line row drawn anew mid-rename keeps its height, and what was typed", { skip: !live && "CHROME is not set" }, async (t) => {
  const app = await openApp({ width: 1440, signal: t.signal });
  try {
    const LONG = "Drawn anew: a thread named at such length that its row in the sidebar takes two lines";
    const id = cmd(app.hub, "thread.create", { title: LONG, harness: "claude-code" }).result.output.row.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!${LI(id)}`, 15_000);
    const row = await app.run(BOX(LI(id)));
    assert.ok(row.h >= 40, `two lines (${row.h}px)`);
    await dblclick(app, await app.run(settledCentre(`${LI(id)}.querySelector(':scope>.row')`)));
    await app.until(fieldReady(FIELD, LONG));
    await type(app, "Half typed");
    // The list folded, and unfolded once its row is gone: its rows are drawn anew, well inside the wait a rename gives
    // them. By the member's saved layout, as another device's fold comes, never a press on the head here: right after a
    // rename opens a press is now and then lost, on its own account, and what is checked is the row drawn anew.
    const FOLDED = (on) => `__pill.the().setMemberUiPrefs({ sidebar_collapsed: { discussions: ${on} } })`;
    await app.run(`(${LI(id)}.dataset.old = '1', true)`);
    await app.run(`(async () => { const frame = () => new Promise((r) => requestAnimationFrame(() => r())); ${FOLDED(true)}; const by = performance.now() + 5000; while (${LI(id)} && performance.now() < by) await frame(); const gone = !${LI(id)}; ${FOLDED(false)}; return gone; })()`).then((gone) => assert.equal(gone, true, "the row left the page"));
    await app.until(`!!${FIELD} && ${LI(id)}?.dataset.old === undefined`);
    assert.equal(await app.run(`${FIELD}.value`), "Half typed", "what was typed goes on");
    assert.equal((await app.run(BOX(LI(id)))).h, row.h, "the new row is held to the two lines' height");
    await key(app, "Escape");
    await app.until(`!${FIELD}`);
    assert.equal(await app.run(`${LI(id)}.style.minHeight`), "", "and let go once the rename is over");
    assert.equal(titleOf(app.hub, id), LONG);
  } finally {
    await app.close();
  }
});
