// Whose ⌘Z (Ctrl+Z off Apple devices) is it, with an Undo toast up (waves/active #61502): the field that has the focus,
// or the toast? Pressed as the browser sends it, in the real app on the demo hub. The reading itself (`typingIn`,
// shell/typing.ts) is typing.test.mjs's, and the toast's rules are kit-toast.test.mjs's; this runs them together with
// the composer's own editor, which has a ⌘Z of its own.
//
// - An enabled `<select>` keeps it: the toast stays, its Undo not run.
// - A read-only field takes no words, so it is the toast's.
// - A new discussion's words that took the focus on their own, untouched (`data-autofocused`): the toast's, though their
//   editor takes the press (`preventDefault`) even with nothing to undo.
// - The same words once typed in: the member's, and never the toast's, with the words undone or not.
// - Untouched words a draft was put in (kept by another tab): their editor has that to undo, so the press is its alone.
//
// Z is the letter typed, wherever the layout has it: QWERTZ's Ctrl+Y and Dvorak's Ctrl+; (QWERTY's Z key) are no Undo.
//
// The select, the read-only field, and the untouched and typed-in words are pressed with both chords the toast hears.
// Only the device's own is also the editor's, so the other says what the toast alone makes of the focus. The other
// layouts' keys and the draft are pressed with the device's own chord alone.
//
// Runs on a real hub and a headless Chrome (CHROME=…).

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);

const CTRL = 2;
const META = 4;
const FRESH_BOX = `document.querySelector('.th.fresh .cmp form.comp')`;
/** The new discussion's words hold the focus, marked as given on their own, or not. */
const IN_FRESH = (marked) => `(() => { const b = ${FRESH_BOX}; return !!b && b.contains(document.activeElement) && b.hasAttribute("data-autofocused") === ${marked}; })()`;
const UP = `!!document.querySelector('.u-toast-item[data-toast="tu-undo"]:not([data-leaving])')`;
const STATE = `(() => { const a = document.activeElement; return { undone: window.__undone, up: ${UP}, active: a ? a.tagName + "." + String(a.className).slice(0, 40) : null, marked: !!${FRESH_BOX}?.hasAttribute("data-autofocused"), words: ${FRESH_BOX} ? (a?.value ?? a?.textContent ?? "").trim() : null }; })()`;

async function press(app, key, code, vk, modifiers = 0, text = "") {
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key, code, modifiers, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, ...(text ? { text, unmodifiedText: text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, modifiers, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });
}
const pressZ = (app, modifiers) => press(app, "z", "KeyZ", 90, modifiers);

/** An Undo toast up and standing still, its presses counted from 0 (`__undone`). It takes no focus. */
async function raise(app) {
  await app.run(`(window.__undone = 0, __pill.toast({ id: "tu-undo", text: "Dismissed “Ship the deck”", icon: "i-ask", duration: 600000, actions: [{ label: "Undo", undo: true, run: () => { window.__undone++; } }] }), true)`);
  await app.until(`(() => { const e = document.querySelector('.u-toast-item[data-toast="tu-undo"]:not([data-leaving])'); return !!e && !e.dataset.entering && !e.getAnimations({ subtree: true }).length; })()`, 10_000);
}
/** The press was the toast's: its Undo run once, and the toast gone. */
async function toasts(app, what) {
  await app.until(`window.__undone === 1 && !(${UP})`, 3_000).catch(async (e) => {
    throw new Error(`${what}: the toast's Undo did not run: ${e.message}: ${J(await app.run(STATE))}`);
  });
}
/** The press was not the toast's: its Undo not run, and the toast still up. */
async function notToasts(app, what) {
  await sleep(300);
  const s = await app.run(STATE);
  assert.deepEqual({ undone: s.undone, up: s.up }, { undone: 0, up: true }, `${what}: ${J(s)}`);
}
/** A field of the page's own put on it, with the focus. */
const FIELD = (html) => `(() => { document.getElementById("tu-field")?.remove(); const d = document.createElement("div"); d.id = "tu-field"; d.style.cssText = "position:fixed;left:40px;bottom:40px"; d.innerHTML = ${J(html)}; document.body.append(d); d.firstElementChild.focus(); return document.activeElement === d.firstElementChild; })()`;
/** The new discussion's draft kept by another tab, as this page hears of it. */
const DRAFT_ELSEWHERE = (words) => `(() => { const key = "pill:draft:new:" + (__pillRoute.place().project ?? "home"); const oldValue = localStorage.getItem(key); localStorage.setItem(key, ${J(words)}); window.dispatchEvent(new StorageEvent("storage", { key, oldValue, newValue: ${J(words)}, storageArea: localStorage, url: location.href })); return true; })()`;

test("⌘Z with an Undo toast up: a select's and typed-in words' stay theirs; a read-only field's and untouched words' are the toast's, unless their editor has a draft to undo", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 30_000);
    const apple = await app.run(`/mac|iphone|ipad|ipod/i.test((navigator.platform || '') + ' ' + (navigator.userAgent || ''))`);
    const own = apple ? META : CTRL;
    const chords = [[own, apple ? "⌘Z" : "Ctrl+Z"], [apple ? CTRL : META, apple ? "Ctrl+Z" : "⌘Z"]];

    step("an enabled select");
    await raise(app);
    assert.equal(await app.run(FIELD(`<select><option>One</option><option>Two</option></select>`)), true, "the select has the focus");
    for (const [mod, name] of chords) {
      await pressZ(app, mod);
      await notToasts(app, `${name} in a select`);
    }

    step("a read-only field");
    for (const [mod, name] of chords) {
      await raise(app);
      assert.equal(await app.run(FIELD(`<input type="text" readonly value="A link">`)), true, "the read-only field has the focus");
      await pressZ(app, mod);
      await toasts(app, `${name} in a read-only field`);
    }

    step("the same field, on a QWERTZ keyboard, then Dvorak");
    await raise(app);
    await press(app, "y", "KeyZ", 89, own);
    await notToasts(app, "Y, where QWERTY has Z");
    await press(app, "z", "KeyY", 90, own);
    await toasts(app, "Z, where QWERTY has Y");
    await raise(app);
    await press(app, ";", "KeyZ", 186, own);
    await notToasts(app, "Dvorak's ;, where QWERTY has Z");
    await press(app, "z", "Slash", 90, own);
    await toasts(app, "Z, where QWERTY has /");
    await app.run(`(document.activeElement.blur(), document.getElementById("tu-field").remove(), true)`);

    step("a new discussion's untouched words");
    const start = await app.run(`JSON.stringify(__pillRoute.place())`);
    await press(app, "n", "KeyN", 78, own);
    await app.until(IN_FRESH(true), 10_000).catch(async (e) => {
      throw new Error(`the words took the focus on their own: ${e.message}: ${J(await app.run(STATE))}`);
    });
    for (const [mod, name] of chords.toReversed()) {
      await raise(app);
      assert.equal(await app.run(IN_FRESH(true)), true, `untouched still, the toast up: ${J(await app.run(STATE))}`);
      await pressZ(app, mod);
      await toasts(app, `${name} in untouched words`);
      assert.equal(await app.run(IN_FRESH(true)), true, `the press leaves them untouched: ${J(await app.run(STATE))}`);
    }

    step("the same words, typed in");
    await raise(app);
    await press(app, "h", "KeyH", 72, 0, "h");
    await app.until(IN_FRESH(false), 5_000);
    assert.equal((await app.run(STATE)).words, "h");
    for (const [mod, name] of chords.toReversed()) {
      await pressZ(app, mod);
      await notToasts(app, `${name} in typed words`);
    }
    // The device's own chord undid the letter; the words, empty again, are still the member's.
    assert.equal((await app.run(STATE)).words, "", "the editor's own undo");
    await pressZ(app, own);
    await notToasts(app, "again, with nothing left to undo");

    step("another new discussion's untouched words, a draft put in them");
    await app.run(`(__pill.go(${start}), true)`);
    await app.until(`__pillRoute.place().screen.kind !== "new" && !(${FRESH_BOX})?.contains(document.activeElement)`, 10_000);
    await press(app, "n", "KeyN", 78, own);
    await app.until(IN_FRESH(true), 10_000).catch(async (e) => {
      throw new Error(`the words took the focus on their own again: ${e.message}: ${J(await app.run(STATE))}`);
    });
    assert.equal((await app.run(STATE)).words, "", "no draft yet");
    // Another tab keeps a draft for the same discussion: this page hears of it as the browser says it (`storage`).
    await app.run(DRAFT_ELSEWHERE("Ship the deck on Friday"));
    await app.until(`(${STATE}).words === "Ship the deck on Friday"`, 5_000).catch(async (e) => {
      throw new Error(`the draft was put in the words: ${e.message}: ${J(await app.run(STATE))}`);
    });
    await raise(app);
    assert.equal(await app.run(IN_FRESH(true)), true, `untouched still, the draft in them and the toast up: ${J(await app.run(STATE))}`);
    await pressZ(app, own);
    await app.until(`(${STATE}).words === ""`, 3_000).catch(async (e) => {
      throw new Error(`the editor undid the draft: ${e.message}: ${J(await app.run(STATE))}`);
    });
    await notToasts(app, "in untouched words with a draft to undo");
    assert.equal(await app.run(IN_FRESH(false)), true, `the words, changed by the undo, are the member's now: ${J(await app.run(STATE))}`);
  } finally {
    await app.close();
  }
});
