// Pictures of the rebuilt setup guide's flat capsules in Windows' High Contrast (`forced-colors: active`), as they stand
// where nothing can be drawn in 3D: the first screen, the assistant's name and the harnesses, on a desktop, a tablet and a
// phone, dark and light. Each as it is (`-after`), with the rule that keeps their colours taken out of the page before
// the guide opens (`-before`), and with no forced colors (`-normal`). Then the 3D ones, with forced colors (`-hc`) and
// without, and how far apart the two are over the capsule. Not a test of the suite.
//
//   CHROME=… node test/onboarding-flat-capsule-shots.mjs <folder>

import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { pixels } from "./forced-colors-pixels.mjs";
import { UNRULED } from "./onboarding-flat-capsule.mjs";
import { MODES, VIEWS, at } from "./high-contrast-forced-colors-shots.mjs";
import { openGuide, still } from "./onboarding-forced-colors-shots.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "onboarding-flat-capsule-shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
// For every hub started here, side by side as they are.
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "none,capsules,onboarding_flow" });
const STEPS = ["welcome", "assistant", "harnesses"];
const shade = (mode) => (mode === "ink" ? "dark" : "light");
const faults = [];
let taken = 0;
const attempt = async (name, fn) => {
  try {
    await fn();
  } catch (e) {
    faults.push(`${name}: ${String(e?.message ?? e).slice(0, 400)}`);
  }
};
const shoot = async (app, name) => (await app.shot(join(out, `${name}.png`)), taken++);
/** One step from the guide's start; `bare`: with the capsules' rule out of the page. */
async function open(app, step, o, bare = false) {
  await at(app, { ...o, hash: "#/", ready: "!!__pill.the()" });
  await app.run(`(__pill.onboarding.close(), true)`);
  await app.until(`!document.querySelector('.onb')`, 10_000);
  if (bare) {
    const gone = await app.run(UNRULED);
    if (gone !== 1) throw new Error(`${gone} rules taken out, 1 expected`);
  }
  await app.run(`(__pill.onboarding.reset(), __pill.onboarding.open(${J(step)}), true)`);
  await app.until(`document.querySelector('.ofl .ofl-main')?.dataset.step === ${J(step)}`, 20_000);
}

async function flat(v) {
  const app = await openGuide(v, { flow: true });
  try {
    for (const mode of MODES)
      for (const step of STEPS)
        for (const kind of ["after", "before", "normal"]) {
          const name = `flat-${step}-${v.view}-${shade(mode)}`;
          await attempt(name, async () => {
            await open(app, step, { ...v, mode, forced: kind !== "normal" }, kind === "before");
            await app.until(`document.querySelectorAll('.ofl-flat').length === 10`, 20_000);
            await wait(1500);
            await app.run(`(document.activeElement?.blur?.(), true)`);
            await still(app);
            await shoot(app, `${name}-${kind}`);
          });
        }
  } finally {
    await app.close();
  }
}

// Software WebGL taken for a chip that keeps up, as onboarding-flow-browser.test.mjs has it.
const CHIP = `(() => {
  for (const C of [HTMLCanvasElement, OffscreenCanvas]) {
    const own = C.prototype.getContext;
    C.prototype.getContext = function (kind, asked) { return own.call(this, kind, kind === 'webgl2' ? { ...asked, failIfMajorPerformanceCaveat: false } : asked); };
  }
  const P = WebGL2RenderingContext.prototype, own = P.getSyncParameter;
  P.getSyncParameter = function (sync, what) { return what === this.SYNC_STATUS ? this.SIGNALED : own.call(this, sync, what); };
})()`;
async function drawn(v) {
  const app = await openApp({ bare: true, width: v.width, height: v.height, hover: !v.finger, webgl: true, scale: 1 });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: CHIP });
    for (const mode of MODES) {
      const seen = [];
      for (const forced of [true, false]) {
        const name = `drawn-assistant-${v.view}-${shade(mode)}`;
        await attempt(name, async () => {
          await open(app, "assistant", { ...v, mode, forced });
          await app.until(`document.querySelector('.ofl-cv').hasAttribute('data-on')`, 40_000);
          await wait(7000);
          await shoot(app, `${name}-${forced ? "hc" : "normal"}`);
          // Along the capsule's middle, where it is opaque whatever the page's ground: by the room's.
          const spot = (i) => `(() => { const r = document.querySelector('.ofl-room').getBoundingClientRect(); return [r.left + r.width * (0.3 + 0.05 * ${i}), r.top + r.height / 2]; })()`;
          seen.push((await pixels(app, { at: Object.fromEntries([0, 1, 2, 3, 4, 5, 6, 7, 8].map((i) => [i, spot(i)])) })).at);
        });
      }
      if (seen.length === 2) console.log(`DRAWN ${v.view} ${shade(mode)}: ${Math.max(...Object.keys(seen[0]).flatMap((k) => seen[0][k].map((c, i) => Math.abs(c - seen[1][k][i]))))} apart at most, ${J(seen[0])}`);
    }
  } finally {
    await app.close();
  }
}

await Promise.all(VIEWS.map((v) => attempt(`flat ${v.view}`, () => flat(v))));
await Promise.all(VIEWS.map((v) => attempt(`drawn ${v.view}`, () => drawn(v))));
for (const f of faults) console.log(`FAULT ${f}`);
console.log(`onboarding-flat-capsule-shots: ${taken} pictures, ${faults.length} faults`);
process.exit(faults.length ? 1 : 0);
