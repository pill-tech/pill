#!/usr/bin/env node
// What flagship integrations' actions open to (thread/actionUi/parsers: github, messaging, cloud, productivity), on the
// real app and a real hub: one thread whose turn is demo/nativeIntegrations.mjs. Every line folded, then each opened, at
// Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), in Dark (ink) and Light (paper). The
// showcase of every other native drawer is test/native-actions-shots.mjs; this takes its pictures the same way.
//
//   CHROME=/path/to/chrome node test/native-integrations-shots.mjs --out /tmp/native [--stamp "<branch> <sha>"]
//   SHOTS_VIEWS=phone,desktop SHOTS_ONLY=stream,checks   (some of them)

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { NATIVE_INTEGRATIONS_ASK, NATIVE_INTEGRATIONS_END } from "../demo/nativeIntegrations.mjs";

process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "native_action_ui" });
const { openAppWithRoom: openApp, rows } = await import("./browser.mjs");

const argv = process.argv.slice(2);
const arg = (flag, fallback) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : fallback);
const OUT = arg("--out", "/tmp/native-integrations");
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
/** [shot, the line's words, Raw too, the verb it starts with, which of the lines that say them] */
const LINES = [
  ["pr", "Checked a pull request", false],
  ["checks", "Checked a pull request's checks", true],
  ["change", "Read a pull request's changes", false],
  ["runs", "Listed workflow runs", false],
  ["run", "Checked a workflow run", false],
  ["release", "Checked a release", false],
  ["inbox", "Listed emails", false],
  ["letter", "Read an email", false],
  ["chat", "Read WhatsApp messages", false],
  ["ec2", "Listed AWS instances", false],
  ["deploys", "Listed Vercel deployments", false],
  ["monitors", "Listed monitors on Better Stack", false],
  ["boxes", "Listed Docker containers", false],
  ["events", "Listed calendar events", false],
  ["todos", "Listed reminders", false],
  ["issues", "Listed issues on Linear", false],
  ["pages", "Created pages on Notion", false],
  ["tasks", "Created pages on Notion", false, "", 1],
  ["money", "Listed charges on Stripe", false],
].filter(([n]) => !only || only.includes(n));

const app = await openApp({ width: 1440, height: 900, listen: true });
const base = `http://127.0.0.1:${app.port}/`;
const manifest = { stamp: arg("--stamp", ""), shots: [], notes: [] };
const project = rows(app.hub, "project").find((r) => r.state !== "archived")?.id ?? null;

await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
const made = await app.run(`__pill.the().send("thread.create", { project: ${J(project)}, title: "Integrations release", harness: "claude-code" }).answer`);
if (!made.ok) throw new Error(J(made));
const THREAD = made.output.row.id;
await app.until(`!!__pill.the().row('thread', ${J(THREAD)})`);
await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(THREAD)} } })`);
await app.until(`!!document.querySelector('#th-title')`, 15_000);
const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(THREAD)}, text: ${J(`Get trading-core ${NATIVE_INTEGRATIONS_ASK}.`)} }).answer`);
if (!sent.ok) throw new Error(J(sent));
await app.until(`(__pill.the().thread(${J(THREAD)})?.pieces ?? []).some((p) => p.entry?.text === ${J(NATIVE_INTEGRATIONS_END)})`, 60_000);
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

/** The line of these words; a file's, by its verb too where more than one names it. */
const LINE = (words, verb = "", nth = 0) => `[...document.querySelectorAll('.th .al')].filter((l) => { const h = l.querySelector('.alh'); return h?.textContent.includes(${J(words)}) && (!${J(verb)} || h.textContent.startsWith(${J(verb)})); })[${nth || 0}]`;
const press = (words, verb, nth) => app.run(`(() => { const l = ${LINE(words, verb, nth)}; const b = l?.querySelector('.alh-t') ?? l?.querySelector('button.alh'); b?.click(); return !!b; })()`);
/** The line and what it opened in the middle of the pane, or its top near the pane's where it is taller. */
const show = async (words, block = "", verb = "", nth = 0) => {
  await settle();
  await app.run(`(() => { const l = ${LINE(words, verb, nth)}; if (!l) return false; const tall = l.getBoundingClientRect().height > innerHeight * 0.62; l.style.scrollMarginTop = '84px'; l.scrollIntoView({ block: ${block ? J(block) : "tall ? 'start' : 'center'"} }); return true; })()`);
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
  // A state broken inside its word, and a dot with nothing after it.
  for (const e of document.querySelectorAll('.th .na .na-st')) if (e.offsetHeight > 24) cut.push('a state on two lines: ' + e.textContent);
  for (const e of document.querySelectorAll('.th .na .na-table td:not(:first-child)')) if (e.offsetWidth && !e.textContent.trim() && !e.querySelector('.ic') && getComputedStyle(e, '::before').content.includes('·')) cut.push('a dot with nothing after it');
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
      await show("Checked a pull request", "start");
      await shot("stream", f, theme);
    }
    for (const [name, words, raw, verb, nth] of LINES) {
      if (!(await press(words, verb, nth))) {
        manifest.notes.push(`${name}-${f.name}-${theme}: no line`);
        continue;
      }
      await app.until(`!!${LINE(words, verb, nth)}?.querySelector('.na')`, 5_000).catch(() => manifest.notes.push(`${name}-${f.name}-${theme}: no native drawer`));
      if (name === "change") await app.until(`!!${LINE(words)}?.querySelector('.pz-d')?.shadowRoot || !!${LINE(words)}?.querySelector('.pz-d diffs-container')`, 8_000).catch(() => manifest.notes.push(`${name}-${f.name}-${theme}: the change is not highlighted`));
      await sleep(name === "change" ? 700 : 100);
      await show(words, "", verb, nth);
      await shot(name, f, theme);
      if (raw) {
        await app.run(`${LINE(words, verb)}.querySelector('.na-raw').click()`);
        await show(words, "", verb);
        await shot(`${name}-raw`, f, theme);
      }
      await press(words, verb, nth);
      await settle();
    }
  }
}
writeFileSync(join(OUT, "manifest.json"), `${J(manifest, null, 1)}\n`);
console.log(`shots: ${n} in ${OUT}; notes: ${manifest.notes.length}`);
for (const note of manifest.notes) console.log(`note: ${note}`);
await app.close?.();
process.exit(0);
