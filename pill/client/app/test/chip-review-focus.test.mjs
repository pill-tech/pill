// Closing what a composer's chip opened gives the focus back without a surprise (#66306). A press on a chip leaves the
// focus in the draft's words, so the words are what the file goes back to: with a finger that raised the software
// keyboard over them, and Safari put the caret at their start (Chrome, which runs this, keeps it by itself: the caret's
// part here holds that nothing we do moves it). Held here, on a real hub:
//   - with a finger, Done never focuses the words, for a picture and for a pasted text's editor alike; the draft, its
//     chips and its scroll stand, and what is put in next still goes where the caret last stood;
//   - with a finger, a pasted text's Remove, its toast's Undo and its chip's x never focus the words either;
//   - opened from a keyboard, or on a screen with a mouse or a trackpad, the words take the focus back, the caret (or
//     the selection, whichever way it was made) where it was;
//   - on a tablet with a mouse or a trackpad, they take it a frame after the press and never within it: with no keyboard
//     attached, which no page can tell, iPadOS raises its own for a focus given within a press (#78414); and with
//     `inputmode="none"`, as the iOS app raises it for a focus given at any time, until the words are pressed.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, ownThread } from "./browser.mjs";
import { TRACKPAD_FLAGS } from "./alx-chips.mjs";
import { load } from "./ts.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const source = (path) => readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src", path), "utf8");

// ── The rule, with no page ───────────────────────────────────────────────────────────────────────────────────────────

test("raisesKeyboard: a field, on a finger's screen, not opened by a key; nothing else", async () => {
  const had = { window: globalThis.window, matchMedia: globalThis.matchMedia };
  const on = {};
  globalThis.window = { addEventListener: (type, fn) => (on[type] = fn) };
  const pointer = (coarse, hover) => (globalThis.matchMedia = (q) => ({ matches: q.includes("coarse") ? coarse : hover }));
  try {
    const F = await load("shell/focusBack");
    const editor = { isContentEditable: true };
    const input = { matches: () => true };
    const button = { matches: () => false };
    pointer(true, false);
    on.pointerdown();
    assert.equal(F.raisesKeyboard(editor), true, "an editor");
    assert.equal(F.raisesKeyboard(input), true, "an input");
    assert.equal(F.raisesKeyboard(button), false, "a button raises nothing");
    on.keydown({ keyCode: 13 });
    assert.equal(F.openedByKey(), true);
    assert.equal(F.raisesKeyboard(editor), false, "opened by a key: a keyboard is at hand");
    on.pointerdown();
    on.keydown({ keyCode: 229 });
    assert.equal(F.openedByKey(), false, "a software keyboard's composed key is not one");
    pointer(true, true);
    assert.equal(F.raisesKeyboard(editor), false, "an iPad with its trackpad");
    assert.equal(F.pressRaisesKeyboard(editor), true, "but within the press it could, no keyboard being attached");
    assert.equal(F.pressRaisesKeyboard(input), true, "an input too");
    assert.equal(F.pressRaisesKeyboard(button), false, "a button raises nothing");
    on.keydown({ keyCode: 13 });
    assert.equal(F.pressRaisesKeyboard(editor), false, "closed by a key: a keyboard is at hand");
    on.pointerdown();
    pointer(true, false);
    assert.equal(F.pressRaisesKeyboard(editor), true, "a finger alone");
    pointer(false, true);
    assert.equal(F.raisesKeyboard(editor), false, "a desktop");
    assert.equal(F.pressRaisesKeyboard(editor), false, "a desktop, within the press");
  } finally {
    globalThis.window = had.window;
    globalThis.matchMedia = had.matchMedia;
  }
});

test("holdUndo: Undo pressed while the focus is on its way back to a field is taken, whatever else is up; any other press is not", async () => {
  const had = { window: globalThis.window, document: globalThis.document, HTMLElement: globalThis.HTMLElement, HTMLTextAreaElement: globalThis.HTMLTextAreaElement, HTMLInputElement: globalThis.HTMLInputElement, HTMLSelectElement: globalThis.HTMLSelectElement };
  const heard = new Set();
  class Element {
    ownerDocument = null;
    marked = false;
    closest(sel) {
      return sel === "[data-autofocused]" && this.marked ? this : null;
    }
    getAttribute() {
      return null;
    }
  }
  globalThis.window = { addEventListener: (type, fn, capture) => type === "keydown" && capture === true && heard.add(fn), removeEventListener: (_type, fn) => heard.delete(fn) };
  Object.assign(globalThis, { HTMLElement: Element, HTMLTextAreaElement: class extends Element {}, HTMLInputElement: class extends Element {}, HTMLSelectElement: class extends Element {} });
  try {
    const F = await load("shell/focusBack");
    const [body, button, words] = [new Element(), new Element(), Object.assign(new Element(), { isContentEditable: true })];
    globalThis.document = { body, activeElement: body };
    heard.clear();
    let to = words;
    const letGo = F.holdUndo(() => to);
    const press = (over = {}) => {
      let took = false;
      for (const fn of heard) fn({ key: "z", code: "KeyZ", ctrlKey: true, metaKey: false, shiftKey: false, altKey: false, preventDefault: () => (took = true), ...over });
      return took;
    };
    assert.equal(press(), true, "Ctrl+Z");
    assert.equal(press({ ctrlKey: false, metaKey: true }), true, "⌘Z");
    assert.equal(press({ shiftKey: true }), false, "Redo");
    assert.equal(press({ key: "k", code: "KeyK" }), false, "another chord");
    assert.equal(press({ ctrlKey: false }), false, "a letter");
    globalThis.document.activeElement = button;
    assert.equal(press(), false, "the focus somewhere: its own");
    globalThis.document.activeElement = body;
    to = button;
    assert.equal(press(), false, "on its way to a button: anyone's");
    to = Object.assign(new Element(), { isContentEditable: true, marked: true });
    assert.equal(press(), false, "to words untouched since they took the focus on their own: anyone's, as typing.ts reads them");
    to = words;
    letGo();
    assert.equal(press(), false, "let go");
  } finally {
    Object.assign(globalThis, had);
  }
});

test("focusNow: on a tablet with a mouse, a field waits for the press to be past; a button, or a desktop's field, does not", async () => {
  const had = { window: globalThis.window, document: globalThis.document, matchMedia: globalThis.matchMedia, HTMLSelectElement: globalThis.HTMLSelectElement };
  const on = {};
  const body = {};
  const pointer = (coarse, hover) => (globalThis.matchMedia = (q) => ({ matches: q.includes("coarse") ? coarse : hover }));
  Object.assign(globalThis, { window: { addEventListener: (type, fn) => (on[type] = fn) }, document: { body, activeElement: body }, HTMLSelectElement: class {} });
  try {
    const F = await load("shell/focusBack");
    const words = { isContentEditable: true, isConnected: true, closest: () => null };
    const button = { matches: () => false, isConnected: true, closest: () => null };
    on.pointerdown?.();
    for (const [what, coarse, hover, el, inPress, past] of [
      ["a tablet with a mouse, the words", true, true, words, false, true],
      ["a tablet with a mouse, a button", true, true, button, true, true],
      ["a finger alone, the words", true, false, words, false, false],
      ["a desktop, the words", false, true, words, true, true],
    ]) {
      pointer(coarse, hover);
      assert.deepEqual([F.focusNow(el), F.focusNow(el, false)], [inPress, past], what);
    }
  } finally {
    Object.assign(globalThis, had);
  }
});

test("Review's dialog and the last note's removal follow the same rule", () => {
  assert.match(source("review/Review.tsx"), /finalFocus=\{quietClose\(\) \? "none" : "trigger"\}/);
  assert.match(source("attach/Chips.tsx"), /if \(to && !raisesKeyboard\(to\)\) to\.focus\(/);
});

// ── In the app ───────────────────────────────────────────────────────────────────────────────────────────────────────

const FIELD = `document.querySelector('.th #msg')`;
const PICTURE = `.th #msg .ich[data-type=att]`;
const PASTE = `.th #msg .ich[data-type=paste]`;
const OVERLAY = `document.querySelector('.dlo')`;
const EDITOR = `document.querySelector('.pm-sheet')`;
const LOG = Array.from({ length: 84 }, (_, i) => `2026-12-21T10:00:${String(i % 60).padStart(2, "0")}Z INFO hub: sync tick ${i}`).join("\n");

const pastePicture = `(() => { const t = ${FIELD}; t.focus(); const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='), (c) => c.charCodeAt(0)); const d = new DataTransfer(); d.items.add(new File([png], 'shot.png', { type: 'image/png' })); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;
const pasteText = `(() => { const t = ${FIELD}; t.focus(); const d = new DataTransfer(); d.setData('text/plain', ${J(LOG)}); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`;

/** Selects from `a` to `b` characters into the field's first words (backward when `b` is before `a`). */
const select = (a, b = a) => `(() => { const t = ${FIELD}; t.focus(); const n = document.createTreeWalker(t, NodeFilter.SHOW_TEXT).nextNode(); getSelection().setBaseAndExtent(n, ${a}, n, ${b}); return true; })()`;
/** Where the selection stands: its two ends' offsets, and the words it is in. */
const SELECTION = `(() => { const s = getSelection(); return s.rangeCount && ${FIELD}.contains(s.anchorNode) ? { from: s.anchorOffset, to: s.focusOffset, words: (s.anchorNode.data ?? '').slice(0, 5) } : null; })()`;
const STATE = `({ focused: document.activeElement === ${FIELD}, focuses: window.__focuses, value: ${FIELD}.value, chips: document.querySelectorAll('.th #msg .ich').length, scroll: ${FIELD}.scrollTop })`;
/** Counts every time the words take the focus from here on. */
const watch = `(() => { window.__focuses = 0; if (!window.__watching) { window.__watching = true; document.addEventListener('focusin', (e) => { if (e.target === ${FIELD}) window.__focuses++; }, true); } return true; })()`;

const middle = (app, sel) => app.until(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return r.width ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : false; })()`, 15_000);
async function tap(app, sel) {
  const at = await middle(app, sel);
  await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
  await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}
async function click(app, sel) {
  const at = await middle(app, sel);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
}
async function enter(app) {
  const k = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 };
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...k, text: "\r" });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
}

/** The app on a thread whose draft reads `Chips: <words> [picture] [pasted text]`, taller than the field. */
async function drafted(t, opts) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "composer_superpowers" });
  let app;
  try {
    app = await openApp({ width: 820, height: 1180, ...opts, signal: t.signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  try {
    await app.until(`(__pill.the().status.features ?? []).includes('feat:composer_superpowers')`, 30_000);
    await ownThread(app, "Chips and the keyboard");
    await app.run(`(${FIELD}.focus(), true)`);
    await app.send("Input.insertText", { text: `Chips: ${"a draft long enough to wrap and to scroll in its field. ".repeat(30)}` });
    await app.run(pastePicture);
    await app.until(`!!document.querySelector(${J(PICTURE)}) && !document.querySelector('.th #msg .ich[data-pending]')`, 20_000);
    await app.run(pasteText);
    await app.until(`!!document.querySelector(${J(PASTE)})`, 10_000);
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}
/** Opens a chip and closes what it opened, both with `press`; gives the state before and a while after. */
async function openAndClose(app, press, chip, shown, close) {
  await app.run(watch);
  await middle(app, chip);
  await sleep(100);
  const before = await app.run(STATE);
  await press(app, chip);
  await app.until(`!!${shown}`, 15_000);
  await sleep(300);
  await press(app, close);
  await app.until(`!${shown}`, 10_000);
  // Past the frames a closing sheet keeps trying for (`refocus`).
  await sleep(900);
  return { before, after: await app.run(STATE) };
}

test("with a finger: Done on a chip's picture, and a pasted text's Cancel, never focus the words", { timeout: 180_000 }, async (t) => {
  const app = await drafted(t);
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`matchMedia('(pointer: coarse)').matches && !matchMedia('(any-hover: hover)').matches`, 10_000);
    for (const [what, chip, shown, close] of [
      ["the picture", PICTURE, OVERLAY, ".dlo .dlo-done"],
      ["the pasted text", PASTE, EDITOR, ".pm-sheet .pm-no"],
    ]) {
      await app.run(select(7));
      await sleep(100);
      const { before, after } = await openAndClose(app, tap, chip, shown, close);
      assert.equal(before.focused, true, `${what}: the words had the focus as it opened`);
      assert.deepEqual(after, { ...before, focused: false, focuses: 0 }, `${what}: no focus, so no keyboard; the draft as it was`);
    }
    // The pasted text taken out in its editor, back by the toast's Undo, and off by its x: no focus at any of them.
    const chips = `document.querySelectorAll('.th #msg .ich').length`;
    const UNDO = ".u-toast-item:not([data-leaving]) .u-toast-a[data-undo], .u-toast-item:not([data-leaving]) .u-toast-a";
    await app.run(select(7));
    await sleep(100);
    const { before: had, after: removed } = await openAndClose(app, tap, PASTE, EDITOR, ".pm-sheet .pm-rm");
    assert.deepEqual([had.chips, removed.chips, removed.focused, removed.focuses], [2, 1, false, 0], `Remove: ${J(removed)}`);
    await tap(app, UNDO);
    await app.until(`${chips} === 2`, 5_000);
    await sleep(900);
    assert.deepEqual(await app.run(STATE).then((s) => [s.focused, s.focuses, s.value]), [false, 0, had.value], "the toast's Undo");
    await tap(app, `${PASTE} .icx`);
    await app.until(`${chips} === 1`, 5_000);
    await sleep(900);
    assert.deepEqual(await app.run(STATE).then((s) => [s.focused, s.focuses]), [false, 0], "its x");
    await tap(app, UNDO);
    await app.until(`${chips} === 2`, 5_000);
    await sleep(900);
    assert.deepEqual(await app.run(STATE).then((s) => [s.focused, s.focuses, s.value]), [false, 0, had.value], "and Undo again");
    await app.run(select(7));
    await sleep(100);
    // What is put in next (a pick, dictation) goes where the caret stood, never at the start.
    await app.run(`(${FIELD}.__api.insertText('HERE'), true)`);
    assert.match(await app.run(`${FIELD}.value`), /^Chips: HERE a draft/);

    // A keyboard joined: the chip selected, Enter opens it, and the words take the focus back.
    await app.run(`(() => { const c = document.querySelector(${J(PICTURE)}); const h = c.closest('[data-slot=token-input-host]') ?? c; ${FIELD}.focus(); const r = document.createRange(); r.selectNode(h); const s = getSelection(); s.removeAllRanges(); s.addRange(r); return true; })()`);
    await sleep(150);
    await enter(app);
    await app.until(`!!${OVERLAY}`, 15_000);
    await tap(app, ".dlo .dlo-done");
    await app.until(`!${OVERLAY}`, 10_000);
    await app.until(`document.activeElement === ${FIELD}`, 5_000);
    // The pasted text's editor too.
    await app.run(`(() => { const c = document.querySelector(${J(PASTE)}); const h = c.closest('[data-slot=token-input-host]') ?? c; const r = document.createRange(); r.selectNode(h); const s = getSelection(); s.removeAllRanges(); s.addRange(r); return true; })()`);
    await sleep(150);
    await enter(app);
    await app.until(`!!${EDITOR}`, 15_000);
    await tap(app, ".pm-sheet .pm-no");
    await app.until(`!${EDITOR} && document.activeElement === ${FIELD}`, 5_000);
  } finally {
    await app.close();
  }
});

/**
 * Says of every focus the words take from here on whether it came within a press. A click's own dispatch ends with the
 * window's last listener; what its listeners queued as microtasks runs before the next task or frame, so whichever of
 * the two comes first closes the press after both (a frame asked for here runs before any the app asks for later).
 */
const watchPress = `(() => {
  window.__took = [];
  if (window.__pressWatched) return true;
  window.__pressWatched = true;
  let inPress = false;
  const over = new MessageChannel();
  over.port1.onmessage = () => (inPress = false);
  for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) window.addEventListener(type, () => { inPress = true; over.port2.postMessage(0); requestAnimationFrame(() => (inPress = false)); }, true);
  document.addEventListener('focusin', (e) => { if (e.target === ${FIELD}) window.__took.push((inPress ? 'in the press' : 'after it') + (e.target.inputMode === 'none' ? ', quietly' : '')); }, true);
  return true;
})()`;

const MODE = `${FIELD}.inputMode`;

test("on an iPad with a mouse: what closes gives the words the focus back after the press, never within it", { timeout: 180_000 }, async (t) => {
  const app = await drafted(t, { width: 1180, height: 820, chrome: TRACKPAD_FLAGS });
  const chips = `document.querySelectorAll('.th #msg .ich').length`;
  const UNDO = ".u-toast-item:not([data-leaving]) .u-toast-a[data-undo], .u-toast-item:not([data-leaving]) .u-toast-a";
  const back = async (what, done) => {
    await app.until(done, 10_000);
    await app.until(`document.activeElement === ${FIELD}`, 5_000);
    await sleep(300);
    const took = await app.run(`window.__took`);
    assert.ok(took.length > 0 && took.every((w) => w === "after it, quietly"), `${what}: ${J(took)}`);
    assert.equal(await app.run(MODE), "none", `${what}: no keyboard until the words are pressed`);
  };
  try {
    assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches && matchMedia('(any-hover: hover)').matches`), true, "a tablet with a mouse");
    for (const [what, chip, shown, close] of [
      ["the picture's Done", PICTURE, OVERLAY, ".dlo .dlo-done"],
      ["the pasted text's Cancel", PASTE, EDITOR, ".pm-sheet .pm-no"],
      ["the pasted text's Remove", PASTE, EDITOR, ".pm-sheet .pm-rm"],
    ]) {
      await app.run(select(7));
      await sleep(100);
      await click(app, chip);
      await app.until(`!!${shown}`, 15_000);
      await sleep(300);
      await app.run(watchPress);
      await click(app, close);
      await back(what, `!${shown}`);
    }
    await app.run(`(document.activeElement.blur(), true)`);
    await app.run(watchPress);
    await click(app, UNDO);
    await back("the toast's Undo", `${chips} === 2`);
    // A press on a chip opens it and asks for no keyboard; one on the words does, as ever.
    const up = (sel) => `(document.querySelector(${J(sel)}).dispatchEvent(new PointerEvent('pointerup', { bubbles: true })), ${MODE})`;
    assert.equal(await app.run(up(PASTE)), "none", "a press on a chip");
    assert.equal(await app.run(up(".th #msg")), "", "a press in the words");
    // A chip's own x: the words keep the focus, or take it back within the press, but quietly.
    await app.run(`(document.activeElement.blur(), window.__took = [], true)`);
    await click(app, `${PASTE} .icx`);
    await app.until(`${chips} === 1 && document.activeElement === ${FIELD}`, 5_000);
    await sleep(300);
    const took = await app.run(`window.__took`);
    assert.ok(took.length > 0 && took.every((w) => w.endsWith(", quietly")), `a chip's x: ${J(took)}`);
    assert.equal(await app.run(MODE), "none", "a chip's x: no keyboard until the words are pressed");
    // No toast offers it back here, only on a finger's own screen: the words have the focus for an attached keyboard's undo.
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "z", code: "KeyZ", modifiers: 2, windowsVirtualKeyCode: 90, nativeVirtualKeyCode: 90 });
    await app.until(`${chips} === 2`, 5_000);
    await app.run(`(document.activeElement.blur(), true)`);
    assert.equal(await app.run(MODE), "", "the focus gone: its own again");
    // What is typed next goes into the words.
    await app.run(select(7));
    await app.send("Input.insertText", { text: "HERE" });
    assert.match(await app.run(`${FIELD}.value`), /^Chips: HERE/);
  } finally {
    await app.close();
  }
});

for (const [name, opts] of [
  ["a mouse", { width: 1440, height: 900, hover: true }],
  ["an iPad's trackpad", { width: 1180, height: 820, chrome: TRACKPAD_FLAGS }],
]) {
  test(`with ${name}: Done gives the words the focus back, the caret where it stood`, { timeout: 180_000 }, async (t) => {
    const app = await drafted(t, opts);
    try {
      for (const [from, to] of [[12, 12], [9, 14], [14, 9]]) {
        await app.run(select(from, to));
        await sleep(100);
        const { before, after } = await openAndClose(app, click, PICTURE, OVERLAY, ".dlo .dlo-done");
        assert.deepEqual({ ...after, focuses: 0 }, before, `${from}-${to}: focused again, the draft and its scroll as they were`);
        assert.deepEqual(await app.run(SELECTION), { from, to, words: "Chips" }, `${from}-${to}: the selection as it was`);
        assert.equal(await app.run(MODE), name === "a mouse" ? "" : "none", `${from}-${to}: a keyboard is kept away on a touch screen alone`);
      }
    } finally {
      await app.close();
    }
  });
}
