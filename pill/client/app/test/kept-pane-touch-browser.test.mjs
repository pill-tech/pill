// A thread kept out of sight (thread/parked.ts) stands under the screen on show, never over it, in a real browser: over it,
// Chromium asked the kept thread's box whether a finger's moves may be refused, and a gesture that listens on its own
// element of the screen on show (a file pulled away, a View's card held, an Inbox tick) heard only moves past refusing.
// Nothing on the page itself may cover for that: with no gesture's listener there, a finger's moves wait for no one.
//
//   CHROME=… node --test test/kept-pane-touch-browser.test.mjs      (needs target/release/pill-hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const skip = !(existsSync(HUB) && process.env.CHROME) && "no release pill-hub or CHROME";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const threads = (hub) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "thread" }), "--data", hub]).toString()).result.map((r) => r.row);

const MAIN = `document.querySelector('.app.r27>.main')`;
const KEPT = `document.querySelectorAll('.app.r27>.th[data-parked]').length`;

for (const [name, width, height] of [["a phone", 390, 844], ["an iPad upright", 834, 1194], ["an iPad on its side", 1194, 834]])
  test(`${name}: a screen come to from a thread has its own gestures' moves to refuse`, { skip, timeout: 180_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
      await app.until(`typeof __pill !== 'undefined' && matchMedia('(pointer: coarse)').matches && !!document.querySelector('.col, .main')`, 30_000);
      const thread = threads(app.hub).find((x) => x.project === app.world.projects[0]);
      assert.ok(thread, "the demo project has a thread");
      await app.run(`(__pill.go(${J({ project: thread.project, screen: { kind: "thread", id: thread.id } })}), true)`);
      await app.until(`!!document.querySelector('.app.r27>.th.pane:not([data-parked]) .msgs')`, 20_000);
      assert.equal(await app.run(KEPT), 0, "no thread is kept yet");
      await sleep(500);
      await app.run(`(__pill.go(${J({ project: thread.project, screen: { kind: "board" } })}), true)`);
      await app.until(`!!${MAIN} && ${KEPT} === 1`, 20_000);
      await sleep(1000);

      // What each move of one finger, from the middle of the screen up, may do: 1 it may be refused, 0 it may not.
      await app.run(`(addEventListener('touchmove', (e) => (globalThis.__moves += e.cancelable ? 1 : 0), { capture: true, passive: true }), true)`);
      const finger = async () => {
        await app.run(`(globalThis.__moves = '', true)`);
        const x = Math.round(width * 0.6), y = Math.round(height * 0.6);
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
        for (let i = 1; i <= 6; i++) {
          await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y - i * 8, id: 1 }] });
          await sleep(16);
        }
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        await sleep(300);
        return app.run(`globalThis.__moves`);
      };
      assert.match(await finger(), /^0+$/, "with no gesture there, no move waits to be refused");
      await app.run(`(${MAIN}.addEventListener('touchmove', () => {}, { passive: false }), true)`);
      await sleep(300);
      assert.match(await finger(), /^1/, "the screen's own listener may refuse the first move, the kept thread or not");
      assert.equal(await app.run(KEPT), 1, "the thread was kept all along");
    } finally {
      await app.close();
    }
  });
