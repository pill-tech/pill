// Pictures of a project's redesigned Roles (`feat:roles_ux_v2`) on the running app: one real hub told to offer them, one
// seeded project (roles-ux-world.mjs), and every screen of the redesign at a desktop, an iPad and a phone, dark and light.
//
//   CHROME=… node test/roles-ux-shots.mjs --out <folder> [--dist <dist>] [--only overview,role] [--frames desktop,ipad,landscape,phone]
//
// And whether Roles as it was is still as it was: with `--parity --base <dist>`, the same hub told not to offer them, and
// two builds of the app shown on it in turn, the one before the redesign (`--base`) and this one. The demo reads the app
// from disk at every load, so the folder it serves is a link turned from one build to the other. Compared at every frame:
// the page's markup, every element's box and computed style, and the picture itself. A build's own difference is there every
// time, so a pair that differs is said, with where, and taken again: it fails if no one of three pairs is the same.
//
// Not a test: a scene that cannot be reached is said (`skip …`), the rest are shot, and it exits 1. `checks.json` beside
// the pictures holds what was measured in each: words cut short, anything past the window's edge, a finger's small targets, a row's parts over one another.

import { mkdirSync, mkdtempSync, renameSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { keyTo } from "./high-contrast-keyboard-shots.mjs";
import { closePicker, openPicker, pickRow } from "./model-picker-ui.mjs";
import { cmd, rolesWorld, rows } from "./roles-ux-world.mjs";

const arg = (name, fallback = "") => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const out = resolve(arg("out", "shots"));
const HERE = dirname(fileURLToPath(import.meta.url));
const parity = process.argv.includes("--parity");
const builds = { before: arg("base") && resolve(arg("base")), after: resolve(arg("dist") || join(HERE, "../dist")) };
if (parity && !builds.before) throw new Error("--parity needs --base <dist>");
const only = arg("only").split(",").filter(Boolean);
/** The widths to draw at, the desktop first: a run of each alone may go beside the others. */
const widths = ["desktop", "ipad", "landscape", "phone"].filter((f) => !arg("frames") || arg("frames").split(",").includes(f));
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const FRAMES = {
  desktop: { width: 1440, height: 900, finger: false },
  ipad: { width: 834, height: 1194, finger: true },
  // The list alone, where its rows are two bands.
  landscape: { width: 1194, height: 834, finger: true },
  phone: { width: 390, height: 844, finger: true },
};
const COARSE = [
  { name: "hover", value: "none" },
  { name: "pointer", value: "coarse" },
  { name: "any-hover", value: "none" },
  { name: "any-pointer", value: "coarse" },
];

const link = join(mkdtempSync(join(tmpdir(), "roles-ux-")), "dist");
/** The build the demo serves from the next load on: the link replaced in one step, never missing between. */
function serve(which) {
  symlinkSync(builds[which], `${link}.next`);
  renameSync(`${link}.next`, link);
}

serve(parity ? "before" : "after");
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: parity ? "-roles_ux_v2" : "roles_ux_v2,token_efficiency_settings_ui" });
const app = await openApp({ width: 1440, height: 900, realistic: true, dist: link, listen: true, hover: true });
const checks = [];
let project = null;
let roles = {};

/** `contrast`: High Contrast, in the system's dark or light palette (`ink`, `paper`), or the one Pill's `mode` is (true). */
async function frame(name, mode, contrast = false) {
  const f = FRAMES[name];
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: f.finger, ...(f.finger ? { maxTouchPoints: 5 } : {}) });
  await app.send("Emulation.setScrollbarsHidden", { hidden: f.finger });
  await app.send("Emulation.setEmulatedMedia", { features: [...(f.finger ? COARSE : []), ...(contrast ? [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: (contrast === true ? mode : contrast) === "ink" ? "dark" : "light" }] : [])] });
  await app.run(`localStorage.setItem('pill.theme', ${J(mode === "ink" ? "dark" : "light")}); true`);
}
async function open(hash, mode) {
  await app.run(`location.hash = ${J(hash)}; true`);
  await app.run(`setTimeout(() => location.reload(), 0); true`);
  await wait(400);
  await app.until(`document.readyState === 'complete' && !!window.__pill`, 30_000);
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(mode)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(mode)})); return true; })()`);
  await app.until(`!!document.querySelector('.main.rlp')`, 20_000);
}
const press = (label) => app.run(`(() => { const b = [...document.querySelectorAll('button, [role=menuitem], a')].filter((x) => x.getClientRects().length).find((x) => (x.getAttribute('aria-label') ?? x.textContent).trim() === ${J(label)}); b?.click(); return !!b; })()`);
const pressed = async (label) => {
  for (let i = 0; i < 40; i++) {
    if (await press(label)) return;
    await wait(100);
  }
  throw new Error(`no control named ${label}`);
};
const list = () => app.until(`document.querySelectorAll('.rlp .rxc').length >= 8 && [...document.querySelectorAll('.rlp .rxc select')].length >= 8`, 20_000);
const rolePage = (name) => app.until(`document.querySelector('.rlp .rp-name')?.textContent.trim() === ${J(name)} && document.querySelectorAll('.rlp .rp select').length >= 2`, 20_000);
const sheet = () => app.until(`!!document.querySelector('.u-sheet.rl-sh form')`);
const row = (name) => `[...document.querySelectorAll('.rlp .rxc')].find((li) => li.querySelector('.rxh > b')?.textContent === ${J(name)})`;
const copyOf = async (name) => (await list(), await pressed(`More for ${name}`), await pressed("Duplicate"), sheet());
const stillUsed = async () => (await list(), await pressed("More for Design master"), await pressed("Remove"), app.until(`document.querySelectorAll('.u-confirm .rp-held li').length === 3`, 10_000));
/** Another model picked in `chip`'s picker and refused by the hub itself: asked against a revision of the role long past. */
async function refuseModel(chip, why) {
  await app.run(`(() => { const p = __pill.the(), send = p.send.bind(p); p.send = (name, args, opts) => send(name, args, name === 'role.update' ? { ...opts, expect: [{ row: { kind: 'role', id: args.role }, rev: 1 }] } : opts); return true; })()`);
  await openPicker(app, chip);
  await pickRow(app, "Gemini 4 Neon");
  await app.until(`!!${why}?.textContent.trim()`, 10_000);
  await closePicker(app);
}
const at = (tail = "") => `#/p/${encodeURIComponent(project)}/roles${tail}`;

/** What went wrong in the picture, if anything: read from the page as it stands. */
const LOOK = `(() => {
  const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight && getComputedStyle(e).visibility !== 'hidden'; };
  const top = document.querySelector('.u-sheet') ?? document.querySelector('.main.rlp');
  const all = [...top.querySelectorAll('*')].filter(seen);
  const name = (e) => (e.getAttribute('aria-label') || e.textContent || e.tagName).trim().replace(/\\s+/g, ' ').slice(0, 60);
  const cut = all.filter((e) => !e.children.length && e.textContent.trim() && e.scrollWidth > e.clientWidth + 1 && ['hidden', 'clip'].includes(getComputedStyle(e).overflowX) && !e.closest('.sr, .u-sr')).map(name);
  const out = all.filter((e) => { const r = e.getBoundingClientRect(); return (r.right > innerWidth + 1 || r.left < -1) && !e.closest('.sr, .u-sr'); }).map(name);
  const small = matchMedia('(pointer: coarse)').matches ? all.filter((e) => e.matches('button, select, a[href], [role=switch]') && !e.closest('label.u-toggle')).filter((e) => e.getBoundingClientRect().height < 43.5).map((e) => name(e) + ' ' + Math.round(e.getBoundingClientRect().height)) : [];
  // A row's parts, each clear of the others: who it is, what it runs on, where, how many, More. A control's words one letter a line are too narrow.
  const over = [], hit = (a, b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
  for (const c of top.querySelectorAll('.rxc')) {
    const parts = [...c.querySelectorAll('.rxh > b, .rx-desc, .rxm .u-mp-chip, .rx-fb, .rx-why, .rx-at select, .rx-ld > span, .rx-ao.nst')].filter((e) => e.getClientRects().length).map((e) => [e, e.getBoundingClientRect()]);
    parts.forEach(([e, r], i) => parts.slice(i + 1).forEach(([f, s]) => hit(r, s) && over.push(name(e) + ' / ' + name(f))));
    for (const [e, r] of parts) if (e.matches('.rx-why, .u-mp-chip') && r.width < 60) over.push(name(e) + ' ' + Math.round(r.width) + ' wide');
  }
  return { cut: [...new Set(cut)], out: [...new Set(out)].slice(0, 5), small: [...new Set(small)], over: [...new Set(over)].slice(0, 8), sideways: top.scrollWidth > top.clientWidth + 1 };
})()`;

let skipped = 0;
async function shoot(file, focused = false) {
  if (!focused) await app.run(`document.activeElement?.blur?.(); true`).catch(() => {});
  await wait(900);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, file), Buffer.from(data, "base64"));
  const look = await app.run(LOOK).catch((e) => ({ error: String(e.message).slice(0, 200) }));
  checks.push({ file, ...look });
  console.log(`shot ${file} ${J(look)}`);
  return data;
}

const foot = () => app.run(`(() => { const m = document.querySelector('.main.rlp'); m.scrollTop = m.scrollHeight; return true; })()`);
const theme = { ink: "dark", paper: "light" };

/** Advanced, on a role's page or in the sheet, opened or not, in the middle of the one pane that scrolls there: never
 *  `scrollIntoView`, which scrolls the sheet's own clipped box too, its title off the top. */
const advanced = async (open) => {
  await app.until(`!!document.querySelector('.adv-t')`);
  if (open) await app.run(`document.querySelector('.adv-t').click(); true`);
  await wait(900);
  await app.run(`(() => { const e = document.querySelector('.adv'), pane = e.closest('.u-sheet-b') ?? document.querySelector('.main.rlp'), r = e.getBoundingClientRect(), p = pane.getBoundingClientRect(); pane.scrollTop += (r.top + r.bottom - p.top - p.bottom) / 2; return true; })()`);
};
/** The keyboard on a role's limit, its number selected as Tab selects it. */
const onLimit = (sel) => keyTo(app, sel).then(() => app.run(`(document.activeElement.scrollIntoView({ block: 'center' }), document.activeElement.select(), true)`));
const rtl = () => app.run(`document.documentElement.dir = 'rtl'; true`);
/** Every screen of the redesign, and how it is reached. `role`: opened at that role's own address. */
const SCENES = [
  { name: "overview", frames: ["desktop", "ipad", "landscape", "phone"], go: () => list() },
  // A role that is full, with turns waiting: the longest line a phone's row says.
  { name: "waiting", frames: ["phone"], go: async () => (await list(), app.run(`(() => { ${row("Reviewer")}.scrollIntoView({ block: 'center' }); return true; })()`)) },
  // The end of the ledger, where the roles whose auto start is off are.
  { name: "auto-start-off", go: async () => (await list(), foot()) },
  { name: "role", role: "Reviewer", go: () => rolePage("Reviewer") },
  { name: "role-end", role: "Reviewer", frames: ["phone"], go: async () => (await rolePage("Reviewer"), foot()) },
  { name: "add", go: async () => (await list(), await pressed("Add manually"), sheet()) },
  // With an approval level of its own, which the copy leaves behind and the sheet says so. As it opens, never scrolled.
  { name: "duplicate", go: () => copyOf("Computer use") },
  // One with settings the sheet has no control for: each said after the rows it belongs with. And its end, where it scrolls.
  { name: "duplicate-facts", go: () => copyOf("Reviewer") },
  { name: "duplicate-end", frames: ["phone"], go: async () => (await copyOf("Reviewer"), app.run(`(() => { const b = document.querySelector('.u-sheet.rl-sh .u-sheet-b'); b.scrollTop = b.scrollHeight; return true; })()`)) },
  // A model the hub refuses: why, on the list's row and on the role's page, the chip back at the role's own.
  { name: "refused-overview", go: async () => (await list(), refuseModel(`${row("Workhorse")}.querySelector('.rxm .u-mp-chip')`, `${row("Workhorse")}?.querySelector('.rx-why')`)) },
  { name: "refused-role", role: "Reviewer", go: async () => (await rolePage("Reviewer"), refuseModel(`document.querySelector('.rlp .rp .rxm .u-mp-chip')`, `document.querySelector('.rlp .rp-l > .rp-why')`)) },
  // Words changed and not yet saved: Cancel and Save inside the words' own container.
  { name: "words", role: "Writer", go: async () => (await rolePage("Writer"), await app.run(`(() => { const e = document.querySelector('.rlp .rp-when textarea'); e.value += ' Never before the owner has read them.'; e.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`), app.until(`document.querySelectorAll('.rlp .rp-foot button').length === 2`)) },
  { name: "still-in-use", go: () => stillUsed() },
  // One with a limit and nothing running: its meter empty beside its settings.
  { name: "role-idle", role: "Gate auditor", frames: ["desktop"], go: () => rolePage("Gate auditor") },
  // How a role spends its tokens, under Advanced: shut, saying what is set, and open; on Claude Code, and on Codex.
  { name: "advanced-shut", role: "Reviewer", go: async () => (await rolePage("Reviewer"), advanced(false)) },
  { name: "advanced", role: "Reviewer", go: async () => (await rolePage("Reviewer"), advanced(true)) },
  { name: "advanced-codex-shut", role: "Computer use", go: async () => (await rolePage("Computer use"), advanced(false)) },
  { name: "advanced-codex", role: "Computer use", go: async () => (await rolePage("Computer use"), advanced(true)) },
  { name: "duplicate-advanced-shut", go: async () => (await copyOf("Reviewer"), advanced(false)) },
  { name: "duplicate-advanced", go: async () => (await copyOf("Reviewer"), advanced(true)) },
  { name: "add-advanced-shut", go: async () => (await list(), await pressed("Add manually"), await sheet(), advanced(false)) },
  { name: "add-advanced", go: async () => (await list(), await pressed("Add manually"), await sheet(), advanced(true)) },
  // Right to left, and in forced colors (one theme: the system's own colours draw both).
  { name: "rtl-overview", frames: ["desktop", "ipad", "phone"], go: async () => (await list(), rtl()) },
  { name: "rtl-role", role: "Reviewer", frames: ["desktop", "phone"], modes: ["paper"], go: async () => (await rolePage("Reviewer"), rtl()) },
  { name: "contrast-overview", frames: ["desktop", "phone"], modes: ["ink"], contrast: true, go: () => list() },
  { name: "contrast-duplicate", frames: ["desktop", "phone"], modes: ["ink"], contrast: true, go: () => copyOf("Reviewer") },
  { name: "contrast-still-in-use", frames: ["desktop"], modes: ["ink"], contrast: true, go: () => stillUsed() },
  { name: "contrast-role", role: "Reviewer", frames: ["desktop", "phone"], modes: ["ink"], contrast: true, go: () => rolePage("Reviewer") },
  { name: "contrast-advanced", role: "Reviewer", frames: ["desktop", "phone"], contrast: true, go: async () => (await rolePage("Reviewer"), advanced(true)) },
  // The keyboard on a role's limit, in the palette of Pill's own mode; then Pill dark in the light one.
  { name: "contrast-limit", frames: ["desktop"], contrast: true, focused: true, go: async () => (await list(), onLimit(".rlp .rxc:nth-child(3) .rx-ao input")) },
  { name: "contrast-limit-role", role: "Reviewer", frames: ["desktop"], contrast: true, focused: true, go: async () => (await rolePage("Reviewer"), onLimit(".rlp .rp .rx-ao input")) },
  { name: "contrast-limit-against", frames: ["desktop"], modes: ["ink"], contrast: "paper", focused: true, go: async () => (await list(), onLimit(".rlp .rxc:nth-child(3) .rx-ao input")) },
];

async function pictures() {
  roles = await rolesWorld(app.hub, project);
  // Settings its page has no control for, so it says each: how its context is kept, and when it is stuck.
  cmd(app.hub, "role.update", { role: roles.Reviewer, context_window: "200k", prompt_cache_ttl: "1h", auto_compact_cold_over: 60_000, auto_rotate_over: 150_000, stuck_if_silent: 45 });
  const wanted = SCENES.filter((x) => !only.length || only.includes(x.name));
  // The desktop's first: a headless Chrome loses the mouse it was launched with once touch is turned on and off again.
  for (const f of widths)
    for (const s of wanted.filter((x) => (x.frames ?? ["desktop", "ipad", "phone"]).includes(f)))
      for (const mode of s.modes ?? ["ink", "paper"]) {
        const file = `${s.name}-${f}-${theme[mode]}`;
        try {
          await frame(f, mode, s.contrast);
          await open(at(s.role ? `/${roles[s.role]}` : ""), mode);
          await s.go();
          await shoot(`${file}.png`, s.focused);
        } catch (e) {
          skipped++;
          console.log(`skip ${file}: ${String(e.message).slice(0, 400)}`);
          await shoot(`${file}-skipped.png`).catch(() => {});
        }
      }
}

/** A markup with ui-sdk's own ids (`ui-sdk-cl-19-trigger`) counted in the order they are met. Its counter runs in the order
 *  parts happen to load, so one build says 17 or 19 of one button from load to load; which part names which still shows. */
const counted = (html) => {
  const met = new Map();
  return html.replace(/\bui-sdk-cl-\d+/g, (id) => met.get(id) ?? (met.set(id, `ui-sdk-cl-#${met.size + 1}`), met.get(id)));
};
/** The page (or the sheet over it) as it is drawn: its markup, and each element's box and whole computed style. */
const DRAWN = (sel) => `(() => {
  const top = document.querySelector(${J(sel)});
  const all = [top, ...top.querySelectorAll('*')].map((e) => {
    const r = e.getBoundingClientRect(), said = (pseudo) => { const c = getComputedStyle(e, pseudo); return [...c].map((p) => p + ':' + c.getPropertyValue(p)).join(';'); };
    return [e.tagName + '.' + (e.getAttribute('class') ?? ''), [r.x, r.y, r.width, r.height].join(), said(), said('::before'), said('::after')];
  });
  return { html: top.outerHTML, all };
})()`;
/** Where two pictures differ, in pixels of the screen: the box round every pixel that does. */
const where = (a, b) => app.run(`(async () => {
  const data = async (s) => { const i = await createImageBitmap(new Blob([Uint8Array.from(atob(s), (c) => c.charCodeAt(0))], { type: 'image/png' })); const c = new OffscreenCanvas(i.width, i.height).getContext('2d'); c.drawImage(i, 0, 0); return c.getImageData(0, 0, i.width, i.height); };
  const x = await data(${J(a)}), y = await data(${J(b)});
  let l = 1e9, t = 1e9, r = -1, d = -1, n = 0;
  for (let i = 0; i < x.data.length; i += 4) if (x.data[i] !== y.data[i] || x.data[i + 1] !== y.data[i + 1] || x.data[i + 2] !== y.data[i + 2]) { const p = i / 4, px = p % x.width, py = (p / x.width) | 0; n++; l = Math.min(l, px); r = Math.max(r, px); t = Math.min(t, py); d = Math.max(d, py); }
  return { pixels: n, box: [l, t, r, d].map((v) => v / devicePixelRatio) };
})()`);
/** The first place two markups part, with a little of each. */
const parts = (a, b) => {
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  return [a, b].map((x) => x.slice(Math.max(0, i - 60), i + 60));
};
/** The old Roles, as each build draws it on one hub at rest. */
async function same() {
  // One role with everything the redesign shows and the old page never did.
  const tester = rows(app.hub, "role").find((x) => x.scope?.project === project && !x.project_role);
  cmd(app.hub, "role.update", { role: tester.id, auto_dispatch: false, asks_first: "commands", fallbacks: [{ model: "Sonnet 5.5", harness: "claude-code", effort: "High" }] });
  for (let i = 0; i < 400 && rows(app.hub, "thread").some((t) => t.state === "running" || t.state === "queued"); i++) await wait(300);
  const label = tester.name[0].toUpperCase() + tester.name.slice(1);
  const old = () => app.until(`document.querySelectorAll('.rlp .rlc').length >= 3 && [...document.querySelectorAll('.rlp .rlc select')].length >= 3`, 20_000);
  const views = [
    { name: "overview", el: ".main.rlp", go: old },
    { name: "overview-end", el: ".main.rlp", go: async () => (await old(), foot()) },
    { name: "edit", el: ".u-sheet.rl-sh", go: async () => (await old(), await pressed(`Edit ${label}`), sheet()) },
    { name: "add", el: ".u-sheet.rl-sh", go: async () => (await old(), await pressed("Add manually"), sheet()) },
  ];
  let differ = 0;
  for (const f of widths)
    for (const v of views)
      for (const mode of ["ink", "paper"]) {
        let ok = false;
        for (let take = 1; take <= 3 && !ok; take++) {
          const got = {};
          for (const which of ["before", "after"]) {
            serve(which);
            await frame(f, mode);
            await open(at(), mode);
            await v.go();
            await app.run(`document.activeElement?.blur?.(); true`);
            await wait(900);
            const drawn = await app.run(DRAWN(v.el));
            got[which] = { ...drawn, html: counted(drawn.html), png: await shoot(`parity-${v.name}-${f}-${theme[mode]}-${which}.png`) };
          }
          const { before: b, after: a } = got;
          const styles = b.all.length === a.all.length ? b.all.flatMap((x, i) => (J(x) === J(a.all[i]) ? [] : [x[0]])) : [`${b.all.length} elements, now ${a.all.length}`];
          ok = b.html === a.html && !styles.length && b.png === a.png;
          const said = ok ? { elements: b.all.length } : { styles: styles.slice(0, 5), markup: b.html === a.html ? "same" : parts(b.html, a.html), picture: b.png === a.png ? "same" : await where(b.png, a.png) };
          console.log(`${ok ? "same" : "DIFFERS"} ${v.name} ${f} ${theme[mode]} take ${take} ${J(said)}`);
        }
        if (!ok) differ++;
      }
  console.log(`parity: ${differ} of ${widths.length * views.length * 2} views differ`);
  skipped += differ;
}

try {
  project = app.world.projects[0];
  await (parity ? same() : pictures());
} finally {
  writeFileSync(join(out, "checks.json"), J(checks, null, 1));
  const bad = app.said.filter((x) => x.level === "error").map((x) => x.text.slice(0, 300));
  if (bad.length) console.log(`the page said ${bad.length} errors:\n${[...new Set(bad)].slice(0, 8).join("\n")}`);
  await app.close();
  roles.done?.();
}
if (skipped) process.exitCode = 1;
