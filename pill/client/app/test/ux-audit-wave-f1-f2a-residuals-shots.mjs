// Pictures and measures for UI/UX Audit Wave F1/F2a Residuals (waves/active #35339; the 4-layer UI gate,
// `engineering/ui-quality-gate`), Ink and Paper. Not a test by itself: what each window measured is written to
// notes.json beside the pictures, and every fault to faults[] (the run exits 1 when there are any).
// ux-audit-wave-f1-f2a-residuals.test.mjs runs the same measures (`overlays`, `stops`, `appearance`) as a test.
//
//   Phone on its side, a finger, with the device's insets (`Emulation.setSafeAreaInsetsOverride`):
//     844×390 an iPhone (the Dynamic Island's 59px each side, the home indicator's 21px), 851×393 an Android (its
//     camera's 48px on the left, 16px under), 844×390 a browser tab (no insets): the menu sheet (a thread's More), the
//     kit's sheet (Move to; the dock's More), the model picker's sheet, the toasts and the phone's Search keep every
//     control between the insets (`--u-safe-l/r`), their surfaces still edge to edge.
//     The picker's sheet (Where it runs, a project thread's place chip) and Health's sheet (`.pksh`) pad their sides 8px
//     past the insets (`--u-safe-l/r`), their foot past the home indicator, every row clear of the notch.
//   390×844 a finger, upright (59px top, 34px foot, no side insets): the same, with not one pixel of side padding.
//   834×1194 a finger (an iPad upright) and 1440×900 a mouse: the menu and the picker as popovers, the toasts in the
//     corner, Where it runs and Health as popovers; on the desktop a running thread with a composer that a question holds
//     shows one Stop (the composer's); a helper's own question goes to its parent first (`for_hive`), holding nothing,
//     and once passed on to the member (`ask.escalate`) its live end reads "Waiting for your answer" with "Stop this
//     turn"; Settings > General opened with `?mode=paper` over a kept Dark names Light.
//   A workbook's filter list (the File Format Showcase's sheet, a column's filter): on a desktop (1440×900) and a
//     tablet upright (834×1194, a finger) the popover as it was (12px inside, 280px at most); on a phone upright
//     (390×844) and on its side (844×390, an iPhone's 59/59 and an Android's 48/0) the sheet from the foot, edge to
//     edge, its checkboxes and Reset/Apply 16px past each side's inset (16px upright), clear of the home indicator.
//     The workbook's own surface there too: on a phone its ground edge to edge, its side padding the insets exactly, its
//     top bar (Back, Notes, More), tools (the strip at its foot, in its bar on its side, as far as it shows) and Notes' Hide (Notes
//     opened) all between the insets. No Steer bar (#38561): with nothing waiting no foot at all; a note added, the tray
//     at the foot (Notes + send) between the insets too, then the note discarded.
//   On a phone, More › Health measured and pictured as the member sees it (Health is More's there).
//   Contact sheets (`contact-*.jpg`) put each new picture, Ink and Paper, every window, side by side, in plain words.
//
// CHROME=… node test/ux-audit-wave-f1-f2a-residuals-shots.mjs <folder>

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { WAKE_ROOM, openApp, openComposer } from "./browser.mjs";

const J = JSON.stringify;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const frames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
const still = `!document.getAnimations().some((a) => a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming?.().endTime ?? Infinity))`;

/** A hub command, as `thread` when named (an ask is raised by the thread it holds). */
export const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 600)} ${String(e.stderr ?? "").slice(0, 300)}`);
  }
};
export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

export const NONE = { top: 0, right: 0, bottom: 0, left: 0 };
const MAIN = "section.dlv:not([data-placement=inline])";
/** The windows measured: a phone on its side three ways, a phone upright, an iPad upright and a desktop. */
export const DEVICES = [
  { name: "phone-land-iphone", width: 844, height: 390, finger: true, phone: true, safe: { top: 0, right: 59, bottom: 21, left: 59 } },
  { name: "phone-land-android", width: 851, height: 393, finger: true, phone: true, safe: { top: 0, right: 0, bottom: 16, left: 48 } },
  { name: "phone-land-tab", width: 844, height: 390, finger: true, phone: true, safe: NONE },
  { name: "phone-port", width: 390, height: 844, finger: true, phone: true, safe: { top: 59, right: 0, bottom: 34, left: 0 } },
  { name: "ipad-port", width: 834, height: 1194, finger: true, phone: false, safe: NONE },
  { name: "desktop", width: 1440, height: 900, finger: false, phone: false, safe: NONE },
];

/**
 * The windows a workbook's filter list is measured in: a desktop, a tablet upright, a phone upright, and a phone on its
 * side as an iPhone (59/59) and as an Android (48/0) give it, both 844×390.
 */
export const FILTER_DEVICES = [
  DEVICES.find((d) => d.name === "desktop"),
  DEVICES.find((d) => d.name === "ipad-port"),
  DEVICES.find((d) => d.name === "phone-port"),
  DEVICES.find((d) => d.name === "phone-land-iphone"),
  { ...DEVICES.find((d) => d.name === "phone-land-android"), width: 844, height: 390 },
];

/** The window's size, its pointer and its insets, as the device has them. */
export async function size(app, d) {
  await app.send("Emulation.setTouchEmulationEnabled", d.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: d.finger ? [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] : [] });
  // The screen is the device's own: a finger's window is a phone by its screen's short side (route.ts).
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.finger, screenWidth: d.width, screenHeight: d.height });
  const t = d.safe;
  await app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: t.top, topMax: t.top, left: t.left, leftMax: t.left, right: t.right, rightMax: t.right, bottom: t.bottom, bottomMax: t.bottom } });
  await app.until(`matchMedia('(pointer: coarse)').matches === ${d.finger}`, 5_000);
  await app.until(`document.documentElement.dataset.uAt === ${J(d.phone ? "phone" : "desk")}`, 5_000);
}

export async function settle(app) {
  await app.until(frames, 5_000);
  await app.until(still, 3_000).catch(() => {});
  await app.until(frames, 5_000);
  await sleep(250);
}

async function escape(app) {
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
}

/**
 * An overlay's surface and the controls in it: the surface's box and its side padding, and every control drawn on top
 * (its centre hit at that point, so one scrolled out of a strip is not counted), its left and right; the window's
 * sideways spill. Null when the surface is not there.
 */
export const MEASURE = (surface, parts) => `(() => {
  const s = document.querySelector(${J(surface)});
  if (!s) return null;
  const shown = (e) => { const r = e.getBoundingClientRect(), c = getComputedStyle(e); return r.width > 0 && r.height > 0 && c.visibility !== 'hidden' && c.display !== 'none'; };
  const top = (e) => { const r = e.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; if (x < 0 || x > innerWidth || y < 0 || y > innerHeight) return false; const at = document.elementFromPoint(x, y); return !!at && (at === e || e.contains(at) || at.contains(e)); };
  const name = (e) => (e.getAttribute('aria-label') || e.textContent || e.className || e.tagName).trim().replace(/\\s+/g, ' ').slice(0, 24);
  const hits = [...s.querySelectorAll(${J(parts)})].filter(shown).filter(top).map((e) => { const r = e.getBoundingClientRect(); return { n: name(e), l: Math.round(r.left * 10) / 10, r: Math.round(r.right * 10) / 10, w: Math.round(r.width), h: Math.round(r.height) }; });
  const r = s.getBoundingClientRect(), c = getComputedStyle(s);
  return {
    surface: [Math.round(r.left), Math.round(r.right)],
    pad: [parseFloat(c.paddingLeft), parseFloat(c.paddingRight)],
    n: hits.length,
    minL: hits.length ? Math.min(...hits.map((h) => h.l)) : null,
    maxR: hits.length ? Math.max(...hits.map((h) => h.r)) : null,
    first: hits.slice(0, 3),
    small: hits.filter((h) => h.w < 43.5 || h.h < 43.5).map((h) => h.n + ' ' + h.w + 'x' + h.h).slice(0, 6),
    overflowX: s.scrollWidth - s.clientWidth,
    vw: innerWidth,
    spill: document.documentElement.scrollWidth - innerWidth,
  };
})()`;

/** A system modal's veil (`.dlw.phw`) and the sheet in it: the veil's padding, the sheet's foot, the sheet's controls. */
const VEIL = (veil, sheet) => `(() => {
  const v = document.querySelector(${J(veil)}), s = v?.querySelector(${J(sheet)});
  if (!v || !s) return null;
  const vc = getComputedStyle(v), sc = getComputedStyle(s), r = s.getBoundingClientRect();
  return {
    veil: { pad: [parseFloat(vc.paddingLeft), parseFloat(vc.paddingRight), parseFloat(vc.paddingBottom)], top: Math.round(v.getBoundingClientRect().top), height: Math.round(v.getBoundingClientRect().height), position: vc.position },
    sheet: { padB: parseFloat(sc.paddingBottom), left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top), bottom: Math.round(r.bottom), height: Math.round(r.height) },
    // Its own buttons (the foot's and Close): each box, and whether a box that holds it clips it (an overflow between).
    btns: [...s.querySelectorAll('.stp-a .btn, .nph [aria-label=Close], .nph .ib')].map((b) => {
      const q = b.getBoundingClientRect();
      let clip = false;
      for (let e = b.parentElement; e && e !== v.parentElement; e = e.parentElement) {
        const o = getComputedStyle(e), c = e.getBoundingClientRect();
        if (/(hidden|clip|auto|scroll)/.test(o.overflowX + o.overflowY) && (q.top < c.top - 0.5 || q.bottom > c.bottom + 0.5 || q.left < c.left - 0.5 || q.right > c.right + 0.5)) clip = true;
      }
      return { n: (b.getAttribute('aria-label') || b.textContent || '').trim(), top: Math.round(q.top), bottom: Math.round(q.bottom), h: Math.round(q.height), clip };
    }),
    vh: innerHeight,
    m: ${MEASURE(veil + " " + sheet, "button, a[href], input, [role=button]")},
  };
})()`;

/** The toast stack and its front card. */
const TOAST = `(() => {
  const s = document.querySelector('.u-toast-stack');
  const i = document.querySelector('.u-toast-item:not([data-leaving])');
  if (!s || !i) return null;
  const a = s.getBoundingClientRect(), b = i.getBoundingClientRect();
  return { stack: [Math.round(a.left), Math.round(a.right)], item: [Math.round(b.left * 10) / 10, Math.round(b.right * 10) / 10], vw: innerWidth };
})()`;

/** A bottom sheet (`.pksh`) or its popover: MEASURE, its foot's padding, whether it is the sheet, its grab as styled. */
const SHEET = (surface, parts) => `(() => {
  const m = ${MEASURE(surface, parts)};
  const s = document.querySelector(${J(surface)});
  if (!m || !s) return null;
  const c = getComputedStyle(s), g = getComputedStyle(s, '::before');
  return { ...m, padB: parseFloat(c.paddingBottom), sheet: s.classList.contains('pksh'), bg: c.backgroundColor, font: c.fontFamily.split(',')[0].trim(), appFont: getComputedStyle(document.querySelector('.bd .pd') ?? document.body).fontFamily.split(',')[0].trim(), grab: { content: g.content, display: g.display, w: parseFloat(g.width), h: parseFloat(g.height) } };
})()`;
const WHERE_OPEN = `.pkp.upop.plp:popover-open`;
const WHERE_PARTS = ".pkh, .pkgl, [role=option], button, [role=button], a[href], input";

/**
 * Every overlay the wave clears of a sideways phone's insets, opened as a member opens it, measured and (with `shot`)
 * pictured: `{ facts, faults }`. `thread`: an idle thread outside any project, with a model picker in its composer;
 * `project`: the project whose wiki doc (`idleThread` writes it) carries the kit's menu, whose sidebar opens Priority
 * and Stops; `attach`: an open ask (`askToComment`) whose comment's paperclip opens the Attach sheet.
 */
export async function overlays(app, d, mode, thread, shot = null, project = null, attach = null, where = null) {
  const facts = [];
  const faults = [];
  const tag = `${mode}-${d.name}`;
  const l = d.safe.left, r = d.safe.right;
  const picture = async (what) => {
    if (shot) await shot(`${tag}-${what}`);
  };
  /** The controls between the insets, the surface edge to edge on a phone, its side padding the insets exactly. */
  const between = (what, m, { bleed = d.phone, pad = d.phone } = {}) => {
    facts.push({ where: `${tag} ${what}`, m });
    if (!m) return void faults.push(`${tag} ${what}: not open`);
    if (!m.n) return void faults.push(`${tag} ${what}: no control measured`);
    if (m.minL < l - 0.5 || m.maxR > m.vw - r + 0.5) faults.push(`${tag} ${what}: controls ${m.minL}..${m.maxR} reach the insets (${l}, ${m.vw - r})`);
    if (m.overflowX > 0 || m.spill > 0) faults.push(`${tag} ${what}: ${Math.max(m.overflowX, m.spill)}px sideways`);
    if (bleed && (m.surface[0] > 0.5 || m.surface[1] < m.vw - 0.5)) faults.push(`${tag} ${what}: the surface ${J(m.surface)} is not edge to edge`);
    if (pad && (Math.abs(m.pad[0] - l) > 0.5 || Math.abs(m.pad[1] - r) > 0.5)) faults.push(`${tag} ${what}: side padding ${J(m.pad)}, wanted [${l}, ${r}]`);
  };

  // Home: a toast, then Search and More from the dock on a phone.
  await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
  await app.until(d.phone ? `!!document.querySelector('nav.u-dock')` : `!!document.querySelector('.app.r27')`, 15_000);
  await app.run(`(__pill.toast({ id: 'residuals', text: 'Moved to Archive', duration: 0, action: { label: 'Undo', run: () => {}, keepOpen: true } }), true)`);
  await app.until(`!!document.querySelector('.u-toast-stack .u-toast-item:not([data-leaving]) .u-toast-x')`, 8_000).catch(() => {});
  await settle(app);
  const t = await app.run(TOAST);
  facts.push({ where: `${tag} toast`, t });
  if (!t) faults.push(`${tag} toast: not drawn`);
  else if (d.phone && (t.item[0] < l + 11.5 || t.item[1] > t.vw - r - 11.5)) faults.push(`${tag} toast: ${J(t.item)} not 12px past the insets (${l}, ${t.vw - r})`);
  else if (d.phone && !l && !r && (t.stack[0] !== 12 || t.stack[1] !== t.vw - 12)) faults.push(`${tag} toast: the stack ${J(t.stack)}, wanted 12px each side`);
  else if (!d.phone && t.item[1] < t.vw - 400) faults.push(`${tag} toast: not in the corner ${J(t.item)}`);
  await picture("toast");
  await app.run(`(document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-x')?.click(), true)`);
  await app.until(`!document.querySelector('.u-toast-item:not([data-leaving])')`, 5_000).catch(() => {});

  if (d.phone) {
    await app.until(`(document.querySelector('.u-dock-b[data-tab=search]')?.click(), !!document.querySelector('.srp'))`, 10_000);
    await settle(app);
    between("search", await app.run(MEASURE(".srp", ".pgh :is(button, input), .pgh .ib, input, .res :is(a[href], button, [role=option]), .nil")));
    await picture("search");
    await app.run(`(document.querySelector('.srp .pgh>.ib:first-child')?.click(), true)`);
    await app.until(`!document.querySelector('.srp')`, 5_000).catch(async () => (await escape(app), app.until(`!document.querySelector('.srp')`, 5_000)));

    await app.until(`(document.querySelector('.u-dock-b[data-tab=more]')?.click(), !!document.querySelector('.u-sheet.u-more'))`, 10_000);
    await settle(app);
    between("more sheet", await app.run(MEASURE(".u-sheet.u-more", ".u-sheet-h :is(button, h2), .u-sheet-b :is(a[href], button, [role=button]), .u-sheet-f button")));
    await picture("more-sheet");
    await escape(app);
    await app.until(`!document.querySelector('.u-sheet.u-more')`, 5_000).catch(() => {});
  }

  if (project) {
    // Stops (the project's menu > Pause), on every surface (Step 4b): its veil the whole window, never the sidebar row
    // that opened it; the sheet whole, its Close, Cancel and Pause inside it, none clipped; on a phone a sheet on the
    // foot, the veil 6px under it and the sheet holding the home indicator (16 + b), its sides clear of the insets.
    const b = d.safe.bottom;
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
    const menuBtn = `[...document.querySelectorAll(".pj [data-slot=menu-trigger], .pj .ib")].find((e) => e.getClientRects().length > 0)`;
    await app.until(`!!${menuBtn}`, 10_000).catch(() => {});
    await app.run(`(${menuBtn}?.click(), true)`);
    await app.until(`[...document.querySelectorAll('[role=menu] .mi')].some((m) => m.textContent.trim() === 'Pause')`, 8_000).catch(() => {});
    await app.run(`([...document.querySelectorAll('[role=menu] .mi')].find((m) => m.textContent.trim() === 'Pause')?.click(), true)`);
    await app.until(`!!document.querySelector('.dlw.stpw .dp.stp') && !!document.querySelector('.stpw .stp-b[aria-busy="false"]')`, 10_000).catch(() => {});
    await settle(app);
    const st = await app.run(VEIL(".dlw.stpw", ".dp.stp"));
    between("stops", st?.m ?? null, { bleed: false, pad: false });
    if (!st) faults.push(`${tag} stops: not open`);
    else {
      facts.push({ where: `${tag} stops veil`, st: { veil: st.veil, sheet: st.sheet, btns: st.btns } });
      if (st.veil.top > 1 || Math.abs(st.veil.height - st.vh) > 1) faults.push(`${tag} stops: the veil ${st.veil.top}+${st.veil.height} (${st.veil.position}), not the window's ${st.vh}`);
      if (st.sheet.height < 120) faults.push(`${tag} stops: the sheet ${st.sheet.height}px tall, a sliver`);
      const named = st.btns.map((x) => x.n);
      for (const want of ["Close", "Cancel", "Pause"]) if (!named.includes(want)) faults.push(`${tag} stops: no ${want} in ${J(named)}`);
      for (const x of st.btns) {
        if (x.h <= 0 || x.clip || x.top < st.sheet.top - 0.5 || x.bottom > st.sheet.bottom + 0.5) faults.push(`${tag} stops: ${x.n} ${J(x)} outside or clipped by the sheet ${J(st.sheet)}`);
        if (x.bottom > st.vh - (d.phone ? b : 0) + 0.5) faults.push(`${tag} stops: ${x.n} ends at ${x.bottom}, under the home indicator (${st.vh - b})`);
      }
      if (d.phone) {
        const want = [Math.max(6, l), Math.max(6, r), 6];
        if (st.veil.pad.some((v, k) => Math.abs(v - want[k]) > 0.5)) faults.push(`${tag} stops: veil padding ${J(st.veil.pad)}, wanted ${J(want)}`);
        if (Math.abs(st.sheet.padB - (16 + b)) > 0.5) faults.push(`${tag} stops: the sheet's foot ${st.sheet.padB}px, wanted ${16 + b}`);
        if (Math.abs(st.sheet.bottom - (st.vh - 6)) > 1) faults.push(`${tag} stops: the sheet ends at ${st.sheet.bottom}, wanted ${st.vh - 6}`);
      }
    }
    await picture("stops");
    await app.run(`(document.querySelector('.dlw.stpw [aria-label=Close]')?.click(), true)`);
    await app.until(`!document.querySelector('.dlw.stpw')`, 5_000).catch(async () => (await escape(app), app.until(`!document.querySelector('.dlw.stpw')`, 5_000).catch(() => {})));
  }

  if (d.phone && project) {
    // Priority's sheet (the system modal's veil, `.dlw.phw`): its controls between the side insets; the foot's inset
    // counted once (P2-2): the sheet holds it itself, so its veil keeps 6px.
    const b = d.safe.bottom;
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
    const info = `[...document.querySelectorAll(".col .pri-i")].find((e) => e.getClientRects().length > 0)`;
    await app.until(`!!${info}`, 15_000).catch(() => {});
    await app.run(`(${info}?.scrollIntoView({ block: 'center' }), ${info}?.click(), true)`);
    await app.until(`!!document.querySelector('.pri-pop .lk')`, 5_000).catch(() => {});
    await app.run(`(document.querySelector('.pri-pop .lk')?.click(), true)`);
    await app.until(`!!document.querySelector('.dlw.prw .dp.prd')`, 8_000).catch(() => {});
    await settle(app);
    const pr = await app.run(VEIL(".dlw.prw", ".dp.prd"));
    between("priority", pr?.m ?? null, { bleed: false, pad: false });
    if (pr) {
      facts.push({ where: `${tag} priority veil`, pr: { veil: pr.veil, sheet: pr.sheet } });
      if (Math.abs(pr.veil.pad[0] - Math.max(6, l)) > 0.5 || Math.abs(pr.veil.pad[1] - Math.max(6, r)) > 0.5) faults.push(`${tag} priority: veil sides ${J(pr.veil.pad)}, wanted [${Math.max(6, l)}, ${Math.max(6, r)}]`);
      if (Math.abs(pr.veil.pad[2] - 6) > 0.5) faults.push(`${tag} priority: veil foot ${pr.veil.pad[2]}px, wanted 6 (the sheet holds the indicator)`);
      if (Math.abs(pr.sheet.padB - (20 + b)) > 0.5) faults.push(`${tag} priority: the sheet's foot ${pr.sheet.padB}px, wanted ${20 + b}`);
      if (Math.abs(pr.sheet.bottom - (pr.vh - 6)) > 1) faults.push(`${tag} priority: the sheet ends at ${pr.sheet.bottom}, wanted ${pr.vh - 6}`);
    }
    await picture("priority");
    await app.run(`(document.querySelector('.dlw.prw [aria-label=Close]')?.click(), true)`);
    await app.until(`!document.querySelector('.dlw.prw')`, 5_000).catch(async () => (await escape(app), app.until(`!document.querySelector('.dlw.prw')`, 5_000).catch(() => {})));

    // The Attach sheet (attach/Chips.tsx RefPicker), opened from an ask comment's paperclip: its one opener.
    if (attach) {
      await app.run(`(location.hash = ${J(`#/p/${attach.project}/inbox/${attach.ask}`)}, true)`);
      const view = `document.querySelector(${J(`.main.akv[data-ask="${attach.ask}"]`)})`;
      await app.until(`!!${view}?.querySelector('.aop-o')`, 20_000).catch(() => {});
      await app.run(`(() => { const o = [...(${view}?.querySelectorAll('.aop-o') ?? [])].find((o) => o.textContent.includes('Monday')); o?.querySelector('input')?.click(); return true; })()`);
      // Under 700px of ask the comment is folded to its icon (asks/commentFold.ts, `.akb-row[data-fold]>.akf-w`): the
      // paperclip is in the DOM but not drawn, as on the iPhone on its side (726px between the insets) and upright. A
      // member opens the comment first, as here; a sheet opened from a paperclip nobody can see is laid out nowhere.
      const drawn = (q) => `[...(${view}?.querySelectorAll(${J(q)}) ?? [])].find((e) => e.getClientRects().length > 0)`;
      await app.until(`!!(${drawn(".akb .akna-clip")} || ${drawn(".akb .akb-cm")})`, 10_000).catch(() => {});
      if (!(await app.run(`!!${drawn(".akb .akna-clip")}`))) {
        await app.run(`(${drawn(".akb .akb-cm[aria-expanded=false]")}?.click(), true)`);
        await app.until(`!!${drawn(".akb .akna-clip")}`, 5_000).catch(() => {});
      }
      if (!(await app.run(`!!${drawn(".akb .akna-clip")}`))) faults.push(`${tag} attach sheet: the comment's paperclip is not drawn, folded or not`);
      await app.run(`(${drawn(".akb .akna-clip")}?.click(), true)`);
      await app.until(`!!document.querySelector('.rfw .srp.rfs')`, 10_000).catch(() => {});
      await settle(app);
      between("attach sheet", await app.run(MEASURE(".rfw .srp.rfs", ".pcm>.pf input, .rfa button, .res :is(a[href], button, [role=option])")), { bleed: true, pad: true });
      await picture("attach");
      await escape(app);
      await app.until(`!document.querySelector('.rfw .srp.rfs')`, 5_000).catch(async () => (await app.run(`(document.querySelector('.rfw .veil')?.click(), true)`), app.until(`!document.querySelector('.rfw .srp.rfs')`, 5_000).catch(() => {})));
    }
  }

  // A wiki doc's More: the kit's menu (kit/Menu.tsx), a sheet on a phone.
  if (project) {
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "wiki", slug: ${J(WIKI_SLUG)} } }), true)`);
    await app.until(`[...document.querySelectorAll('.wk-more')].some((e) => e.getClientRects().length > 0)`, 20_000).catch(() => {});
    await settle(app);
    await app.run(`([...document.querySelectorAll('.wk-more')].find((e) => e.getClientRects().length > 0)?.click(), true)`);
    await app.until(`!!document.querySelector('.u-menu [role=menuitem]')`, 8_000).catch(() => {});
    await settle(app);
    between("menu", await app.run(MEASURE(d.phone ? ".u-menu.u-menu-sheet" : ".u-menu", "[role=menuitem], .u-menu-i")), { pad: d.phone });
    if (d.phone && !(await app.run(`!!document.querySelector('.u-menu.u-menu-sheet')`))) faults.push(`${tag} menu: not a sheet on a phone`);
    await picture("menu");
    await escape(app);
    await app.until(`!document.querySelector('.u-menu [role=menuitem]')`, 5_000).catch(() => {});
  }

  /**
   * A `.pksh` sheet on a phone: edge to edge, its sides 8px past the insets (8 upright: no delta), its foot `foot` past
   * the home indicator, every row 8px clear of the insets, nothing sideways, its grab drawn. Off a phone, a popover
   * inside the window.
   */
  const sheet = (what, m, foot) => {
    facts.push({ where: `${tag} ${what}`, m });
    if (!m) return void faults.push(`${tag} ${what}: not open`);
    if (!m.n) return void faults.push(`${tag} ${what}: no row measured`);
    if (m.overflowX > 0 || m.spill > 0) faults.push(`${tag} ${what}: ${Math.max(m.overflowX, m.spill)}px sideways`);
    if (!d.phone) {
      if (m.sheet) faults.push(`${tag} ${what}: a sheet off a phone`);
      if (m.minL < -0.5 || m.maxR > m.vw + 0.5) faults.push(`${tag} ${what}: rows ${m.minL}..${m.maxR} outside the window`);
      return;
    }
    const b = d.safe.bottom;
    if (!m.sheet) faults.push(`${tag} ${what}: not a sheet on a phone`);
    if (m.surface[0] > 0.5 || m.surface[1] < m.vw - 0.5) faults.push(`${tag} ${what}: the surface ${J(m.surface)} is not edge to edge`);
    if (Math.abs(m.pad[0] - (8 + l)) > 0.5 || Math.abs(m.pad[1] - (8 + r)) > 0.5) faults.push(`${tag} ${what}: side padding ${J(m.pad)}, wanted [${8 + l}, ${8 + r}]`);
    if (Math.abs(m.padB - (foot + b)) > 0.5) faults.push(`${tag} ${what}: its foot ${m.padB}px, wanted ${foot + b}`);
    if (m.minL < l + 8 - 0.5 || m.maxR > m.vw - r - 8 + 0.5) faults.push(`${tag} ${what}: rows ${m.minL}..${m.maxR} not 8px past the insets (${l + 8}, ${m.vw - r - 8})`);
    // Opaque, in the app's own face: a sheet the page shows through (no theme's `--control` under it) is no sheet.
    if (!m.bg || /^transparent$|rgba\([^)]*,\s*0\)$/.test(m.bg)) faults.push(`${tag} ${what}: its background ${J(m.bg)} lets the page through`);
    if (m.font !== m.appFont) faults.push(`${tag} ${what}: drawn in ${J(m.font)}, not the app's ${J(m.appFont)}`);
    if (m.grab.content === "none" || m.grab.display === "none" || Math.abs(m.grab.w - 36) > 0.5 || Math.abs(m.grab.h - 4) > 0.5) faults.push(`${tag} ${what}: its grab ${J(m.grab)}, wanted 36x4`);
  };

  // Where it runs (Picker.tsx): a project thread's place chip, its picker a sheet on a phone, a popover elsewhere.
  if (where) {
    await app.run(`(__pill.go({ project: ${J(where.project)}, screen: { kind: "thread", id: ${J(where.thread)} } }), true)`);
    await openComposer(app).catch(() => {});
    const chip = `[...document.querySelectorAll('.th .comp .pkc.plc')].find((e) => e.getClientRects().length > 0)`;
    await app.until(`!!${chip}`, 20_000).catch(() => {});
    await settle(app);
    await app.run(`(${chip}?.click(), true)`);
    await app.until(`!!document.querySelector(${J(WHERE_OPEN)})`, 8_000).catch(() => {});
    await settle(app);
    sheet("where picker", await app.run(SHEET(WHERE_OPEN, WHERE_PARTS)), 8);
    await picture("where-picker");
    await escape(app);
    await app.until(`!document.querySelector(${J(WHERE_OPEN)})`, 5_000).catch(() => {});
  } else faults.push(`${tag} where picker: no thread with a place chip`);

  // Health. A phone draws no sidebar foot (Health is More's), so its sheet (`.hp.upop.pksh`) is stood up as the Popover
  // draws it, inside the themed screen (`.scr.pd`, where the sidebar foot's popover lives and the theme's colours and
  // face are set), holding Health's own rows as More's Health drew them. Elsewhere the sidebar foot's mark opens it as a popover.
  if (d.phone) {
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    let rowsHtml = null;
    if (await app.until(`(document.querySelector('.u-dock-b[data-tab=more]')?.click(), !!document.querySelector('.u-more .u-more-health'))`, 10_000).then(() => true, () => false)) {
      await app.run(`(document.querySelector('.u-more .u-more-health')?.click(), true)`);
      await app.until(`!!document.querySelector('.u-more-hp .hl')`, 8_000).catch(() => {});
      // More › Health as the member sees it on a phone (#37535 M1): measured and pictured while it is open, then its rows
      // copied for the sheet's CSS preview below.
      await settle(app);
      between("more health", await app.run(MEASURE(".u-sheet.u-more", ".u-more-back, .u-more-hp .hl")));
      await picture("more-health");
      rowsHtml = await app.run(`document.querySelector('.u-more-hp')?.innerHTML ?? null`);
      await escape(app);
      await app.until(`!document.querySelector('.u-sheet.u-more')`, 5_000).catch(async () => (await escape(app), app.until(`!document.querySelector('.u-sheet.u-more')`, 5_000).catch(() => {})));
    }
    if (!rowsHtml) faults.push(`${tag} more health: More › Health did not open`);
    await app.run(`(() => { document.getElementById('hp-probe')?.remove(); const h = document.createElement('div'); h.className = 'hp upop pksh'; h.id = 'hp-probe'; h.setAttribute('popover', 'manual'); h.setAttribute('aria-label', 'Health'); h.innerHTML = ${J(rowsHtml ?? "")} || ['Hub', 'Machines', 'Sync'].map((t) => '<section class="hs" aria-label="' + t + '"><h3>' + t + '</h3><ul><li class="hl"><span class="n">Connection</span><span class="v">Direct</span></li></ul></section>').join(''); (document.querySelector('.bd .scr.pd') ?? document.querySelector('.bd .pd') ?? document.querySelector('.bd')).append(h); h.showPopover(); return true; })()`);
    await settle(app);
    sheet("health sheet", await app.run(SHEET("#hp-probe.hp.upop.pksh", ".hl")), 16);
    await picture("health-sheet");
    await app.run(`(document.getElementById('hp-probe')?.remove(), true)`);
  } else {
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    const mark = `[...document.querySelectorAll('.sft .hm')].find((e) => e.getClientRects().length > 0)`;
    if (await app.until(`!!${mark}`, 10_000).then(() => true, () => false)) {
      await app.run(`(${mark}.click(), true)`);
      await app.until(`!!document.querySelector('.hp.upop:popover-open .hl')`, 8_000).catch(() => {});
      await settle(app);
      sheet("health sheet", await app.run(SHEET(".hp.upop:popover-open", ".hl")), 16);
      await picture("health-sheet");
      await escape(app);
      await app.until(`!document.querySelector('.hp.upop:popover-open')`, 5_000).catch(() => {});
    } else if (d.name === "desktop") faults.push(`${tag} health: no sidebar foot mark (.sft .hm) at ${d.width}×${d.height}`);
    // An iPad upright may fold its sidebar away: no mark there is no fault (#37535 M5).
    else facts.push({ where: `${tag} health: no sidebar foot at this width` });
  }

  // A thread: its More, then Move to (the kit's sheet), then the model picker.
  await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
  await app.until(`!!document.querySelector('.th [aria-label=More]') && !!document.querySelector('.th .comp .u-mp-chip')`, 20_000);
  await settle(app);
  await app.run(`(document.querySelector('.th :is(header, .thh) [aria-label=More]') ?? document.querySelector('.th [aria-label=More]')).click()`);
  await app.until(`[...document.querySelectorAll('[role=menuitem]')].some((m) => m.textContent.trim() === 'Move to')`, 8_000).catch(() => {});
  await app.run(`([...document.querySelectorAll('[role=menuitem]')].find((m) => m.textContent.trim() === 'Move to')?.click(), true)`);
  await app.until(`!!document.querySelector('.u-sheet.u-sheet-in')`, 8_000).catch(() => {});
  await settle(app);
  between("move sheet", await app.run(MEASURE(".u-sheet.u-sheet-in", ".u-sheet-h :is(button, h2), .u-sheet-b :is(a[href], button, input, [role=button], [role=option], [role=radio]), .u-sheet-f button")), { bleed: d.phone, pad: d.phone });
  await picture("move-sheet");
  await escape(app);
  await app.until(`!document.querySelector('.u-sheet.u-sheet-in')`, 5_000).catch(() => {});

  await app.run(`document.querySelector('.th .comp .u-mp-chip').click()`);
  await app.until(`!!document.querySelector('.u-mp .u-mp-rows .u-mp-pick')`, 10_000);
  await settle(app);
  const mp = d.phone ? ".u-mp.u-mp-sheet" : ".u-mp";
  between("model picker", await app.run(MEASURE(mp, ".u-mp-sheet-h :is(button, h2), .u-mp-find input, .u-mp-strip :is(button, a[href]), .u-mp-pick, .u-mp-star, .u-mp-dock :is(button, input, [role=radio], [role=switch])")), { pad: d.phone });
  if (d.phone) {
    const sheet = await app.run(`!!document.querySelector('.u-mp.u-mp-sheet, .u-mp[data-presentation=sheet]')`);
    if (!sheet) faults.push(`${tag} model picker: not a sheet on a phone`);
  }
  await picture("model-picker");
  await escape(app);
  await app.until(`!document.querySelector('.u-mp .u-mp-rows')`, 5_000).catch(async () => {
    await app.run(`document.querySelector('.u-mp [aria-label=Close]')?.click()`);
    await app.until(`!document.querySelector('.u-mp .u-mp-rows')`, 5_000).catch(() => {});
  });
  return { facts, faults };
}

/** A workbook's filter list open: its box, side and foot padding, its checkboxes' and Reset/Apply's boxes, the insets. */
const FILTER = `(() => {
  const s = document.querySelector('.dlv-filter-pop');
  if (!s) return null;
  const round = (v) => Math.round(v * 10) / 10;
  const boxes = (sel) => [...s.querySelectorAll(sel)].filter((e) => { const q = e.getBoundingClientRect(); return q.width > 0 && q.height > 0; }).map((e) => { const q = e.getBoundingClientRect(); return { n: (e.textContent || e.getAttribute('aria-label') || e.tagName).trim().slice(0, 24), l: round(q.left), r: round(q.right), t: round(q.top), b: round(q.bottom), w: Math.round(q.width), h: Math.round(q.height) }; });
  const r = s.getBoundingClientRect(), c = getComputedStyle(s), root = getComputedStyle(document.documentElement);
  return {
    sheet: s.classList.contains('pksh'),
    open: s.matches(':popover-open'),
    surface: [round(r.left), round(r.right)],
    box: { top: round(r.top), bottom: round(r.bottom), w: round(r.width) },
    pad: [parseFloat(c.paddingLeft), parseFloat(c.paddingRight)],
    border: [parseFloat(c.borderLeftWidth), parseFloat(c.borderRightWidth)],
    padB: parseFloat(c.paddingBottom),
    inputs: boxes('.dlv-filter-item input'),
    buttons: boxes('.dlv-filter-actions .dlv-btn'),
    safe: [root.getPropertyValue('--u-safe-l').trim(), root.getPropertyValue('--u-safe-r').trim(), root.getPropertyValue('--u-safe-b').trim()],
    bg: c.backgroundColor,
    overflowX: s.scrollWidth - s.clientWidth,
    vw: innerWidth,
    vh: innerHeight,
    spill: document.documentElement.scrollWidth - innerWidth,
  };
})()`;

/**
 * The Deliverable Surface's own controls, by where each stands: the top bar, the host's foot, the tools' strip (at the
 * foot; on a phone on its side in the bar's middle slot, #58701), the tray at the foot (what waits to send: no Steer
 * field any more, #38561), Notes' Hide. The strip scrolls sideways: its tools are counted as far as the strip shows
 * them (each box cut to the strip's, a tool scrolled out of it not counted), never as the bar's own, and the strip's own
 * box is given.
 */
const SURFACE_CONTROLS = `(() => {
  const s = document.querySelector(${J(MAIN)});
  if (!s) return null;
  const round = (v) => Math.round(v * 10) / 10;
  const hit = (e) => { const q = e.getBoundingClientRect(); if (q.width <= 0 || q.height <= 0) return false; const x = q.left + q.width / 2, y = q.top + q.height / 2; if (x < 0 || x > innerWidth || y < 0 || y > innerHeight) return false; const at = document.elementFromPoint(x, y); return !!at && (at === e || e.contains(at) || at.contains(e)); };
  const name = (e) => (e.getAttribute('aria-label') || e.getAttribute('title') || e.textContent || e.className || e.tagName).trim().replace(/\\s+/g, ' ').slice(0, 24);
  const group = (sel, clip = null) => {
    const c = clip && s.querySelector(clip)?.getBoundingClientRect();
    const shows = (e) => { if (!c) return true; const q = e.getBoundingClientRect(), x = q.left + q.width / 2; return x > c.left && x < c.right && q.right > c.left && q.left < c.right; };
    const xs = [...s.querySelectorAll(sel)].filter(hit).filter(shows).map((e) => { const q = e.getBoundingClientRect(); return { n: name(e), l: round(c ? Math.max(q.left, c.left) : q.left), r: round(c ? Math.min(q.right, c.right) : q.right) }; });
    return xs.length ? { n: xs.length, l: Math.min(...xs.map((x) => x.l)), r: Math.max(...xs.map((x) => x.r)), first: xs.find((x) => x.l === Math.min(...xs.map((y) => y.l))).n, last: xs.find((x) => x.r === Math.max(...xs.map((y) => y.r))).n } : null;
  };
  const r = s.getBoundingClientRect(), c = getComputedStyle(s);
  const inBar = s.dataset.placement === 'mobile' && s.dataset.shortWide === 'true';
  const tools = inBar ? '.dlv-bar-slot[data-slot=center]' : '.dlv-bottom';
  return {
    placement: s.dataset.placement ?? null,
    surface: [round(r.left), round(r.right)],
    pad: [parseFloat(c.paddingLeft), parseFloat(c.paddingRight)],
    vw: innerWidth,
    bar: group(inBar ? '.dlv-bar-slot:not([data-slot=center]) :is(button, [role=button], a[href])' : '.dlv-bar :is(button, [role=button], a[href])'),
    foot: group('.dlv-host-foot :is(button, [role=button], input, select)'),
    strip: group(tools + ' :is(button, [role=button], input, select)', tools),
    stripBox: (() => { const b = s.querySelector(tools)?.getBoundingClientRect(); return b && b.width > 0 ? [round(b.left), round(b.right)] : null; })(),
    steerFoot: !!s.querySelector('.dlv-steer-foot, .dlv-steer'),
    footRow: (() => { const f = s.querySelector(':scope > .dlv-foot'); if (!f) return null; const b = f.getBoundingClientRect(); return b.height > 0 ? { cls: f.className, l: round(b.left), r: round(b.right), h: round(b.height) } : null; })(),
    tray: group('.dlv-foot .dlv-tray-foot :is(button, [role=button])'),
    trayBox: (() => { const b = s.querySelector('.dlv-foot .dlv-tray-foot')?.getBoundingClientRect(); return b && b.width > 0 ? [round(b.left), round(b.right)] : null; })(),
    bodyEnd: (() => { const b = s.querySelector(':scope > .dlv-body')?.getBoundingClientRect(); return b ? round(b.bottom) : null; })(),
    vh: innerHeight,
    hide: group('.dlv-notes .dlv-notes-hide'),
  };
})()`;

/**
 * A workbook's filter list (`xlsx`: `{ project, deliverable }`, the showcase's sheet with its `<autoFilter>`), opened
 * from a column's filter button as a member opens it, measured and (with `shot`) pictured: `{ facts, faults }`. On a
 * phone the sheet from the foot, edge to edge, its side padding 16px past each inset (16 upright), its checkboxes and
 * Reset/Apply as far in, its foot clear of the home indicator; elsewhere the popover as it was, inside the window.
 */
export async function filterList(app, d, mode, xlsx, shot = null) {
  const facts = [];
  const faults = [];
  const tag = `${mode}-${d.name}`;
  const l = d.safe.left, r = d.safe.right, b = d.safe.bottom;
  await app.run(`(__pill.go({ project: ${J(xlsx.project)}, screen: { kind: "deliverable", id: ${J(xlsx.deliverable)} } }), true)`);
  const drawn = await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-grid td`)}) && !!document.querySelector(${J(`${MAIN} .dlv-filter-btn`)})`, 40_000).then(() => true, () => false);
  if (!drawn) return { facts, faults: [`${tag} filter list: the workbook or its filter buttons did not draw`] };
  await settle(app);
  // The surface itself on a phone: its ground edge to edge, its side padding the insets exactly, and each of its rows'
  // controls between them (the top bar, a host's foot, the bottom tools; then Notes' Hide, Notes opened; then the tray
  // with a note waiting).
  const between = (what, g, need) => {
    if (!g) return void (need && faults.push(`${tag} surface: no ${what} measured`));
    if (d.phone && (g.l < l - 0.5 || g.r > m0.vw - r + 0.5)) faults.push(`${tag} surface: ${what} ${g.l}..${g.r} (${g.first} … ${g.last}) reach the insets (${l}, ${m0.vw - r})`);
  };
  const m0 = await app.run(SURFACE_CONTROLS);
  facts.push({ where: `${tag} surface`, m: m0 });
  if (!m0) faults.push(`${tag} surface: not drawn`);
  else {
    if (d.phone) {
      if (m0.placement !== "mobile") faults.push(`${tag} surface: placement ${J(m0.placement)} on a phone, wanted mobile`);
      if (m0.surface[0] > 0.5 || m0.surface[1] < m0.vw - 0.5) faults.push(`${tag} surface: its ground ${J(m0.surface)} is not edge to edge`);
      if (Math.abs(m0.pad[0] - l) > 0.5 || Math.abs(m0.pad[1] - r) > 0.5) faults.push(`${tag} surface: side padding ${J(m0.pad)}, wanted [${l}, ${r}]`);
    }
    between("top bar", m0.bar, true);
    between("host's foot", m0.foot, false);
    between("tools", m0.strip, d.phone);
    if (d.phone && m0.stripBox && (m0.stripBox[0] < l - 0.5 || m0.stripBox[1] > m0.vw - r + 0.5)) faults.push(`${tag} surface: the tools' strip ${J(m0.stripBox)} reaches the insets (${l}, ${m0.vw - r})`);
    // No Steer bar (the owner's call, #38561), and with nothing waiting no foot at all: the canvas has the height.
    if (m0.steerFoot) faults.push(`${tag} surface: a Steer bar is drawn`);
    if (m0.footRow) faults.push(`${tag} surface: a foot ${J(m0.footRow)} with nothing waiting`);
    if (shot) await shot(`${tag}-surface-idle`);
    const notes = `document.querySelector(${J(`${MAIN} .dlv-notes .dlv-notes-hide`)})`;
    if (!(await app.run(`!!${notes}`))) await app.run(`(document.querySelector(${J(`${MAIN} .dlv-notes-btn`)})?.click(), true)`);
    const opened = await app.until(`!!${notes} && ${notes}.getClientRects().length > 0`, 8_000).then(() => true, () => false);
    await settle(app);
    const m1 = opened ? await app.run(SURFACE_CONTROLS) : null;
    facts.push({ where: `${tag} surface, Notes open`, opened, hide: m1?.hide ?? null });
    if (m1) between("Notes' Hide", m1.hide, d.phone && d.width > d.height);
    else if (d.phone && d.width > d.height) faults.push(`${tag} surface: Notes did not open`);
    if (opened) {
      // Notes + send: a note written and added waits in Notes' Ready to send, and the tray at the foot sends it. Its
      // words and its send clear the insets on a phone on its side, as everything else does.
      const FIELD = `${MAIN} .dlv-notes textarea[placeholder="Add a note"]`;
      await app.run(`(() => { const t = document.querySelector(${J(FIELD)}); if (!t) return false; t.focus({ preventScroll: true }); t.value = "Check the Sahel total against October"; t.dispatchEvent(new InputEvent("input", { bubbles: true })); t.blur(); return true; })()`);
      await app.run(`(() => { const f = document.querySelector(${J(FIELD)})?.closest("form"); const b = f && [...f.querySelectorAll("button[type=submit]")].find((x) => x.textContent.trim() === "Add note"); b?.click(); return !!b; })()`);
      const staged = await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-foot .dlv-tray-foot`)}) && !!document.querySelector(${J(`${MAIN} .dlv-ready .dlv-note.is-draft`)})`, 10_000).then(() => true, () => false);
      await settle(app);
      const m2 = staged ? await app.run(SURFACE_CONTROLS) : null;
      facts.push({ where: `${tag} surface, a note ready to send`, staged, tray: m2?.tray ?? null, trayBox: m2?.trayBox ?? null, steerFoot: m2?.steerFoot ?? null });
      if (!m2) faults.push(`${tag} surface: a note added, no tray to send it`);
      else {
        if (m2.steerFoot) faults.push(`${tag} surface: a Steer bar is drawn with a note waiting`);
        between("tray (Notes + send)", m2.tray, true);
        if (d.phone && m2.trayBox && (m2.trayBox[0] < l - 0.5 || m2.trayBox[1] > m2.vw - r + 0.5)) faults.push(`${tag} surface: the tray ${J(m2.trayBox)} reaches the insets (${l}, ${m2.vw - r})`);
      }
      if (shot) await shot(`${tag}-surface-notes`);
      // Discarded, so the next window opens the file with nothing waiting.
      await app.run(`(() => { const b = [...document.querySelectorAll(${J(`${MAIN} .dlv-ready .dlv-note.is-draft button`)})].find((x) => x.textContent.trim() === "Discard"); b?.click(); return !!b; })()`);
      if (!(await app.until(`!document.querySelector(${J(`${MAIN} .dlv-foot .dlv-tray-foot`)})`, 8_000).then(() => true, () => false))) faults.push(`${tag} surface: the note was not discarded (the tray stays)`);
      await app.run(`(${notes}?.click(), true)`);
      await app.until(`!${notes}`, 5_000).catch(() => {});
      await settle(app);
    } else if (shot) await shot(`${tag}-surface-notes`);
  }
  // The Status column's (G: three values), as the showcase opens it, or else the first in view.
  await app.run(`(() => { const all = [...document.querySelectorAll(${J(`${MAIN} .dlv-filter-btn`)})]; const seen = (e) => { const q = e.getBoundingClientRect(); return q.width > 0 && q.left >= 0 && q.right <= innerWidth && q.top >= 0 && q.bottom <= innerHeight; }; const btn = all[6] && seen(all[6]) ? all[6] : all.find(seen) ?? all[6] ?? all[0]; btn.click(); return true; })()`);
  if (!(await app.until(`!!document.querySelector('.dlv-filter-pop .dlv-filter-item input') && !!document.querySelector('.dlv-filter-pop .dlv-filter-actions .dlv-btn')`, 10_000).then(() => true, () => false))) {
    return { facts, faults: [`${tag} filter list: did not open`] };
  }
  await settle(app);
  const m = await app.run(FILTER);
  facts.push({ where: `${tag} filter list`, m });
  const edge = (xs) => (xs.length ? [Math.min(...xs.map((x) => x.l)), Math.max(...xs.map((x) => x.r))] : null);
  const ins = m && edge(m.inputs), btns = m && edge(m.buttons);
  if (!m) faults.push(`${tag} filter list: not open`);
  else if (!ins || m.buttons.length !== 2) faults.push(`${tag} filter list: ${m.inputs.length} checkboxes, ${m.buttons.length} buttons (wanted Reset and Apply)`);
  else {
    if (m.overflowX > 0 || m.spill > 0) faults.push(`${tag} filter list: ${Math.max(m.overflowX, m.spill)}px sideways`);
    if (!m.bg || /^transparent$|rgba\([^)]*,\s*0\)$/.test(m.bg)) faults.push(`${tag} filter list: its background ${J(m.bg)} lets the page through`);
    if (d.phone) {
      // Its controls start inside its 1px side borders (the popover's own edge, kept on the sheet), then 16px past the inset.
      const L = 16 + l + m.border[0], R = m.vw - r - 16 - m.border[1];
      if (!m.sheet) faults.push(`${tag} filter list: not a sheet on a phone`);
      if (m.surface[0] > 0.5 || m.surface[1] < m.vw - 0.5) faults.push(`${tag} filter list: the sheet ${J(m.surface)} is not edge to edge`);
      if (Math.abs(m.pad[0] - (16 + l)) > 0.5 || Math.abs(m.pad[1] - (16 + r)) > 0.5) faults.push(`${tag} filter list: side padding ${J(m.pad)}, wanted [${16 + l}, ${16 + r}]`);
      if (ins[0] < L - 0.5 || ins[1] > R + 0.5) faults.push(`${tag} filter list: checkboxes ${ins[0]}..${ins[1]} not 16px past the insets (${L}, ${R})`);
      if (Math.abs(btns[0] - L) > 0.5 || Math.abs(btns[1] - R) > 0.5) faults.push(`${tag} filter list: Reset/Apply ${btns[0]}..${btns[1]}, wanted ${L}..${R} (16px past the insets, inside its ${J(m.border)}px borders)`);
      if (Math.abs(m.padB - Math.max(16, b)) > 0.5) faults.push(`${tag} filter list: its foot ${m.padB}px, wanted ${Math.max(16, b)}`);
      const low = Math.max(...m.buttons.map((x) => x.b));
      if (low > m.vh - b + 0.5) faults.push(`${tag} filter list: Reset/Apply end at ${low}, under the home indicator (${m.vh - b})`);
    } else {
      if (m.sheet) faults.push(`${tag} filter list: a sheet off a phone`);
      if (Math.abs(m.pad[0] - 12) > 0.5 || Math.abs(m.pad[1] - 12) > 0.5) faults.push(`${tag} filter list: the popover's padding ${J(m.pad)}, wanted [12, 12]`);
      if (m.box.w > 280.5) faults.push(`${tag} filter list: the popover ${m.box.w}px wide, wanted 280 at most`);
      if (m.surface[0] < -0.5 || m.surface[1] > m.vw + 0.5) faults.push(`${tag} filter list: the popover ${J(m.surface)} outside the window`);
      if (Math.min(ins[0], btns[0]) < m.surface[0] + 11.5 || Math.max(ins[1], btns[1]) > m.surface[1] - 11.5) faults.push(`${tag} filter list: controls ${Math.min(ins[0], btns[0])}..${Math.max(ins[1], btns[1])} outside the popover's 12px (${J(m.surface)})`);
    }
  }
  if (shot) await shot(`${tag}-filter-list`);
  await escape(app);
  await app.until(`!document.querySelector('.dlv-filter-pop')`, 5_000).catch(() => {});
  return { facts, faults };
}

/** The Stops on the live end and beside it, by where each is: the composer's, the running line's, the live end's. */
const STOPS = `[...document.querySelectorAll('.app.r27>.th button')].filter((b) => b.getClientRects().length > 0 && /^Stop(ping)?( |$)/.test((b.getAttribute('aria-label') || b.textContent).trim())).map((b) => b.closest('form.comp') ? 'composer' : b.closest('.live.le') ? 'le' : b.closest('.live .arun') ? 'arun' : b.className)`;
const LE_STOP = `document.querySelectorAll('.th .le [aria-label="Stop this turn"]').length`;
const QUESTION = {
  title: "Which day do we ship?",
  context: "The spring launch needs a day before Friday, when the events team closes bookings. Pick one so the turn can carry on.",
  blocking: true,
  parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }],
};

/**
 * A running turn held by its own question (`ownLine()` "you"): in a thread with a composer, no Stop on the live end
 * (the composer's is the one); in a helper (no composer), its own question is its parent's first (nothing on the live
 * end), and passed on to the member the live end's "Stop this turn" with "Waiting for your answer". No question put by
 * the member stands in for the helper's own. `{ facts, faults }`.
 */
export async function stops(app, mode, shot = null) {
  const facts = [];
  const faults = [];
  const open = async (id) => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    await app.until(`!!document.querySelector('#th-title')`, 15_000);
  };
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Asks while it runs", harness: "claude-code" }).answer`);
  const thread = made.output.row.id;
  await app.until(`!!__pill.the().row('thread', ${J(thread)})`, 10_000);
  await open(thread);
  await app.run(`__pill.the().send("thread.send", { thread: ${J(thread)}, text: "Show me plumbing at work" }).answer`);
  await app.until(`[...document.querySelectorAll('.live .arun .one')].some((e) => e.textContent === 'Running Rust tests')`, 30_000);
  cmd(app.hub, "ask.raise", { thread, ...QUESTION }, thread);
  await app.until(`!!document.querySelector('.th .live.le[data-le=you]')`, 15_000).catch((e) => faults.push(`${mode} messageable: ${e.message}`));
  await settle(app);
  const one = { stops: await app.run(STOPS), le: await app.run(LE_STOP), running: await app.run(`!!__pill.the().row('thread', ${J(thread)})?.turn`) };
  facts.push({ where: `${mode} messageable`, ...one });
  if (!one.running) faults.push(`${mode} messageable: the turn ended before it was measured`);
  if (one.le !== 0 || J(one.stops) !== J(["composer"])) faults.push(`${mode} messageable: Stops ${J(one.stops)} (live end ${one.le}), wanted none but the composer's`);
  if (shot) await shot(`${mode}-desktop-stop-messageable`);

  try {
    const helper = madeId(cmd(app.hub, "thread.create", { project: null, title: "Asks in a helper", harness: "claude-code", parent: { thread, as: "helper" } }));
    await app.until(`!!__pill.the().row('thread', ${J(helper)})`, 10_000);
    await open(helper);
    cmd(app.hub, "thread.send", { thread: helper, text: "Show me plumbing at work" }, thread);
    await app.until(`[...document.querySelectorAll('.live .arun .one')].some((e) => e.textContent === 'Running Rust tests')`, 30_000);
    // The helper's own question: the hub keeps its turn on it and hands it to the thread above first (`for_hive`, the
    // parent, as Hive is in a project), so it holds nothing on the helper's live end; passed on to the member
    // (`ask.escalate`, by the parent) it is the member's, its turn kept, and the live end waits for the answer.
    const helperRow = () => rows(app.hub, "thread").find((x) => x.id === helper);
    const TITLE = "Which day does the helper ship?";
    const askRow = () => rows(app.hub, "ask").find((a) => a.thread === helper && a.title === TITLE);
    const YOU = `!!document.querySelector('.th .live.le[data-le="you"]')`;
    const turnOf = (x) => (x == null ? null : String(x));
    cmd(app.hub, "ask.raise", { thread: helper, ...QUESTION, title: TITLE }, helper);
    const raised = askRow();
    if (!raised) throw new Error("the helper's question was not raised");
    const before = { turn: turnOf(raised.turn), helperTurn: turnOf(helperRow()?.turn), for_hive: raised.for_hive ?? null };
    // The page holds the question, the parent's (#37535 M4): only then does no "you" on the live end prove anything.
    before.synced = await app.until(`__pill.the().row('ask', ${J(raised.id)})?.for_hive === ${J(thread)}`, 10_000).then(() => true, () => false);
    if (!before.synced) faults.push(`${mode} helper: the page never held its question as the parent's (for_hive ${J(await app.run(`__pill.the().row('ask', ${J(raised.id)})?.for_hive ?? null`))})`);
    // Held a moment: a live end that reads "you" for an ask the Hive holds would come within it.
    await sleep(1_500);
    await settle(app);
    before.you = await app.run(YOU);
    before.kind = await app.run(`document.querySelector('.th .live.le')?.dataset.le ?? null`);
    facts.push({ where: `${mode} helper: its own question, the parent's to answer`, ...before });
    if (!before.turn || before.turn !== before.helperTurn) faults.push(`${mode} helper: its question's turn ${before.turn}, the helper's ${before.helperTurn}`);
    if (before.for_hive !== thread) faults.push(`${mode} helper: its question raised to ${J(before.for_hive)}, wanted the parent ${thread}`);
    if (before.you) faults.push(`${mode} helper: the live end reads "you" while the parent holds the question`);
    if (shot) await shot(`${mode}-desktop-stop-helper-hive`);
    cmd(app.hub, "ask.escalate", { ask: raised.id, note: "The member picks the day." }, thread);
    await app.until(YOU, 15_000).catch((e) => faults.push(`${mode} helper: passed on, no "you" live end: ${e.message}`));
    await settle(app);
    const passed = askRow();
    const two = {
      for_hive: passed?.for_hive ?? null,
      turn: turnOf(passed?.turn),
      helperTurn: turnOf(helperRow()?.turn),
      kind: await app.run(`document.querySelector('.th .live.le')?.dataset.le ?? null`),
      says: await app.run(`document.querySelector('.th .live.le[data-le="you"]')?.textContent.trim().replace(/\\s+/g, ' ') ?? null`),
      stops: await app.run(STOPS),
      le: await app.run(LE_STOP),
      composer: await app.run(`!!document.querySelector('.app.r27>.th form.comp')`),
      running: !!helperRow()?.turn,
    };
    facts.push({ where: `${mode} helper: passed on to the member`, ...two });
    if (!two.running) faults.push(`${mode} helper: the turn ended before it was measured`);
    if (two.for_hive) faults.push(`${mode} helper: passed on, still the Hive's (${two.for_hive})`);
    if (!two.turn || two.turn !== before.turn) faults.push(`${mode} helper: passed on, its turn ${two.turn}, wanted ${before.turn} kept`);
    if (two.kind !== "you" || !/Waiting for your answer/.test(two.says ?? "")) faults.push(`${mode} helper: the live end ${J(two.kind)} says ${J(two.says)}, wanted "Waiting for your answer"`);
    if (two.composer || two.le !== 1) faults.push(`${mode} helper: live end Stops ${two.le}, composer ${two.composer}; wanted "Stop this turn" alone`);
    if (shot) await shot(`${mode}-desktop-stop-helper`);
  } catch (e) {
    faults.push(`${mode} helper: ${String(e?.message ?? e).slice(0, 300)}`);
  }
  return { facts, faults };
}

/** Settings > General's Appearance opened with `?mode=paper` over a kept Dark: it names Light, as drawn. */
export async function appearance(app, shot = null) {
  const ROW = `[...document.querySelectorAll('.us-row.us-segrow')].find((r) => /^Appearance/.test(r.textContent.trim()))`;
  const read = () => app.run(`(() => { const r = ${ROW}; return { shown: r?.querySelector('.u-seg > [aria-checked=true]')?.textContent.trim() ?? null, mode: document.documentElement.dataset.mode, kept: localStorage.getItem('pill.theme'), light: matchMedia('(prefers-color-scheme: light)').matches }; })()`);
  const scheme = (v) => app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: v }] });
  const open = async (kept) => {
    await app.run(`(localStorage.setItem('pill.theme', ${J(kept)}), true)`);
    // A URL of its own each time: the same one again would be a same-document hash change, no reload, the kept theme
    // left as the page read it before.
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper&kept=${kept}#/settings/general` });
    await app.until(`typeof __pill !== 'undefined' && location.search.includes(${J(`kept=${kept}`)}) && document.documentElement.dataset.mode === 'paper'`, 30_000);
    await app.until(`!!${ROW}`, 20_000);
    await settle(app);
  };
  const facts = [];
  const faults = [];
  // ?mode=paper over a kept Dark: Light, as drawn.
  await scheme("dark");
  await open("dark");
  const dark = await read();
  facts.push({ where: "appearance: kept Dark, ?mode=paper", ...dark });
  if (dark.shown !== "Light") faults.push(`Appearance reads ${J(dark)} under ?mode=paper over a kept Dark, wanted Light`);
  if (shot) await shot("paper-desktop-settings-appearance");
  // #34810 m2: System kept, ?mode=paper, the device dark: Light; the device turned light with the page open, no
  // reload: System, as kept and as drawn.
  await open("system");
  const before = await read();
  await scheme("light");
  const flipped = await app.until(`(() => { const r = ${ROW}; return r?.querySelector('.u-seg > [aria-checked=true]')?.textContent.trim() === 'System'; })()`, 5_000).then(() => true, () => false);
  const after = await read();
  facts.push({ where: "appearance: kept System, ?mode=paper, the device dark then light", before, after });
  if (before.shown !== "Light") faults.push(`Appearance reads ${J(before)} under ?mode=paper over System on a dark device, wanted Light`);
  if (!flipped || after.shown !== "System") faults.push(`Appearance reads ${J(after)} once the device turned light (no reload), wanted System`);
  if (shot) await shot("paper-desktop-settings-appearance-system");
  await scheme("dark");
  await app.run(`(localStorage.setItem('pill.theme', 'dark'), true)`);
  return { facts, faults };
}

/** An idle thread outside any project, with a model picker in its composer. */
export const WIKI_SLUG = "ops/deploys/runbook";
/** An open choice ask in a thread of `project`, for its comment's paperclip (the Attach sheet's opener). */
export function askToComment(app) {
  const project = app.world.projects[0];
  const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Attach from a comment" }));
  cmd(app.hub, "ask.raise", { thread, ...QUESTION, blocking: false, title: "Which day for the launch post?" }, thread);
  const ask = rows(app.hub, "ask").find((a) => a.title === "Which day for the launch post?")?.id;
  if (!ask) throw new Error("no ask to comment on");
  return { project, thread, ask };
}
export async function idleThread(app) {
  const project = app.world.projects[0];
  await app.run(`Promise.race([__pill.the().send("wiki.write", { project: ${J(project)}, slug: ${J(WIKI_SLUG)}, title: "Runbook", summary: "How a deploy goes", body: "# Runbook\\n\\nHow a deploy goes, step by step.", expected_version: 0, change_summary: "New doc" }).answer, new Promise((r) => setTimeout(r, 10000))]).then(() => true)`).catch(() => null);
  const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Pick a model", harness: "claude-code" }).answer`);
  const id = made?.output?.row?.id;
  if (!id) throw new Error(`no thread: ${J(made).slice(0, 300)}`);
  await app.until(`!!__pill.the().row('thread', ${J(id)})`, 10_000);
  return id;
}

/** A thread in a project whose composer has a place chip (Where it runs): `{ project, thread }`, or null. */
export async function whereThread(app) {
  const all = rows(app.hub, "thread");
  const ids = [...new Set([app.world.threads[4], ...app.world.threads].filter(Boolean))];
  for (const id of ids) {
    const project = all.find((x) => x.id === id)?.project;
    if (!project) continue;
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    if (await app.until(`!!document.querySelector('.th .comp .pkc.plc')`, 8_000).then(() => true, () => false)) return { project, thread: id };
  }
  return null;
}

/** The windows as the contact sheets name them. */
const SURFACE_NAMES = {
  "phone-land-iphone": "Phone landscape · iPhone (59 / 59)",
  "phone-land-android": "Phone landscape · Android (48 / 0)",
  "phone-land-tab": "Phone landscape · browser tab (0 / 0)",
  "phone-port": "Phone portrait (0 / 0)",
  "ipad-port": "Tablet portrait (iPad)",
  desktop: "Desktop",
};

/**
 * One labelled JPEG per picture set, Ink over Paper, each window side by side, drawn by the browser itself from the
 * pictures in `out` (`contact-<what>.jpg`); a picture not taken is said so in its place. The paths written.
 */
export async function contactSheets(app, out) {
  // Owner-facing: plain words in every title and caption, never a CSS selector or a field's name.
  const sets = [
    { what: "filter-list", title: "Workbook filter list: a sheet from the bottom on phones, clear of the notch or camera when sideways; a popover on tablet and desktop", files: (m) => FILTER_DEVICES.map((d) => [SURFACE_NAMES[d.name], `${m}-${d.name}-filter-list.jpg`]) },
    { what: "surface-idle", title: "Workbook open, nothing waiting to send: no bar at the bottom, the sheet has the full height; on a phone on its side it clears the notch or camera", files: (m) => FILTER_DEVICES.map((d) => [SURFACE_NAMES[d.name], `${m}-${d.name}-surface-idle.jpg`]) },
    { what: "surface", title: "Workbook with a note ready to send: Notes, and the send bar at the bottom; on a phone on its side both clear the notch or camera", files: (m) => FILTER_DEVICES.map((d) => [SURFACE_NAMES[d.name], `${m}-${d.name}-surface-notes.jpg`]) },
    { what: "where-picker", title: "Where it runs picker: a sheet on phones, a popover on tablet and desktop", files: (m) => DEVICES.map((d) => [SURFACE_NAMES[d.name], `${m}-${d.name}-where-picker.jpg`]) },
    { what: "more-health", title: "Health on phones: More › Health, as you see it", files: (m) => DEVICES.filter((d) => d.phone).map((d) => [SURFACE_NAMES[d.name], `${m}-${d.name}-more-health.jpg`]) },
    { what: "health-sheet", title: "Health: a popover on tablet and desktop", files: (m) => DEVICES.map((d) => [d.phone ? `${SURFACE_NAMES[d.name]} · Health sheet (CSS preview; phones show Health in More)` : SURFACE_NAMES[d.name], `${m}-${d.name}-health-sheet.jpg`]) },
    { what: "stop-helper", title: "A helper thread's own blocking question: answered by its parent thread first, then passed on to you", files: (m) => [["Desktop · held by the parent thread", `${m}-desktop-stop-helper-hive.png`], ["Desktop · passed on to you: Waiting for your answer", `${m}-desktop-stop-helper.png`]] },
  ];
  const made = [];
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  for (const set of sets) {
    const row = (mode, label) =>
      `<section><h2>${label}</h2><div class="row">${set
        .files(mode)
        .map(([name, file]) => `<figure>${existsSync(join(out, file)) ? `<img src="${esc(file)}">` : `<div class="none">not taken</div>`}<figcaption>${esc(name)}</figcaption></figure>`)
        .join("")}</div></section>`;
    const html = `<!doctype html><meta charset="utf-8"><style>body{margin:0;padding:24px;background:#1b1c1a;color:#eee;font:14px/1.3 system-ui,sans-serif;width:max-content}h1{font-size:20px;margin:0 0 16px}h2{font-size:15px;margin:16px 0 8px;color:#bbb}.row{display:flex;gap:16px;align-items:flex-end}figure{margin:0}img{display:block;height:300px;width:auto;border:1px solid #444;border-radius:6px}.none{height:300px;width:200px;display:grid;place-items:center;border:1px dashed #666;border-radius:6px;color:#999}figcaption{margin-top:6px;font-size:13px;color:#ccc}</style><h1>${esc(set.title)}</h1>${row("ink", "Ink (Dark)")}${row("paper", "Paper (Light)")}`;
    const page = join(out, `contact-${set.what}.html`);
    writeFileSync(page, html);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 800, deviceScaleFactor: 0, mobile: false });
    await app.send("Page.navigate", { url: pathToFileURL(page).href });
    await app.until(`document.readyState === 'complete' && [...document.images].every((i) => i.complete && i.naturalWidth > 0)`, 20_000);
    const box = await app.run(`({ w: Math.ceil(document.body.getBoundingClientRect().width), h: Math.ceil(document.body.getBoundingClientRect().height) })`);
    await app.send("Emulation.setDeviceMetricsOverride", { width: box.w, height: box.h, deviceScaleFactor: 0, mobile: false });
    await sleep(200);
    const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 80, clip: { x: 0, y: 0, width: box.w, height: box.h, scale: 1 } });
    const file = join(out, `contact-${set.what}.jpg`);
    writeFileSync(file, Buffer.from(g.data, "base64"));
    made.push(file);
  }
  return made;
}

export async function toMode(app, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
}

// ---------------------------------------------------------------- the run (as a script)

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const out = resolve(process.argv[2] ?? "shots/ux-audit-wave-f1-f2a-residuals");
  mkdirSync(out, { recursive: true });
  const notes = [];
  const faults = [];
  const take = (r) => (notes.push(...r.facts), faults.push(...r.faults));
  {
    const app = await openApp({ width: 1440, height: 900 });
    const shot = async (name) => {
      await settle(app);
      const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 72, clip: { x: 0, y: 0, width: await app.run("innerWidth"), height: await app.run("innerHeight"), scale: 0.5 } });
      writeFileSync(join(out, `${name}.jpg`), Buffer.from(g.data, "base64"));
    };
    try {
      const thread = await idleThread(app);
      const attach = askToComment(app);
      const where = await whereThread(app);
      notes.push({ where: "the thread with a place chip", at: where });
      const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
      const seeded = await seedShowcase(app.hub);
      const xlsx = { project: seeded.project, deliverable: seeded.files.xlsx.deliverable };
      notes.push({ where: "the workbook with a filter", at: xlsx });
      for (const mode of ["ink", "paper"]) {
        await toMode(app, mode);
        for (const d of DEVICES) {
          console.log(`step: ${mode} ${d.name}`);
          try {
            await size(app, d);
            take(await overlays(app, d, mode, thread, shot, app.world.projects[0], attach, where));
          } catch (e) {
            faults.push(`${mode} ${d.name}: ${String(e?.message ?? e).slice(0, 400)}`);
          }
        }
        for (const d of FILTER_DEVICES) {
          console.log(`step: ${mode} ${d.name} filter list`);
          try {
            await size(app, d);
            take(await filterList(app, d, mode, xlsx, shot));
          } catch (e) {
            faults.push(`${mode} ${d.name} filter list: ${String(e?.message ?? e).slice(0, 400)}`);
          }
        }
        await size(app, DEVICES.at(-1));
      }
      try {
        take(await appearance(app, shot));
      } catch (e) {
        faults.push(`appearance: ${String(e?.message ?? e).slice(0, 400)}`);
      }
    } finally {
      await app.close();
    }
  }
  for (const mode of ["ink", "paper"]) {
    const app = await openApp({ width: 1440, height: 900, hover: true, room: WAKE_ROOM });
    try {
      await toMode(app, mode);
      take(
        await stops(app, mode, async (name) => {
          await settle(app);
          await app.shot(join(out, `${name}.png`));
        }),
      );
      if (mode === "paper") notes.push({ where: "contact sheets", made: await contactSheets(app, out) });
    } catch (e) {
      faults.push(`${mode} stops: ${String(e?.message ?? e).slice(0, 400)}`);
    } finally {
      await app.close();
    }
  }
  writeFileSync(join(out, "notes.json"), J({ notes, faults }, null, 2) + "\n");
  for (const n of notes) console.log(`note ${J(n)}`);
  console.log(`faults (${faults.length}):\n${faults.join("\n")}`);
  process.exit(faults.length ? 1 : 0);
}
