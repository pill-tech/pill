// Pictures of the Connect sheets that ask for a level, for looking at by eye: the UI quality gate's screenshot pack
// (engineering/ui-quality-gate, Layer 3). Not a test: it says what it could not reach and goes on, and writes what each
// picture shows beside it (levels.json). It ends with 1 where a sheet does not show what is written for it below.
//
//   CHROME=… node test/integrations-proxmox-level-shots.mjs <folder>
//   SHOTS_VIEWS=phone SHOTS_SHEETS=mlflow,docker …   (some screens, some sheets)
//
// On the real app and a real hub (demo/run.mjs, target/release/pill-hub): desktop 1440x900 (a mouse), tablet 834x1194
// and phone 390x844 (a finger), in Ink and Paper. Each sheet as it opens, then at each level, pressed as a member does:
//   - Proxmox VE: a key with permissions by level, made on the member's own server. Empty, then with an address typed,
//     so the page to make it on has its link: how it is made, the level, its roles in words.
//   - Docker: nothing to sign in to, but a profile for its machine: "Can do", three levels.
//   - Tailscale: the same with one level: "Can do", said and not asked.
//   - MLflow: three levels under fields of its own. Flighty's pasted token: how it is come by, under its label.
// Over each sheet stands how it is set up (SetupGuide.tsx), said once; Proxmox VE, MLflow and Flighty have their page
// before they are connected pictured too, which says the same.
// Where a sheet has three levels, the choice stands in the same place at every one of them. Its frame never scrolls.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const out = resolve(process.argv[2] ?? "integrations-proxmox-level-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];
const levels = {};

/** Each sheet: its level's words, the level it opens at, what each level pressed shows, and the note it says once. */
const SHEETS = [
  {
    id: "proxmox", title: "Proxmox VE", guide: "Signs in with an API token you create on your own Proxmox server.", page: true, label: "Give it these permissions", opens: "Admin", note: "Datacenter, Permissions, API Tokens, Add:",
    levels: { Admin: ["Administrator role: full access"], "Read-only": ["Auditor role: view everything"], Standard: ["VM Admin role: manage VMs and containers", "Datastore User role: use storage and make backups"] },
    // The page's link comes with the address: empty, the step says what to type first.
    empty: "Type the server address above first.", type: ["https://pve.example.lan:8006", "https://pve.example.lan:8006"],
  },
  { id: "docker", title: "Docker", guide: "Needs Docker Engine or Docker Desktop running on this machine", label: "Can do", opens: "Admin", levels: { "Read-only": [], Standard: [] } },
  { id: "tailscale", title: "Tailscale", guide: "Install Tailscale on this machine", label: "Can do", opens: "Read-only", levels: {} },
  { id: "mlflow", title: "MLflow", guide: "If you use a tracking server, have its address ready.", page: true, label: "Can do", opens: "Admin", levels: { "Read-only": [], Standard: [] }, note: "Only if your server asks for a bearer token." },
  { id: "flighty", title: "Flighty", guide: "Needs Flighty signed in on your Mac or iPhone.", page: true, way: /token/i, label: "Can do", opens: "Read-only", levels: {}, note: "Flighty has no web sign-in or official API" },
];
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent.trim() ?? '')`;
const SHEET = `document.querySelector('.um-int-sheet')`;

/** What the sheet shows of the level: how many times it is asked, under which words, the one chosen and its roles. */
const SHOWN = `(() => {
  const sheet = ${SHEET};
  if (!sheet) return null;
  const cans = [...sheet.querySelectorAll('[data-k="can"]')];
  const can = cans[0];
  const order = [...sheet.querySelectorAll('.um-int-inputs > *')].map((e) => (e.querySelector('label, .um-int-k') ?? e).textContent.trim());
  return {
    asked: cans.length,
    label: can?.querySelector('.um-int-k')?.textContent.trim() ?? null,
    chosen: (can?.querySelector('[role="radio"][aria-checked="true"]') ?? can?.querySelector('.um-int-v'))?.textContent.trim() ?? null,
    says: sheet.innerText.replace(/\\s+/g, ' '),
    roles: can ? [...can.querySelectorAll('.um-int-scopes li')].map((c) => c.textContent.trim()) : [],
    order,
    // Where the choice stands in the sheet's own column, however far that is scrolled.
    at: (() => {
      const seg = can?.querySelector('[role="radiogroup"]') ?? can?.querySelector('[role="radio"]')?.parentElement;
      const col = sheet.querySelector('.um-int-setup');
      if (!seg || !col) return null;
      const a = seg.getBoundingClientRect(), b = col.getBoundingClientRect();
      return [Math.round(a.left - b.left), Math.round(a.top - b.top)];
    })(),
    // The frame stands still: how far it has scrolled, and could.
    frame: (() => { const f = sheet.closest('.u-sheet-in') ?? sheet.querySelector('.u-sheet-in') ?? sheet; return [f.scrollTop, f.scrollHeight - f.clientHeight]; })(),
    overflowX: document.scrollingElement.scrollWidth > innerWidth || [...sheet.querySelectorAll('.u-sheet-b')].some((b) => b.scrollWidth > b.clientWidth),
  };
})()`;

async function shot(app, key) {
  await wait(500);
  const file = join(out, `${key}.png`);
  await app.shot(file);
  taken.push(file);
  levels[key] = await app.run(SHOWN);
}

/** One sheet, opened from its page, at each of its levels. What it shows is held to what SHEETS says. */
async function pictures(app, sheet, tag) {
  const { id, title, label, opens, levels: pressed, note, way, empty, type, guide, page } = sheet;
  const holds = (key, level, roles) => {
    const s = levels[key];
    const said = note ? (s?.says ?? "").split(note).length - 1 : 1;
    const guided = (s?.says ?? "").split(guide).length - 1;
    if (s?.asked !== 1 || s.label !== label || s.chosen !== level || J(s.roles) !== J(roles) || said !== 1 || guided !== 1 || s.overflowX || J(s.frame) !== "[0,0]") missed.push(`${key}: shows ${J(s)}, not ${level} with ${J(roles)} asked once, its note and its guide said once and its frame still`);
  };
  try {
    await app.run(`__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [id] })} })`);
    const add = `document.querySelector('.us-page .um-int-intro .um-int-connect')`;
    await app.until(`${TITLE} === ${J(title)} && !!${add}`, 15_000);
    if (page) {
      const key = `${id}-page-${tag}`;
      await shot(app, key);
      const says = await app.run(`document.querySelector('.us-page').innerText.replace(/\\s+/g, ' ')`);
      if (says.split(guide).length !== 2) missed.push(`${key}: its guide is not said once: ${says.slice(0, 400)}`);
      levels[key] = { page: true, says };
    }
    await app.run(`${add}.click()`);
    await app.until(`!!${SHEET}?.querySelector('.um-int-setup')`, 15_000);
    // The way in named, from the list the sheet opens on where the machine chosen did not start on one.
    if (way) {
      const row = `[...(${SHEET}?.querySelectorAll('button, [role="button"], a') ?? [])].find((r) => ${way}.test(r.textContent))`;
      await app.until(`!!(${row}) || !!${SHEET}?.querySelector('[data-k="can"]')`, 10_000);
      await app.run(`(${row})?.click()`);
    }
    await app.until(`!!${SHEET}?.querySelector('[data-k="can"]')`, 10_000);
    await shot(app, `${id}-open-${tag}`);
    holds(`${id}-open-${tag}`, opens, pressed[opens] ?? []);
    if (empty && !levels[`${id}-open-${tag}`].says.includes(empty)) missed.push(`${id}-open-${tag}: does not say ${J(empty)}`);
    if (type) {
      const [placeholder, value] = type;
      await app.run(`${SHEET}.querySelector('input[placeholder=${J(placeholder)}]').focus()`);
      await app.send("Input.insertText", { text: value });
      await app.until(`!!${SHEET}.querySelector('.um-int-steps a[href^=${J(value)}]')`, 5_000);
    }
    const stands = [];
    for (const [level, roles] of Object.entries(pressed)) {
      const key = `${id}-${level.toLowerCase()}-${tag}`;
      const radio = `[...(${SHEET}?.querySelectorAll('[data-k="can"] [role="radio"]') ?? [])].find((r) => r.textContent.trim() === ${J(level)})`;
      await app.until(`!!(${radio})`, 5_000);
      if (level !== opens) await app.run(`(${radio}).click()`);
      await app.run(`${SHEET}.querySelector('[data-k="can"]').scrollIntoView({ block: 'center' })`);
      await shot(app, key);
      holds(key, level, roles);
      stands.push([level, J(levels[key].at)]);
    }
    if (!type && stands.length) stands.push([opens, J(levels[`${id}-open-${tag}`].at)]);
    if (new Set(stands.map(([, at]) => at)).size > 1) missed.push(`${id}-${tag}: the choice moves with the level: ${stands.map(([l, at]) => `${l} ${at}`).join(", ")}`);
  } catch (e) {
    missed.push(`${id}-${tag}: ${String(e.message ?? e).slice(0, 300)}; the sheet shows ${J(await app.run(SHOWN).catch(() => null))}`);
  }
  await app.run(`${SHEET}?.querySelector('.u-sheet-x')?.click()`).catch(() => {});
  await app.until(`!${SHEET}`, 5_000).catch(() => {});
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

const WANTED = SHEETS.filter((s) => !process.env.SHOTS_SHEETS || process.env.SHOTS_SHEETS.split(",").includes(s.id));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, hover: !finger });
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      await app.send("Page.navigate", { url: "about:blank" });
      await wait(300);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await wait(400);
      if (finger && !(await app.run(`matchMedia('(pointer: coarse)').matches`))) missed.push(`${tag}: no coarse pointer where one was wanted`);
      for (const sheet of WANTED) await pictures(app, sheet, tag);
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "levels.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, levels }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
for (const [k, g] of Object.entries(levels)) console.log(`level ${k}: ${J({ ...g, says: undefined })}`);
if (missed.length) console.log(`shots: missed:\n  ${missed.join("\n  ")}`);
process.exitCode = missed.length ? 1 : 0;
