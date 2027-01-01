#!/usr/bin/env node
// The owner's visual sign-off sheet for the minimal session chrome pill and the inline red Health mark (waves/active
// #38702; UI Quality Gate, layer 3): drawn by the built app against the demo hub, the sessions stood in by
// `src/demo/sessionFixtures.ts` (`__pill.sessions`), in Dark (ink) and Light (paper), at Desktop (1440x900, a mouse),
// Tablet (834x1194 and 1194x834, a finger) and Phone (390x844, a finger), at a 2x screen so every pixel is clear.
//
//   A. every item type in the sidebar's foot (Desktop): iOS Sim, Android Sim, Cloud Browser, Vault, Session (a kind this
//      client does not know), Stopping, Failed;
//   B. several at once (Desktop and Tablet), closed and with the list open: 2 iOS Sims, 2 Devices, 3 Live, 5 Live, and
//      3 Live with a failed stop in the list;
//   C. every place: the sidebar's foot and the active header with the sidebar put away (Desktop, Tablet), the phone's
//      drawer (one, several, the sheet open) and the strip under a phone's thread head (one, several);
//   D. Health in the sidebar's foot (Desktop, Tablet): a fault (the pulse red, inline beside the member, no row of words
//      above them), red under a mouse's hover, beside a live session, its panel open; and well (the pulse quiet).
//
// Each frame is measured in the page too, and any finding fails the run (exit 1): one pill at most and the one wanted,
// saying the name wanted; the capsule a tap tall and flat (no hairline round it), what is pressed inside it the whole
// tap; no `.btn` and no View in the pill or its list, no button inside a row's button, nothing fixed or sticky; the
// foot's pill from the member's start to Health's end; Health one icon on the member's row, no words beside it, red
// (an outline) on a fault; nothing within 8px of the viewport's sides, no sideways scroll; a finger's targets 44px and
// a mouse's 28px; no mid-dot, AppDrop, "Node" or "Needs you"; no page error. Every frame is kept whole (`NNN-*.png`), each a
// close-up of what it is about (`NNN-*-close.png`), and contact sheets of the close-ups by section and theme
// (`sheet-*.png`) for the sign-off ask; `audit.json` and `manifest.json` beside them.
//
//   CHROME=/path/to/chrome node test/session-health-signoff-shots.mjs [--out DIR] [--frames desk,tab-p,tab-l,phone] [--modes ink,paper]

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, saidSince } from "./browser.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = resolve(flag("out", join(HERE, "session-health-signoff")));
const ONLY_FRAMES = flag("frames", "desk,tab-p,tab-l,phone").split(",");
const MODES = flag("modes", "ink,paper").split(",");
mkdirSync(OUT, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const FRAMES = [
  { name: "desk", label: "Desktop 1440x900", width: 1440, height: 900, finger: false },
  { name: "tab-p", label: "Tablet 834x1194", width: 834, height: 1194, finger: true },
  { name: "tab-l", label: "Tablet 1194x834", width: 1194, height: 834, finger: true },
  { name: "phone", label: "Phone 390x844", width: 390, height: 844, finger: true },
].filter((f) => ONLY_FRAMES.includes(f.name));

// A finger for the tablet and the phone: Chrome launched as a touch screen, so `(pointer: coarse)` holds.
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const NAMES = { ios: "iOS Sim", android: "Android Sim", browser: "Cloud Browser", unknown: "Session", two_ios: "2 iOS Sims", two: "2 Devices", multi: "3 Live", multi_devices_4: "5 Live" };
const audit = { shots: [], issues: [], notes: [] };
const manifest = [];
/** The close-ups each contact sheet gathers, by the sheet's name. */
const sheets = new Map();
let app;
let base = "";
let HERE_T = "";
let OTHER_T = "";

async function made(title) {
  const r = await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(title)}, harness: "claude-code" }).answer`);
  if (!r?.ok) throw new Error(`thread.create: ${J(r)}`);
  return r.output.row.id;
}
async function frame(f, mode) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger && f.width <= 600 });
  if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.sessions && !!document.querySelector('.col, .u-dock') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}
const settle = async () => {
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  await sleep(400);
};
const go = async (screen) => {
  await app.run(`__pill.go({ project: null, screen: ${J(screen)} })`);
  await settle();
};
const openThread = async (id) => {
  await go({ kind: "thread", id });
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
};
/** A scenario in, its sessions in another thread than the one on screen unless said (no live preview over the frame). */
const fixture = (name, more = {}) => app.run(`__pill.sessions.fixture(${J(name)}, ${J({ thread: OTHER_T, other: OTHER_T, frames: 12, ...more })}).then((r) => r.sessions.length)`);
const clear = () => app.run(`__pill.sessions.clear().then(() => true)`);
const escape = async () => {
  await app.run(`(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })), true`);
  await settle();
};
const sidebarOff = () => app.run(`document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false`);
async function setSidebar(off) {
  for (const mods of [{ ctrlKey: true }, { metaKey: true }]) {
    if ((await sidebarOff()) === off) return true;
    await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\\\", code: "Backslash", bubbles: true, ...${J(mods)} })), true)`);
    await settle();
  }
  return (await sidebarOff()) === off;
}
const click = (sel) => app.run(`(() => { const el = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length); if (!el) return false; el.click(); return true; })()`);
const until = (expr, what, ms = 6_000) => app.until(expr, ms).then(() => true, () => (audit.issues.push(`${what}: never came`), false));

/** What this shot is about, measured as drawn: the findings, and the facts the wants read. */
const MEASURE = (expectPills, finger) => `(() => {
  const issues = [];
  const vw = document.documentElement.clientWidth;
  const tap = ${finger ? 44 : 32};
  const shown = (el) => { const r = el.getBoundingClientRect(); const cs = getComputedStyle(el); return r.width > 0 && r.height > 0 && cs.visibility !== 'hidden' && el.checkVisibility?.({ visibilityProperty: true }) !== false; };
  const box = (el) => { const r = el.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; };
  const pills = [...document.querySelectorAll('.scp')].filter(shown);
  if (pills.length > 1) issues.push('chrome pill drawn ' + pills.length + ' times');
  if (${J(expectPills)} !== null && pills.length !== ${J(expectPills)}) issues.push('chrome pills: ' + pills.length + ', wanted ' + ${J(expectPills)});
  if (document.documentElement.scrollWidth > vw + 1) issues.push('sideways scroll: ' + document.documentElement.scrollWidth + 'px in ' + vw);
  for (const p of pills) {
    const at = p.dataset.at, b = box(p), cs = getComputedStyle(p);
    if (/fixed|sticky/.test(cs.position)) issues.push('pill ' + at + ' is ' + cs.position);
    // A header's pill is the header's own control height: 32 under a mouse; to a finger the press is the bar's 44 and the
    // capsule is drawn 32 inside it (6px clear of a 44px bar's edges, #40965). Elsewhere the tap's own height, flat (no
    // hairlines round it, #51430).
    const least = at === 'head' && !${J(finger)} ? tap - 2 : tap;
    if (at === 'thread') { if (b.h + 0.5 < tap + 1) issues.push('thread strip ' + Math.round(b.h) + 'px tall'); }
    else if (at === 'head') {
      if (Math.abs(b.h - tap) > 0.5) issues.push('header pill ' + b.h + 'px tall, wanted ' + tap);
      if (${J(finger)}) {
        const drawn = p.querySelector('.scp-b') && getComputedStyle(p.querySelector('.scp-b'), '::before');
        const dh = drawn ? b.h - parseFloat(drawn.top) - parseFloat(drawn.bottom) : 0;
        if (!drawn || drawn.content === 'none' || Math.abs(dh - 32) > 0.5) issues.push('header pill to a finger: drawn ' + dh + 'px, wanted 32 inside its 44');
      }
      const bar = p.closest('.u-bar, .iac-h, .ccbar, .thh, .mh, .pgh');
      if (bar) { const r = bar.getBoundingClientRect(); if (b.t < r.top - 0.5 || b.b > r.bottom + 0.5) issues.push('header pill past its bar: ' + J([b.t, b.b, r.top, r.bottom])); }
    }
    else if (Math.abs(b.h - tap) > 0.5) issues.push('pill ' + at + ' ' + b.h + 'px tall, wanted ' + tap);
    for (const t of p.querySelectorAll(':scope > button, :scope > .scp-b')) if (shown(t) && t.getBoundingClientRect().height + 0.5 < least) issues.push('pill ' + at + ' target ' + (t.getAttribute('aria-label') || '').slice(0, 30) + ' ' + Math.round(t.getBoundingClientRect().height) + 'px tall');
    if (cs.boxShadow && cs.boxShadow !== 'none') issues.push('pill ' + at + ' has a shadow in flow');
    // The owner (#38702): no Stop or Lock on the pill's face in any place; the whole capsule is one target. A stop on
    // its way says a muted Stopping in the timer's place (the owner's choice), never a second button.
    // Its list (a top-layer popover drawn inside it) is not its face.
    const face = [...p.querySelectorAll('button, [role=button]')].filter((x) => !x.closest('.scp-pop'));
    const bare = p.cloneNode(true); bare.querySelectorAll('.scp-pop').forEach((y) => y.remove()); const faceText = bare.textContent;
    const stopping = p.querySelector('.scp-b > .scp-p');
    if (face.length !== 1 || /\\b(Stop|Lock|Locking|Vault)\\b/.test(faceText) || (!stopping && /\\bStopping\\b/.test(faceText))) issues.push('pill ' + at + ' carries an action on its face: ' + faceText.replace(/\\s+/g, ' ').trim());
    if (stopping && (stopping.textContent !== 'Stopping' || getComputedStyle(stopping).color !== getComputedStyle(p.querySelector('.scp-b > .scp-i')).color)) issues.push('pill ' + at + ' Stopping not muted: ' + stopping.textContent + ' ' + getComputedStyle(stopping).color);
    if (getComputedStyle(p).opacity !== '1' || getComputedStyle(p.querySelector('.scp-b')).opacity !== '1') issues.push('pill ' + at + ' dimmed');
    if (at === 'side') {
      const sft = p.closest('.sft'), wsb = sft?.querySelector('.wsb'), hm = sft?.querySelector('.hm');
      if (wsb && hm) {
        const w = box(wsb), h = box(hm);
        if (Math.abs(b.l - w.l) > 1 || Math.abs(b.r - h.r) > 1) issues.push('foot pill ' + J([b.l, b.r]) + ' not from the member\\'s start ' + w.l + ' to Health\\'s end ' + h.r);
      }
    }
  }
  for (const s of [...document.querySelectorAll('.scp, .scp-pop')].filter(shown)) {
    const r = s.getBoundingClientRect();
    const name = s.className.toString().split(' ').slice(0, 3).join('.');
    if (s.querySelector('.btn')) issues.push(name + ' holds a .btn pill');
    if ([...s.querySelectorAll('button')].some((x) => x.textContent.trim() === 'View')) issues.push(name + ' has a View button');
    if (s.querySelector('.scp-go button, button .scp-row-x')) issues.push(name + ' nests a button');
    const edgeToEdge = s.matches('.th>.scp[data-at="thread"], .sh>.scp');
    if (!edgeToEdge && (r.left < 8 - 0.5 || vw - r.right < 8 - 0.5)) issues.push(name + ' within 8px of the side: ' + Math.round(r.left) + '/' + Math.round(vw - r.right));
    if (r.right > vw + 0.5 || r.left < -0.5) issues.push(name + ' past the viewport');
    for (const t of s.querySelectorAll('button, a[href]')) {
      if (!shown(t) || t.closest('[inert]')) continue;
      const h = t.getBoundingClientRect().height;
      if (h + 0.5 < ${finger ? 44 : 28}) issues.push(name + ' target ' + (t.getAttribute('aria-label') || t.textContent.trim()).slice(0, 40) + ' ' + Math.round(h) + 'px tall');
    }
    const text = s.innerText || '';
    if (/[·•]/.test(text)) issues.push(name + ' says a mid-dot');
    if (/app\\s*-?\\s*drop/i.test(text)) issues.push(name + ' says AppDrop');
    if (/\\bNode\\b|Needs you/.test(text)) issues.push(name + ' says a retired word');
  }
  // Health in the sidebar's foot: one icon on the member's row, no words beside it; red (an outline) on a fault.
  let health = null;
  const hm = [...document.querySelectorAll('.sft .hm')].find(shown);
  if (hm) {
    const wsb = hm.closest('.sft').querySelector('.wsb');
    const h = box(hm), w = box(wsb), ic = hm.querySelector(':scope>svg'), ics = getComputedStyle(ic);
    const probe = document.createElement('i'); probe.style.color = 'var(--u-fault, var(--fault))'; hm.parentElement.append(probe);
    const fault = getComputedStyle(probe).color; probe.remove();
    const bad = hm.classList.contains('bad');
    health = { bad, title: hm.title, color: ics.color, red: ics.color === fault, fill: ics.fill, w: h.w, h: h.h };
    if (hm.textContent.trim()) issues.push('Health says words beside its mark: ' + hm.textContent.trim().slice(0, 40));
    if (Math.abs(h.t + h.h / 2 - (w.t + w.h / 2)) > 1) issues.push('Health off the member\\'s row: ' + J([h.t, w.t]));
    if (Math.abs(h.w - tap) > 0.5 || Math.abs(h.h - tap) > 0.5) issues.push('Health ' + h.w + 'x' + h.h + ', wanted ' + tap);
    if (bad && !health.red) issues.push('Health on a fault is ' + ics.color + ', wanted ' + fault);
    if (bad && ics.fill !== 'none') issues.push('Health on a fault is filled (' + ics.fill + '), wanted an outline');
    if (!bad && health.red) issues.push('Health well but red');
    if (!hm.title) issues.push('Health has no title');
  }
  const pop = [...document.querySelectorAll('.scp-pop')].find(shown);
  return { issues, facts: {
    pills: pills.map((p) => ({ at: p.dataset.at, text: (p.querySelector('.scp-b')?.innerText ?? '').replace(/\\s+/g, ' ').trim() })),
    rows: pop ? [...pop.querySelectorAll('.scp-row')].map((r) => r.innerText.replace(/\\s+/g, ' ').trim()) : [],
    foot: pop?.querySelector('.scp-foot')?.innerText.replace(/\\s+/g, ' ').trim() ?? null,
    failed: !!document.querySelector('.scp-f'),
    health,
    panel: !!document.querySelector('.hp.upop:not([hidden]) .hs'),
    sbOff: document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false,
    pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine',
  } };
  function J(x) { return JSON.stringify(x); }
})()`;

let since = () => app.said ?? [];
function pageSaid() {
  const now = since();
  since = saidSince(app.said ?? []);
  const errors = now.filter((x) => x.level === "error");
  const net = (x) => /^\[(network|intervention|violation)\]/.test(x.text);
  return { issues: errors.filter((x) => !net(x)).map((x) => `page error: ${x.text.slice(0, 200)}`), notes: errors.filter(net).map((x) => x.text.slice(0, 200)) };
}

/** The union of what `sels` find drawn, padded and held to the viewport: a close-up's box. */
const AREA = (sels, pad) => `(() => {
  const vw = document.documentElement.clientWidth, vh = innerHeight;
  let l = Infinity, t = Infinity, r = -Infinity, b = -Infinity;
  for (const s of ${J(sels)}) for (const e of document.querySelectorAll(s)) {
    const x = e.getBoundingClientRect();
    if (!x.width || !x.height || !e.checkVisibility?.({ visibilityProperty: true })) continue;
    l = Math.min(l, x.left); t = Math.min(t, x.top); r = Math.max(r, x.right); b = Math.max(b, x.bottom);
  }
  if (!Number.isFinite(l)) return null;
  l = Math.max(0, l - ${pad}); t = Math.max(0, t - ${pad}); r = Math.min(vw, r + ${pad}); b = Math.min(vh, b + ${pad});
  return { x: l, y: t, width: r - l, height: b - t };
})()`;

let n = 0;
/**
 * One frame: measured, kept whole, and its close-up of `close` (selectors) for the sheet `sheet`. `want`: the pill's
 * name (`name`), a list open (`rows`), its foot (`foot`), Health's state (`bad`), its panel open (`panel`).
 */
async function shot(state, f, mode, { pills = 1, want = {}, close = null, sheet = null, caption = "" } = {}) {
  await settle();
  const m = await app.run(MEASURE(pills, f.finger));
  const heard = pageSaid();
  m.issues.push(...heard.issues);
  for (const note of heard.notes) audit.notes.push(`${state}-${f.name}-${mode}: ${note}`);
  const issues = [...m.issues];
  const said = m.facts.pills[0]?.text ?? "";
  if (want.name !== undefined && !(said === want.name || said.startsWith(`${want.name} `))) issues.push(`pill says "${said}", wanted "${want.name}"`);
  if (want.rows !== undefined && m.facts.rows.length !== want.rows) issues.push(`list rows: ${m.facts.rows.length}, wanted ${want.rows}`);
  if (want.foot !== undefined && m.facts.foot !== want.foot) issues.push(`list foot: ${J(m.facts.foot)}, wanted ${J(want.foot)}`);
  if (want.failed !== undefined && m.facts.failed !== want.failed) issues.push(`Failed shown: ${m.facts.failed}, wanted ${want.failed}`);
  if (want.bad !== undefined && m.facts.health?.bad !== want.bad) issues.push(`Health bad: ${m.facts.health?.bad}, wanted ${want.bad}`);
  if (want.panel !== undefined && m.facts.panel !== want.panel) issues.push(`Health panel open: ${m.facts.panel}, wanted ${want.panel}`);
  if (want.text !== undefined && !said.includes(want.text)) issues.push(`pill says "${said}", wanted it to say "${want.text}"`);
  const stem = `${String(++n).padStart(3, "0")}-${state}-${f.name}-${mode}`;
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(OUT, `${stem}.png`), Buffer.from(g.data, "base64"));
  let closeFile = null;
  if (close) {
    const clip = await app.run(AREA(close, f.width <= 600 ? 8 : 16));
    if (clip && clip.width > 0 && clip.height > 0) {
      const c = await app.send("Page.captureScreenshot", { format: "png", clip: { ...clip, scale: 1 } });
      closeFile = `${stem}-close.png`;
      writeFileSync(join(OUT, closeFile), Buffer.from(c.data, "base64"));
    } else issues.push(`nothing to close in on: ${J(close)}`);
  }
  const label = `${caption || state} | ${f.label} | ${mode === "ink" ? "Dark" : "Light"}`;
  audit.shots.push({ file: `${stem}.png`, close: closeFile, state, viewport: `${f.width}x${f.height}`, mode, ...m.facts, issues });
  manifest.push({ file: `${stem}.png`, close: closeFile, label, sheet });
  if (sheet && closeFile) {
    // One sheet a section, viewport and theme: each short enough to read at a glance.
    const key = `${sheet}-${f.name}-${mode}`;
    if (!sheets.has(key)) sheets.set(key, []);
    sheets.get(key).push({ file: closeFile, label: caption || state });
  }
  for (const i of issues) audit.issues.push(`${stem}: ${i}`);
  console.log(`shot ${stem}${issues.length ? `  ISSUES ${issues.join("; ")}` : ""}`);
}

const FOOT = [".sft"];
const FOOT_POP = [".sft", ".scp-pop"];

/** A: every item type in the sidebar's foot (the desktop). */
async function itemTypes(f, mode) {
  await setSidebar(false);
  await go({ kind: "none" });
  for (const [state, name, opts, want] of [
    ["ios", "ios", {}, { name: "iOS Sim" }],
    ["android", "android", {}, { name: "Android Sim" }],
    ["browser", "browser", {}, { name: "Cloud Browser" }],
    ["unknown", "unknown", {}, { name: "Session" }],
    ["ios-stopping", "ios", { stopping: ["run_cloud_ios"] }, { name: "iOS Sim", text: "Stopping" }],
    ["ios-failed", "ios", { failed: ["run_cloud_ios"] }, { name: "iOS Sim", text: "Failed", failed: true }],
  ]) {
    await fixture(name, opts);
    await until(`!!document.querySelector('.sft .scp')`, `${state}-${f.name}-${mode} foot pill`);
    await shot(`A-item-${state}`, f, mode, { want, close: FOOT, sheet: "A-items", caption: `${want.name}${state.includes("-") ? ` (${state.split("-")[1]})` : ""}` });
  }
  // A vault is never on the chrome pill (dec_01MABF7QFWH76ANC4TTM7CNTP8): alone, no pill; with an iOS Sim, the iOS Sim alone.
  await fixture("vault");
  await settle();
  await shot("A-vault-no-pill", f, mode, { pills: 0, close: FOOT, sheet: "A-items", caption: "Vault alone: no pill" });
  await fixture("ios_vault");
  await until(`!!document.querySelector('.sft .scp')`, `ios-vault-${f.name}-${mode} foot pill`);
  await shot("A-ios-and-vault", f, mode, { want: { name: "iOS Sim" }, close: FOOT, sheet: "A-items", caption: "iOS Sim and a vault: the iOS Sim alone" });
}

/** B: several at once, closed and with the list open (the sidebar's foot). */
async function multiples(f, mode) {
  await setSidebar(false);
  await go({ kind: "none" });
  for (const [state, name, opts, rows, foot] of [
    ["two_ios", "two_ios", {}, 2, "2 active Stop all"],
    ["two", "two", {}, 2, "2 active Stop all"],
    ["multi", "multi", {}, 3, "3 active Stop all"],
    ["multi_devices_4", "multi_devices_4", {}, 5, "5 active Stop all"],
    ["multi-failed", "multi", { failed: ["browser_use_cloud"] }, 3, "3 active Stop all"],
  ]) {
    await fixture(name, opts);
    await until(`!!document.querySelector('.sft .scp')`, `${state}-${f.name}-${mode} foot pill`);
    const label = NAMES[name];
    if (state !== "multi_devices_4") await shot(`B-${state}-closed`, f, mode, { want: { name: label }, close: FOOT, sheet: "B-multi", caption: `${label}${state === "multi-failed" ? " (one failed)" : ""}, closed` });
    if (await click(".sft .scp-b")) {
      await until(`!!document.querySelector('.scp-pop .scp-row')`, `${state}-${f.name}-${mode} list`);
      await shot(`B-${state}-open`, f, mode, { want: { name: label, rows, foot, ...(state === "multi-failed" ? { failed: true } : {}) }, close: FOOT_POP, sheet: "B-multi", caption: `${label}${state === "multi-failed" ? " (one failed)" : ""}, list open` });
      await escape();
    } else audit.issues.push(`${state}-${f.name}-${mode}: no pill to open`);
  }
}

/** C: the sidebar's foot (one) and the active header, the sidebar put away (one; several with the list open). */
async function places(f, mode) {
  await setSidebar(false);
  await openThread(HERE_T);
  await fixture("ios");
  await until(`!!document.querySelector('.sft .scp')`, `side-${f.name}-${mode}`);
  await shot("C-side-single", f, mode, { want: { name: "iOS Sim" }, close: FOOT, sheet: "C-places", caption: "Sidebar foot, one" });
  if (await setSidebar(true)) {
    await until(`!!document.querySelector('.scp[data-at=head]')`, `head-${f.name}-${mode}`);
    await shot("C-head-single", f, mode, { want: { name: "iOS Sim" }, close: [".thh"], sheet: "C-places", caption: "Header (sidebar away), one" });
    await fixture("multi");
    await settle();
    await shot("C-head-multi", f, mode, { want: { name: "3 Live" }, close: [".thh"], sheet: "C-places", caption: "Header (sidebar away), several" });
    if (await click(".scp[data-at=head] .scp-b")) {
      await until(`!!document.querySelector('.scp-pop .scp-row')`, `head-list-${f.name}-${mode}`);
      await shot("C-head-multi-open", f, mode, { want: { name: "3 Live", rows: 3 }, close: [".thh", ".scp-pop"], sheet: "C-places", caption: "Header (sidebar away), list open" });
      await escape();
    }
    await setSidebar(false);
  } else audit.notes.push(`${f.name}-${mode}: the sidebar did not fold away`);
}

/** C on a phone: the drawer (one, several, the sheet) and the strip under a thread's head (one, several). */
async function phonePlaces(f, mode) {
  await go({ kind: "none" });
  await fixture("ios");
  await until(`!!document.querySelector('.sh .scp')`, `drawer-${f.name}-${mode}`);
  await shot("C-drawer-single", f, mode, { want: { name: "iOS Sim" }, close: [".sh"], sheet: "C-places", caption: "Phone drawer, one" });
  await fixture("multi");
  await settle();
  await shot("C-drawer-multi", f, mode, { want: { name: "3 Live" }, close: [".sh"], sheet: "C-places", caption: "Phone drawer, several" });
  if (await click(".sh .scp-b")) {
    await until(`!!document.querySelector('.scp-pop .scp-row')`, `drawer-sheet-${f.name}-${mode}`);
    await shot("C-drawer-multi-sheet", f, mode, { want: { name: "3 Live", rows: 3, foot: "3 active Stop all" }, close: [".scp-pop"], sheet: "C-places", caption: "Phone drawer, sheet open" });
    await escape();
  }
  await fixture("vault");
  await settle();
  await shot("C-drawer-vault-no-pill", f, mode, { pills: 0 });
  await openThread(HERE_T);
  await fixture("ios");
  await until(`!!document.querySelector('.th>.scp[data-at=thread]')`, `thread-strip-${f.name}-${mode}`);
  await shot("C-thread-single", f, mode, { want: { name: "iOS Sim" }, close: [".thh", ".th>.scp"], sheet: "C-places", caption: "Phone thread strip, one" });
  await fixture("multi_devices_4", { thread: OTHER_T, other: OTHER_T });
  await settle();
  await shot("C-thread-multi", f, mode, { want: { name: "5 Live" }, close: [".thh", ".th>.scp"], sheet: "C-places", caption: "Phone thread strip, several" });
}

/** D: Health in the foot on a fault: inline and red, under a hover, beside a session, its panel open. */
async function healthFault(f, mode) {
  await setSidebar(false);
  await clear();
  await go({ kind: "none" });
  await until(`!!document.querySelector('.sft .hm.bad')`, `health-${f.name}-${mode}`, 20_000);
  await shot("D-health-fault", f, mode, { pills: 0, want: { bad: true }, close: FOOT, sheet: "D-health", caption: "Health, fault (red, inline)" });
  if (!f.finger) {
    const at = await app.run(`(() => { const r = document.querySelector('.sft .hm').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y, button: "none", buttons: 0 });
    await shot("D-health-fault-hover", f, mode, { pills: 0, want: { bad: true }, close: FOOT, sheet: "D-health", caption: "Health, fault, under a hover" });
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4, button: "none", buttons: 0 });
  }
  await fixture("ios");
  await until(`!!document.querySelector('.sft .scp')`, `health-session-${f.name}-${mode}`);
  await shot("D-health-fault-session", f, mode, { want: { bad: true, name: "iOS Sim" }, close: FOOT, sheet: "D-health", caption: "Health fault beside a live session" });
  await clear();
  await settle();
  if (await click(".sft .hm")) {
    await until(`!!document.querySelector('.hp.upop:not([hidden]) .hs')`, `health-panel-${f.name}-${mode}`, 20_000);
    await shot("D-health-panel", f, mode, { pills: 0, want: { bad: true, panel: true }, close: [".sft", ".hp.upop:not([hidden])"], sheet: "D-health", caption: "Health panel open from the red mark" });
    await escape();
  }
}

/** D: Health well, the pulse quiet (after the stand-in's machine away is revoked). */
async function healthWell(f, mode) {
  await setSidebar(false);
  await clear();
  await go({ kind: "none" });
  await until(`!!document.querySelector('.sft .hm:not(.bad)')`, `health-well-${f.name}-${mode}`, 20_000);
  await shot("D-health-well", f, mode, { pills: 0, want: { bad: false }, close: FOOT, sheet: "D-health", caption: "Health, all well (quiet)" });
}

const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());

const GROUPS = [FRAMES.filter((f) => !f.finger), FRAMES.filter((f) => f.finger)].filter((g) => g.length);
for (const group of GROUPS) {
  const finger = group[0].finger;
  app = await openApp({ width: group[0].width, height: group[0].height, hover: !finger, scale: 2, chrome: finger ? FINGER : [], listen: true });
  since = () => app.said ?? [];
  base = `http://127.0.0.1:${app.port}/`;
  HERE_T = await made("Ship the Expo onboarding flow");
  OTHER_T = await made("Check the US checkout prices");
  await app.until(`!!__pill.the().row('thread', ${J(HERE_T)}) && !!__pill.the().row('thread', ${J(OTHER_T)})`, 15_000);
  const pointer = await app.run(`matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine'`);
  if (pointer !== (finger ? "coarse" : "fine")) audit.issues.push(`the browser's pointer is ${pointer}, wanted ${finger ? "coarse" : "fine"}`);
  for (const mode of MODES) {
    for (const f of group) {
      await frame(f, mode);
      if (f.width <= 600) {
        await phonePlaces(f, mode);
      } else {
        if (!f.finger) await itemTypes(f, mode);
        await multiples(f, mode);
        await places(f, mode);
        await healthFault(f, mode);
      }
      await clear();
    }
  }
  // Well: the stand-in fleet's machine kept away is revoked, so the hub is well (as sync-ux.test.mjs does).
  const wide = group.filter((f) => f.width > 600);
  if (wide.length) {
    for (const node of rows(app.hub, "node").filter((x) => x.name === "Home server" && !x.revoked)) if (!cmd(app.hub, "node.revoke", { node: node.id }).ok) audit.issues.push("could not revoke the stand-in's Home server");
    await app.until(`__pill.the().health()?.well === true`, 30_000).catch(() => audit.issues.push("the hub never became well"));
    for (const mode of MODES) for (const f of wide) {
      await frame(f, mode);
      await healthWell(f, mode);
    }
  }
  // The sheets gather every group's close-ups: drawn once, in the last browser, before it goes.
  if (group === GROUPS[GROUPS.length - 1]) await contactSheets();
  await app.close?.();
}

/** The close-ups of each section and theme on one sheet, labelled, at the screen's 2x: what the sign-off ask shows. */
async function contactSheets() {
  for (const [key, list] of sheets) {
    const cells = list
      .map(({ file, label }) => `<figure><img src="data:image/png;base64,${readFileSync(join(OUT, file)).toString("base64")}"><figcaption>${label.replace(/[<&]/g, (c) => (c === "<" ? "&lt;" : "&amp;"))}</figcaption></figure>`)
      .join("");
    const dark = key.endsWith("-ink");
    const html = `<!doctype html><meta charset="utf-8"><style>body{margin:0;padding:24px;background:${dark ? "#0b0c0e" : "#f4f4f2"};color:${dark ? "#e9e9ea" : "#1b1c1f"};font:500 13px/18px system-ui,sans-serif}h1{margin:0 0 16px;font:600 18px/24px system-ui,sans-serif}main{display:flex;flex-wrap:wrap;gap:20px;align-items:flex-start}figure{margin:0;display:flex;flex-direction:column;gap:6px;max-width:760px}img{display:block;max-width:760px;height:auto;border:1px solid ${dark ? "#2a2c31" : "#d9d9d6"};border-radius:8px}figcaption{opacity:.75}</style><h1>${key.replace(/-(ink|paper)$/, (_, m) => (m === "ink" ? " | Dark" : " | Light"))}</h1><main>${cells}</main>`;
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1600, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.send("Page.navigate", { url: "about:blank" });
    await sleep(200);
    const tree = await app.send("Page.getFrameTree", {});
    await app.send("Page.setDocumentContent", { frameId: tree.frameTree.frame.id, html });
    await app.run(`Promise.all([...document.images].map((i) => i.decode().catch(() => null))).then(() => true)`);
    const size = await app.run(`({ w: document.documentElement.scrollWidth, h: document.documentElement.scrollHeight })`);
    const g = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: size.w, height: size.h, scale: 1 } });
    const file = `sheet-${key}.png`;
    writeFileSync(join(OUT, file), Buffer.from(g.data, "base64"));
    manifest.push({ file, label: `Contact sheet ${key}`, sheet: key });
    console.log(`sheet ${file} (${list.length} close-ups)`);
  }
}

writeFileSync(join(OUT, "audit.json"), `${J(audit, null, 1)}\n`);
writeFileSync(join(OUT, "manifest.json"), `${J(manifest, null, 1)}\n`);
console.log(`shots: ${n} in ${OUT}; sheets: ${sheets.size}; issues: ${audit.issues.length}; notes: ${audit.notes.length}`);
for (const i of audit.issues) console.log(`ISSUE ${i}`);
for (const i of audit.notes) console.log(`NOTE ${i}`);
process.exit(audit.issues.length ? 1 : 0);
