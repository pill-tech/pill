#!/usr/bin/env node
// The native drawers of the tools every turn uses (thread/actionUi parsers coding, workspace and web), for the owner's
// visual sign-off: on the real app and a real hub (demo/run.mjs), one thread whose turn (demo/nativeCoreTools.mjs) reads,
// lists, searches and changes files, reads the board and the Wiki, files tasks, writes to threads, asks, runs jobs and
// reads the web. The hub is told to offer the part (`native_action_ui`, hidden in every build). At Desktop (1440x900,
// mouse), Tablet (834x1194, finger) and Phone (390x844, finger), in Dark (ink) and Light (paper): each line opened, some
// in Raw too.
//
//   CHROME=/path/to/chrome node test/native-core-tools-shots.mjs --out /tmp/native [--stamp "<branch> <sha>"]
// On the phone in Dark, two of them right to left too (`-rtl`): the page's direction turned, its words as they are.
//
//   SHOTS_VIEWS=phone,desktop SHOTS_ONLY=stream,pr   (some of them)
//   PILL_DEMO_NATIVE_REPO=owner/name                 (the repository the list is of)

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { NATIVE_CORE_ASK, NATIVE_CORE_END } from "../demo/nativeCoreTools.mjs";

process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "native_action_ui" });
const { openAppWithRoom: openApp, rows } = await import("./browser.mjs");

const argv = process.argv.slice(2);
const arg = (flag, fallback) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : fallback);
const OUT = arg("--out", "/tmp/native-actions");
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const some = (name) => (process.env[name] ? process.env[name].split(",") : null);
const views = some("SHOTS_VIEWS");
const only = some("SHOTS_ONLY");

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((f) => !views || views.includes(f.name));
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];
/** [shot, the line's words, Raw too, which of the lines that say them] */
const LINES = [
  ["read", "rounding.rs", false, 0],
  ["read-node", "rounding.rs", true, 1],
  ["read-make", "Read Makefile", false],
  ["glob", "Found files matching **", false],
  ["find", "Found files matching rounding", false],
  ["list", "Listed settlement", false],
  ["grep-node", "Searched for settle(", false],
  ["patch", "Edited 4 files", true],
  ["patch-own", "Edited 3 files", false],
  ["board", "Read #releases", false],
  ["board-thread", "Read agent board", false],
  ["board-search", "Searched board", false],
  ["wiki", "Read wiki", false],
  ["wiki-search", "Searched wiki", false],
  ["wiki-write", "Updated wiki", false],
  ["recall", "Searched Memory", false],
  ["file", "Filed task", false],
  ["claim", "Claimed a task", false],
  ["close", "Closed a task", false],
  ["hold", "Changed who holds", false],
  ["send", "Messaged a thread", false],
  ["peer", "Asked a peer", false],
  ["peer-answered", "Asked a peer", false, 1],
  ["ask", "Raised Inbox ask", false],
  ["jobs", "Checked jobs", false],
  ["job-ran", "Ran the settlement", false],
  ["job-output", "Checked job output", false],
  ["fetch", "Read a page", false],
  ["fetch-links", "Read an install page", false],
  ["ask-web", "Asked Perplexity", false],
  ["search-web", "Searched the web", false],
].filter(([n]) => !only || only.includes(n));

const app = await openApp({ width: 1440, height: 900, listen: true });
const base = `http://127.0.0.1:${app.port}/`;
const manifest = { stamp: arg("--stamp", ""), shots: [], notes: [] };
const project = rows(app.hub, "project").find((r) => r.state !== "archived")?.id ?? null;

await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Settlement handover", harness: "claude-code" }).answer`);
if (!made.ok) throw new Error(J(made));
const THREAD = made.output.row.id;
await app.until(`!!__pill.the().row('thread', ${J(THREAD)})`);
await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(THREAD)} } })`);
await app.until(`!!document.querySelector('#th-title')`, 15_000);
const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(THREAD)}, text: ${J(`Please ${NATIVE_CORE_ASK}.`)} }).answer`);
if (!sent.ok) throw new Error(J(sent));
await app.until(`(__pill.the().thread(${J(THREAD)})?.pieces ?? []).some((p) => p.entry?.text === ${J(NATIVE_CORE_END)})`, 60_000);
await sleep(800);

const settle = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
let touched = false;
async function frame(f, mode) {
  if (!f.finger && touched) {
    await app.renew();
    touched = false;
  }
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger });
  await app.send("Emulation.setEmulatedMedia", { features: f.finger ? [{ name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }, { name: "hover", value: "none" }, { name: "any-hover", value: "none" }] : [] });
  if (f.finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    touched = true;
  }
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(150);
  await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(THREAD)} } })`);
  await app.until(`document.querySelectorAll('.th article.ag .btw .wkh .fold').length > 0`, 20_000);
  await sleep(500);
  // Every run of work opened, so each line is there to press.
  await app.run(`(() => { for (const b of document.querySelectorAll('.th article.ag .btw .wkh .fold[aria-expanded=false]')) b.click(); return true; })()`);
  await app.until(`document.querySelectorAll('.th .al').length >= 12`, 10_000).catch(() => manifest.notes.push(`${f.name}: not every line is drawn`));
  await app.until(`document.querySelectorAll('.th .al[data-na]').length >= 12`, 10_000).catch(() => manifest.notes.push(`${f.name}: not every line is native`));
  await sleep(500);
}

/** The line of these words; `nth` of the lines that say them. */
const LINE = (words, nth = 0) => `[...document.querySelectorAll('.th .al')].filter((l) => l.querySelector('.alh')?.textContent.includes(${J(words)}))[${nth || 0}]`;
const press = (words, nth) => app.run(`(() => { const l = ${LINE(words, nth)}; const b = l?.querySelector('.alh-t') ?? l?.querySelector('button.alh'); b?.click(); return !!b; })()`);
/** The line and what it opened in the middle of the pane, or its top near the pane's where it is taller. */
const show = async (words, block = "", nth = 0) => {
  await settle();
  await app.run(`(() => { const l = ${LINE(words, nth)}; if (!l) return false; const tall = l.getBoundingClientRect().height > innerHeight * 0.62; l.style.scrollMarginTop = '84px'; l.scrollIntoView({ block: ${block ? J(block) : "tall ? 'start' : 'center'"} }); return true; })()`);
  await settle();
};
/** What no picture says: anything wider than the page, a control a finger would miss, words cut with no way to read them. */
const FACTS = `(() => {
  const coarse = matchMedia('(pointer: coarse)').matches;
  const wide = [...document.querySelectorAll('.th .na, .th .na *, .th .na-chip')].filter((e) => { const r = e.getBoundingClientRect(); return r.width && (r.right > innerWidth + 0.5 || r.left < -0.5); }).map((e) => e.className || e.tagName);
  const small = !coarse ? [] : [...document.querySelectorAll('.th .na :is(a, button)')].flatMap((e) => { const r = e.getBoundingClientRect(); if (e.matches('.na-row')) { const h = e.closest('tr').getBoundingClientRect().height; return h && h < 43.5 ? ['na-row ' + Math.round(h)] : []; } const a = getComputedStyle(e, '::after'); const more = a.content !== 'none' && a.position === 'absolute' ? -parseFloat(a.top) - parseFloat(a.bottom) : 0; return r.height && r.height + (more || 0) < 43.5 ? [(e.className || e.tagName) + ' ' + Math.round(r.height + (more || 0))] : []; });
  // A folded line's words or its chip cut short, by however little (an ellipsis needs no whole pixel). The first part of
  // a chip that gave way is not one: it is on the line above the one that shows, out whole.
  const wide1 = (e) => { const r = document.createRange(); r.selectNodeContents(e); const hidden = e.querySelector('.sr'); if (hidden) r.setEndBefore(hidden); return r.getBoundingClientRect().width; };
  const room = (e) => { const s = getComputedStyle(e); return e.getBoundingClientRect().width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight); };
  const out = (e) => e.matches('.na-chip > span') && e.getBoundingClientRect().bottom <= e.parentElement.getBoundingClientRect().top + 1;
  const cut = [...document.querySelectorAll('.th .al[data-na]:not([data-open]) :is(.alt, .na-chip > span)')].filter((e) => !out(e) && wide1(e) > room(e) + 0.02).map((e) => 'cut: ' + e.textContent.slice(0, 40));
  const thin = [...document.querySelectorAll('.th .na .pz-d')].filter((e) => e.getBoundingClientRect().width < 200).map(() => 'a change with no width');
  if (thin.length) cut.push(...thin);
  const most = coarse ? 45 : 33;
  for (const e of document.querySelectorAll('.th .al[data-na]:not([data-open])>.alh')) if (e.offsetHeight > most) cut.push('two lines: ' + e.textContent.slice(0, 30));
  return { cut: cut.slice(0, 6), pageWide: document.documentElement.scrollWidth > innerWidth, wide: [...new Set(wide)].slice(0, 6), small: [...new Set(small)].slice(0, 6), pw: document.querySelector('.th')?.dataset.pw ?? '' };
})()`;

let n = 0;
async function shot(surface, f, theme) {
  await settle();
  await sleep(350);
  const file = `${String(++n).padStart(3, "0")}-${surface}-${f.name}-${theme}.png`;
  await app.shot(join(OUT, file));
  const facts = await app.run(FACTS);
  manifest.shots.push({ file, surface, viewport: `${f.width}x${f.height}`, theme, ...facts });
  if (facts.cut.length || facts.pageWide || facts.wide.length || facts.small.length) manifest.notes.push(`${file}: ${J(facts)}`);
  console.log(`shot: ${file}`);
}

for (const [mode, theme] of MODES) {
  for (const f of FRAMES) {
    await frame(f, mode);
    if (!only || only.includes("stream")) {
      await show("Edited 4 files", "start");
      await shot("stream", f, theme);
    }
    for (const [name, words, raw, nth] of LINES) {
      if (!(await press(words, nth))) {
        manifest.notes.push(`${name}-${f.name}-${theme}: no line`);
        continue;
      }
      await app.until(`!!${LINE(words, nth)}?.querySelector('.na')`, 5_000).catch(() => manifest.notes.push(`${name}-${f.name}-${theme}: no native drawer`));
      if (["read", "read-node", "patch", "patch-own"].includes(name)) await app.until(`!!${LINE(words, nth)}?.querySelector('.pz-d')?.shadowRoot || !!${LINE(words, nth)}?.querySelector('.pz-d diffs-container')`, 8_000).catch(() => manifest.notes.push(`${name}-${f.name}-${theme}: the change is not highlighted`));
      await sleep(/^(?:read|patch|wiki|fetch|ask)/.test(name) ? 700 : 150);
      await show(words, "", nth);
      await shot(name, f, theme);
      if (raw) {
        await app.run(`${LINE(words, nth)}.querySelector('.na-raw').click()`);
        await show(words, "", nth);
        await shot(`${name}-raw`, f, theme);
      }
      await press(words, nth);
      await settle();
    }
    if (theme === "dark" && f.name === "phone" && !only) {
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      await show("Edited 4 files", "start");
      await shot("stream-rtl", f, theme);
      await press("Edited 4 files");
      await app.until(`!!${LINE("Edited 4 files")}?.querySelector('.na')`, 5_000);
      await show("Edited 4 files");
      await shot("patch-rtl", f, theme);
      await press("Edited 4 files");
      await app.run(`(document.documentElement.dir = 'ltr', true)`);
    }
  }
}
writeFileSync(join(OUT, "manifest.json"), `${J(manifest, null, 1)}\n`);
console.log(`shots: ${n} in ${OUT}; notes: ${manifest.notes.length}`);
for (const note of manifest.notes) console.log(`note: ${note}`);
await app.close?.();
process.exit(0);
