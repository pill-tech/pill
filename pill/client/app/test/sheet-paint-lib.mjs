// Whether an open sheet is really on the screen. A sheet whose way in has run can stand in the page whole (its box, its
// opacity 1, its animation finished) and still be missing from the picture, all of it or some tiles of it, so a computed
// style never tells: only the picture's own pixels do. Or it is stopped part way in, the page showing through it. Shared by sheet-paint-browser.test.mjs and, run by itself, a
// count over many openings with other styles put over the app's (`node test/sheet-paint-lib.mjs --help`).

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { availableParallelism } from "node:os";
import { openApp } from "./browser.mjs";
import { apart, pngPixels } from "./docs-paper-selection-probe.mjs";

const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The surfaces a sheet opens on. `rise`: the way in it has there (unified.css). */
export const SURFACES = {
  desktop: { width: 1440, height: 900, touch: false, rise: "u-in-c" },
  tablet: { width: 834, height: 1194, touch: true, rise: "u-in-c" },
  "tablet-wide": { width: 1194, height: 834, touch: true, rise: "u-in-c" },
  phone: { width: 390, height: 844, touch: true, rise: "u-up" },
};

/** The app on one surface; its size is said once and never changed (a new size draws the page again). */
export async function openOn(surface, { signal = null, ...opts } = {}) {
  const s = SURFACES[surface];
  const app = await openApp({ width: s.width, height: s.height, plugins: true, ...opts, signal });
  if (s.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  return app;
}

/** The page loaded afresh with a sheet about to open over it: GitHub's setup sheet over its settings page. */
export async function toSettings(app, { mode = "paper", css = "" } = {}) {
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(100);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 40_000);
  if (css) await app.run(`(document.head.append(Object.assign(document.createElement('style'), { textContent: ${J(css)} })), true)`);
  await app.run(`(__pill.go({ project: null, screen: { kind: 'settings-page', area: 'integrations', path: ['github'] } }), true)`);
  await app.until("!!document.querySelector('.us-page')?.textContent", 20_000);
}

/** The sheet opened, and its way in over (its running animations ended). */
export async function openSheet(app) {
  await app.run("(__pill.integrations.openSetup({ integration: 'github' }), true)");
  await app.until("!!document.querySelector('.u-sheet-in .u-sheet-f')", 15_000);
  await app.until("!document.querySelector('.u-sheet-in').getAnimations().some((a) => a.playState !== 'finished')", 15_000);
}
export async function closeSheet(app) {
  await app.run("(document.querySelector('.u-sheet-in .u-sheet-x').click(), true)");
  await app.until("!document.querySelector('.u-sheet-in')", 10_000);
}

/**
 * The sheet as the page has it: its box, its opacity, what still holds it, and `tones`: over a grid of 11 by 11 points of
 * its box, the tone the page gives each, which is the sheet's own with every ground laid over it there (a field, a button,
 * a card, a chosen segment). So a sheet with much on it is known as well as a bare one.
 */
export const LAID = `(() => {
  const el = document.querySelector('.u-sheet-in'), r = el.getBoundingClientRect(), s = getComputedStyle(el);
  const c = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
  const toneAt = (x, y) => {
    const over = [];
    const top = document.elementFromPoint(x, y);
    for (let e = el.contains(top) ? top : el; e !== el; e = e.parentElement) over.unshift(e);
    for (const e of [el, ...over]) { c.fillStyle = getComputedStyle(e).backgroundColor; c.fillRect(0, 0, 1, 1); }
    return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3);
  };
  const tones = [];
  for (let i = 1; i <= 11; i++) for (let k = 1; k <= 11; k++) { const x = r.x + (r.width * i) / 12, y = r.y + (r.height * k) / 12; tones.push({ x, y, tone: toneAt(x, y) }); }
  const held = (e) => e.getAnimations().map((a) => [a.animationName, a.playState]);
  return { x: r.x, y: r.y, w: r.width, h: r.height, wide: innerWidth, tones, opacity: s.opacity, held: held(el), scrim: held(document.querySelector('.u-scrim')) };
})()`;

export const picture = async (app) => Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64");

/** How far round a point (CSS pixels) its tone is looked for: past the stroke of a letter or an icon drawn on it. */
const ROUND = 4;
/** Of the 121 points over the sheet's box (`LAID`), how many (%) the picture draws in the tone the page gives them. */
export function painted(png, at) {
  const p = pngPixels(png);
  const by = p.w / at.wide;
  const drawn = ({ x, y, tone }) => {
    for (let dx = -ROUND; dx <= ROUND; dx++) for (let dy = -ROUND; dy <= ROUND; dy++) if (apart(p.rgb(Math.round((x + dx) * by), Math.round((y + dy) * by)), tone) <= 4) return true;
    return false;
  };
  return Math.round((at.tones.filter(drawn).length / at.tones.length) * 100);
}
/**
 * At least this much (%) in its tones: the sheet is in the picture. Drawn whole it is 100 on every surface, dark and light,
 * whatever is on it; with a third of it cut off 74 at most, and let through at opacity 0.85 90 at most.
 */
export const DRAWN = 95;
/** Ways an open sheet is not whole on the screen, put over the app's styles: each is to be under `DRAWN`. */
export const SPOILED = {
  "sheet and scrim gone": ".u-sheet-in, .u-sheet-in *, .u-scrim { visibility: hidden !important }",
  "sheet gone": ".u-sheet-in, .u-sheet-in * { visibility: hidden !important }",
  "its foot cut off": ".u-sheet-in { clip-path: inset(0 0 33% 0) !important }",
  "nothing on it": ".u-sheet-in > *, .u-sheet-in > * * { visibility: hidden !important }",
  "the page showing through": ".u-sheet-in { opacity: 0.85 !important }",
};
/** The points (%) of the sheet's box, and of the scrim beside it, that two pictures of one screen draw differently. */
export function changed(was, now, at) {
  const [a, b] = [pngPixels(was), pngPixels(now)];
  const by = a.w / at.wide;
  let n = 0;
  let all = 0;
  for (let i = 1; i <= 15; i++)
    for (let k = 1; k <= 15; k++) {
      const [x, y] = [Math.round((a.w * i) / 16), Math.round((a.h * k) / 16)];
      const inside = x >= at.x * by && x <= (at.x + at.w) * by && y >= at.y * by && y <= (at.y + at.h) * by;
      const scrim = y < at.y * by;
      if (!inside && !scrim) continue;
      all++;
      if (apart(a.rgb(x, y), b.rgb(x, y)) > 4) n++;
    }
  return Math.round((n / all) * 100);
}
/** The sheet and its scrim styled again with nothing changed to see: what was left off the screen is drawn. */
export const REDRAW = `(() => { for (const e of document.querySelectorAll('.u-sheet-in, .u-scrim')) e.style.outline = '1px solid transparent'; return true; })()`;
/**
 * The open sheet as pictured, and how much of it (`missing`, %) only a redraw brought onto the screen. Its tones
 * alone (`share`) are no proof: the cards of the page under it are the same tone, and pass for it where it is missing.
 */
export async function look(app) {
  const png = await picture(app);
  const at = await app.run(LAID);
  return { png, at, share: painted(png, at) };
}
/** More of the picture than this (%) changed by a redraw alone: the sheet was not on the screen as it stands. */
export const MISSING = 5;
export async function seen(app) {
  const first = await look(app);
  await app.run(REDRAW);
  await sleep(300);
  const drawn = await look(app);
  return { ...first, drawn: drawn.share, missing: changed(first.png, drawn.png, first.at) };
}

/** Every core kept busy until the returned function is called. */
export function busy(n = availableParallelism()) {
  const hogs = Array.from({ length: n }, () => spawn("sh", ["-c", "while :; do :; done"], { stdio: "ignore" }));
  return () => hogs.forEach((h) => h.kill("SIGKILL"));
}

/** The way in's fill put over the app's, to count each with. */
export const VARIANTS = {
  app: "",
  none: ".u-sheet.u-sheet-in, .u-scrim { animation: none !important }",
  both: ".u-sheet.u-sheet-in, .u-scrim { animation-fill-mode: both !important }",
  backwards: ".u-sheet.u-sheet-in, .u-scrim { animation-fill-mode: backwards !important }",
  "sheet-backwards": ".u-sheet.u-sheet-in { animation-fill-mode: backwards !important }",
  "scrim-backwards": ".u-scrim { animation-fill-mode: backwards !important }",
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const arg = (name, or) => (process.argv.includes(`--${name}`) ? process.argv[process.argv.indexOf(`--${name}`) + 1] : or);
  if (process.argv.includes("--help")) {
    console.log(`node test/sheet-paint-lib.mjs --surface ${Object.keys(SURFACES).join("|")} --variant ${Object.keys(VARIANTS).join("|")} --n 90 --out DIR --chrome "FLAGS"`);
    process.exit(0);
  }
  const surface = arg("surface", "tablet");
  const variant = arg("variant", "app");
  const out = arg("out", "");
  const tag = `${arg("tag", "")}${surface}/${variant}`;
  if (out) mkdirSync(out, { recursive: true });
  const app = await openOn(surface, { chrome: arg("chrome", "").split(" ").filter(Boolean) });
  let blank = 0;
  let part = 0;
  let done = 0;
  let worst = 0;
  for (let n = 0; n < Number(arg("n", "90")); n++) {
    try {
      await toSettings(app, { css: VARIANTS[variant] });
      await openSheet(app);
      await sleep(700);
      const first = await look(app);
      // Looked at again before anything is touched: whether what is missing comes by itself.
      await sleep(1000);
      const later = await look(app);
      const { missing, drawn } = await seen(app);
      done++;
      worst = Math.max(worst, missing);
      if (missing <= MISSING) continue;
      blank++;
      if (first.share >= 80) part++;
      if (out) writeFileSync(join(out, `${tag.replaceAll("/", "-")}-${n}.png`), later.png);
      console.log(`BLANK ${tag} ${J({ n, missing, share: later.share, drawn, held: first.at.held, scrim: first.at.scrim, opacity: first.at.opacity })}`);
    } catch (e) {
      console.log(`skipped ${tag} ${n}: ${String(e.message ?? e).slice(0, 200)}`);
    }
  }
  console.log(`TOTAL ${tag}: ${blank} of ${done} not on the screen as they stand (${part} of them stopped part way in, the rest missing); most changed by a redraw ${worst}%`);
  await app.close();
}
