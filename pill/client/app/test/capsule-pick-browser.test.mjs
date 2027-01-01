// The ring as the app has it on screen (`craft/RingStage.tsx`), in a real browser: the capsule in front, picked from the
// icons while the ring goes round by itself, is where it stops, and no other is said to be taken after it. New project
// was made with whichever came to the front next. On a page of its own (fixtures/ring-pick), with the app's own Solid,
// on a clock stepped by hand; the drawing (`craft/engine.ts`) is stood in for, so it needs no graphics chip and no hub.
// The ring's own turn is in capsule-pick.
//
//   CHROME=… node --test test/capsule-pick-browser.test.mjs

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import solid from "@solidjs/vite-plugin";
import { launchBrowser } from "./playwright-launch.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const J = JSON.stringify;
const AT = "http://ring.test/";
const ENGINE = `
  export const canDraw = () => true;
  export const ready = () => true;
  export const tooSlow = () => {};
  export const behind = () => false;
  export const share = () => 1;
  export const warm = () => {};
  export const reprint = () => {};
  export const drained = async () => 0;
  export const draw = () => true;
`;

let dist;
let browser;
before(async () => {
  dist = await mkdtemp(join(tmpdir(), "pill-ring-pick-"));
  await build({
    configFile: false,
    root: resolve(dirname(fileURLToPath(import.meta.url)), "fixtures/ring-pick"),
    logLevel: "warn",
    plugins: [{ name: "engine-stood-in-for", enforce: "pre", load: (id) => (id.split("?")[0].endsWith("/src/craft/engine.ts") ? ENGINE : null) }, solid()],
    define: { __PILL_APP_VERSION__: J("") },
    resolve: { alias: SYNC_ALIAS },
    build: { outDir: dist, emptyOutDir: true, target: "es2022" },
  });
  browser = await launchBrowser();
});
after(async () => {
  await browser?.close();
  if (dist) await rm(dist, { recursive: true, force: true });
});

/** The ring on a page just opened, going round. */
async function opened() {
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e));
  await page.route(`${AT}**`, (route) => {
    const { pathname } = new URL(route.request().url());
    return route.fulfill({ path: join(dist, pathname === "/" ? "index.html" : pathname) });
  });
  await page.goto(AT);
  await page.waitForFunction("globalThis.__ring?.up()");
  // What wakes a ring as its page opens is over: its fonts there, and it seen to be in sight.
  await page.evaluate("document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 0)))))");
  return { page, errors, ring: (what) => page.evaluate(`__ring.${what}`) };
}

test("the capsule in front, picked while the ring turns, is the one it stops on", { timeout: 120_000 }, async () => {
  const { page, errors, ring } = await opened();
  const came = await ring("play(6)");
  assert.ok(new Set(came).size > 1, `it goes round: ${J(came)}`);
  const front = await ring("front()");
  assert.equal(came.at(-1), front);
  await ring(`pick(${J(front)})`);
  // Longer than it goes round when left alone.
  assert.deepEqual(await ring("play(16)"), [], "no other is taken after it");
  assert.equal(await ring("front()"), front);
  assert.equal(await ring("moving()"), false, "it is still");
  // There already, and at rest: it is not woken to be drawn again.
  await ring(`pick(${J(front)})`);
  assert.equal(await ring("moving()"), false, "nor woken by the same pick again");
  assert.deepEqual(errors, []);
  await page.close();
});

test("any other, picked while the ring turns, is brought to the front", { timeout: 120_000 }, async () => {
  const { page, errors, ring } = await opened();
  await ring("play(6)");
  const other = (await ring("front()")) === "ink" ? "moss" : "ink";
  await ring(`pick(${J(other)})`);
  assert.deepEqual(await ring("play(16)"), [other]);
  assert.equal(await ring("front()"), other);
  assert.equal(await ring("moving()"), false);
  assert.deepEqual(errors, []);
  await page.close();
});
