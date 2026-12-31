// Pictures of a project's redesigned Overview (`feat:project_overview_v2`) and of what changes round it, on the running app:
// one real hub, one project as busy as outcome-ledger-world.mjs makes it, at a desktop, an iPad and a phone, dark and light.
//
//   CHROME=… node test/project-overview-v2-shots.mjs --out <folder> [--frames desktop,tablet,landscape,wide,split,phone] [--only V1,V3] [--modes dark] [--before]
//
// `--before`: the same project on a hub that does not offer it (the scenes marked `both`, the pictures' other half). Each
// run has a hub of its own, so the widths may be shot beside one another. Not a test: a scene that cannot be reached is said
// (`skip …`), the rest are shot, and it exits 1. `checks-*.json` holds what was measured in each: words cut short, anything
// past the window's edge, a finger's small targets, columns that do not stand straight.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { media } from "./high-contrast-forced-colors-shots.mjs";
import { cmd, outcomesWorld } from "./outcome-ledger-world.mjs";

const arg = (name, fallback = "") => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(arg("out", "shots"));
const before = process.argv.includes("--before");
const modes = arg("modes", "dark,light").split(",");
const only = arg("only").split(",").filter(Boolean);
const FRAMES = {
  desktop: { width: 1440, height: 900, finger: false },
  tablet: { width: 834, height: 1194, finger: true },
  landscape: { width: 1194, height: 834, finger: true },
  wide: { width: 1920, height: 1080, finger: false },
  // A pane of a split, or a small pop-out: the page alone, as wide as one.
  split: { width: 480, height: 900, finger: false, popout: true },
  phone: { width: 390, height: 844, finger: true },
};
const widths = Object.keys(FRAMES).filter((f) => !arg("frames") || arg("frames").split(",").includes(f));
mkdirSync(out, { recursive: true });

process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: `${before ? "-project_overview_v2" : "project_overview_v2"},i18n_chinese` });
const app = await openApp({ width: 1440, height: 900, listen: true, hover: true, quiet: true });
const checks = [];
let skipped = 0;

const world = await outcomesWorld(app.hub, { now: app.port });
const { project, ids, parts } = world;
const quiet = await outcomesWorld(app.hub, { name: "Lighthouse", open: 3, loose: 0, small: true });
const empty = (await cmd(app.hub, "project.create", { name: "Lantern" }))?.result?.output?.row?.id;
const items = JSON.parse(JSON.stringify(await (await import("./outcome-ledger-world.mjs")).rows(app.hub, "item")));
const partTask = items.find((i) => i.outcome === parts[0].id && i.claim)?.id ?? items.find((i) => i.outcome === parts[0].id).id;

const hash = (rest = "", of = project) => `#/p/${encodeURIComponent(of)}${rest}`;
const LI = (n) => `.led li[data-ranked]:nth-child(${n})`;
const point = (sel, fx = 0.5) => app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width * ${fx}, y: r.top + r.height / 2 }; })()`);
const mouse = (type, p, extra = {}) => app.send("Input.dispatchMouseEvent", { type, ...p, ...extra });
const touch = (type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ ...p, id: 1 }] : [] });
const NOW_IN = `(document.querySelectorAll('.nb .gl-r').length > 0)`;
const list = () => app.until(`document.querySelectorAll('.led li[data-ranked]').length === ${ids.length} && !document.querySelector('.led .gl-d[data-known=no]') && ${NOW_IN}`, 30_000);
const old = () => app.until(`document.querySelectorAll('.pjo .gl-oc').length > 0 && document.querySelectorAll('.pjo .gl-r').length > ${ids.length}`, 30_000);
const page = () => (before ? old() : list());
const outcome = () => app.until(`!!document.querySelector('.main.s10e .oc-strip, .main.s10e .itm')`, 20_000);
const column = () => app.until(`[...document.querySelectorAll('.col .row .one')].some((e) => e.textContent.trim() === 'Routines')`, 20_000);
const home = () => app.until(`document.querySelectorAll('.gl .gl-r').length > 3`, 20_000);

const drags = { data: { items: [{ mimeType: "text/plain", data: "x" }], files: [], dragOperationsMask: 19 } };
/** #7 on its way to #2, held there: by the browser's own drag with a mouse, by its handle with a finger. */
async function held(f) {
  await list();
  // Both places in view: a phone shows five or so at once.
  if (f.width <= 600) await app.run(`(document.querySelector(${J(LI(4))}).scrollIntoView({ block: 'center' }), true)`), await wait(200);
  const to = await point(LI(2));
  if (f.finger) {
    const g = await point(`${LI(7)} .led-grip`);
    await touch("touchStart", g);
    for (let i = 1; i <= 12; i++) await touch("touchMove", { x: g.x, y: g.y + ((to.y - 6 - g.y) * i) / 12 }), await wait(16);
    return () => touch("touchCancel");
  }
  const from = await point(LI(7), 0.3);
  await app.send("Input.setInterceptDrags", { enabled: true });
  await mouse("mouseMoved", from);
  await mouse("mousePressed", from, { button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 6; i++) await mouse("mouseMoved", { x: from.x + 3 * i, y: from.y + i }, { button: "left", buttons: 1 }), await wait(16);
  await app.until(`document.documentElement.dataset.dragging === 'ref'`, 3_000);
  for (const type of ["dragEnter", "dragOver", "dragOver"]) await app.send("Input.dispatchDragEvent", { type, x: from.x, y: to.y - 6, ...drags });
  return async () => {
    await app.send("Input.dispatchDragEvent", { type: "dragCancel", x: from.x, y: to.y, ...drags }).catch(() => {});
    await mouse("mouseReleased", from, { button: "left", buttons: 0, clickCount: 1 });
    await app.send("Input.setInterceptDrags", { enabled: false });
    await app.run(`(document.querySelector('.led li.lift')?.dispatchEvent(new DragEvent('dragend', { bubbles: true })), true)`);
  };
}
/** #5 held over the composer: the rows are back in their places, and the composer says it takes it. */
async function overComposer() {
  await list();
  const from = await point(LI(5), 0.3), words = await point("form.comp", 0.4);
  await app.send("Input.setInterceptDrags", { enabled: true });
  await mouse("mouseMoved", from);
  await mouse("mousePressed", from, { button: "left", buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 6; i++) await mouse("mouseMoved", { x: from.x + 3 * i, y: from.y + i }, { button: "left", buttons: 1 }), await wait(16);
  await app.until(`document.documentElement.dataset.dragging === 'ref'`, 3_000);
  for (const type of ["dragEnter", "dragOver", "dragOver"]) await app.send("Input.dispatchDragEvent", { type, ...words, ...drags });
  return async () => {
    await app.send("Input.dispatchDragEvent", { type: "dragCancel", ...words, ...drags }).catch(() => {});
    await mouse("mouseReleased", from, { button: "left", buttons: 0, clickCount: 1 });
    await app.send("Input.setInterceptDrags", { enabled: false });
    await app.run(`(document.querySelector('.led li.lift')?.dispatchEvent(new DragEvent('dragend', { bubbles: true })), true)`);
  };
}
/** The keyboard on #3's name. */
async function keyboard() {
  await list();
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
  await app.run(`(document.querySelector(${J(LI(3))} + ' .led-go').focus({ focusVisible: true }), true)`);
}
/** The menu that is up: a popover's, or a phone's sheet. */
const MENU = `[...document.querySelectorAll('.u-menu')].find((m) => m.matches(':popover-open') || (m.classList.contains('u-menu-sheet') && m.getClientRects().length > 0))`;
const click = (sel) => app.run(`(document.querySelector(${J(sel)}).click(), true)`);
const ALL = ["desktop", "tablet", "phone"];
const BIG = ["desktop", "phone"];
const at = (rest) => (width) => (width === "phone" ? `${rest}/overview` : rest);
const seg = (k) => app.run(`([...document.querySelectorAll('.nb-seg button')].find((b) => b.getAttribute('aria-label').startsWith(${J(k)})).click(), true)`);
const state = (name) => cmd(app.hub, name, { project, reason: "" });
let waiting = world.asks;
const SCENES = [
  { id: "V1", name: "overview", both: true, frames: ["desktop", "tablet", "phone", "landscape", "wide", "split"], at: at(""), go: page },
  { id: "V2", name: "working", at: at(""), go: async () => (await list(), await seg("Working now"), app.until(`document.querySelectorAll('.nb .gl-n').length > 0`, 5_000)) },
  { id: "V2n", name: "notices", frames: BIG, at: at(""), go: async () => (await list(), seg("Notices")) },
  { id: "V3", name: "foot", at: at(""), go: async () => (await list(), await click(".led-fold"), await wait(200), app.run(`(document.querySelector('.led-fold').scrollIntoView({ block: 'center' }), true)`)), after: () => click(".led-fold") },
  { id: "V4", name: "mid-drag", at: at(""), go: held },
  { id: "V5", name: "move-menu", at: at(""), go: async () => (await list(), await app.run(`(document.querySelector(${J(LI(12))}).scrollIntoView({ block: 'center' }), document.querySelector(${J(`${LI(12)} .led-grip`)}).click(), true)`), app.until(`(${MENU})?.querySelectorAll('.u-menu-i').length === 4`, 5_000)) },
  // Opened from Home with the hub's counts held back: what each row says until they are in.
  { id: "V6", name: "counting", frames: BIG, home: true, at: at(""), go: async (f) => (await app.run(`(__pill.the().itemsPage = () => new Promise(() => {}), __pill.go({ project: ${J(project)}, screen: { kind: ${J(f.width <= 600 ? "overview" : "none")} } }), true)`), app.until(`document.querySelectorAll('.led li[data-ranked]').length === ${ids.length} && ${NOW_IN}`, 20_000)) },
  { id: "V7", name: "quiet", at: at(""), of: quiet.project, go: () => app.until(`document.querySelectorAll('.led li[data-ranked]').length === 3 && !document.querySelector('.led .gl-d[data-known=no]')`, 20_000) },
  { id: "V8", name: "none", at: at(""), of: empty, go: () => app.until(`!!document.querySelector('.po .u-empty')`, 20_000) },
  { id: "V9", name: "paused", frames: BIG, at: at(""), before: () => state("project.pause"), go: () => app.until(`!!document.querySelector('.po-off .u-btn')`, 20_000), after: () => state("project.resume") },
  { id: "V9s", name: "stopped", frames: ["desktop"], modes: ["dark"], at: at(""), before: () => state("project.stop"), go: () => app.until(`!!document.querySelector('.po-off .u-btn')`, 20_000), after: () => state("project.start") },
  // Every ask gone while its list is open. Raised again before the next picture of it.
  { id: "V10", name: "none-waiting", frames: BIG, at: at(""), before: async () => void (waiting ??= await world.raise()), go: async () => (await list(), await wait(900), await Promise.all(waiting.map((ask) => cmd(app.hub, "ask.withdraw", { ask }))), (waiting = null), app.until(`!!document.querySelector('.nb-none')`, 10_000)) },
  { id: "V11", name: "hovered", frames: ["desktop"], at: at(""), go: async () => (await list(), mouse("mouseMoved", await point(LI(5), 0.5))) },
  { id: "V11c", name: "over-composer", frames: ["desktop"], at: at(""), go: overComposer },
  // Scrolled, with Settled in view: what is under the bar fades out.
  { id: "V3s", name: "scrolled", frames: ["desktop"], at: at(""), go: async () => (await list(), app.run(`(() => { const b = document.querySelector('.po > .pj-gl'); b.scrollTop = b.scrollHeight; b.scrollTop -= 14; return true; })()`)) },
  { id: "K1", name: "keyboard", frames: ["desktop"], at: at(""), go: keyboard },
  { id: "K1c", name: "keyboard-high-contrast", frames: ["desktop"], modes: ["dark"], forced: true, at: at(""), go: keyboard },
  { id: "S1", name: "sidebar", both: true, at: () => "", go: column },
  { id: "S1h", name: "sidebar-name-hovered", frames: ["desktop"], at: () => "/wiki", go: async () => (await column(), mouse("mouseMoved", await point(".pjn > a", 0.5))) },
  { id: "S1r", name: "sidebar-name-at-rest", both: true, frames: ["desktop", "tablet"], at: () => "/wiki", go: column },
  { id: "D1", name: "outcome", both: true, at: () => `/o/${ids[1]}`, go: outcome },
  { id: "D2", name: "part-task", both: true, at: () => `/o/${parts[0].id}/i/${partTask}`, go: outcome },
  { id: "G1", name: "settings", both: true, frames: BIG, hash: "#/settings/general", go: async () => (await app.until(`!!document.querySelector('#us-ss')`, 20_000), app.run(`(document.querySelector('#us-ss').scrollIntoView({ block: 'center' }), true)`)) },
  { id: "Q1", name: "search", frames: BIG, at: at(""), go: async () => {
    await list();
    await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', code: 'KeyK', metaKey: true, bubbles: true })), true)`);
    await app.until(`!!document.querySelector('.srw input')`, 5_000);
    await app.run(`(document.querySelector('.srw input').focus(), true)`);
    await app.send("Input.insertText", { text: "outcomes" });
    await wait(600);
  } },
  { id: "H1", name: "home-overview", both: true, hash: (width) => (width === "phone" ? "#/overview" : "#/"), go: home },
  { id: "R1", name: "rtl", frames: BIG, at: at(""), go: async () => (await list(), app.run(`(document.documentElement.dir = 'rtl', true)`)) },
  { id: "Z1", name: "chinese", frames: BIG, at: at(""), locale: "zh-CN", go: list },
  { id: "C1", name: "high-contrast", frames: BIG, modes: ["dark"], forced: true, at: at(""), go: list },
];

/** Home first, as its two pictures are held to each other; those that take the project's asks and its work away last. */
const turn = (s) => ["H1"].includes(s.id) ? -1 : ["V10", "V9", "V9s"].indexOf(s.id) + 1;

/** What went wrong in the picture, if anything, and the columns of the page's rows: read from the page as it stands. */
const LOOK = `(() => {
  const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight && getComputedStyle(e).visibility !== 'hidden'; };
  const top = document.querySelector('.main') ?? document.body;
  const all = [...top.querySelectorAll('*')].filter(seen);
  const name = (e) => (e.getAttribute('aria-label') || e.textContent || e.tagName).trim().replace(/\\s+/g, ' ').slice(0, 60);
  const cut = all.filter((e) => !e.children.length && e.textContent.trim() && e.scrollWidth > e.clientWidth + 1 && ['hidden', 'clip'].includes(getComputedStyle(e).overflowX) && !e.closest('.sr, .u-sr')).map(name);
  const past = all.filter((e) => { const r = e.getBoundingClientRect(); return (r.right > innerWidth + 1 || r.left < -1) && !e.closest('.sr, .u-sr'); }).map(name);
  const small = matchMedia('(pointer: coarse)').matches ? all.filter((e) => e.matches('.led button, .led li, .nb button, .pjl a')).filter((e) => e.getBoundingClientRect().height < 43.5).map(name) : [];
  const col = (sel, edge) => [...new Set([...document.querySelectorAll('.led li[data-ranked] ' + sel)].map((e) => Math.round(e.getBoundingClientRect()[edge] * 2) / 2))];
  return { cut: [...new Set(cut)].slice(0, 6), past: [...new Set(past)].slice(0, 5), small: [...new Set(small)].slice(0, 5), columns: { grip: col('.led-grip', 'left'), rank: col('.led-n', 'left'), name: col('.led-t', 'left'), meter: col('.gl-d', 'left'), count: col('.gl-of', 'left') } };
})()`;

async function scene(s, width, mode) {
  const f = FRAMES[width];
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: f.finger, ...(f.finger ? { maxTouchPoints: 5 } : {}) });
  await app.send("Emulation.setScrollbarsHidden", { hidden: f.finger });
  await app.send("Emulation.setEmulatedMedia", { features: media({ finger: f.finger, mode: mode === "dark" ? "ink" : "paper", forced: !!s.forced }) });
  if (!f.finger) await mouse("mouseMoved", { x: 1430, y: 890 });
  await s.before?.();
  const to = typeof s.hash === "function" ? s.hash(width) : (s.hash ?? hash(s.at(width), s.of));
  await app.run(`(localStorage.setItem('pill.theme', ${J(mode)}), location.hash = ${J(s.home ? "#/" : to)}, window.__old = true)`);
  if (f.popout) await app.send("Page.navigate", { url: "about:blank" }), await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?popout=1${to}` });
  else if (await app.run(`location.search !== ''`)) await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${s.home ? "#/" : to}` });
  else await app.send("Page.reload", {});
  await app.until(`!window.__old && typeof __pill !== 'undefined' && __pill.the().status.caughtUp && !document.querySelector('.scr.app.isync')`, 30_000);
  const done = await s.go(f);
  await wait(700);
  const file = `${before ? "before" : "after"}-${s.id}-${s.name}-${width}-${mode}`;
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${file}.png`), Buffer.from(data, "base64"));
  const look = await app.run(LOOK).catch((e) => ({ error: String(e.message).slice(0, 200) }));
  checks.push({ file, ...look });
  console.log(`shot ${file} ${J(look)}`);
  if (typeof done === "function") await done();
  await s.after?.();
}

try {
  let said = "en";
  for (const width of widths)
    for (const s of SCENES.filter((x) => (!only.length || only.includes(x.id)) && (!before || x.both) && (x.frames ?? ALL).includes(width)).sort((a, b) => turn(a) - turn(b)))
      for (const mode of (s.modes ?? modes).filter((m) => modes.includes(m))) {
        const speak = s.locale ?? "en";
        if (speak !== said) await cmd(app.hub, "member.set_ui_prefs", { locale: speak }), (said = speak), await wait(500);
        try {
          await scene(s, width, mode);
        } catch (e) {
          skipped++;
          console.log(`skip ${s.id} ${width} ${mode}: ${String(e.message).slice(0, 400)}`);
        }
      }
} finally {
  writeFileSync(join(out, `checks-${before ? "before-" : ""}${widths.join("-")}.json`), J(checks, null, 1));
  await app.close();
}
process.exit(skipped ? 1 : 0);
