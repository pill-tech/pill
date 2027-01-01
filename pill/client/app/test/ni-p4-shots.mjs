#!/usr/bin/env node
// NI-P4's contact sheet (waves/active #32330, Lane A; UI Quality Gate, layer 3): a metered session's chrome pill, live
// preview and screenshot strip, drawn by the built app against the demo hub with the sessions stood in by
// `src/demo/sessionFixtures.ts` (`__pill.sessions`), in Dark (ink) and Light (paper), at Desktop (1440x900 and
// 1920x1080, a mouse; with the sidebar away both leave a computer use Tile its 1264px of pane beside the 768 column),
// Tablet (834x1194 and 1194x834, a finger) and Phone (390x844 and 844x390, a finger). Each frame is measured in the page
// too: one chrome pill at most and the one expected, nothing of NI-P4's within 8px of the viewport's sides or sideways
// scroll, a finger's targets 44px tall and a mouse's at least 28px, a dragged Tile 8px inside its pane, and none of the
// retired words (a mid-dot, AppDrop, "Node", "Needs you"). Computer use's preview beside a session's bar keeps 8px
// between them in the slot row, and the bar takes no more room than `liveBarH` counts (Review 1 M4); a stop kept for a
// machine that is away (`stopWaits`) draws its wait line 8px under the fold's line, no taller than `FOLD_WAIT`. Computer
// use alone says Reconnecting and Offline on its card, bar, enlarged view and fold, every pill seen on its ground (the
// Tile's, on the picture it lies over, and a click on it opens that picture), and its fold keeps the pill clear of
// Detach and the stop down to a 320px phone. The findings go to `audit.json` beside the PNGs; any is a failure (exit 1).
//
//   CHROME=/path/to/chrome node test/ni-p4-shots.mjs [--out test/ni-p4-shots] [--frames desk,desk-1920,tab-p,tab-l,phone-p,phone-l] [--modes ink,paper]

import { mkdirSync, writeFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, saidSince } from "./browser.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
// The stand-in node says it runs computer use (set before the demo starts, which hands its environment on): a seeded
// thread can hold its desktop, for computer use's preview beside a metered session's (`/__demo/cua-hold`).
process.env.PILL_STAND_IN_CUA = "1";
const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = resolve(flag("out", join(HERE, "ni-p4-shots")));
const ONLY_FRAMES = flag("frames", "desk,desk-1920,tab-p,tab-l,phone-p,phone-l").split(",");
const MODES = flag("modes", "ink,paper").split(",");
mkdirSync(OUT, { recursive: true });
const J = JSON.stringify;
/** The room computer use's fold counts for a waiting stop's line (`FOLD_WAIT`, `src/thread/cua.ts`). */
const FOLD_WAIT = 40;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const FRAMES = [
  // Both desktops hold the Tile with the sidebar away (TILE_PANE, 1264px of pane beside the 768 column, #52462): its drag,
  // clamp and dock are measured here, and a Tile missing is a failure, never a note (#45964 Review 1 P2-3).
  { name: "desk", width: 1440, height: 900, finger: false, tile: true },
  { name: "desk-1920", width: 1920, height: 1080, finger: false, tile: true },
  { name: "tab-p", width: 834, height: 1194, finger: true },
  { name: "tab-l", width: 1194, height: 834, finger: true },
  { name: "phone-p", width: 390, height: 844, finger: true },
  { name: "phone-l", width: 844, height: 390, finger: true },
].filter((f) => ONLY_FRAMES.includes(f.name));

// A mouse for the desktop; a finger for the tablet and the phone: Chrome launched as a touch screen, so `(pointer:
// coarse)` holds (touch emulation alone leaves the media query on the mouse).
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const audit = { shots: [], issues: [], notes: [] };
let app;
let base = "";

/** Two threads of Home: the one on screen, and one the other sessions run in. */
async function made(title) {
  const r = await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(title)}, harness: "claude-code" }).answer`);
  if (!r?.ok) throw new Error(`thread.create: ${J(r)}`);
  return r.output.row.id;
}
/** A 480x300 PNG of a made-up window, for computer use's live frames. */
function framePng(w = 480, h = 300) {
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) {
    const row = y * (w * 3 + 1);
    for (let x = 0; x < w; x++) raw.set(y < 24 ? [214, 218, 226] : x < 110 ? [226, 230, 237] : (y - 24) % 32 < 20 && x > 130 ? [92, 124, 250] : [236, 239, 244], row + 1 + x * 3);
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]).toString("base64");
}
const CUA_FRAME = framePng();
async function cuaHold(thread) {
  const r = await fetch(`http://127.0.0.1:${app.port}/__demo/cua-hold`, { method: "POST", body: J(thread ? { thread, png_base64: CUA_FRAME, width: 480, height: 300, every_ms: 500 } : {}) });
  return (await r.json().catch(() => ({}))).ok === true;
}

let HERE_T = "";
let OTHER_T = "";

async function frame(f, mode) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger && f.width <= 600 });
  if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Page.navigate", { url: `${base}${mode === "paper" ? "?mode=paper" : ""}` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.sessions && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}
const settle = async () => {
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
  await sleep(350);
};
const go = async (screen) => {
  await app.run(`__pill.go({ project: null, screen: ${J(screen)} })`);
  await settle();
};
const openThread = async (id) => {
  await go({ kind: "thread", id });
  await app.until(`!!document.querySelector('#th-title')`, 15_000);
};
const fixture = (name, more = {}) => app.run(`__pill.sessions.fixture(${J(name)}, ${J({ thread: HERE_T, other: OTHER_T, frames: 12, ...more })}).then((r) => r.sessions.length)`);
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

/** NI-P4's surfaces, measured as drawn: the findings for this shot. */
const MEASURE = (expectPills, finger) => `(() => {
  const issues = [];
  const vw = document.documentElement.clientWidth, vh = innerHeight;
  const shown = (el) => { const r = el.getBoundingClientRect(); const cs = getComputedStyle(el); return r.width > 0 && r.height > 0 && cs.visibility !== 'hidden' && el.checkVisibility?.({ visibilityProperty: true }) !== false; };
  // A preview's pill, seen: one a rule hides (unpainted, or clear) says nothing to anyone.
  const seen = (el) => shown(el) && el.checkVisibility?.({ opacityProperty: true }) !== false;
  const pills = [...document.querySelectorAll('.scp')].filter(shown);
  if (pills.length > 1) issues.push('chrome pill drawn ' + pills.length + ' times');
  if (${J(expectPills)} !== null && pills.length !== ${J(expectPills)}) issues.push('chrome pills: ' + pills.length + ', wanted ' + ${J(expectPills)});
  if (document.documentElement.scrollWidth > vw + 1) issues.push('sideways scroll: ' + document.documentElement.scrollWidth + 'px in ' + vw);
  const surfaces = [...document.querySelectorAll('.scp, .lsp, .ssp, .ssp-big, .scp-pop, .cua-pv, .cua-big')].filter(shown);
  for (const s of surfaces) {
    const r = s.getBoundingClientRect();
    const name = s.className.toString().split(' ').slice(0, 3).join('.');
    // The side region and the fold run to the pane's edge by design: their contents keep the gutter.
    // The enlarged view lies across its pane from edge to edge, as computer use's does (.cua-big).
    const edgeToEdge = s.matches('.ssp, .cua-fold, .cua-big, .th>.scp[data-at="thread"], .sh>.scp');
    if (!edgeToEdge && (r.left < 8 - 0.5 || vw - r.right < 8 - 0.5)) issues.push(name + ' within 8px of the side: ' + Math.round(r.left) + '/' + Math.round(vw - r.right));
    if (r.right > vw + 0.5 || r.left < -0.5) issues.push(name + ' past the viewport');
    for (const b of s.querySelectorAll('button, a[href], [role="option"], [role="radio"]')) {
      if (!shown(b) || b.closest('[inert]')) continue;
      const h = b.getBoundingClientRect().height;
      const least = ${finger ? 44 : 28};
      if (h + 0.5 < least) issues.push(name + ' target ' + (b.getAttribute('aria-label') || b.textContent.trim()).slice(0, 40) + ' ' + Math.round(h) + 'px tall');
    }
    // A session's bar is one row: its actions never wrap under its head.
    if (s.matches('.cua-bar.lsp')) {
      const rows = new Set([...s.querySelectorAll(':scope > .btn, :scope > .ib')].filter(shown).map((b) => Math.round(b.getBoundingClientRect().top / 4)));
      if (rows.size > 1) issues.push(name + ' bar wraps onto ' + rows.size + ' rows');
    }
    // A label on one line: "Screenshots (12)" never breaks under its count.
    for (const t of s.querySelectorAll('.lsp-shots-t')) {
      const lines = new Set([...t.getClientRects()].map((r) => Math.round(r.top))).size;
      if (shown(t) && lines > 1) issues.push(name + ' Screenshots label wraps onto ' + lines + ' lines');
    }
    const text = s.innerText || '';
    if (/[·•]/.test(text)) issues.push(name + ' says a mid-dot');
    if (/app\\s*-?\\s*drop/i.test(text)) issues.push(name + ' says AppDrop');
    if (/\\bNode\\b|Needs you/.test(text)) issues.push(name + ' says a retired word');
  }
  // A dragged Tile: inside its pane, 8px kept.
  for (const t of document.querySelectorAll('.cua-pv[data-moved]')) {
    const pane = t.closest('.th.pane');
    if (!pane) continue;
    const a = t.getBoundingClientRect(), p = pane.getBoundingClientRect();
    if (a.left < p.left + 8 - 0.5 || a.right > p.right - 8 + 0.5 || a.top < p.top + 8 - 0.5 || a.bottom > p.bottom - 8 + 0.5) issues.push('dragged Tile outside its pane: ' + J([a.left, a.top, a.right, a.bottom].map(Math.round)));
  }
  // A device's stage (#49843, the polish round): its stream stands in the device's own shape, centred and whole on its
  // stage, over its picture edge for edge (no sliver of the one past the other), and is never hidden (a hidden frame
  // stops painting H.264); enlarged, the stage keeps to its head's column.
  const boxes = [];
  for (const w of [...document.querySelectorAll('.lsp-live-wrap[data-device]')].filter(shown)) {
    const at = w.closest('.lsp-big') ? 'enlarged' : w.closest('.cua-fold') ? 'fold' : 'compact';
    const stage = w.closest('.cua-pic') || w.closest('.lsp-stage')?.querySelector('.cua-pic');
    const img = stage?.querySelector('img');
    const r = w.getBoundingClientRect(), s = stage.getBoundingClientRect();
    const ar = parseFloat(getComputedStyle(w).getPropertyValue('--lsp-ar'));
    boxes.push({ at, stage: [s.width, s.height].map(Math.round), device: [r.width, r.height].map(Math.round), ar });
    if (!(Math.abs(r.width / r.height / ar - 1) < 0.01)) issues.push(at + ' device ' + Math.round(r.width) + 'x' + Math.round(r.height) + ' is not in its own shape ' + ar);
    if (r.left - s.left < 5.5 || r.top - s.top < 5.5) issues.push(at + ' device touches its stage');
    if (Math.abs(r.left - s.left - (s.right - r.right)) > 1 || Math.abs(r.top - s.top - (s.bottom - r.bottom)) > 1) issues.push(at + ' device off the centre of its stage');
    if (img) { const p = img.getBoundingClientRect(); if ([p.left - r.left, p.top - r.top, p.right - r.right, p.bottom - r.bottom].some((d) => Math.abs(d) > 0.6)) issues.push(at + ' picture and stream stand apart'); }
    if (w.querySelector('.lsp-frame')?.contentDocument?.documentElement?.dataset.streaming === 'true' && !w.hasAttribute('data-streaming')) issues.push(at + ' stream draws, and the view does not know it');
    if (w.hasAttribute('data-streaming') && img && getComputedStyle(img).opacity !== '0') issues.push(at + ' picture still drawn under a drawing stream');
    for (let el = w.querySelector('.lsp-frame'); el && el !== document.body; el = el.parentElement) { const cs = getComputedStyle(el); if (cs.opacity !== '1' || cs.visibility !== 'visible' || cs.display === 'none') { issues.push(at + ' stream hidden by ' + (el.className || el.tagName)); break; } }
    if (at === 'enlarged') { const h = w.closest('.lsp-big').querySelector(':scope > .cua-hd').getBoundingClientRect(); if (Math.abs(h.left - s.left) > 1 || Math.abs(h.right - s.right) > 1) issues.push('enlarged stage off the column of its head: ' + Math.round(s.left - h.left) + '/' + Math.round(h.right - s.right)); }
  }
  // A filled pill is seen on what it stands on, in either mode: Light's control tone is the ground's own. On, Sound stands
  // clear of the ground and of a pill at rest.
  const px = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const lum = (c) => { px.clearRect(0, 0, 1, 1); px.fillStyle = c; px.fillRect(0, 0, 1, 1); const d = px.getImageData(0, 0, 1, 1).data; const f = (v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return d[3] < 250 ? null : 0.2126 * f(d[0]) + 0.7152 * f(d[1]) + 0.0722 * f(d[2]); };
  const behind = (el) => { for (let e = el.parentElement; e; e = e.parentElement) { const l = lum(getComputedStyle(e).backgroundColor); if (l !== null) return l; } return 1; };
  // The Tile's Reconnecting or Offline lies over the picture, not on the card its head stands on: the picture's own ground,
  // at the strength it is dimmed to, over that card.
  const under = (b) => {
    const pic = b.matches('.cua-pv[data-form="tile"]:not(.lsp)>.cua-hd>.cua-pill') ? b.closest('.cua-pv').querySelector('.cua-pic') : null;
    if (!pic) return behind(b);
    const ground = (el) => { for (let e = el; e; e = e.parentElement) { const c = getComputedStyle(e).backgroundColor; if (lum(c) !== null) return c; } return '#fff'; };
    const card = ground(pic.parentElement), own = ground(pic);
    px.clearRect(0, 0, 1, 1);
    px.fillStyle = card; px.fillRect(0, 0, 1, 1);
    px.globalAlpha = parseFloat(getComputedStyle(pic).opacity); px.fillStyle = own; px.fillRect(0, 0, 1, 1); px.globalAlpha = 1;
    const d = px.getImageData(0, 0, 1, 1).data;
    return lum('rgb(' + d[0] + ',' + d[1] + ',' + d[2] + ')');
  };
  const step = (a, b) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  const tones = {};
  for (const b of [...document.querySelectorAll('.cua .btn, .cua-big .btn, .lsp-sw-b[aria-checked="true"], .cua .cua-pill, .cua-big .cua-pill')].filter(shown)) {
    const l = lum(getComputedStyle(b).backgroundColor), g = under(b);
    const of = l === null ? 1 : step(l, g);
    const name = b.classList.contains('lsp-audio') ? 'Sound ' + (b.getAttribute('aria-pressed') === 'true' ? 'on' : 'off') : b.textContent.trim().replace(/\\s+/g, ' ').slice(0, 24);
    tones[name] = Math.round(of * 100) / 100;
    if (of < 1.08) issues.push(name + ' is not seen on its ground (' + of.toFixed(2) + ':1)');
    if (name === 'Sound on' && of < 1.4) issues.push('Sound on is hardly past a pill at rest (' + of.toFixed(2) + ':1)');
  }
  // The app's name reads beside the pill: computer use's Reconnecting or Offline never cuts it under 80px (or its whole
  // self, if shorter). On the Tile the pill stands inside the picture; on the fold, whole under the name and clear of
  // Detach and the stop, nothing on the line running past it. One drawn but hidden is a finding, never passed over.
  for (const c of [...document.querySelectorAll('.cua:not(.lsp), .cua-big:not(.lsp-big)')].filter(shown)) {
    const pill = c.querySelector('.cua-pill'), word = c.querySelector('.cua-h, .cua-ft>.one:not(.q)');
    const form = c.dataset.form || c.className.toString().split(' ').pop();
    if (form === 'cua-fold') {
      const fh = c.querySelector(':scope>.cua-fh'), fb = fh.querySelector(':scope>.cua-fb');
      for (const e of [c, fh, fb]) if (e.scrollWidth > e.clientWidth) issues.push('cua-fold: .' + e.classList[e.classList.length - 1] + ' runs ' + (e.scrollWidth - e.clientWidth) + 'px past its width');
      for (const b of [...fh.querySelectorAll(':scope>button:not(.cua-fb)')].filter(shown)) {
        const r = b.getBoundingClientRect(), name = b.getAttribute('aria-label') || b.textContent.trim();
        if (r.width < 43.5) issues.push('cua-fold: ' + name + ' ' + Math.round(r.width) + 'px wide');
        for (const e of [fb, pill].filter(Boolean)) { const p = e.getBoundingClientRect(); if (p.width && p.left < r.right - 0.5 && p.right > r.left + 0.5 && p.top < r.bottom && p.bottom > r.top) issues.push('cua-fold: ' + (e === pill ? pill.textContent : 'its name') + ' runs under ' + name); }
      }
    }
    if (!pill) continue;
    if (!seen(pill)) { issues.push(form + ': ' + pill.textContent + ' is drawn hidden'); continue; }
    if (!word) continue;
    const look = getComputedStyle(pill);
    if (parseFloat(look.borderTopLeftRadius) * 2 < pill.getBoundingClientRect().height || parseFloat(look.borderTopWidth) || look.boxShadow !== 'none') issues.push(form + ': ' + pill.textContent + ' is not a flat pill');
    const p = pill.getBoundingClientRect(), w = word.getBoundingClientRect();
    if (w.width + 1 < Math.min(word.scrollWidth, 80)) issues.push(form + ': ' + pill.textContent + ' cuts the app name to ' + Math.round(w.width) + 'px of ' + word.scrollWidth);
    if (pill.scrollWidth > pill.clientWidth + 1) issues.push(form + ': ' + pill.textContent + ' is cut');
    const on = form === 'tile' ? c.querySelector('.cua-pic') : form === 'cua-fold' ? c.querySelector('.cua-fb') : null;
    if (on) { const r = on.getBoundingClientRect(); if (p.left < r.left - 0.5 || p.right > r.right + 0.5 || p.top < r.top - 0.5 || p.bottom > r.bottom + 0.5) issues.push(form + ': ' + pill.textContent + ' stands out of its place'); }
    if (form === 'cua-fold' && p.top < w.bottom - 0.5) issues.push('cua-fold: ' + pill.textContent + ' over the app name');
  }
  // The phone's fold (#41005): its line keeps 8px inside its rule above and below, centred, never flush on the rule (a
  // 44px "Screenshots" or "Stop" on a finger); opened, the first part keeps 8px under the line and the last 12px over the
  // rule. A session's bar under computer use's fold keeps 8px under its rule and the page's gutters.
  for (const f of [...document.querySelectorAll('.cua-fold')].filter(shown)) {
    const r = f.getBoundingClientRect(), cs = getComputedStyle(f);
    const top = r.top + (parseFloat(cs.borderTopWidth) || 0), floor = r.bottom - (parseFloat(cs.borderBottomWidth) || 0);
    const open = f.hasAttribute('data-open');
    const name = (f.classList.contains('lsp') ? 'session fold' : 'computer use fold') + (open ? ' (open)' : '');
    const fh = f.querySelector(':scope > .cua-fh');
    const ctrls = fh ? [...fh.querySelectorAll('button, .cua-pill')].filter(shown).map((c) => c.getBoundingClientRect()) : [];
    if (!ctrls.length) { issues.push(name + ': no controls on its line'); continue; }
    const cTop = Math.min(...ctrls.map((c) => c.top)), cBottom = Math.max(...ctrls.map((c) => c.bottom));
    const topGap = cTop - top;
    if (topGap < 7.5) issues.push(name + ': its line ' + topGap.toFixed(1) + 'px under its top edge');
    const after = [...f.children].filter((c) => c !== fh && shown(c));
    const lastBottom = Math.max(cBottom, ...after.map((c) => c.getBoundingClientRect().bottom));
    const bottomGap = floor - lastBottom;
    if (!open) {
      if (bottomGap < 7.5) issues.push(name + ': ' + bottomGap.toFixed(1) + 'px over its rule');
      if (Math.abs(topGap - bottomGap) > 1.5) issues.push(name + ': its line off centre, ' + topGap.toFixed(1) + 'px above and ' + bottomGap.toFixed(1) + 'px below');
    } else {
      if (bottomGap < 11.5) issues.push(name + ': its last part ' + bottomGap.toFixed(1) + 'px over its rule');
      if (after.length) {
        const under = after[0].getBoundingClientRect().top - cBottom;
        if (under < 7.5) issues.push(name + ': its first part ' + under.toFixed(1) + 'px under its line');
      }
    }
    const bar = f.nextElementSibling;
    if (bar && bar.matches('.cua-bar.lsp') && shown(bar) && f.parentElement && f.parentElement.matches('.phn .th>.th-slot')) {
      const b = bar.getBoundingClientRect(), slot = f.parentElement.getBoundingClientRect();
      if (b.top - r.bottom < 7.5) issues.push('session bar ' + (b.top - r.bottom).toFixed(1) + 'px under the fold rule');
      if (b.left - slot.left < 15.5 || slot.right - b.right < 15.5) issues.push('session bar off the page gutters: ' + Math.round(b.left - slot.left) + '/' + Math.round(slot.right - b.right));
    }
  }
  // A waiting stop in computer use's fold (Review 1 M2, #41005): its line 8px under the fold's line (\`.cua-fold
  // .cua-wait{margin-top:8px}\`), and no taller than the room the fold's rule counts for it (\`FOLD_WAIT\`, 40px).
  let foldWait = null;
  for (const f of [...document.querySelectorAll('.cua-fold:not(.lsp)')].filter(shown)) {
    const w = f.querySelector(':scope > .cua-wait');
    const fh = f.querySelector(':scope > .cua-fh');
    if (!w || !fh || !shown(w)) continue;
    const line = fh.getBoundingClientRect(), r = w.getBoundingClientRect();
    foldWait = Math.round((r.bottom - line.bottom) * 10) / 10;
    if (r.top - line.bottom < 7.5) issues.push('computer use fold: its wait line ' + (r.top - line.bottom).toFixed(1) + 'px under its line');
    if (r.bottom - line.bottom > ${FOLD_WAIT} + 0.5) issues.push('computer use fold: its wait line takes ' + (r.bottom - line.bottom).toFixed(1) + 'px, the fold counts ' + ${FOLD_WAIT});
  }
  // The slot row (#42152): what stands in its flow (never the Tile or the enlarged view, out of it) keeps 8px between
  // each part and, past the phone, 8px inside the row's edges; a session's bar under computer use's preview takes no
  // more than the room the preview counts for it (\`liveBarH\`: 68px on the phone, 60px to a finger, 48px to a mouse).
  let liveBar = null;
  let tileBar = null;
  for (const slot of [...document.querySelectorAll('.th>.th-slot')].filter(shown)) {
    const kids = [...slot.children].filter((c) => shown(c) && getComputedStyle(c).position !== 'absolute');
    const onPhone = !!slot.closest('.phn');
    const sr = slot.getBoundingClientRect();
    if (!onPhone && kids.length) {
      const first = kids[0].getBoundingClientRect(), last = kids[kids.length - 1].getBoundingClientRect();
      if (first.top - sr.top < 7.5) issues.push('slot row: its first part ' + (first.top - sr.top).toFixed(1) + 'px under its top');
      if (sr.bottom - last.bottom < 7.5) issues.push('slot row: its last part ' + (sr.bottom - last.bottom).toFixed(1) + 'px over its bottom');
    }
    for (let i = 1; i < kids.length; i++) {
      const gap = kids[i].getBoundingClientRect().top - kids[i - 1].getBoundingClientRect().bottom;
      if (gap < 7.5) issues.push('slot row: ' + kids[i].className.toString().split(' ').slice(0, 3).join('.') + ' ' + gap.toFixed(1) + 'px under ' + kids[i - 1].className.toString().split(' ').slice(0, 3).join('.'));
    }
    const bar = kids.find((c) => c.matches('.cua-bar.lsp'));
    const above = bar && kids[kids.indexOf(bar) - 1];
    if (bar && above && above.matches('.cua:not(.lsp)')) {
      const b = bar.getBoundingClientRect(), cs = getComputedStyle(bar);
      const counted = onPhone ? 68 : matchMedia('(pointer: coarse)').matches ? 60 : 48;
      liveBar = Math.round((b.bottom + (onPhone ? parseFloat(cs.marginBottom) || 0 : 0) - above.getBoundingClientRect().bottom) * 10) / 10;
      if (liveBar > counted + 0.5) issues.push('session bar takes ' + liveBar + 'px under computer use, its preview counts ' + counted);
    }
    // The Tile beside a session's bar (Review 1 P2-1): out of flow, so the bar alone keeps the row's 8px above and
    // below (checked above); the Tile's top is the bar's (both 8px under the row's top), and it stands beside the bar,
    // never over it.
    const tile = slot.querySelector(':scope > .cua-pv[data-form="tile"]:not(.lsp):not([data-moved])');
    const tbar = slot.querySelector(':scope > .cua-bar.lsp');
    if (tile && tbar && shown(tile) && shown(tbar)) {
      const t = tile.getBoundingClientRect(), b = tbar.getBoundingClientRect();
      const rtl = getComputedStyle(slot).direction === 'rtl';
      tileBar = { top: Math.round((t.top - b.top) * 10) / 10, pad: Math.round((b.top - sr.top) * 10) / 10, foot: Math.round((sr.bottom - b.bottom) * 10) / 10 };
      if (Math.abs(t.top - b.top) > 0.5) issues.push('Tile ' + (t.top - b.top).toFixed(1) + 'px off the top of the session bar');
      if (rtl ? t.right > b.left + 0.5 : t.left < b.right - 0.5) issues.push('Tile over the session bar: ' + (rtl ? t.right - b.left : b.right - t.left).toFixed(1) + 'px');
    }
  }
  const facts = {
    boxes,
    tones,
    foldWait,
    liveBar,
    tileBar,
    tile: !!document.querySelector('.th.pane .cua-pv[data-form="tile"]:not(.lsp)'),
    cuaWait: !!document.querySelector('.th.pane .cua:not(.lsp) .cua-wait'),
    cuaFoldOpen: !!document.querySelector('.cua-fold:not(.lsp)[data-open]'),
    pills: pills.map((p) => ({ at: p.dataset.at, text: p.innerText.replace(/\\s+/g, ' ').trim() })),
    preview: (() => { const p = [...document.querySelectorAll('.lsp')].find(shown); return p ? { form: p.dataset.form || (p.classList.contains('cua-fold') ? 'fold' : p.classList.contains('cua-bar') ? 'bar' : ''), moved: p.hasAttribute('data-moved') } : null; })(),
    strip: !!document.querySelector('.ssp'),
    foldOpen: !!document.querySelector('.lsp.cua-fold[data-open]'),
    failed: !!document.querySelector('.lsp-failed, .scp-f'),
    failedStop: (() => { const b = document.querySelector('.lsp .cua-stop'); return b ? b.getAttribute('aria-disabled') !== 'true' : null; })(),
    cua: !!document.querySelector('.th.pane .cua:not(.lsp)'),
    // Computer use's own preview: its form, and its pill's word wherever it is drawn (the enlarged view over it, first).
    cuaForm: (() => { const c = document.querySelector('.th.pane .cua:not(.lsp)'); return c ? c.dataset.form || (c.classList.contains('cua-fold') ? 'fold' : 'bar') : null; })(),
    cuaBig: !!document.querySelector('.cua-big:not(.lsp-big)'),
    cuaPill: [...document.querySelectorAll('.cua-big:not(.lsp-big) .cua-pill'), ...document.querySelectorAll('.th.pane .cua:not(.lsp) .cua-pill')].find(seen)?.textContent ?? null,
    frames: document.querySelectorAll('.ssp-f').length,
    sbOff: document.querySelector('.scr.app')?.classList.contains('sb-off') ?? false,
    // A cloud browser's live view (#44671): the frames drawn, each one's mode as its page says it (the stand-in's page
    // is this origin's), whether every watched one is inert, and Take over pressed and focused.
    liveFrames: [...document.querySelectorAll('.lsp-frame')].filter(shown).length,
    liveModes: [...document.querySelectorAll('.lsp-frame')].filter(shown).map((f) => { try { return f.contentDocument?.documentElement?.dataset.mode ?? ''; } catch { return 'cross-origin'; } }),
    watchInert: [...document.querySelectorAll('.lsp-frame')].filter(shown).every((f) => f.closest('[data-takeover]') ? !f.closest('[inert]') : !!f.closest('[inert]')),
    takeover: !!document.querySelector('.lsp-takeover[data-taken]'),
    // A simulator's stream (#49843): its sound pill's state, the device's way up, the viewer's own params, its drawing.
    sound: document.querySelector('.lsp-big .lsp-audio')?.getAttribute('aria-pressed') ?? null,
    orientation: document.querySelector('.lsp-big .cua-pic[data-orientation]')?.dataset.orientation ?? null,
    deviceParams: (() => { const fr = [...document.querySelectorAll('.lsp-frame')].find((x) => x.getClientRects().length); try { return fr?.contentDocument?.documentElement?.dataset.params ?? null; } catch { return null; } })(),
    streaming: !!document.querySelector('.lsp-live-wrap[data-streaming]'),
    takeoverFocused: document.activeElement?.classList?.contains('lsp-frame') === true && !!document.activeElement.closest('[data-takeover]'),
    big: !!document.querySelector('.lsp-big'),
    pointer: matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine',
  };
  function J(x) { return JSON.stringify(x); }
  return { issues, facts };
})()`;

let n = 0;
/** What the page said since the last shot: an uncaught exception or a console error is a finding; the browser's own log (a resource that did not load) is a note. */
const allSaid = () => app.said ?? [];
let sinceLast = allSaid;
function pageSaid() {
  const now = sinceLast();
  sinceLast = saidSince(allSaid());
  const errors = now.filter((x) => x.level === "error");
  return { issues: errors.filter((x) => !/^\[(network|intervention|violation)\]/.test(x.text)).map((x) => `page error: ${x.text.slice(0, 200)}`), notes: errors.filter((x) => /^\[(network|intervention|violation)\]/.test(x.text)).map((x) => x.text.slice(0, 200)) };
}

async function shot(state, f, mode, { pills = null, want = null } = {}) {
  await settle();
  const m = await app.run(MEASURE(pills, f.finger));
  const heard = pageSaid();
  m.issues.push(...heard.issues);
  for (const note of heard.notes) audit.notes.push(`${state}-${f.name}-${mode}: ${note}`);
  const file = `${String(++n).padStart(3, "0")}-${state}-${f.name}-${mode}.png`;
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(OUT, file), Buffer.from(g.data, "base64"));
  const issues = [...m.issues];
  if (want) for (const [k, v] of Object.entries(want)) if (J(k === "form" ? m.facts.preview?.form : k === "moved" ? m.facts.preview?.moved : m.facts[k]) !== J(v)) issues.push(`${k}: ${J(k === "form" ? m.facts.preview?.form : k === "moved" ? m.facts.preview?.moved : m.facts[k])}, wanted ${J(v)}`);
  audit.shots.push({ file, state, viewport: `${f.width}x${f.height}`, mode, ...m.facts, issues });
  for (const i of issues) audit.issues.push(`${file}: ${i}`);
  console.log(`shot ${file}${issues.length ? `  ISSUES ${issues.join("; ")}` : ""}`);
}

/** Drags the Tile by its head with the mouse, then measures it inside the pane. */
async function drag(dx, dy) {
  const at = await app.run(`(() => { const h = document.querySelector('.lsp[data-form="tile"] .cua-hd .cua-h'); if (!h) return null; const r = h.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`);
  if (!at) return false;
  const mouse = (type, x, y, buttons) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons, clickCount: 1, pointerType: "mouse" });
  await mouse("mouseMoved", at.x, at.y, 0);
  await mouse("mousePressed", at.x, at.y, 1);
  for (let i = 1; i <= 8; i++) await mouse("mouseMoved", at.x + (dx * i) / 8, at.y + (dy * i) / 8, 1);
  await mouse("mouseReleased", at.x + dx, at.y + dy, 0);
  await settle();
  return true;
}

/**
 * The page's line as every screen hears it (`status`, `src/sync.ts`): `dialling` or `offline` said in place of the real
 * one, which stays up (computer use's frames still come), until `null` puts the real one back. The listeners are the
 * page's own, told through their set's iterator, so one that comes or goes meanwhile is kept or let go as ever.
 */
const lineSays = (word) =>
  app.run(`(() => {
    const p = __pill.the(), heard = p.statusListeners, word = ${J(word)};
    delete heard[Symbol.iterator];
    if (word) heard[Symbol.iterator] = function* () { for (const fn of Set.prototype.values.call(this)) yield (s) => fn({ ...s, line: word }); };
    for (const fn of [...heard]) fn(p.status);
    return true;
  })()`);

/** A phone as narrow as they come, held upright: the first iPhone SE's screen. */
const NARROW = { name: "phone-n", width: 320, height: 568, finger: true };

/** The Tile's pill never takes a click (`pointer-events: none`): one at its centre, by the mouse, opens the picture under it. */
async function clickThrough(at, word) {
  const BIG = `!!document.querySelector('.cua-big:not(.lsp-big)[style]')`;
  const p = await app.run(`(() => {
    const el = document.querySelector('.th.pane .cua-pv[data-form="tile"]:not(.lsp)>.cua-hd>.cua-pill');
    if (!el) return null;
    const r = el.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2, hit = document.elementFromPoint(x, y);
    return { x, y, open: !!hit?.closest('.cua-pv[data-form="tile"]:not(.lsp)>.cua-open'), hit: hit?.className?.toString() ?? '' };
  })()`);
  if (!p) return void audit.issues.push(`${at}: no ${word} on the Tile to click`);
  if (!p.open) audit.issues.push(`${at}: ${word} on the Tile lies over ${J(p.hit)}, not the picture's button`);
  const mouse = (type, buttons) => app.send("Input.dispatchMouseEvent", { type, x: p.x, y: p.y, button: type === "mouseMoved" ? "none" : "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1, pointerType: "mouse" });
  await mouse("mouseMoved", 0);
  await mouse("mousePressed", 1);
  await mouse("mouseReleased", 0);
  if (!(await app.until(BIG, 5_000).then(() => true, () => false))) return void audit.issues.push(`${at}: a click on the Tile's ${word} did not open its picture`);
  await click(".cua-big:not(.lsp-big) .cua-big-x");
  await app.until(`!document.querySelector('.cua-big:not(.lsp-big)') && !!document.querySelector('.th.pane .cua-pv[data-form="tile"]:not(.lsp):not([inert])')`, 5_000).catch(() => audit.issues.push(`${at}: the picture opened through the Tile's ${word} did not close`));
  await settle();
}

/**
 * Computer use's preview alone, no session beside it: its card, its bar and its enlarged view (a phone's fold, closed and
 * open), with the pill it says when the line is lost, Reconnecting or Offline. Every pill and button is seen on what it
 * stands on (`tones`), in Light as in Dark.
 */
async function cuaAlone(f, mode, phone) {
  const at = `${f.name}-${mode}`;
  await app.run(`__pill.sessions.clear()`);
  await app.until(`!document.querySelector('.lsp') && !!document.querySelector('.th.pane .cua:not(.lsp)')`, 10_000).catch(() => audit.issues.push(`${at}: computer use's preview never stood alone`));
  const says = async (word) => {
    await lineSays(word);
    const pill = word === "dialling" ? "Reconnecting" : word === "offline" ? "Offline" : null;
    await app.until(`(document.querySelector('.th.pane .cua:not(.lsp) .cua-pill')?.textContent ?? null) === ${J(pill)}`, 5_000).catch(() => audit.issues.push(`${at}: computer use's preview did not say ${pill}`));
    return pill;
  };
  const snap = (state, want) => shot(state, f, mode, { pills: 0, want: { preview: null, cua: true, ...want } });
  try {
    if (phone) {
      const isOpen = () => app.run(`!!document.querySelector('.cua-fold:not(.lsp)[data-open]')`);
      const press = async () => void ((await click(".cua-fold:not(.lsp) .cua-fb")), await settle());
      if (await isOpen()) await press();
      await snap("cua-fold-closed-offline", { cuaForm: "fold", cuaFoldOpen: false, cuaPill: await says("offline") });
      await snap("cua-fold-closed-reconnecting", { cuaForm: "fold", cuaFoldOpen: false, cuaPill: await says("dialling") });
      if (f.name === "phone-p") {
        // Narrower phones, closed: every width down to 320 measured (where the line's own rule for them starts among
        // them), and 320 drawn. Put back to this frame after.
        const sized = async (w) => {
          await app.send("Emulation.setDeviceMetricsOverride", { width: w.width, height: w.height, deviceScaleFactor: 0, mobile: true });
          await app.until(`innerWidth === ${w.width}`, 5_000).catch(() => audit.issues.push(`${at}: the phone did not take ${w.width}px`));
          await settle();
        };
        for (const [word, line] of [["Offline", "offline"], ["Reconnecting", "dialling"]]) {
          await says(line);
          for (let width = 384; width > NARROW.width; width -= 8) {
            await sized({ ...NARROW, width });
            for (const i of (await app.run(MEASURE(0, true))).issues) audit.issues.push(`${at} at ${width}px, ${word}: ${i}`);
          }
          await sized(NARROW);
          await shot(`cua-fold-closed-${word.toLowerCase()}`, NARROW, mode, { pills: 0, want: { preview: null, cua: true, cuaForm: "fold", cuaFoldOpen: false, cuaPill: word } });
        }
        await sized(f);
      }
      await press();
      if (await isOpen()) {
        await snap("cua-fold-open-reconnecting", { cuaForm: "fold", cuaFoldOpen: true, cuaPill: "Reconnecting" });
        await snap("cua-fold-open-offline", { cuaForm: "fold", cuaFoldOpen: true, cuaPill: await says("offline") });
        await press();
      } else (f.height >= f.width ? audit.issues : audit.notes).push(`${at}: computer use's fold, alone, stays closed`);
      return;
    }
    await snap("cua-card", { cuaPill: null });
    await snap("cua-card-reconnecting", { cuaPill: await says("dialling") });
    if (f.tile) {
      if (await setSidebar(true)) {
        await app.until(`!!document.querySelector('.th.pane .cua-pv[data-form="tile"]:not(.lsp)')`, 10_000).catch(() => {});
        await snap("cua-tile-reconnecting", { cuaForm: "tile", cuaPill: "Reconnecting" });
        await clickThrough(at, "Reconnecting");
        await snap("cua-tile-offline", { cuaForm: "tile", cuaPill: await says("offline") });
        await clickThrough(at, "Offline");
        await says("dialling");
      } else audit.issues.push(`${at}: the sidebar did not fold away for computer use's Tile`);
      await setSidebar(false);
    }
    if (await click(".cua-pv:not(.lsp) .cua-min")) {
      await settle();
      await snap("cua-bar-offline", { cuaForm: "bar", cuaPill: await says("offline") });
      await click(".cua-bar:not(.lsp) .cua-max");
      await settle();
    } else audit.issues.push(`${at}: computer use's preview has no Minimize`);
    if (await click(".cua-pv:not(.lsp) .cua-open")) {
      await app.until(`!!document.querySelector('.cua-big:not(.lsp-big)[style]')`, 5_000).catch(() => audit.issues.push(`${at}: computer use's preview did not expand`));
      await snap("cua-big-offline", { cuaBig: true, cuaPill: await says("offline") });
      await snap("cua-big-reconnecting", { cuaBig: true, cuaPill: await says("dialling") });
      await click(".cua-big:not(.lsp-big) .cua-big-x");
      await settle();
    } else audit.issues.push(`${at}: computer use's preview does not expand`);
  } finally {
    await lineSays(null);
    await settle();
  }
}

for (const group of [FRAMES.filter((f) => !f.finger), FRAMES.filter((f) => f.finger)]) {
  if (!group.length) continue;
  const finger = group[0].finger;
  // `listen`: what the page says (console, uncaught exceptions, the browser's log) is kept, and held to no error.
  app = await openApp({ width: group[0].width, height: group[0].height, hover: !finger, scale: 1, chrome: finger ? FINGER : [], listen: true });
  sinceLast = allSaid;
  base = `http://127.0.0.1:${app.port}/`;
  HERE_T = await made("Ship the Expo onboarding flow");
  OTHER_T = await made("Check the US checkout prices");
  await app.until(`!!__pill.the().row('thread', ${J(HERE_T)}) && !!__pill.the().row('thread', ${J(OTHER_T)})`, 15_000);
  const pointer = await app.run(`matchMedia('(pointer: coarse)').matches ? 'coarse' : 'fine'`);
  if (pointer !== (finger ? "coarse" : "fine")) audit.issues.push(`the browser's pointer is ${pointer}, wanted ${finger ? "coarse" : "fine"}`);
for (const mode of MODES) {
  for (const f of group) {
    await frame(f, mode);
    // The app's own layout, never a width: a finger on a screen with a phone's short side (844x390 too) is a phone
    // (`phone()`, route.ts), its own sessions in the thread's preview and the strip counting the others'.
    const phone = await app.run(`document.querySelector('.scr.app')?.classList.contains('phn') ?? innerWidth <= 600`);
    const wide = !phone;

    // 1. Run Cloud iOS: the live preview in the thread, the chrome pill in its one place.
    if (wide) await setSidebar(false);
    await openThread(HERE_T);
    await fixture("ios");
    await app.until(`!!document.querySelector('.lsp')`, 10_000).catch(() => audit.notes.push(`${f.name}-${mode}: no live preview`));
    await shot("ios-docked", f, mode, { pills: phone ? 0 : 1 });
    // Its screenshots in the side region (on a phone, from the fold's head: in reach whether the fold opens or not).
    if (await click(".lsp .lsp-shots")) {
      await app.until(`document.querySelectorAll('.ssp-f').length > 0`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: the strip drew no frames`));
      await shot("ios-strip", f, mode, { pills: phone ? 0 : 1, want: { strip: true, frames: 12 } });
      // An older frame picked: Jump to latest offers itself.
      await app.run(`(() => { const o = document.querySelectorAll('.ssp-f'); o[3]?.click(); return true; })()`);
      await shot("ios-strip-picked", f, mode, { pills: phone ? 0 : 1 });
      await click(".ssp-x");
      await settle();
    } else audit.issues.push(`${f.name}-${mode}: no Screenshots button`);
    // The enlarged view (a fold has none: it opens in place).
    if (phone) {
      if (!(await app.run(`!!document.querySelector('.lsp.cua-fold[data-open]')`))) await click(".lsp .cua-fb");
      await shot("ios-fold-open", f, mode, { pills: 0, want: { form: "fold", foldOpen: true } });
    } else if (await click(".lsp .cua-open")) {
      await app.until(`!!document.querySelector('.lsp-big')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no enlarged view`));
      await shot("ios-big", f, mode, { pills: 1 });
      await app.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })), true`);
      await settle();
    }
    // The sidebar put away: the Tile on a desktop, dragged and docked; the pill in the screen's header.
    if (wide) {
      if (await setSidebar(true)) {
        await settle();
        await shot("ios-sidebar-off-head", f, mode, { pills: 1 });
        if (!f.finger) {
          const form = await app.run(`document.querySelector('.lsp')?.dataset.form ?? ''`);
          if (form === "tile") {
            await drag(-520, 240);
            await shot("ios-tile-dragged", f, mode, { pills: 1, want: { moved: true } });
            await drag(-4000, 4000);
            await shot("ios-tile-dragged-clamped", f, mode, { pills: 1, want: { moved: true } });
            await click(".lsp .cua-dock");
            await shot("ios-tile-docked-again", f, mode, { pills: 1, want: { moved: false } });
          } else (f.tile ? audit.issues : audit.notes).push(`${f.name}-${mode}: no Tile with the sidebar away (form ${form})`);
        }
        await setSidebar(false);
      } else (f.tile ? audit.issues : audit.notes).push(`${f.name}-${mode}: the sidebar did not fold away`);
    }

    // 2. Browser Use Cloud in this thread, then an iOS sim here and an Android sim and a browser elsewhere: the popover
    // of several (the paid cloud sessions alone: never a vault, dec_01MABF7QFWH76ANC4TTM7CNTP8).
    await fixture("browser");
    await app.until(`!!document.querySelector('.lsp')`, 10_000).catch(() => {});
    await shot("browser-pip", f, mode, { pills: phone ? 0 : 1 });
    // Its live view framed (#44671): the stand-in's page on this origin (`/__demo/live-browser`) for Browser Use's
    // viewer, watch-only and inert over the newest picture; a phone's fold closed mounts none.
    const liveReady = (n, modes) => app.until(`(() => { const fs = [...document.querySelectorAll('.lsp-frame')].filter((x) => x.getClientRects().length); return fs.length === ${n} && fs.every((x, i) => x.contentDocument?.documentElement?.dataset.mode === ${J(modes)}[i]); })()`, 10_000).catch(() => audit.notes.push(`${f.name}-${mode}: the live view did not draw (${n})`));
    if (phone) {
      // The fold as the member left it (opened for the simulator above): closed first, so a closed fold is measured.
      if (await app.run(`!!document.querySelector('.lsp.cua-fold[data-open]')`)) await click(".lsp .cua-fb");
      await settle();
      await shot("browser-live-pip", f, mode, { pills: 0, want: { form: "fold", foldOpen: false, liveFrames: 0 } });
      await click(".lsp .cua-fb");
      await liveReady(1, ["watch"]);
      await shot("browser-live-fold-open", f, mode, { pills: 0, want: { form: "fold", foldOpen: true, liveFrames: 1, liveModes: ["watch"], watchInert: true } });
      if (await click(".lsp .lsp-expand")) {
        await app.until(`!!document.querySelector('.lsp-big')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: Expand opened no enlarged view`));
        await liveReady(1, ["watch"]);
        await shot("browser-live-fold-expand", f, mode, { pills: 0, want: { big: true, takeover: false, watchInert: true } });
      } else audit.issues.push(`${f.name}-${mode}: no Expand in the opened fold`);
    } else {
      await liveReady(1, ["watch"]);
      await shot("browser-live-pip", f, mode, { pills: 1, want: { liveFrames: 1, liveModes: ["watch"], watchInert: true } });
      if (await click(".lsp .cua-open")) {
        await app.until(`!!document.querySelector('.lsp-big')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no enlarged view`));
        await liveReady(1, ["watch"]);
        await shot("browser-live-big-watch", f, mode, { pills: 1, want: { big: true, takeover: false, liveModes: ["watch"], watchInert: true } });
      } else audit.issues.push(`${f.name}-${mode}: the live preview did not expand`);
    }
    // Taken over: the member's own pointer, keys and paste, the frame focused as it comes; Watch puts it back.
    if (await click(".lsp-big .lsp-takeover")) {
      await app.until(`document.activeElement?.classList?.contains('lsp-frame') && !!document.activeElement.closest('[data-takeover]')`, 5_000).catch(() => audit.issues.push(`${f.name}-${mode}: Take over did not focus the live view`));
      await liveReady(1, ["takeover"]);
      await shot("browser-live-big-takeover", f, mode, { pills: phone ? 0 : 1, want: { big: true, takeover: true, takeoverFocused: true, liveModes: ["takeover"], watchInert: true } });
      // Closed, then opened again: watched, never left taken over.
      await app.run(`(document.querySelector('.lsp-big .cua-big-x')?.click(), true)`);
      await settle();
      const left = await app.run(`!!document.querySelector('.lsp-big') || !!document.querySelector('.lsp-takeover[data-taken]')`);
      if (left) audit.issues.push(`${f.name}-${mode}: Take over outlived its enlarged view`);
    } else audit.issues.push(`${f.name}-${mode}: no Take over in the enlarged view`);
    // Run Cloud's live stream (#49843): the stand-in's device page on this origin (`/__demo/live-device`) for Run Cloud's
    // signed viewer, `embed=1` alone (never Browser Use's switches), drawn at once over the newest picture; its
    // `postMessage` heard from its own frame alone: its stream and orientation, the sound the enlarged view's pill
    // drives, a token that ran out (a fresh viewer asked of the hub, paced) and the session's end (the picture again).
    const foldIs = () => app.run(`!!document.querySelector('.lsp.cua-fold[data-open]')`);
    const deviceReady = (n) => app.until(`(() => { const fs = [...document.querySelectorAll('.lsp-frame')].filter((x) => x.getClientRects().length); return fs.length === ${n} && fs.every((x) => x.contentDocument?.documentElement?.dataset.mode === "device" && x.contentDocument.documentElement.dataset.streaming === "true"); })()`, 10_000).catch(() => audit.notes.push(`${f.name}-${mode}: the device stream did not draw (${n})`));
    const emit = (type) => app.run(`(() => { const fr = [...document.querySelectorAll('.lsp-frame')].find((x) => x.getClientRects().length); if (!fr?.contentWindow?.__emit) return false; fr.contentWindow.__emit(${J(type)}); return true; })()`);
    const turn = (to) => app.run(`(() => { const fr = [...document.querySelectorAll('.lsp-frame')].find((x) => x.getClientRects().length); if (!fr?.contentWindow?.__turn) return false; fr.contentWindow.__turn(${J(to)}); return true; })()`);
    const refreshes = () => app.run(`__pill.sessions.sent().then((s) => s.filter(([n, a]) => n === "integration_session_refresh_live_url" && a.session_id === "ise_01JD00000000000000000000A1").length)`);
    await fixture("ios");
    await settle();
    if (phone) {
      if (await foldIs()) await click(".lsp .cua-fb");
      await settle();
      await shot("ios-live-fold-closed", f, mode, { pills: 0, want: { form: "fold", foldOpen: false, liveFrames: 0 } });
      await click(".lsp .cua-fb");
      await deviceReady(1);
      await shot("ios-live-fold-open", f, mode, { pills: 0, want: { form: "fold", foldOpen: true, liveFrames: 1, liveModes: ["device"], watchInert: true, deviceParams: "embed,platform" } });
      if (!(await click(".lsp .lsp-expand"))) audit.issues.push(`${f.name}-${mode}: no Expand in the opened fold of a simulator`);
    } else {
      await deviceReady(1);
      await shot("ios-live-pip", f, mode, { pills: 1, want: { liveFrames: 1, liveModes: ["device"], watchInert: true, streaming: true, deviceParams: "embed,platform" } });
      if (!(await click(".lsp .cua-open"))) audit.issues.push(`${f.name}-${mode}: the simulator's live preview did not expand`);
    }
    await app.until(`!!document.querySelector('.lsp-big')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no enlarged view of the simulator`));
    await deviceReady(1);
    await shot("ios-live-big-watch", f, mode, { pills: phone ? 0 : 1, want: { big: true, takeover: false, watchInert: true, liveModes: ["device"], sound: "false", orientation: "portrait" } });
    if (await click(".lsp-big .lsp-takeover")) {
      await app.until(`document.activeElement?.classList?.contains('lsp-frame') && !!document.activeElement.closest('[data-takeover]')`, 5_000).catch(() => audit.issues.push(`${f.name}-${mode}: Take over did not focus the simulator's stream`));
      await deviceReady(1);
      // Its sound turned on: told to the viewer's own origin, which says it back.
      if (await click(".lsp-big .lsp-audio")) {
        await app.until(`document.querySelector('.lsp-big .lsp-frame')?.contentDocument?.documentElement?.dataset.muted === "false"`, 5_000).catch(() => audit.issues.push(`${f.name}-${mode}: the viewer was not told to unmute`));
      } else audit.issues.push(`${f.name}-${mode}: no sound pill in the simulator's enlarged view`);
      await shot("ios-live-big-takeover", f, mode, { pills: phone ? 0 : 1, want: { big: true, takeover: true, takeoverFocused: true, watchInert: true, liveModes: ["device"], sound: "true" } });
      // Turned on its side while taken over: the frame takes the device's new shape in place, never loaded anew.
      await app.run(`(document.querySelector('.lsp-big .lsp-frame').contentWindow.__kept = true, true)`);
      await turn("landscape_right");
      await shot("ios-live-big-landscape", f, mode, { pills: phone ? 0 : 1, want: { big: true, takeover: true, orientation: "landscape", sound: "true" } });
      if (!(await app.run(`document.querySelector('.lsp-big .lsp-frame')?.contentWindow?.__kept === true`))) audit.issues.push(`${f.name}-${mode}: turning the device loaded its stream anew`);
      await turn("portrait");
      // A heartbeat of the session's row (the same session said again) while the member writes in the composer: the same
      // frame plays on, Sound still says so, and the keys stay in the composer.
      const typing = await app.run(`(() => { const c = [...document.querySelectorAll('.th.pane textarea, .th.pane [contenteditable="true"]')].find((x) => x.getClientRects().length && !x.closest('.lsp-big')); if (!c) return false; c.focus(); window.__typing = c; return document.activeElement === c; })()`);
      if (!typing) audit.issues.push(`${f.name}-${mode}: no composer to write in beside a simulator taken over`);
      await fixture("ios");
      await settle();
      const beat = await app.run(`(() => { const fr = document.querySelector('.lsp-big .lsp-frame'); return { kept: fr?.contentWindow?.__kept === true, sound: document.querySelector('.lsp-big .lsp-audio')?.getAttribute('aria-pressed'), muted: fr?.contentDocument?.documentElement?.dataset.muted, streaming: !!document.querySelector('.lsp-big .lsp-live-wrap[data-streaming]'), typing: document.activeElement === window.__typing }; })()`);
      if (J(beat) !== J({ kept: true, sound: "true", muted: "false", streaming: true, typing: true })) audit.issues.push(`${f.name}-${mode}: a heartbeat disturbed the simulator taken over: ${J(beat)}`);
      // A token that ran out: a fresh viewer asked of the hub once, never again at once (paced).
      const before = await refreshes();
      await emit("ios-simulator:auth-error");
      await settle();
      await emit("ios-simulator:auth-error");
      await settle();
      const asked = (await refreshes()) - before;
      if (asked !== 1) audit.issues.push(`${f.name}-${mode}: an expired viewer asked for a fresh one ${asked} times, wanted 1`);
      // A message from anywhere but the viewer's own frame is never heard.
      await app.run(`(window.postMessage({ type: "ios-simulator:session-ended" }, location.origin), true)`);
      await settle();
      if (!(await app.run(`!!document.querySelector('.lsp-big .lsp-frame')`))) audit.issues.push(`${f.name}-${mode}: a message from the page itself ended the simulator's stream`);
      // The session ended, as the viewer says: the stream let go, Take over ended, the focus on Close, the picture.
      await emit("ios-simulator:session-ended");
      await app.until(`!document.querySelector('.lsp-frame') && document.activeElement?.classList?.contains('cua-big-x')`, 5_000).catch(() => audit.issues.push(`${f.name}-${mode}: an ended stream did not fall back to the picture with the focus on Close`));
      await shot("ios-live-ended", f, mode, { pills: phone ? 0 : 1, want: { big: true, takeover: false, liveFrames: 0, sound: null } });
      // The hub is asked as it ends, so it ends the session (or gives a new viewer); a read never brings the dead one back.
      if (!(await app.run(`__pill.sessions.sent().then((s) => s.some(([n, a]) => n === "integration_session_refresh_live_url" && a.session_id === "ise_01JD00000000000000000000A1" && a.why === "ended"))`))) audit.issues.push(`${f.name}-${mode}: an ended viewer asked nothing of the hub`);
    } else audit.issues.push(`${f.name}-${mode}: no Take over in the simulator's enlarged view`);
    await app.run(`(document.querySelector('.lsp-big .cua-big-x')?.click(), true)`);
    await settle();
    // An iPad's own shape, upright then on its side: compact, and enlarged with the stream turned as its viewer says.
    await fixture("ipad");
    await settle();
    if (phone && !(await foldIs())) await click(".lsp .cua-fb");
    await deviceReady(1);
    await shot("ipad-live-pip", f, mode, { pills: phone ? 0 : 1, want: { liveFrames: 1, liveModes: ["device"], watchInert: true } });
    if (await click(phone ? ".lsp .lsp-expand" : ".lsp .cua-open")) {
      await app.until(`!!document.querySelector('.lsp-big')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no enlarged view of the iPad`));
      await deviceReady(1);
      await shot("ipad-live-big", f, mode, { pills: phone ? 0 : 1, want: { big: true, orientation: "portrait" } });
      await turn("landscape_left");
      await shot("ipad-live-big-landscape", f, mode, { pills: phone ? 0 : 1, want: { big: true, orientation: "landscape" } });
      await app.run(`(document.querySelector('.lsp-big .cua-big-x')?.click(), true)`);
      await settle();
    } else audit.issues.push(`${f.name}-${mode}: the iPad's live preview did not expand`);
    if (phone && (await foldIs())) await click(".lsp .cua-fb");
    // A page whose policy refused the frame, or a viewer gone: the picture alone, no Take over.
    await fixture("ios", { embed: false });
    await settle();
    if (phone && !(await foldIs())) await click(".lsp .cua-fb");
    await shot("ios-picture-fallback", f, mode, { pills: phone ? 0 : 1, want: { liveFrames: 0 } });
    if (phone && (await foldIs())) await click(".lsp .cua-fb");
    // A simulator and a cloud browser in one thread: the switch between them, each its own live view.
    await fixture("ios_browser");
    await settle();
    if (phone && !(await foldIs())) await click(".lsp .cua-fb");
    // The newest started (the browser) first; switched to the simulator, its own stream in the same place.
    await app.until(`[...document.querySelectorAll('.lsp-frame')].some((x) => x.getClientRects().length && x.contentDocument?.documentElement?.dataset.mode === "watch")`, 10_000).catch(() => audit.notes.push(`${f.name}-${mode}: the browser's live view did not draw beside a simulator`));
    await shot("ios-browser-switch-browser", f, mode, { pills: phone ? 0 : 1, want: { liveFrames: 1, liveModes: ["watch"] } });
    if (await app.run(`(() => { const b = [...document.querySelectorAll('.lsp-sw-b')].find((x) => x.getClientRects().length && x.getAttribute('aria-checked') === 'false'); if (!b) return false; b.click(); return true; })()`)) {
      await deviceReady(1);
      await shot("ios-browser-switch", f, mode, { pills: phone ? 0 : 1, want: { liveFrames: 1, liveModes: ["device"] } });
    } else audit.issues.push(`${f.name}-${mode}: no switch between a simulator and a browser in one thread`);
    if (phone && (await foldIs())) await click(".lsp .cua-fb");
    await fixture("multi");
    await settle();
    if (phone) {
      // The phone's thread: its own session in the fold, the others in the strip under the head.
      await shot("multi-phone-thread-strip", f, mode, { pills: 1 });
      await go({ kind: "none" });
      await app.until(`!!document.querySelector('.sh .scp')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no strip under the drawer's header`));
      await shot("multi-drawer-strip", f, mode, { pills: 1 });
      if (await click(".sh .scp-b")) {
        await app.until(`!!document.querySelector('.scp-pop .scp-row')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no popover`));
        await shot("multi-drawer-popover", f, mode, { pills: 1 });
      }
    } else {
      if (await click(".scp .scp-b")) {
        await app.until(`!!document.querySelector('.scp-pop .scp-row')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no popover`));
        await shot("multi-popover", f, mode, { pills: 1 });
        // Stop the Android sim from the list: Stopping at once.
        await app.run(`(() => { const row = [...document.querySelectorAll('.scp-pop .scp-row')].find((r) => r.innerText.includes('Android')); row?.querySelector('.scp-row-x')?.click(); return !!row; })()`);
        await shot("multi-popover-stopping", f, mode, { pills: 1 });
        await app.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })), true`);
      }
      if (await setSidebar(true)) {
        await fixture("multi");
        await shot("multi-sidebar-off-head", f, mode, { pills: 1 });
        await setSidebar(false);
      }
    }

    // 3. A vault alone: never on the chrome pill (it locks itself per its secret lease); then a stop on its way.
    await openThread(HERE_T);
    await fixture("vault", { stopping: [] });
    await shot("vault-no-pill", f, mode, { pills: 0 });
    await fixture("ios", { stopping: ["run_cloud_ios"] });
    await shot("ios-stopping", f, mode, { pills: phone ? 0 : 1 });
    // A stop the provider did not take: Failed, its Stop pressable again.
    await fixture("ios", { failed: ["run_cloud_ios"] });
    await shot("ios-failed", f, mode, { pills: phone ? 0 : 1, want: { failed: true, failedStop: true } });
    // Pressed again: Stopping at once, the press sent, Failed gone while it is on its way.
    const stopsBefore = await app.run(`__pill.sessions.sent().then((s) => s.length)`);
    if (await click(".lsp .cua-stop")) {
      await app.until(`document.querySelector('.lsp .cua-stop')?.getAttribute('aria-disabled') === 'true'`, 5_000).catch(() => audit.issues.push(`${f.name}-${mode}: a failed stop's Stop did not go on its way`));
      const sentStop = await app.run(`__pill.sessions.sent().then((s) => s.slice(${stopsBefore}).some(([n, a]) => n === "integration.session_stop" && a.session_id === "ise_01JD00000000000000000000A1"))`);
      if (!sentStop) audit.issues.push(`${f.name}-${mode}: a failed stop's Stop sent nothing`);
      await shot("ios-failed-restop", f, mode, { pills: phone ? 0 : 1, want: { failed: false, failedStop: false } });
    } else audit.issues.push(`${f.name}-${mode}: no Stop on a failed stop`);
    if (!phone) {
      await fixture("multi", { failed: ["browser_use_cloud"] });
      await settle();
      if (await click(".scp .scp-b")) {
        await app.until(`!!document.querySelector('.scp-pop .scp-f')`, 5_000).catch(() => audit.notes.push(`${f.name}-${mode}: no Failed in the list`));
        await shot("multi-failed-popover", f, mode, { pills: 1, want: { failed: true } });
        await app.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })), true`);
      }
    }
    // Two live in one thread: the switch between them.
    await fixture("two");
    await settle();
    if (phone) await click(".lsp .cua-fb");
    await shot("two-in-thread-switch", f, mode, { pills: phone ? 0 : 1 });
    // The switch is one tab stop that the arrows move along: a real key, the next one checked and focused.
    const was = await app.run(`(() => { const b = document.querySelector('.lsp-sw-b[aria-checked="true"]'); if (!b) return null; b.focus(); return b.textContent; })()`);
    if (was !== null) {
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
      await settle();
      const now = await app.run(`(() => { const b = document.querySelector('.lsp-sw-b[aria-checked="true"]'); return b ? { text: b.textContent, focused: document.activeElement === b, stops: [...document.querySelectorAll('.lsp-sw-b')].filter((x) => x.tabIndex === 0).length } : null; })()`);
      if (!now || now.text === was || !now.focused || now.stops !== 1) audit.issues.push(`${f.name}-${mode}: the session switch's arrows did not move (${J(now)})`);
    } else if (!phone || (await app.run(`!!document.querySelector('.lsp.cua-fold[data-open]')`))) audit.notes.push(`${f.name}-${mode}: no session switch drawn`);
    // Computer use holding the same thread: the session draws as its bar under computer use's preview (never a second
    // floating preview, never a second fold).
    const seeded = app.world?.threads?.[0];
    if (seeded) {
      await openThread(seeded);
      if (await cuaHold(seeded)) {
        await app.until(`!!document.querySelector('.th.pane .cua:not(.lsp)')`, 30_000).catch(() => audit.notes.push(`${f.name}-${mode}: computer use's preview never came`));
        await cuaAlone(f, mode, phone);
        await fixture("ios", { thread: seeded });
        await app.until(`!!document.querySelector('.lsp')`, 10_000).catch(() => {});
        await shot("cua-coexist", f, mode, { pills: phone ? 0 : 1, want: { form: "bar", cua: true } });
        // The sidebar put away on the desktop: computer use's Tile in the end gutter, the session's bar beside it in the
        // slot row (Review 1 P2-1): the bar keeps the row's 8px above and below, the Tile's top is the bar's.
        const tileShot = async (state, more = {}) => {
          if (!(await setSidebar(true))) return void audit.issues.push(`${f.name}-${mode}: the sidebar did not fold away for the Tile beside a session's bar`);
          const drawn = await app.until(`!!document.querySelector('.th.pane .cua-pv[data-form="tile"]:not(.lsp)')`, 10_000).then(() => true, () => false);
          if (drawn) await shot(state, f, mode, { pills: 1, want: { form: "bar", cua: true, tile: true, ...more } });
          else audit.issues.push(`${f.name}-${mode}: no Tile beside a session's bar with the sidebar away (${state})`);
          await setSidebar(false);
        };
        // Only where the pane holds the Tile beside the 768 column (a desktop, the sidebar away); else the bar alone.
        if (f.tile) await tileShot("cua-coexist-tile");
        else if (!f.finger) audit.notes.push(`${f.name}-${mode}: no Tile beside a session's bar (the pane too narrow beside the 768 column)`);
        // A stop kept for a machine that is away (Review 1 M2): the hub's `queued_offline` answer stood in, in the page
        // (the stand-in node never goes away while it holds the desktop), so the real thread draws its wait line: in the
        // fold on the phone, closed and opened, in the strip, the bar or the Tile elsewhere, with the session's bar under it.
        const stoodIn = await app.run(`(() => { const p = __pill.the(); if (p.__sendWas) return false; p.__sendWas = p.send; p.send = function (name, args, opts) { return name === "thread.cua_stop" ? { answer: Promise.resolve({ ok: true, output: { queued_offline: true } }) } : p.__sendWas.call(this, name, args, opts); }; return true; })()`);
        if (!stoodIn) audit.issues.push(`${f.name}-${mode}: the hub's answer to a stop was already stood in (a run before did not restore it)`);
        else if (await click(".th.pane .cua:not(.lsp) .cua-stop")) {
          await app.until(`!!document.querySelector('.th.pane .cua:not(.lsp) .cua-wait')`, 5_000).catch(() => audit.issues.push(`${f.name}-${mode}: a waiting stop drew no wait line`));
          await shot("cua-coexist-stop-waits", f, mode, { pills: phone ? 0 : 1, want: { form: "bar", cua: true, cuaWait: true } });
          if (f.tile) await tileShot("cua-coexist-tile-stop-waits", { cuaWait: true });
          if (phone) {
            if (!(await app.run(`!!document.querySelector('.cua-fold:not(.lsp)[data-open]')`))) await click(".cua-fold:not(.lsp) .cua-fb");
            await settle();
            if (await app.run(`!!document.querySelector('.cua-fold:not(.lsp)[data-open]')`)) {
              await shot("cua-coexist-stop-waits-open", f, mode, { pills: 0, want: { form: "bar", cua: true, cuaWait: true, cuaFoldOpen: true } });
              await click(".cua-fold:not(.lsp) .cua-fb");
            } else audit.notes.push(`${f.name}-${mode}: computer use's fold stays closed with a waiting stop and a session's bar (no room for 240px of messages)`);
            // Computer use alone, its stop still waiting (Review 1 M1): the session gone, the fold opens with its wait
            // line under the picture, held to FOLD_WAIT. A phone held upright has the room; on its side (390px tall)
            // the fold keeps closed, as its rule says.
            await app.run(`__pill.sessions.clear()`);
            await app.until(`!document.querySelector('.lsp')`, 5_000).catch(() => {});
            await settle();
            if (!(await app.run(`!!document.querySelector('.cua-fold:not(.lsp)[data-open]')`))) await click(".cua-fold:not(.lsp) .cua-fb");
            await settle();
            if (await app.run(`!!document.querySelector('.cua-fold:not(.lsp)[data-open] .cua-wait')`)) {
              await shot("cua-stop-waits-open", f, mode, { pills: 0, want: { preview: null, cua: true, cuaWait: true, cuaFoldOpen: true } });
              await click(".cua-fold:not(.lsp) .cua-fb");
            } else if (f.height >= f.width) audit.issues.push(`${f.name}-${mode}: computer use's fold, alone with a waiting stop, did not open with its wait line`);
            else audit.notes.push(`${f.name}-${mode}: computer use's fold, alone with a waiting stop, stays closed on a phone on its side (no room for 240px of messages)`);
          }
        } else audit.issues.push(`${f.name}-${mode}: no Stop computer use to press`);
        await app.run(`(() => { const p = __pill.the(); if (p.__sendWas) { delete p.send; delete p.__sendWas; } return true; })()`);
        await cuaHold(null);
      } else audit.notes.push(`${f.name}-${mode}: no computer use hold`);
    } else audit.notes.push(`${f.name}-${mode}: no seeded thread`);
    await app.run(`__pill.sessions.clear()`);
  }
}
  await app.close?.();
}

writeFileSync(join(OUT, "audit.json"), `${J(audit, null, 1)}\n`);
console.log(`shots: ${n} in ${OUT}; issues: ${audit.issues.length}; notes: ${audit.notes.length}`);
// Grouped: each distinct finding once, with how many shots and the first of them.
const groups = new Map();
for (const i of audit.issues) {
  const at = i.indexOf(": ");
  const what = (at > 0 ? i.slice(at + 2) : i).replace(/\d+px tall/, "Npx tall").replace(/: -?\d+\/-?\d+$/, "");
  const g = groups.get(what) ?? { n: 0, first: i.slice(0, Math.max(0, at)) };
  g.n++;
  groups.set(what, g);
}
for (const [what, g] of groups) console.log(`ISSUE x${g.n} ${what} (first: ${g.first})`);
for (const i of audit.notes) console.log(`NOTE ${i}`);
process.exit(audit.issues.length ? 1 : 0);
