#!/usr/bin/env node
// A cloud sandbox's screen, drawn for review (ui-spec 9; the UI quality gate's layer 3): the built app against the demo
// hub, its sessions stood in by `src/demo/sessionFixtures.ts` and their VNC by `src/demo/fakeScreen.ts`, in Dark (ink) and
// Light (paper), at Desktop (1440x900, a mouse), Tablet (834x1194 and 1194x834, a finger), Phone (390x844 and 360x780, a
// finger) and a narrow window. Every form the preview has, watched, driven, on its way, lost and by its pictures; its
// screenshots; the chrome pill in its places; and Settings, Places, Cloud sandboxes. Each frame is measured too: a
// finger's targets 44px and 8px apart, nothing sideways, the picture and the stream in one box, no word of a live one, the
// status words' contrast. The findings go to `audit.json` beside the PNGs; any is a failure (exit 1).
//
//   CHROME=/path/to/chrome node test/sandbox-screens-shots.mjs [--out DIR] [--frames desk,narrow,tab-p,tab-l,phone,phone-n] [--modes ink,paper]

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, openApp, rows, saidSince } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = resolve(flag("out", join(HERE, "sandbox-screens-shots")));
const ONLY = flag("frames", "desk,narrow,tab-p,tab-l,phone,phone-n").split(",");
const MODES = flag("modes", "ink,paper").split(",");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(OUT, { recursive: true });

// `all`: every state; else what that size alone may change.
const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false, all: true },
  { name: "narrow", width: 760, height: 900, finger: false },
  { name: "tab-p", width: 834, height: 1194, finger: true, all: true },
  { name: "tab-l", width: 1194, height: 834, finger: true },
  { name: "phone", width: 390, height: 844, finger: true, all: true },
  { name: "phone-n", width: 360, height: 780, finger: true },
].filter((f) => ONLY.includes(f.name));
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const LIVE = `!!document.querySelector('.lsp-live-wrap[data-streaming]:not([data-dim])')`;
const TAKE = `document.querySelector('.lsp-big .lsp-takeover')`;
const shown = (sel) => `[...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length)`;
const audit = { shots: [], issues: [], notes: [] };
let app;
let n = 0;
let since = () => app.said ?? [];

const MEASURE = (finger) => `(() => {
  const issues = [];
  const shown = (el) => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden' && !el.closest('[inert]');
  const vw = document.documentElement.clientWidth;
  if (document.documentElement.scrollWidth > vw + 1) issues.push('sideways scroll: ' + document.documentElement.scrollWidth + ' in ' + vw);
  for (const s of [...document.querySelectorAll('.lsp, .lsp-big')].filter(shown)) {
    const name = s.classList.contains('lsp-big') ? 'enlarged' : s.dataset.form || (s.classList.contains('cua-fold') ? 'fold' : 'bar');
    const r = s.getBoundingClientRect();
    if (r.left < -0.5 || r.right > vw + 0.5) issues.push(name + ' past the page');
    const acts = [...s.querySelectorAll('button, a[href]')].filter((b) => shown(b) && !b.matches('.cua-open'));
    for (const b of acts) {
      const q = b.getBoundingClientRect(), what = (b.textContent.trim() || b.getAttribute('aria-label') || '').slice(0, 30);
      if (q.height + 0.5 < ${finger ? 44 : 28}) issues.push(name + ' ' + what + ' ' + Math.round(q.height) + 'px tall');
      if (q.right > r.right + 0.5 || q.left < r.left - 0.5) issues.push(name + ' ' + what + ' runs out of it');
      const lines = b.querySelector('*') ? 1 : (() => { const g = document.createRange(); g.selectNodeContents(b); return new Set([...g.getClientRects()].map((x) => Math.round(x.top))).size; })();
      if (lines > 1) issues.push(name + ' ' + what + ' wraps');
    }
    ${finger ? `for (let i = 0; i < acts.length; i++) for (let k = i + 1; k < acts.length; k++) {
      const a = acts[i].getBoundingClientRect(), b = acts[k].getBoundingClientRect();
      const over = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top), gap = Math.max(b.left - a.right, a.left - b.right);
      if (over > 4 && gap < (s.dataset.form === 'tile' ? 4 : 8) - 0.6 && !acts[i].matches('.lsp-sw-b, .cua-fb')) issues.push(name + ' ' + acts[i].textContent.trim() + ' and ' + (acts[k].textContent.trim() || acts[k].getAttribute('aria-label')) + ' ' + gap.toFixed(1) + 'px apart');
    }` : ""}
    const h = s.querySelector('.cua-hd .cua-h');
    if (h && shown(h) && h.getBoundingClientRect().width < 24) issues.push(name + ' title cut to ' + Math.round(h.getBoundingClientRect().width) + 'px');
    if (/\\bLive\\b(?! )/.test(s.innerText)) issues.push(name + ' says Live');
    if (/[.!]\\s*$/.test([...s.querySelectorAll('.lsp-said')].map((x) => x.textContent).join(''))) issues.push(name + ' says a sentence');
  }
  const boxes = [];
  for (const w of [...document.querySelectorAll('.lsp-live-wrap[data-device]')].filter((e) => e.getClientRects().length)) {
    const at = w.closest('.lsp-big') ? 'enlarged' : w.closest('.cua-fold') ? 'fold' : 'compact';
    const stage = w.closest('.cua-pic') || w.closest('.lsp-stage').querySelector('.cua-pic');
    const under = stage.querySelector('img, .lsp-none');
    const a = w.getBoundingClientRect(), s = stage.getBoundingClientRect(), ar = parseFloat(getComputedStyle(w).getPropertyValue('--lsp-ar'));
    boxes.push({ at, stage: [s.width, s.height].map(Math.round), screen: [a.width, a.height].map(Math.round), r: getComputedStyle(w).borderRadius });
    if (Math.abs(a.width / a.height / ar - 1) > 0.01) issues.push(at + ' screen ' + Math.round(a.width) + 'x' + Math.round(a.height) + ' out of shape ' + ar);
    if (Math.abs(a.left - s.left - (s.right - a.right)) > 1 || Math.abs(a.top - s.top - (s.bottom - a.bottom)) > 1) issues.push(at + ' screen off its stage');
    if (under) { const p = under.getBoundingClientRect(); if ([p.left - a.left, p.top - a.top, p.right - a.right, p.bottom - a.bottom].some((d) => Math.abs(d) > 0.7)) issues.push(at + ' picture and stream stand apart'); }
    const c = w.querySelector('.lsp-vnc-in > div:not(.lsp-vnc-last) > canvas');
    if (c && w.hasAttribute('data-streaming') && !w.hasAttribute('data-dim')) { const q = c.getBoundingClientRect(); if (Math.abs(q.width - a.width) > 2 || Math.abs(q.height - a.height) > 2) issues.push(at + ' stream ' + Math.round(q.width) + 'x' + Math.round(q.height) + ' in ' + Math.round(a.width) + 'x' + Math.round(a.height)); }
    if (at === 'enlarged' && w.dataset.device === 'desktop' && a.left - s.left < 9 && Math.abs(a.left - s.left - (a.top - s.top)) > 0.7) issues.push('enlarged screen ' + (a.left - s.left).toFixed(1) + ' in at its side and ' + (a.top - s.top).toFixed(1) + ' at its top');
    if (at === 'enlarged' && w.dataset.device === 'desktop') { const h = w.closest('.lsp-big').querySelector('.cua-hd').getBoundingClientRect(); if (Math.abs(h.left - s.left) > 1 || Math.abs(h.right - s.right) > 1) issues.push('enlarged head off its stage'); }
  }
  const px = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const lum = (c) => { px.clearRect(0, 0, 1, 1); px.fillStyle = c; px.fillRect(0, 0, 1, 1); const d = px.getImageData(0, 0, 1, 1).data; const f = (v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return d[3] < 250 ? null : 0.2126 * f(d[0]) + 0.7152 * f(d[1]) + 0.0722 * f(d[2]); };
  const words = [];
  for (const e of [...document.querySelectorAll('.lsp-said, .lsp-none, .lsp .cua-line')].filter((x) => shown(x) && x.textContent.trim() && getComputedStyle(x).opacity === '1')) {
    let g = null; for (let p = e; p && g === null; p = p.parentElement) g = lum(getComputedStyle(p).backgroundColor);
    const t = lum(getComputedStyle(e).color); if (t === null || g === null) continue;
    const c = (Math.max(t, g) + 0.05) / (Math.min(t, g) + 0.05);
    words.push([e.textContent.trim().slice(0, 30), Math.round(c * 100) / 100]);
    if (e.matches('.lsp-said') && c < 5.4) issues.push('status words at ' + c.toFixed(2) + ':1');
  }
  return { issues, boxes, words, head: document.querySelector('.lsp-big > .cua-hd')?.innerText.replace(/\\s+/g, ' ').trim() ?? null, form: document.querySelector('.lsp')?.dataset.form ?? null };
})()`;

async function settle(ms = 350) {
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  await wait(ms);
}
async function shot(state, f, mode) {
  await settle();
  const m = await app.run(MEASURE(f.finger));
  const said = since();
  since = saidSince(app.said ?? []);
  for (const x of said) if (x.level === "error" && !/^\[(network|intervention|violation)\]/.test(x.text) && !/Failed (when connecting|while connected)/.test(x.text)) m.issues.push(`page error: ${x.text.slice(0, 160)}`);
  const file = `${String(++n).padStart(3, "0")}-${f.name}-${mode === "ink" ? "dark" : "light"}-${state}.png`;
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(OUT, file), Buffer.from(g.data, "base64"));
  audit.shots.push({ file, ...m });
  for (const i of m.issues) audit.issues.push(`${file}: ${i}`);
  console.log(`shot ${file}${m.issues.length ? `  ISSUES ${m.issues.join("; ")}` : ""}`);
}
const click = (sel) => app.run(`(() => { const el = ${shown(sel)}; el?.click(); return !!el; })()`);
/** Waits for what a state needs; what never came is a finding, never a silent shot of something else. */
const until = (what, expression, ms = 10_000) => app.until(expression, ms).catch(() => void audit.issues.push(`${what} never came`));

async function sidebar(off) {
  const is = () => app.run(`document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false`);
  for (const mods of [{ ctrlKey: true }, { metaKey: true }]) {
    if ((await is()) === off) return;
    await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\\\", code: "Backslash", bubbles: true, ...${J(mods)} })), true)`);
    await settle();
  }
}

let HERE_T = "";
let OTHER = "";
let WORK = { id: "", at: 0 };
/** A thread whose one turn the demo holds open for ten minutes (demo/seed.mjs `CODE_MODE_LIVE_ASK`): made anew before those are over. */
const atWork = async () => {
  const running = () => rows(app.hub, "thread").find((t) => t.id === WORK.id)?.state === "running";
  if (Date.now() - WORK.at < 420_000 && running()) return WORK.id;
  WORK = { id: await made("Export the ledger on Windows"), at: Date.now() };
  cmd(app.hub, "thread.send", { thread: WORK.id, text: "Show me a long script at work" });
  for (let i = 0; i < 60 && !running(); i++) await wait(250);
  // Told whole, so nothing of it moves between two shots.
  await wait(1_500);
  return running() ? WORK.id : "";
};
const made = async (title) => (await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(title)}, harness: "claude-code" }).answer`)).output.row.id;
/** The demo's providers have made-up keys, so each list of their sandboxes is answered here: none is running. */
const EMPTY_LISTS = `(() => {
  const timer = setInterval(() => {
    let p;
    try { p = window.__pill.the(); } catch { return; }
    if (!p) return;
    clearInterval(timer);
    const read = p.read.bind(p);
    p.read = (name, args) => (name === "sandboxes.list" ? Promise.resolve({ items: [], total: 0, page: 1, running: 0, running_other: 0, projects: [] }) : read(name, args));
  }, 5);
})()`;
const go = async (thread) => {
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
  await until("the thread", `!!document.querySelector('#th-title')`, 15_000);
  await settle();
};
const fixture = async (name, more = {}) => {
  await app.run(`__pill.sessions.clear()`);
  await settle(100);
  await app.run(`__pill.sessions.fixture(${J(name)}, ${J({ thread: HERE_T, other: OTHER, ...more })}).then(() => true)`);
  await until(`${name}'s preview`, `!!document.querySelector('.lsp, .scp')`);
};
const isPhone = () => app.run(`document.querySelector('.scr.app')?.classList.contains('phn') ?? false`);
const openFold = async () => {
  if (await app.run(`!!${shown(".lsp.cua-fold:not([data-open])")}`)) await click(".lsp .cua-fb");
};
const enlarge = async () => {
  await openFold();
  await settle(150);
  if (!(await click(".lsp .cua-open"))) await click(".lsp .lsp-expand");
  await until("the enlarged view", `!!document.querySelector('.lsp-big')`, 5_000);
};
const close = async () => {
  await click(".lsp-big .cua-big-x");
  await settle(150);
};
const live = (what) => until(`${what}'s stream`, LIVE);
const take = async () => {
  await until("a screen to take over", `${TAKE} && ${TAKE}.getAttribute('aria-disabled') !== 'true'`);
  await click(".lsp-big .lsp-takeover");
  await until("the control", `${TAKE}?.textContent.trim() === 'Hand back'`, 5_000);
};
const type = (text) => app.send("Input.insertText", { text });

async function preview(f, mode) {
  const phone = await isPhone();
  // Each OS, small and enlarged.
  for (const os of f.all ? ["win", "mac", "linux", "linux_169", "sbx_android"] : ["win", "sbx_android"]) {
    await fixture(os);
    if (phone) {
      await shot(`${os}-fold-closed`, f, mode);
      await openFold();
    }
    await live(os);
    await shot(`${os}-${phone ? "fold-open" : "compact"}`, f, mode);
    await enlarge();
    await live(os);
    await shot(`${os}-enlarged`, f, mode);
    if (os === "win") {
      await take();
      await type("fabrikam");
      await shot("win-enlarged-driving", f, mode);
      if (phone) {
        // The keyboard up, as iOS has it: the visual viewport shortened and said, a band drawn where the keys would be.
        await click(".lsp-big .lsp-keys");
        await app.run(`(() => { Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${f.height - 336} }); visualViewport.dispatchEvent(new Event('resize')); const k = document.createElement('div'); k.id = 'sim-kb'; k.textContent = 'keyboard (simulated)'; k.style.cssText = 'position:fixed;inset:auto 0 0;z-index:9999;height:336px;background:#cfd2d7;display:grid;place-items:center;font:600 13px system-ui;color:#2a2b2e;pointer-events:none'; document.body.append(k); return true; })()`);
        await until("the keyboard", `document.documentElement.hasAttribute('data-u-kb') && document.querySelector('.lsp-keys')?.getAttribute('aria-pressed') === 'true'`, 3_000);
        await shot("win-enlarged-driving-keyboard-up", f, mode);
        await app.run(`(document.activeElement?.blur(), delete visualViewport.height, visualViewport.dispatchEvent(new Event('resize')), document.getElementById('sim-kb')?.remove(), true)`);
        await until("the keyboard gone", `!document.documentElement.hasAttribute('data-u-kb')`, 3_000);
        await settle();
      }
    }
    await close();
  }
  // Named by what it runs alone, with no label of its own; and the agent at work: its turn runs.
  const busy = await atWork();
  if (!busy) audit.issues.push(`${f.name}-${mode}: no thread at work`);
  else {
    await go(busy);
    await fixture("win", { thread: busy, unnamed: true });
    await enlarge();
    await live("a working thread");
    await until("Agent driving", `document.querySelector('.lsp-said')?.textContent.trim() === 'Agent driving'`, 5_000);
    await shot("win-enlarged-agent-driving", f, mode);
    if (rows(app.hub, "thread").find((t) => t.id === busy)?.state !== "running") audit.issues.push(`${f.name}-${mode}: its turn was over`);
    await close();
    await go(HERE_T);
  }
  // Asked for, and not on the row yet.
  await fixture("win", { takes: { human: "silent" } });
  await enlarge();
  await until("a screen to take over", `${LIVE} && ${TAKE}?.getAttribute('aria-disabled') !== 'true'`);
  await click(".lsp-big .lsp-takeover");
  await until("Taking over", `${TAKE}?.textContent.trim() === 'Taking over'`, 3_000);
  await shot("win-enlarged-taking-over", f, mode);
  await close();
  // A dark app on a phone's bare screen, its hardest against a dark page.
  await fixture("sbx_android", { dark: true });
  if (phone) await openFold();
  await live("a dark app");
  await shot(`sbx_android_dark-${phone ? "fold-open" : "compact"}`, f, mode);
  await enlarge();
  await live("a dark app");
  await shot("sbx_android_dark-enlarged", f, mode);
  await close();
  // On its way, with a picture and with none; lost; by its pictures alone.
  await fixture("win_connecting");
  if (phone) await openFold();
  await shot("win-connecting-compact", f, mode);
  await enlarge();
  await shot("win-connecting-enlarged", f, mode);
  await fixture("win_connecting", { frames: 0 });
  if (!(await app.run(`!!document.querySelector('.lsp-big')`))) await enlarge();
  await shot("win-connecting-no-picture-enlarged", f, mode);
  await close();
  if (phone) await openFold();
  await shot("win-connecting-no-picture-compact", f, mode);
  await fixture("win_reconnecting");
  await enlarge();
  await until("Reconnecting", `document.querySelector('.lsp-said')?.textContent.trim() === 'Reconnecting'`);
  await shot("win-reconnecting-enlarged", f, mode);
  await close();
  if (phone) await openFold();
  await shot("win-reconnecting-compact", f, mode);
  await fixture("win_frames");
  if (phone) await openFold();
  await shot("win-frames-compact", f, mode);
  await enlarge();
  await shot("win-frames-enlarged", f, mode);
  await close();
  // A person's: from another device, and where the agent is not held back.
  await fixture("win_control");
  if (phone) await shot("win-control-fold-closed", f, mode);
  if (phone) await openFold();
  await live("a held screen");
  await shot("win-control-compact", f, mode);
  await fixture("win_shared");
  await enlarge();
  await live("a shared screen");
  await shot("win-shared-enlarged", f, mode);
  await close();
  // The switch: beside a simulator, and between two of one name.
  await fixture("win_ios");
  if (phone) await openFold();
  await live("the switch");
  await shot("win-ios-switch", f, mode);
  await fixture("two_win");
  if (phone) await openFold();
  await live("two desktops");
  await shot("two-win-switch", f, mode);
  // A Run Cloud simulator's and a cloud browser's own Take over: the same two words, no status.
  await fixture("ios");
  await enlarge();
  await until("the simulator's stream", LIVE);
  await click(".lsp-big .lsp-takeover");
  await shot("ios-enlarged-taken", f, mode);
  await close();
  // Its provider's own viewer, in place of the stream by VNC.
  await fixture("win", { stream: "iframe" });
  await enlarge();
  await live("the provider's viewer");
  await shot("win-viewer-enlarged", f, mode);
  await take();
  await until("the viewer driven", `document.querySelector('.lsp-big [data-takeover][data-streaming] iframe')?.contentDocument?.documentElement.dataset.mode === 'takeover'`);
  await shot("win-viewer-enlarged-driving", f, mode);
  await close();
  // Its screenshots, and one enlarged.
  await fixture("win");
  await click(".lsp .lsp-shots");
  await until("the strip", `document.querySelectorAll('.ssp-f').length > 0`, 5_000);
  await shot("win-screenshots", f, mode);
  await click(".ssp-acts .btn");
  await until("the enlarged frame", `!!document.querySelector('.ssp-big')`, 5_000);
  await shot("win-screenshot-enlarged", f, mode);
  await click(".ssp-big-x");
  await click(".ssp-x");
  if (!phone) {
    await click(".lsp .cua-min");
    await shot("win-bar", f, mode);
    await click(".lsp .cua-max");
    // The sidebar away: a mouse's Tile, and the chrome pill in the header.
    await sidebar(true);
    await live("the Tile");
    await shot("win-sidebar-away", f, mode);
    if (!f.finger) {
      await fixture("linux_169");
      await live("the 16:9 Tile");
      await shot("linux_169-tile", f, mode);
      await fixture("sbx_android");
      await live("the phone's Tile");
      await shot("sbx_android-tile", f, mode);
    }
    await sidebar(false);
  } else {
    // The chrome pill under another thread's head, and in the drawer.
    await go(OTHER);
    await shot("win-pill-thread-head", f, mode);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await shot("win-pill-drawer", f, mode);
    await go(HERE_T);
  }
  // Its list, of several.
  await fixture("two_win");
  if (phone) await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
  await settle();
  if (await click(".scp .scp-b")) await shot("two-win-pill-list", f, mode);
  else audit.issues.push(`${f.name}-${mode}: no chrome pill for two desktops`);
  await app.run(`__pill.sessions.clear()`);
}

async function settings(f, mode, ids) {
  const page = async (state, hash, ready) => {
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}${hash}` });
    await until(state, `document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.us-page') && (${ready})`, 30_000);
    await shot(state, f, mode);
  };
  const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
  await page("settings-providers", "#/settings/places/sandboxes", `document.querySelectorAll('.us-page .sbx-chip').length > 2`);
  await page("settings-provider", `#/settings/places/sandboxes/${ids.instabox}`, `!!${row("Supports")} && !!${row("Allow Windows")}`);
  if (await app.run(`/Couldn't load/.test(document.querySelector('.us-page').innerText)`)) audit.issues.push(`${f.name}-${mode}: a list that did not load`);
  await app.run(`(${row("Allow Windows")}?.scrollIntoView({ block: 'center' }), true)`);
  await shot("settings-provider-allow-windows", f, mode);
  await page("settings-add", "#/settings/places/sandboxes/add", `${row("instabox.sh")}?.querySelectorAll('.sbx-chip').length >= 3`);
  await app.run(`([...document.querySelectorAll('.us-page button, .us-page a')].find((b) => /Attach/.test(b.textContent))?.click(), true)`);
  await until("the plugin's badges", `[...document.querySelectorAll('.sbx-chip')].some((c) => /Screens/.test(c.textContent)) && /Screen Lab/.test(document.body.innerText)`);
  await app.run(`([...document.querySelectorAll('.popt')].find((p) => /Screen Lab/.test(p.textContent))?.scrollIntoView({ block: 'center' }), true)`);
  await shot("settings-attach", f, mode);
}

for (const finger of [false, true]) {
  const group = FRAMES.filter((f) => f.finger === finger);
  if (!group.length) continue;
  since = () => app.said ?? [];
  app = await withHubEnv({ PILL_HUB_FEATURES: "sandbox_screens" }, () => openApp({ listen: true, ...(finger ? { chrome: FINGER } : { hover: true }) }));
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: EMPTY_LISTS });
  WORK = { id: "", at: 0 };
  const sandboxes = () => rows(app.hub, "workspace")[0].sandbox_providers;
  for (const a of [{ plugin: "instabox.sh", key: "ibk_demo_0123456789abcdef" }, { plugin: "daytona.io", key: "dtn_demo_0123456789abcdef0123456789ab" }]) cmd(app.hub, "sandbox_provider.add", { kind: "integrated", ...a });
  const ids = { instabox: sandboxes().find((p) => p.plugin === "instabox.sh").id };
  cmd(app.hub, "sandbox_provider.update", { provider: ids.instabox, allow_windows: true });
  mkdirSync(join(app.hub, "plugins", "screen-lab"), { recursive: true });
  writeFileSync(join(app.hub, "plugins", "screen-lab", "pill-plugin.json"), J({ spec: 2, id: "dev.example.screen-lab", name: "Screen Lab", version: "0.4.0", kind: "sandbox", run: { command: "pill-sandbox-screen-lab" }, resources: { windows: { sizes: [{ name: "default", vcpu: 4, ram_gb: 8 }, { name: "large", vcpu: 8, ram_gb: 16 }] }, android: {} }, capabilities: { screen: true } }));
  for (const mode of MODES) {
    for (const f of group) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger && f.width <= 600 });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}` });
      await until("the app", `typeof __pill !== 'undefined' && !!__pill.sessions && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      if (!HERE_T || !rows(app.hub, "thread").some((t) => t.id === HERE_T)) {
        HERE_T = await made("Check the ledger's export");
        OTHER = await made("Printer drivers on a clean image");
      }
      await go(HERE_T);
      await preview(f, mode);
      if (f.all) await settings(f, mode, ids);
    }
  }
  await app.close();
}

writeFileSync(join(OUT, "audit.json"), `${JSON.stringify(audit, null, 1)}\n`);
console.log(`shots: ${n} in ${OUT}; issues: ${audit.issues.length}; notes: ${audit.notes.length}`);
for (const i of audit.issues) console.log(`ISSUE ${i}`);
for (const i of audit.notes) console.log(`NOTE ${i}`);
process.exit(audit.issues.length ? 1 : 0);
