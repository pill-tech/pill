// The focus of a file beside a thread (thread/besideFocus.ts), in the running app, on a tablet and a desktop:
//
// - Over the pane (under 900px of it) and Expanded in place, the focus is in the file and everything else in the pane is
//   inert; beside the pane (from 900px) neither, and closing never takes the focus from where the reader put it since.
// - A window that narrows or widens under an open file changes from one to the other.
// - A second file in the first's place closes onto what opened the first; so does one opened over the lineage, which
//   steps aside for it and comes back.
//
// - Opened with the focus in a control of the first, the second file has it. Expanded at its own address and back, with the
//   focus in the file, it still closes onto what opened it; the app loaded there, no control of the file counts as its
//   opener. All with `moveBefore` and without it (Safari's).
// - Ctrl+F finds in the file over the pane as it opens and once its words are pressed, and with nothing focused; beside
//   it, in the one the focus is in, else the thread.
// - A press that focuses no button (Safari's) still closes onto that button.
// - An empty thread drawn with its file already over it, nothing known to have opened it: closed, the message box, whether
//   its words could still have taken the focus on their own (about 2 s) or not; never on a finger's screen. Given the
//   focus so, or for an opener in the file, the box says no one is typing in it (`data-autofocused`) until a key is pressed.
// - A tablet with a trackpad, a finger still its first pointer: an empty thread's message box never takes the focus on its
//   own, but has it once such a file goes, with no software keyboard asked for.
//
// From a queued message on a phone: composer-short-room-browser.test.mjs. The rules with no page: beside-focus.test.mjs.

import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { TRACKPAD_FLAGS } from "./alx-chips.mjs";
import { openApp, ownThread } from "./browser.mjs";
import { openOn } from "./cite-popover-lib.mjs";
import { registerKept } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const TH = `document.querySelector('.app.r27>.th:not([data-parked])')`;
const DLP = `${TH}.querySelector(':scope>.dlp')`;
const DESKTOP = { width: 1440, height: 900, touch: false, mobile: false };
const PORTRAIT = { width: 834, height: 1194, touch: true, mobile: false };

const stop = new AbortController();
let app, T;
before(async () => {
  app = await openApp({ width: DESKTOP.width, height: DESKTOP.height, threads: 1, listen: true, signal: stop.signal });
  T = (await ownThread(app, "Beside a file")).id;
});
after(async () => {
  await app?.close();
  stop.abort();
});

async function on(device) {
  await openOn(app, { name: "", ...device });
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(T)} } })`);
  await app.until(`location.hash.includes(${J(T)}) && !!${TH}?.querySelector('#msg') && !!globalThis.__pill?.split`, 20_000);
  await sleep(500);
}
async function narrow(device) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: false });
  await sleep(600);
}
const file = async (name) => {
  assert.equal(await app.run(`__pill.split.beside(${J(T)}, ${J(name)}, 'Words of ${name}')`), true);
  await app.until(`${DLP}?.querySelector('.dlv-title')?.textContent.includes(${J(name)}) && !!${DLP}.querySelector('.dlv-close')`, 15_000);
  await sleep(400);
};
/** `at`: what has the focus, `in` the file, else the first of these it is. */
const seen = () =>
  app.run(`(() => { const th = ${TH}, box = ${DLP}, on = document.activeElement; const behind = [...th.children].filter((e) => e !== box && !e.matches('.lnp-scrim')); return { mode: box?.dataset.mode ?? null, at: box?.contains(on) ? 'in' : on.matches('.lnc') ? 'lineage' : on.closest('.lnp') ? 'panel' : on.closest('.cmp') ? 'words' : on === document.body ? 'none' : on.className || on.tagName, inert: behind.every((e) => e.hasAttribute('inert')) ? 'all' : behind.some((e) => e.hasAttribute('inert')) ? 'some' : 'none' }; })()`);
const focus = (sel) => app.run(`(() => { const e = ${TH}.querySelector(${J(sel)}); e.focus(); return document.activeElement === e; })()`);
/** Whether the message box says the focus it has is no one's typing yet. */
const untouched = () => app.run(`${TH}.querySelector('.cmp form.comp').hasAttribute('data-autofocused')`);
/** A key of the member's in the message box, which changes none of its words: theirs from then on. */
const touch = async () => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "ArrowLeft", code: "ArrowLeft", windowsVirtualKeyCode: 37 });
};
const gone = async () => {
  await app.until(`!${DLP}`, 8_000);
  await sleep(250);
};
const pressX = async () => {
  await app.run(`(() => { const x = ${DLP}.querySelector('.dlv-close'); x.focus(); x.click(); return true; })()`);
  await gone();
};
const escape = async () => {
  for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
};

/** As Safari moves the shared surface: no `moveBefore`, so it is put in again and the focus in it drops. Until the page loads again. */
const noMoveBefore = () => app.run(`(delete Element.prototype.moveBefore, typeof document.body.moveBefore === 'undefined')`);

test("a tablet upright: over the thread, the file has the focus and the rest is inert; a second file keeps the first one's opener", async () => {
  await on(PORTRAIT);
  for (const how of ["×", "Escape", "scrim", "store"]) {
    assert.ok(await focus(".lnc"));
    await file("first.txt");
    assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" }, how);
    assert.equal(await app.run(`${TH}.querySelector(':scope>.thh').matches('[inert]') && !${TH}.querySelector(':scope>.thh').matches('[inert]:not(.th:has(> .dlp) > .thh)')`), true, "the head is the screen's still (SessionChromePill.tsx)");
    await file("second.txt");
    assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" }, `${how}: the second file`);
    if (how === "×") await pressX();
    else {
      if (how === "Escape") await escape();
      else if (how === "scrim") await app.run(`(${TH}.querySelector(':scope>.dlp-scrim').click(), true)`);
      else await app.run(`__pill.split.unbeside(${J(T)}).then(() => true)`);
      await gone();
    }
    assert.deepEqual(await seen(), { mode: null, at: "lineage", inert: "none" }, `${how}: back on what opened the first`);
  }
});

test("a second file opened with the focus in a control of the first: the second has it, and closes onto what opened the first", async () => {
  for (const moves of [true, false]) {
    await on(PORTRAIT);
    if (!moves) assert.ok(await noMoveBefore());
    assert.ok(await focus(".lnc"));
    await file("a.txt");
    assert.ok(await focus(":scope>.dlp .dlv-shared .dlv-close"), "in the first file's own control");
    await file("b.txt");
    assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" }, `moveBefore: ${moves}`);
    await pressX();
    assert.deepEqual(await seen(), { mode: null, at: "lineage", inert: "none" }, `moveBefore: ${moves}`);
  }
});

test("over the lineage: it steps aside for the file, which keeps the rest inert, and comes back as it was", async () => {
  await on(PORTRAIT);
  await app.run(`(${TH}.querySelector('.lnc').click(), true)`);
  await app.until(`${TH}.querySelector(':scope>.lnp')?.dataset.mode === 'over'`, 5_000);
  await sleep(300);
  assert.deepEqual(await seen(), { mode: null, at: "panel", inert: "some" });
  await file("over.txt");
  assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" });
  await pressX();
  const back = await app.run(`(() => { const th = ${TH}, l = th.querySelector(':scope>.lnp'); return { mode: l?.dataset.mode ?? null, live: [...th.children].filter((e) => !e.hasAttribute('inert') && !e.matches('.lnp, .lnp-scrim')).map((e) => e.className) }; })()`);
  assert.deepEqual(back, { mode: "over", live: [] });
  await escape();
  await app.until(`!${TH}.querySelector(':scope>.lnp')`, 5_000);
  await sleep(200);
  assert.deepEqual(await seen(), { mode: null, at: "lineage", inert: "none" });
});

test("a desktop: beside the thread nothing is taken or inert; the focus goes back only if it went with the file", async () => {
  await on(DESKTOP);
  assert.ok(await focus(".lnc"));
  await file("beside.txt");
  assert.deepEqual(await seen(), { mode: "beside", at: "lineage", inert: "none" });
  assert.equal(await app.run(`${DLP}.hasAttribute('tabindex')`), false, "a press on its words takes no focus from the page's keys");
  await pressX();
  assert.deepEqual(await seen(), { mode: null, at: "lineage", inert: "none" }, "closed from inside it");
  await file("beside.txt");
  await focus("#msg");
  await app.run(`__pill.split.unbeside(${J(T)}).then(() => true)`);
  await gone();
  assert.deepEqual(await seen(), { mode: null, at: "words", inert: "none" }, "the reader is in the message box");
});

test("a window that narrows takes the focus into the file, and gives the thread back as it widens; Expanded in place covers it too", async () => {
  await on(DESKTOP);
  assert.ok(await focus(".lnc"));
  await file("turned.txt");
  await focus("#msg");
  await narrow(PORTRAIT);
  assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" });
  await narrow(DESKTOP);
  assert.deepEqual([(await seen()).mode, (await seen()).inert], ["beside", "none"]);
  await app.run(`(() => { const b = ${DLP}.querySelector('.dlv-expand'); b.focus(); b.click(); return true; })()`);
  await app.until(`${DLP}?.dataset.mode === 'expanded'`, 10_000);
  await sleep(500);
  assert.deepEqual(await seen(), { mode: "expanded", at: "in", inert: "all" });
  await escape();
  await app.until(`${DLP}?.dataset.mode === 'beside'`, 10_000);
  await sleep(300);
  assert.equal((await seen()).inert, "none");
  await pressX();
  assert.deepEqual(await seen(), { mode: null, at: "lineage", inert: "none" });
});

const FULL = `document.querySelector('.dlv-page section.dlv')`;
const kept = (name) => registerKept(app.hub, { project: null, thread: T, name, mime: "text/plain", bytes: Buffer.from("Words that come back.") });
const press = (el) => app.run(`(() => { const b = ${el}; b.focus(); const had = document.activeElement === b; b.click(); return had; })()`);
const full = async () => {
  await app.until(`!!${FULL}?.querySelector('.dlv-close') && !${TH}`, 20_000);
  await sleep(500);
};
const goFull = async (id) => {
  await app.run(`(__pill.go({ project: null, screen: { kind: "deliverable", id: ${J(id)} } }), true)`);
  await full();
};
const back = async (name) => {
  await app.until(`!!${TH} && !!${DLP}?.querySelector('.dlv-close') && ${DLP}.querySelector('.dlv-title')?.textContent.includes(${J(name)})`, 20_000);
  await sleep(500);
};

test("Expanded at its own address and back with the focus in the file: closed, the focus is on what opened the first", async () => {
  const id = kept("returned.txt");
  for (const moves of [true, false]) {
    await on(DESKTOP);
    if (!moves) assert.ok(await noMoveBefore());
    assert.ok(await focus(".lnc"));
    await file("first.txt");
    await goFull(id);
    assert.ok(await press(`${FULL}.querySelector('.dlv-beside')`), "Beside the thread, by its own button");
    await back("returned.txt");
    assert.ok(await press(`${DLP}.querySelector('.dlv-expand')`));
    await full();
    assert.ok(await app.run(`(() => { const x = ${FULL}.querySelector('.dlv-close'); x.focus(); const had = document.activeElement === x; history.back(); return had; })()`), "Back, the focus in the file");
    await back("returned.txt");
    assert.equal((await seen()).mode, "beside");
    await pressX();
    assert.deepEqual(await seen(), { mode: null, at: "lineage", inert: "none" }, `moveBefore: ${moves}`);
  }
});

test("the app loaded at a file's own address, then beside its thread: closed, the message box; a file opened from the sidebar since closes onto the sidebar", async () => {
  const id = kept("loaded.txt");
  const ROW = `document.querySelector('.app.r27 .col .row')`;
  for (const moves of [true, false]) {
    for (const second of [false, true]) {
      const why = `moveBefore: ${moves}, a second file: ${second}`;
      await on(DESKTOP);
      await goFull(id);
      await app.run(`(globalThis.__before = true, location.reload(), true)`).catch(() => {});
      await app.until(`!globalThis.__before && !!globalThis.__pill?.split`, 20_000);
      await full();
      if (!moves) assert.ok(await noMoveBefore());
      assert.ok(await press(`${FULL}.querySelector('.dlv-beside')`), why);
      await back("loaded.txt");
      assert.equal((await seen()).mode, "beside", why);
      if (second) {
        assert.ok(await app.run(`(${ROW}.focus(), document.activeElement === ${ROW})`), `${why}: the sidebar has it`);
        await file("since.txt");
      } else {
        // Drawn beside the file, the box may have taken the focus on its own and said so: a key makes it the member's, so
        // what it says below is said as the file goes.
        assert.ok(await focus("#msg"), `${why}: the message box has it`);
        await touch();
        assert.equal(await untouched(), false, `${why}: the member's`);
      }
      await pressX();
      if (second) assert.ok(await app.run(`document.activeElement === ${ROW}`), `${why}: ${J(await seen())}`);
      else {
        assert.deepEqual(await seen(), { mode: null, at: "words", inert: "none" }, why);
        assert.equal(await untouched(), true, `${why}: no one's typing yet`);
        await touch();
        assert.equal(await untouched(), false, `${why}: the member's from the first key`);
      }
    }
  }
});

test("a tablet upright: Expanded at its own address and Back with the focus in the file, over the thread: closed, on what opened the first", async () => {
  const id = kept("upright.txt");
  for (const moves of [true, false]) {
    await on({ ...PORTRAIT, touch: false });
    if (!moves) assert.ok(await noMoveBefore());
    assert.ok(await focus(".lnc"));
    await file("upright.txt");
    await goFull(id);
    assert.ok(await app.run(`(() => { const x = ${FULL}.querySelector('.dlv-close'); x.focus(); const had = document.activeElement === x; history.back(); return had; })()`));
    await back("upright.txt");
    assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" }, `moveBefore: ${moves}`);
    await pressX();
    assert.deepEqual(await seen(), { mode: null, at: "lineage", inert: "none" }, `moveBefore: ${moves}`);
  }
});

test("a window that narrows never takes the focus from outside the pane", async () => {
  await on(DESKTOP);
  await file("aside.txt");
  assert.equal((await seen()).mode, "beside");
  const ROW = `document.querySelector('.app.r27 .col .row')`;
  assert.ok(await app.run(`(${ROW}.focus(), document.activeElement === ${ROW})`), "the sidebar has it");
  await narrow({ width: 1100, height: 900 });
  assert.deepEqual([(await seen()).mode, (await seen()).inert], ["over", "all"]);
  assert.ok(await app.run(`document.activeElement === ${ROW}`), "and keeps it");
  await app.run(`__pill.split.unbeside(${J(T)}).then(() => true)`);
  await gone();
  assert.ok(await app.run(`document.activeElement === ${ROW}`), "closed too");
});

test("Ctrl+F: over the pane it finds in the file, as it opens and once its words are pressed; beside it, where the focus is", async () => {
  const finds = () => app.run(`({ file: !!${DLP}?.querySelector('.dlv-find'), thread: !!document.querySelector('.tf-bar') })`);
  const find = async (want, why) => {
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "f", code: "KeyF", windowsVirtualKeyCode: 70, modifiers: 2 });
    await app.until(`!!document.querySelector('.dlv-find, .tf-bar')`, 5_000).catch(() => {});
    await sleep(200);
    assert.deepEqual(await finds(), want, why);
    await escape();
    await app.until(`!document.querySelector('.dlv-find, .tf-bar')`, 5_000);
  };
  // The words as drawn, in the code view's own root (`diffs-container`).
  const WORDS = `(() => { const h = ${DLP}?.querySelector('.dla-code-host, .dla-plain'), root = h?.querySelector('diffs-container')?.shadowRoot ?? h; if (!root) return null; const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT); for (let n; (n = w.nextNode()); ) if (n.data.includes('Words') && !n.parentElement?.closest('style')) { const r = document.createRange(); r.selectNodeContents(n); const b = r.getBoundingClientRect(); if (b.width) return { x: b.left + 8, y: b.top + b.height / 2 }; } return null; })()`;
  const pressWords = async () => {
    await app.until(`!!${WORDS}`, 10_000);
    const at = await app.run(WORDS);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
    await sleep(100);
    assert.equal((await seen()).at, "in", "a press on its words keeps the focus in the file");
  };
  await on({ ...PORTRAIT, touch: false });
  await focus(".lnc");
  await file("search.txt");
  assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" });
  await find({ file: true, thread: false }, "just opened");
  assert.equal((await seen()).at, "in", "Find put away, the focus is in the file still");
  await pressWords();
  await find({ file: true, thread: false }, "its words pressed");
  await app.run(`(document.activeElement.blur(), true)`);
  assert.equal((await seen()).at, "none");
  await find({ file: true, thread: false }, "nothing focused: never the thread's bar behind it");
  await pressX();
  await on(DESKTOP);
  await file("search.txt");
  assert.equal((await seen()).mode, "beside");
  await focus("#msg");
  await find({ file: false, thread: true }, "beside it, from the thread");
  await app.run(`(${DLP}.querySelector('.dlv-close').focus(), true)`);
  await find({ file: true, thread: false }, "beside it, from the file");
  await app.run(`(document.activeElement.blur(), true)`);
  await find({ file: false, thread: true }, "beside it, nothing focused");
  await pressX();
});

test("a press that focuses no button, as Safari's: the file closes onto the button pressed", async () => {
  for (const device of [{ ...PORTRAIT, touch: false }, DESKTOP]) {
    await on(device);
    // A button in the thread that opens a file; the press itself moves the focus to the page, as Safari has it.
    const at = await app.run(`(() => { document.querySelector('.t-open')?.remove(); const b = document.createElement('button'); b.className = 't-open'; b.textContent = 'Open'; b.style.cssText = 'position:absolute;left:40%;top:40%;z-index:9;width:80px;height:44px'; b.addEventListener('mousedown', (e) => (e.preventDefault(), document.activeElement?.blur())); b.addEventListener('click', () => void __pill.split.beside(${J(T)}, 'tapped.txt', 'Words')); ${TH}.querySelector(':scope>.msgs').append(b); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
    await app.until(`!!${DLP}?.querySelector('.dlv-close')`, 15_000);
    await sleep(400);
    assert.equal((await seen()).mode, device === DESKTOP ? "beside" : "over");
    await pressX();
    assert.equal((await seen()).at, "t-open", `${device.width}`);
    await app.run(`(document.querySelector('.t-open').remove(), true)`);
  }
});

/** The app loaded on `device`, and its empty thread drawn with a file already over it. */
async function already(device, why) {
  await openOn(app, { name: "", ...device });
  await app.until(`!!globalThis.__pill?.split`, 20_000);
  assert.equal(await app.run(`__pill.split.beside(${J(T)}, 'already.txt', 'Words')`), true, why);
  await app.run(`(document.activeElement?.blur(), __pill.go({ project: null, screen: { kind: "thread", id: ${J(T)} } }), true)`);
  await app.until(`location.hash.includes(${J(T)}) && !!${TH}?.querySelector('#msg') && ${DLP}?.dataset.mode === "over" && !!${DLP}.querySelector('.dlv-close')`, 20_000);
}

test("an empty thread drawn with its file already over it, nothing known to have opened it: closed at once or later, the message box; on a finger's screen, nothing", async (t) => {
  for (const [device, at] of [[{ ...PORTRAIT, touch: false }, "words"], [PORTRAIT, "none"]]) {
    // Past the moment the words wait to take the focus on their own (Composer.tsx's AUTOFOCUS_FRAMES), and well within it.
    for (const wait of [0, 3_000]) {
      const why = `${device.width}, touch: ${device.touch}, closed after ${wait} ms`;
      await already(device, why);
      await sleep(wait);
      assert.deepEqual(await seen(), { mode: "over", at: "in", inert: "all" }, why);
      await pressX();
      assert.deepEqual(await seen(), { mode: null, at, inert: "none" }, why);
      assert.equal(await untouched(), at === "words", `${why}: no one's typing yet`);
      if (at === "words") await touch();
      assert.equal(await untouched(), false, `${why}: the member's from the first key`);
      t.diagnostic(why);
    }
  }
});

test("a tablet with a trackpad, a finger still its first pointer: the empty thread's message box never takes the focus on its own, but has it once a file nothing is known to have opened goes, quietly", async () => {
  const had = [app, T];
  // Its pointers are its own Chrome's (`TRACKPAD_FLAGS`), on a hub of its own. The file's signal, not the test's: `app` is what the next test uses.
  app = await openApp({ width: PORTRAIT.width, height: PORTRAIT.height, threads: 1, chrome: TRACKPAD_FLAGS, signal: stop.signal });
  try {
    T = (await ownThread(app, "Beside a file, with a trackpad")).id;
    const device = { ...PORTRAIT, touch: false };
    await on(device);
    assert.deepEqual(await app.run(`['(pointer: coarse)', '(any-hover: hover)'].map((q) => matchMedia(q).matches)`), [true, true]);
    await sleep(2_500);
    assert.notEqual((await seen()).at, "words", "never on its own");
    await already(device, "with a trackpad");
    await pressX();
    assert.deepEqual(await seen(), { mode: null, at: "words", inert: "none" });
    assert.deepEqual([await untouched(), await app.run(`document.activeElement.getAttribute('inputmode')`)], [true, "none"]);
    await touch();
    assert.equal(await untouched(), false, "the member's from the first key");
  } finally {
    await app.close();
    [app, T] = had;
  }
});

test("the thread opened again with its file still beside it: a desktop's message box and page keep the focus", async () => {
  await on(DESKTOP);
  await file("kept.txt");
  await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
  await app.until(`!${TH}`, 10_000);
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(T)} } })`);
  await app.until(`!!${TH} && !!${DLP}`, 10_000);
  await sleep(500);
  const s = await seen();
  assert.equal(s.mode, "beside");
  assert.notEqual(s.at, "in", "an unmeasured pane never counts as covered");
  assert.equal(s.inert, "none");
  await app.run(`__pill.split.unbeside(${J(T)}).then(() => true)`);
  await gone();
  assert.deepEqual(app.said.filter((x) => /REACTIVITY_HALTED|TypeError/.test(x.text)).map((x) => x.text.slice(0, 200)), []);
});
