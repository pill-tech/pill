// The sidebar head under a finger, and a narrow column's Settings search, in the running app over the demo hub, for the
// UI quality gate and the owner's sign-off (itm_01MAGGBYSWC69XRW15JED01DS9, waves/active #89335). Dark and Light:
//   - an iPad on its side (1366x1024, a finger) with the column at its narrowest, 180: a project's Board and Settings,
//     left to right and right to left;
//   - a desktop window under a finger, and with a mouse (1440x900); an iPad upright (834x1194), each at its default
//     column, and the mouse's Settings at 180;
//   - a phone (390x844): its root list and Settings;
//   - a large phone on its side (915x412): a Board wide enough for Stream/Inspect, in the phone's bar;
//   - an iPad on its side at 1194x834, where Inspect's inspector floats and the board's bar has its button;
//   - the iPad with a trackpad, Search under the pointer; and in Windows' High Contrast, close up.
// Each screen whole, and its top line close up (`zoom/`); a Board's whole top line too, the head and the board's bar on it
// (`line/`), with Stream and with Inspect chosen. What each head measured goes to notes.json.
// `--dist <folder>`: another build of the app (main's, for the "before" pictures); `--tag <word>` starts each name.
//
//   CHROME=… node test/sb-head-touch-shots.mjs <folder> [--dist <folder>] [--tag before]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const arg = (name) => { const i = process.argv.indexOf(`--${name}`); return i > 0 ? process.argv[i + 1] : ""; };
const root = resolve(process.argv[2] ?? "shots/sb-head-touch");
const tag = arg("tag") || "after";
const dist = arg("dist") ? resolve(arg("dist")) : "";
for (const d of ["zoom", "line"]) mkdirSync(join(root, d), { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const TRACKPAD = ["--blink-settings=primaryHoverType=1,availableHoverTypes=3,primaryPointerType=2,availablePointerTypes=6"];
const theme = (mode) => (mode === "ink" ? "dark" : "light");

const VIEWS = [
  { name: "ipad-landscape-1366x1024-coarse-col180", width: 1366, height: 1024, pointer: "coarse", col: 180, rtl: true, forced: true },
  { name: "desktop-1440x900-coarse", width: 1440, height: 900, pointer: "coarse" },
  { name: "desktop-1440x900-fine", width: 1440, height: 900, pointer: "fine" },
  { name: "desktop-1440x900-fine-col180", width: 1440, height: 900, pointer: "fine", col: 180 },
  { name: "tablet-834x1194-coarse", width: 834, height: 1194, pointer: "coarse" },
  { name: "phone-390x844-coarse", width: 390, height: 844, pointer: "coarse", phone: true },
  { name: "phone-side-915x412-coarse", width: 915, height: 412, pointer: "coarse", only: "board" },
  { name: "ipad-landscape-1194x834-coarse", width: 1194, height: 834, pointer: "coarse" },
  { name: "ipad-landscape-1366x1024-trackpad-col180", width: 1366, height: 1024, pointer: "trackpad", col: 180 },
];

/** The head's buttons as painted, and the Settings search's words against their room. */
const READ = `(() => {
  const r1 = (n) => Math.round(n * 10) / 10;
  const sh = document.querySelector('.app.r27 > .sh');
  const seen = (e) => !!e && e.getClientRects().length > 0;
  const head = seen(sh) ? [...sh.querySelectorAll(':scope > .ib')].filter(seen).map((e) => { const c = getComputedStyle(e), r = e.getBoundingClientRect(), b = parseFloat(c.borderTopWidth); return { name: e.getAttribute('aria-label'), box: [r1(r.width), r1(r.height)], left: r1(r.left), right: r1(r.right), painted: r1(r.height - 2 * b), top: r1(r.top + b), clip: c.backgroundClip, shadow: c.boxShadow }; }) : [];
  const f = [...document.querySelectorAll('.us-side .u-search-in, .us-root .u-search-in')].find(seen);
  let search = null;
  if (f) { const c = getComputedStyle(f), w = document.createElement('span'); w.textContent = f.placeholder; w.style.cssText = 'position:fixed;visibility:hidden;white-space:pre'; for (const k of ['fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'letterSpacing']) w.style[k] = c[k]; document.body.append(w); search = { words: f.placeholder, need: r1(w.getBoundingClientRect().width), room: r1(f.clientWidth), overflow: c.textOverflow }; w.remove(); }
  return { col: r1(document.querySelector('.app.r27 > .col')?.getBoundingClientRect().width ?? 0), head, search };
})()`;

const notes = [];
let load = 0;
for (const v of VIEWS) {
  const app = await openApp({ width: v.width, height: v.height, dist, hover: v.pointer === "fine", chrome: v.pointer === "trackpad" ? TRACKPAD : [] });
  try {
    const project = app.world.projects[0];
    const pointer = (coarse) => [...["hover", "any-hover"].map((name) => ({ name, value: coarse ? "none" : "hover" })), ...["pointer", "any-pointer"].map((name) => ({ name, value: coarse ? "coarse" : "fine" }))];
    const media = (mode, forced) => app.send("Emulation.setEmulatedMedia", { features: [...(v.pointer === "trackpad" ? [] : pointer(v.pointer === "coarse")), { name: "prefers-color-scheme", value: mode === "ink" ? "dark" : "light" }, { name: "forced-colors", value: forced ? "active" : "none" }] });
    if (v.pointer === "coarse") await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const grab = async (name, clip) => {
      const { data } = await app.send("Page.captureScreenshot", clip ? { format: "png", clip: { ...clip, scale: 2 } } : { format: "png" });
      writeFileSync(join(root, `${name}.png`), Buffer.from(data, "base64"));
    };
    const open = async (mode, dir, hash, ready, forced = false) => {
      await media(mode, forced);
      await app.run(`(${v.col ? `localStorage.setItem('pill.sidebar.width.v1', '${v.col}')` : `localStorage.removeItem('pill.sidebar.width.v1')`}, true)`);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&load=${++load}${hash}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.app.r27')`, 30_000);
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      if (hash === "#/") await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: ${v.phone ? `"none"` : `"board"`} } })`);
      await app.until(ready, 30_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      await wait(600);
    };
    const SCREENS = [
      { screen: v.phone ? "root" : "board", hash: "#/", ready: v.phone ? `!!document.querySelector('.app.r27.phn > .col')` : `!!document.querySelector('.app.r27 > .main .ab-bar button')` },
      { screen: "settings", hash: v.phone ? "#/settings" : "#/settings/general", ready: `[...document.querySelectorAll('.us-side .u-search-in, .us-root .u-search-in')].some((e) => e.getClientRects().length > 0)` },
    ];
    /** The head and what stands under it, on the side the sidebar is on. */
    const corner = async (dir, screen) => {
      const w = Math.min(v.width, v.phone ? v.width : 52 + ((await app.run(READ)).col || 180) + 60);
      return { x: dir === "rtl" ? v.width - w : 0, y: 0, width: w, height: screen === "settings" ? 170 : 72 };
    };
    for (const mode of ["ink", "paper"]) {
      for (const dir of v.rtl ? ["ltr", "rtl"] : ["ltr"]) {
        for (const s of SCREENS.filter((one) => !v.only || one.screen === v.only)) {
          await open(mode, dir, s.hash, s.ready);
          const name = `${tag}-${v.name}-${s.screen}${dir === "rtl" ? "-rtl" : ""}-${theme(mode)}`;
          if (v.pointer === "trackpad") {
            if (s.screen !== "board") continue;
            const [x, y] = await app.run(`(() => { const r = document.querySelector('.app.r27 > .sh > .ib').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
            await wait(400);
          } else await grab(name);
          await grab(`zoom/${name}`, await corner(dir, s.screen));
          if (s.screen === "board") {
            const line = { x: 0, y: 0, width: v.width, height: 72 };
            await grab(`line/${name}`, line);
            const other = `[...document.querySelectorAll('.s10m .ab-seg [data-slot=segmented-control-item]')].find((e) => e.getAttribute('aria-checked') !== 'true')`;
            if (v.pointer === "coarse" && (await app.run(`!!${other}`))) {
              await app.run(`(${other}.click(), true)`);
              await wait(900);
              await grab(`line/${name}-inspect`, line);
              await app.run(`(${other}.click(), true)`);
              await wait(400);
            }
          }
          notes.push({ name, ...(await app.run(READ)) });
        }
      }
      if (v.forced) {
        await open(mode, "ltr", SCREENS[1].hash, SCREENS[1].ready, true);
        const name = `${tag}-${v.name}-high-contrast-${theme(mode)}`;
        await grab(`zoom/${name}`, await corner("ltr", "settings"));
        notes.push({ name, ...(await app.run(READ)) });
        await open(mode, "ltr", SCREENS[0].hash, SCREENS[0].ready, true);
        await grab(`line/${name}`, { x: 0, y: 0, width: v.width, height: 72 });
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(root, `notes-${tag}.json`), JSON.stringify(notes, null, 1));
for (const n of notes) console.log(`${n.name} col ${n.col} ${n.head.map((h) => `${h.name}: ${h.box.join("x")} paints ${h.painted} from ${h.top} [${h.left}-${h.right}] ${h.clip} ${h.shadow}`).join(" | ")}${n.search ? ` || ${n.search.words}: ${n.search.need} in ${n.search.room}, ${n.search.overflow}` : ""}`);
