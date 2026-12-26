// Pictures of Routines, for looking at by eye as the UI Quality Gate asks, taken in the real app on the folder
// routines-ux-seed.mjs makes: the list, a routine that fails, a test run, the form, on the desktop (1440x900, a mouse),
// an iPad (834x1194, a finger) and a phone (390x844, a finger), in Dark and Light. Not a test: a step the build lacks is
// noted and skipped. The same steps run on an older build (`--dist`), so a picture before and one after differ in the
// app alone.
//
//   CHROME=… ROUTINES_SEED=<folder> node test/routines-ux-shots.mjs --out <folder> [--dist <built app>] [--only 1,4] [--extra]

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const val = (flag) => (process.argv.includes(flag) ? process.argv[process.argv.indexOf(flag) + 1] : null);
const out = resolve(val("--out") ?? "shots");
const dist = val("--dist") ? resolve(val("--dist")) : "";
const only = val("--only")?.split(",");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(out, { recursive: true });
// A hub that offers Routines' new parts, unless it is told something else (`PILL_DEMO_HUB_ENV`).
process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "routines_ux_v2" });
const notes = [];

const FRAMES = { desktop: [1440, 900, false], ipad: [834, 1194, true], phone: [390, 844, true] };
const { cobalt, routines } = JSON.parse(readFileSync(join(process.env.ROUTINES_SEED, "routines-ux.json"), "utf8"));

/** The first button (or a segmented control's choice, a menu's row) that says one of `words`, pressed. */
const press = (words, within = "body") =>
  `(() => { const w = ${J([words].flat())}; const all = [...document.querySelectorAll(${J(within)} + ' :is(button, [role=menuitem], [role=radio], a)')].filter((b) => b.getClientRects().length); for (const x of w) { const b = all.find((b) => b.textContent.trim() === x || b.getAttribute('aria-label') === x); if (b) { b.click(); return x; } } return null; })()`;
/** Words typed into the field a form names (`data-field`), in either build's drawing of it. */
const type = (field, text) =>
  `(() => { const el = document.querySelector('.rt-formpg [data-field="${field}"] :is(textarea, input)'); if (!el) return false; el.focus(); el.value = ${J(text)}; el.dispatchEvent(new InputEvent('input', { bubbles: true })); el.blur(); return true; })()`;

function kit(app) {
  const need = async (what, expr) => {
    const r = await app.run(expr);
    if (!r) throw new Error(`nothing to press: ${what}`);
    await wait(350);
    return r;
  };
  const go = async (project, id) => {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs"${id ? `, id: ${J(id)}` : ""} } })`);
    await app.until(id ? `!!document.querySelector('.main .rt-pg .rt-acts')` : `!!document.querySelector('.main .rt-listpg .rl .rn, .main .rt-listpg .rl .u-row')`, 20_000);
    await wait(700);
  };
  return { need, go, list: (p = cobalt) => go(p), page: (name, p = cobalt) => go(p, routines[name]) };
}

/** The new routine the form's pictures make: words and a schedule a person would set, in the names both builds share. */
async function fill(app, k) {
  await k.list();
  await k.need("New routine", press("New routine", ".main"));
  await app.until(`!!document.querySelector('.rt-formpg')`, 10_000);
  await app.run(type("name", "Checkout errors"));
  await k.need("Interval", press(["Interval", "Every so often"], ".rt-formpg"));
  await app.run(type("every", "15 minutes"));
  await app.run(type("says", "Look at the checkout service's errors since the last run. Say what is new, how many customers it touched, and what to do first."));
  await wait(200);
  await app.run(`(() => { document.activeElement?.blur(); const b = document.querySelector('.rt-formpg > .u-body'); b.scrollTop = 0; return true; })()`);
}

/** The eight pictures: a name, a frame, a mode, what is done first. */
const SCENES = [
  ["1 Routines list, desktop dark", "desktop", "ink", (app, k) => k.list()],
  ["2 Routines across projects, desktop light", "desktop", "paper", async (app, k) => {
    await k.list(null);
    await app.run(press("All projects", ".rt-listpg"));
  }],
  ["3 Failing routine as it opens, desktop dark", "desktop", "ink", (app, k) => k.page("Invoice run check")],
  ["4 New routine, desktop light", "desktop", "paper", fill],
  ["5 Test run, iPad dark", "ipad", "ink", async (app, k) => {
    await k.page("Release readiness");
    await k.need("More", press("More", ".rt-pg"));
    await k.need("Test run", press(["Test run", "Test without running"]));
    await wait(900);
  }],
  ["6 Routines list, iPad light", "ipad", "paper", (app, k) => k.list()],
  ["7 Routines list, phone dark", "phone", "ink", (app, k) => k.list()],
  ["8 Failing routine as it opens, phone light", "phone", "paper", (app, k) => k.page("Invoice run check")],
];
/** More to look at, never handed on. */
const EXTRA = [];
for (const [frame, mode] of [["desktop", "ink"], ["desktop", "paper"], ["ipad", "ink"], ["ipad", "paper"], ["phone", "ink"], ["phone", "paper"]]) {
  const x = (name, fn) => EXTRA.push([`x ${frame} ${mode} ${name}`, frame, mode, fn]);
  x("list", (app, k) => k.list());
  x("list home", (app, k) => k.list(null));
  x("list home all", async (app, k) => { await k.list(null); await app.run(press("All projects", ".rt-listpg")); });
  x("row menu", async (app, k) => { await k.list(); await k.need("a row's menu", press("Actions for Release readiness", ".rt-listpg")); });
  x("failing", async (app, k) => { await k.page("Invoice run check"); await app.run(`document.querySelector('.rt-led .rt-run')?.click()`); });
  x("healthy", (app, k) => k.page("Release readiness"));
  x("page menu", async (app, k) => { await k.page("Release readiness"); await k.need("More", press("More", ".rt-pg")); });
  x("stopped", (app, k) => k.page("Backup freshness"));
  x("on test", (app, k) => k.page("Dependency audit"));
  x("skips", async (app, k) => { await k.page("Queue depth alert"); await app.run(`document.querySelector('.rt-skips .rt-run')?.click()`); });
  x("watching", (app, k) => k.page("Gateway rollouts"));
  x("setup", async (app, k) => { await k.page("Invoice run check"); await app.run(press("Setup", ".rt-pg")); });
  x("test sheet", async (app, k) => { await k.page("Queue depth alert"); await k.need("More", press("More", ".rt-pg")); await k.need("Test run", press("Test run")); await wait(500); await app.run(`document.querySelector('.rt-test .u-switch')?.click()`); });
  x("test run", async (app, k) => { await k.page("Queue depth alert"); await k.need("More", press("More", ".rt-pg")); await k.need("Test run", press("Test run")); await wait(500); });
  x("form", fill);
  x("form limit", async (app, k) => { await fill(app, k); await app.run(`document.querySelector('.rt-formpg .rt-prev')?.scrollIntoView({ block: 'center' })`); });
  x("form times", async (app, k) => { await fill(app, k); await app.run(press("Set times", ".rt-formpg")); await wait(200); await app.run(press("Add time", ".rt-formpg")); await app.run(press("Weekdays", ".rt-formpg")); await app.run(`document.querySelector('.rt-formpg [data-sec=trigger]')?.scrollIntoView({ block: 'start' })`); });
  x("form end", async (app, k) => { await fill(app, k); await app.run(`(() => { const b = document.querySelector('.rt-formpg > .u-body'); b.scrollTop = b.scrollHeight; return true; })()`); });
  x("form refused", async (app, k) => { await k.list(); await app.run(press("New routine", ".main")); await wait(500); await app.run(type("times", "soon")); await app.run(press("Make routine", ".rt-formpg")); await wait(500); });
  x("form edit check", async (app, k) => { await k.page("Invoice run check"); await k.need("Edit check", press("Edit check", ".rt-trouble")); await wait(500); });
  x("form edit paused", async (app, k) => { await k.page("Old metrics export"); await k.need("Edit", press("Edit", ".rt-pg")); });
  x("form leave", async (app, k) => { await fill(app, k); await app.run(frame === "phone" ? `document.querySelector('.rt-formpg .u-bar-back')?.click()` : press("Cancel", ".rt-formpg")); await wait(500); });
  if (frame === "phone") x("run screen", async (app, k) => { await k.page("Invoice run check"); await app.run(`document.querySelector('.rt-led .u-row')?.click()`); await wait(500); });
}

const scenes = [...(process.argv.includes("--extra-only") ? [] : SCENES), ...(process.argv.includes("--extra") || process.argv.includes("--extra-only") ? EXTRA : [])].filter(([name]) => !only || only.some((o) => name.startsWith(`${o} `) || name.includes(o)));
for (const frame of Object.keys(FRAMES)) {
  // The test run last: on the build before it leaves its routine on test, which the other pictures would then show.
  const mine = scenes.filter((s) => s[1] === frame).sort((a, b) => Number(/^5 /.test(a[0])) - Number(/^5 /.test(b[0])));
  if (!mine.length) continue;
  const [width, height, finger] = FRAMES[frame];
  const app = await openApp({ width, height, hover: !finger, scale: 2, quiet: true, realistic: true, dist, demoScript: join(here, "routines-ux-seed.mjs") });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: frame === "phone" });
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "prefers-reduced-motion", value: "reduce" }] });
    } else await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    const k = kit(app);
    for (const [name, , mode, act] of mine) {
      // Each from a fresh page in its mode, so no scene inherits another's.
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : "?mode=ink"}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await wait(600);
      try {
        await act(app, k);
      } catch (e) {
        notes.push(`${name}: ${String(e.message).slice(0, 300)}`);
      }
      // A mouse resting in the corner hovers nothing.
      if (!finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: height - 2 });
      await wait(700);
      const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
      writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
      // What the eye may miss: words cut with no ellipsis, a box past the pane's edge.
      const off = await app.run(`(() => { const m = document.querySelector('.main.rt-host'); if (!m) return []; const w = m.getBoundingClientRect(); return [...m.querySelectorAll('*')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 1 && r.height > 1 && (r.right > w.right + 1 || r.left < w.left - 1) && !e.closest('.u-sr, .rt-tools'); }).slice(0, 5).map((e) => e.className?.baseVal ?? e.className ?? e.tagName); })()`);
      if (off?.length) notes.push(`${name}: past the pane: ${J(off)}`);
      console.log(`shot ${name}`);
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n`);
console.log(notes.length ? `notes:\n${notes.join("\n")}` : "no notes");
