// A toast raised as the last one goes, the pointer resting on the deck (itm_01MBAWR0ZRRDSF57V1377GASZ5). The model lets go
// of every hold as the last card goes, and a pointer that never left the stack is not said to come again, so the stack has
// to be found under it (kit/Toast.tsx `holdUnderPointer`). Pressed here with a real pointer that never moves:
//
// - a toast raised where the last one stood, at once (as soon as the page's own `__pill.toast` says it), microtasks, a
//   frame or 60ms later, keeps its time for as long as the pointer rests on it, and runs it out once the pointer is gone;
//   so does one an action's press raises, and a download's failure over its bar while a View is customized (both stand
//   under the bar there). Said at once it was let go of; given longer, the browser says the pointer came again by itself;
// - a download's failure anywhere else: its bar stands under the page's bar and the failure in the corner, out from under
//   the pointer, so it is not held;
// - the pointer gone before, or as, the next is said, or resting where the next does not reach: not held;
// - a finger's tap on an action holds nothing.
//
// Runs on a real hub and a headless Chrome (CHROME=…).

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** How long the next toast stays, unheld: words alone (kit/say.ts `TOAST_MS`). */
const NEXT_MS = 1_800;

const up = (id) => `!!document.querySelector('.u-toast-item[data-toast="${id}"]:not([data-leaving])')`;
const STILL = `(() => { const els = [...document.querySelectorAll('.u-toasts .u-toast-item:not([data-leaving])')]; return els.length > 0 && els.every((e) => !e.dataset.entering && !e.getAnimations({ subtree: true }).length); })()`;
const rect = (sel) => `(() => { const b = document.querySelector('${sel}').getBoundingClientRect(); return { left: b.left, top: b.top, right: b.right, bottom: b.bottom }; })()`;
const card = (id) => `.u-toast-item[data-toast="${id}"] .u-toast-card`;
const NEXT = `__pill.toast({ id: "th-next", text: "Report.html did not download.", tone: "fault" })`;

/** The toasts that go: a download's bar as files/download.ts raises it, words, taller words, and one with an action that says more. */
const FIRST = {
  bar: `{ text: "Downloading Report.html", icon: "i-dl", duration: 0, progress: { loaded: 5, total: 10 }, actions: [{ label: "Cancel", run: () => {} }] }`,
  words: `{ text: "Report.html archived.", duration: 60000 }`,
  tall: `{ text: "Report.html archived.", subtitle: "It is in the project's archive, where it can be found again and put back where it was for as long as the project is kept.", duration: 60000 }`,
  action: `{ text: "Report.html archived.", duration: 60000, action: { label: "Undo", run: () => { ${NEXT}; } } }`,
};
/** The first taken down by its × and the next said, with `between` the two. */
const SWAP = (between = "") => `(async () => {
  document.querySelector('.u-toast-item[data-toast="th-first"] .u-toast-x').click();
  ${between}
  ${NEXT};
  return true;
})()`;
const SEEN = `({ up: ${up("th-next")}, hover: !!document.querySelector(".u-toast-stack:hover"), heard: window.__th.splice(0) })`;

for (const motion of ["no-preference", "reduce"]) {
  test(`a toast raised as the last one goes is held under a pointer at rest on it, and no other (motion: ${motion})`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ width: 1440, height: 900, hover: true, scale: 1, signal: t.signal });
    const mouse = (type, { x, y }, more = {}) => app.send("Input.dispatchMouseEvent", { type, x, y, ...more });
    const AWAY = { x: 300, y: 700 };
    const wrong = [];
    try {
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 30_000);
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: motion }] });
      await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
      await sleep(600);

      /** The first toast up and at rest, and where it stands. */
      const first = async (kind) => {
        await mouse("mouseMoved", AWAY);
        // Both waited for: each loads the toasts first, and on a fresh page the clearing could end after the raising.
        await app.run(`__pill.toasts.dismissAll().then(() => true)`);
        await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 5_000);
        await app.run(`__pill.toast({ id: "th-first", ...${FIRST[kind]} }).then(() => true)`);
        await app.until(STILL, 10_000);
        await sleep(300);
        // What the stack hears of the pointer, from here on.
        await app.run(`(() => {
          window.__th = [];
          const st = document.querySelector(".u-toast-stack");
          if (!st.__th) for (const type of ["pointerenter", "pointerleave"]) st.addEventListener(type, (e) => window.__th.push(type + " " + e.pointerType));
          st.__th = true;
          return true;
        })()`);
        return app.run(rect(card("th-first")));
      };
      const restOn = async (p) => {
        await mouse("mouseMoved", { x: p.x - 4, y: p.y });
        await mouse("mouseMoved", p);
        await sleep(200);
        assert.equal(await app.run(`!!document.querySelector(".u-toast-stack:hover")`), true, `the pointer rests on the first (${J(p)})`);
      };
      const onWords = (b) => ({ x: Math.round((b.left + b.right) / 2), y: Math.round(b.top + 20) });
      /** Past the next one's time with the pointer where it is, then gone from it. */
      const heldThenGone = async (what) => {
        await sleep(600);
        const box = await app.run(`${up("th-next")} ? ${rect(card("th-next"))} : null`);
        await sleep(NEXT_MS + 600);
        const held = await app.run(SEEN);
        await mouse("mouseMoved", AWAY);
        await sleep(NEXT_MS + 700);
        const gone = await app.run(SEEN);
        console.log(`  ${what} (${motion}): ${J({ box, held, gone })}`);
        if (!held.up) wrong.push(`${what}: it ran out its time under the pointer`);
        if (gone.up) wrong.push(`${what}: still held, the pointer gone`);
      };
      /** Never held: gone once its time is. */
      const notHeld = async (what, box) => {
        await sleep(NEXT_MS + 900);
        const ran = await app.run(SEEN);
        console.log(`  ${what} (${motion}): ${J({ box, ran })}`);
        if (ran.up) wrong.push(`${what}: held with no pointer on it`);
      };

      for (const [when, between] of Object.entries({
        "at once": "",
        "microtasks later": "for (let i = 0; i < 20; i++) await null;",
        "a frame later": "await new Promise((r) => requestAnimationFrame(r));",
        "60ms later": "await new Promise((r) => setTimeout(r, 60));",
      })) {
        await restOn(onWords(await first("words")));
        await app.run(SWAP(between));
        await heldThenGone(`said ${when}`);
      }

      // An action pressed with the pointer, whose run says more where it stood.
      await first("action");
      const undo = await app.run(rect(`.u-toast-item[data-toast="th-first"] .u-toast-a`));
      const press = { x: Math.round((undo.left + undo.right) / 2), y: Math.round((undo.top + undo.bottom) / 2) };
      await restOn(press);
      for (const type of ["mousePressed", "mouseReleased"]) await mouse(type, press, { button: "left", clickCount: 1 });
      await heldThenGone("an action pressed");

      // A download fails while a View is customized: every toast stands under the bar there (views/ViewScreen.tsx).
      await app.run(`(document.documentElement.dataset.uToastUnderBar = "1", true)`);
      await restOn(onWords(await first("bar")));
      await app.run(SWAP());
      await heldThenGone("a download's failure, a View customized");
      await app.run(`(delete document.documentElement.dataset.uToastUnderBar, true)`);

      // Anywhere else the bar stands under the page's bar and its failure goes to the corner, clear of the pointer.
      const bar = await first("bar");
      await restOn(onWords(bar));
      await app.run(SWAP());
      await sleep(700);
      const fault = await app.run(rect(card("th-next")));
      assert.ok(fault.bottom < onWords(bar).y, `the failure stands over where its bar was: ${J({ bar, fault })}`);
      await notHeld("a download's failure, in the corner", { bar, fault });

      // The pointer gone by the time the next is said, and gone as it is said.
      const at = onWords(await first("words"));
      await restOn(at);
      await mouse("mouseMoved", AWAY);
      await sleep(200);
      await app.run(SWAP());
      await notHeld("the pointer gone before");
      await first("words");
      await restOn(at);
      await app.run(SWAP());
      await mouse("mouseMoved", AWAY);
      await notHeld("the pointer gone at once");

      // The pointer at a taller toast's foot, where the next one's card does not reach.
      const tall = await first("tall");
      await restOn({ x: at.x, y: Math.round(tall.bottom - 4) });
      await app.run(SWAP());
      await sleep(700);
      const short = await app.run(rect(card("th-next")));
      assert.ok(short.bottom < tall.bottom - 4, `the next is shorter: ${J({ tall, short })}`);
      await notHeld("the pointer below it", { tall, short });

      // A finger's tap on the action: `:hover` stays where it was, and nothing is held by it.
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await first("action");
      const tap = await app.run(rect(`.u-toast-item[data-toast="th-first"] .u-toast-a`));
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: Math.round((tap.left + tap.right) / 2), y: Math.round((tap.top + tap.bottom) / 2), id: 1 }] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await app.until(up("th-next"), 1_500);
      await notHeld("an action tapped");

      assert.deepEqual(wrong, []);
    } finally {
      await app.close();
    }
  });
}
