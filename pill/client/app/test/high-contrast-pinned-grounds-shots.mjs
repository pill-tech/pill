// Pictures of the pinned bars in Windows' High Contrast (`forced-colors: active`), in the running app: Add sheet and More
// over a workbook's sheet tabs (tablet 834x1194 and phone 390x844, a finger; the tablet right to left too), the setup
// guide's buttons over a step longer than its screen (desktop 1440x900, tablet, phone, half a desktop's screen), and what
// scrolls under the guide's top bar on a narrow window (`guide-top`: the last three). Dark and light, each as it is
// (`-after`) and with the rule that keeps the bar's ground taken out of the page (`-before`), and with no forced colors
// (`-normal`), the control; `-near` is the bar itself, larger. It also says which of the guide's steps are longer than
// their screen, at those sizes and on a laptop (1366x768). Not a test of the suite.
//
//   CHROME=… node test/high-contrast-pinned-grounds-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { MODES, VIEWS } from "./high-contrast-forced-colors-shots.mjs";
import { ACTS_RULE, BAR_RULE, HALF, STEPS, TABS_RULE, WIDE, openStep, openTabs, seedWorkbook, underActs, underBar, without } from "./high-contrast-pinned-grounds-probe.mjs";
import { openGuide } from "./onboarding-forced-colors-shots.mjs";

const out = resolve(process.argv[2] ?? "high-contrast-pinned-grounds-shots");
mkdirSync(out, { recursive: true });
const faults = [];
let taken = 0;
/** The whole window, and the bar: `clip` and `pad` round it, or the box of the window `near` names. */
async function shoot(app, name, clip, pad, near = { x: Math.max(0, clip.x - pad), y: Math.max(0, clip.y - 30), width: clip.width + 2 * pad, height: clip.height + 34, scale: 2 }) {
  await app.shot(join(out, `${name}.png`));
  writeFileSync(join(out, `${name}-near.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png", clip: near })).data, "base64"));
  taken += 2;
}
const attempt = async (name, fn) => {
  try {
    await fn();
  } catch (e) {
    faults.push(`${name}: ${String(e?.message ?? e).slice(0, 400)}`);
  }
};
const shade = (mode) => (mode === "ink" ? "dark" : "light");

async function sheets(v) {
  const app = await openApp({ width: v.width, height: v.height });
  try {
    const book = await seedWorkbook(app.hub);
    for (const mode of MODES)
      for (const [forced, rtl] of [[true, false], ...(v.view === "tablet" ? [[true, true]] : []), [false, false]]) {
        const name = `sheets-${v.view}${rtl ? "-rtl" : ""}-${shade(mode)}`;
        await attempt(name, async () => {
          const row = await openTabs(app, book, { ...v, mode, rtl, forced });
          const m = await row.under("Add sheet");
          await shoot(app, `${name}-${forced ? "after" : "normal"}`, m.clip, 110);
          if (!forced) return;
          const gone = await without(app, TABS_RULE);
          if (gone !== 1) throw new Error(`${gone} rules taken out, 1 expected`);
          await shoot(app, `${name}-before`, (await row.under("Add sheet")).clip, 110);
        });
      }
  } finally {
    await app.close();
  }
}

async function guide(v) {
  const app = await openGuide(v, { flow: true });
  try {
    if (v.view !== "laptop")
      for (const mode of MODES)
        for (const forced of [true, false]) {
          const name = `guide-${v.view}-${shade(mode)}`;
          await attempt(name, async () => {
            await openStep(app, STEPS.find((s) => s.name === "connect-key"), { ...v, mode, forced });
            const m = await underActs(app, 36);
            if (!m) throw new Error("no line of the step comes under the bar");
            await shoot(app, `${name}-${forced ? "after" : "normal"}`, m.clip, 16);
            if (!forced) return;
            const gone = await without(app, ACTS_RULE);
            if (gone !== 1) throw new Error(`${gone} rules taken out, 1 expected`);
            await shoot(app, `${name}-before`, m.clip, 16);
          });
          if (v.width >= WIDE) continue;
          const top = `guide-top-${v.view}-${shade(mode)}`;
          await attempt(top, async () => {
            await openStep(app, STEPS.find((s) => s.name === "connect-key"), { ...v, mode, forced });
            const m = await underBar(app);
            if (!m) throw new Error("nothing of the step comes under the top bar");
            const near = { x: 0, y: 0, width: v.width, height: m.clip.y + 72, scale: v.width > 600 ? 1 : 2 };
            await shoot(app, `${top}-${forced ? "after" : "normal"}`, m.clip, 0, near);
            if (!forced) return;
            const gone = await without(app, BAR_RULE);
            if (gone !== 1) throw new Error(`${gone} rules taken out, 1 expected`);
            await shoot(app, `${top}-before`, m.clip, 0, near);
          });
        }
    for (const step of STEPS)
      await attempt(`${step.name} ${v.view}`, async () => {
        const bar = await openStep(app, step, { ...v, mode: "ink", forced: true });
        console.log(`STEP ${v.view} ${v.width}x${v.height} ${step.name}: ${bar.scrolls ? `${bar.scrolls}px longer than its screen` : "fits"}, bar ${bar.position}`);
      });
  } finally {
    await app.close();
  }
}

// Each its own app and Chrome, side by side.
await Promise.all([...VIEWS.filter((v) => v.finger).map((v) => attempt(`sheets ${v.view}`, () => sheets(v))), ...[...VIEWS, HALF, { view: "laptop", width: 1366, height: 768, finger: false }].map((v) => attempt(`guide ${v.view}`, () => guide(v)))]);
for (const f of faults) console.log(`FAULT ${f}`);
console.log(`high-contrast-pinned-grounds-shots: ${taken} pictures, ${faults.length} faults`);
process.exit(faults.length ? 1 : 0);
