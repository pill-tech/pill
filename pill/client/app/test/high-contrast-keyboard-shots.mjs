// Pictures of what High Contrast's second wave draws (waves/active #68051), in the running app, for the UI quality gate's
// look by eye: where the keyboard is (a button, a rail tile, a row, a dock tab, a field, a menu's item, and a sheet that
// holds the focus itself and shows none), the wordmark on the system's palette whatever Pill's mode, and the older
// controls (a dropdown, buttons, At once's stepper, the Assistant's tabs, Access and New senders, the wiki's open doc,
// the phone's New and More). At the desktop (1440x900, a mouse), a tablet (834x1194, a finger) and a phone (390x844, a
// finger), in the dark and the light High Contrast; each also as it was (`-before`: this wave's own rules taken out of the
// page), and with no forced colors as the control. `boxes.json` beside them says where in each its controls are, in
// CSS pixels, for a sheet of close crops. What it shares with high-contrast-forced-colors.test.mjs is exported.
// Not a test of the suite.
//
//   CHROME=… node test/high-contrast-keyboard-shots.mjs <folder> [a pattern: only the pictures whose names match it]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { seedPrDeliverables } from "../demo/pr-deliverables.mjs";
import { ROUTES } from "./input-counter-sizing.mjs";
import { COMPOSER, HARNESS, MODES, SETUP, VIEWS, at, atScene, media, offering, openComposer, openSetup, openView, scenes, seedScenes, wait } from "./high-contrast-forced-colors-shots.mjs";

const J = JSON.stringify;
const HOME = { hash: "", ready: `!!document.querySelector('.col, .main')` };
const go = (place) => `(__pill.go(${J(place)}), true)`;
const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
/** The Assistant on its stand-in (contacts, requests waiting, channels), at one of its places. */
const assistant = (screen) => `__pill.assistant.fixture({}); ${go({ project: null, screen: { kind: "assistant", ...screen } })}`;
const into = (selector, block = "center") => (app) => app.run(`(document.querySelector(${J(selector)})?.scrollIntoView({ block: ${J(block)} }), true)`).then(() => wait(250));

/** Where this wave's controls are: one of `scenes` each, or null where a size has none. */
export function places(ids) {
  const route = (name) => ROUTES(ids).find((r) => r.name === name);
  return {
    // Home's page: its asks each with a button of the older kind, painted in a token of its own.
    home: () => ({ name: "home", ...HOME, open: go({ project: null, screen: { kind: "overview" } }), opened: `!!document.querySelector('.gl .gl-do')` }),
    tabs: () => ({ name: "assistant-tabs", ...HOME, open: assistant({ tab: "requests" }), opened: `document.querySelectorAll('.asx .atabs [data-slot=tabs-tab]').length === 3 && !!document.querySelector('.asx .atabs .rc')` }),
    access: () => ({ name: "assistant-access", ...HOME, open: assistant({ tab: "approved", sel: asId("ctc", 2) }), opened: `!!document.querySelector('.asx .adp [data-sec=access] .aacs')`, act: into(".asx .adp [data-sec=access]") }),
    senders: () => ({ name: "assistant-senders", ...HOME, open: assistant({ tab: "requests", sel: "new-senders" }), opened: `!!document.querySelector('.asx .adp .aopts input:checked')` }),
    channel: () => ({ name: "assistant-channel", ...HOME, open: go({ project: null, screen: { kind: "assistant", tab: "lines", sel: "line:Telegram" } }), opened: `!!document.querySelector('.asx .adp .sel.pd-sel > select')`, act: into(".asx .adp .sel.pd-sel") }),
    preapprove: () => ({ name: "preapprove-sheet", ...HOME, open: `${assistant({ tab: "requests" })}; const press = () => { const b = [...document.querySelectorAll('.asx .apreb')].find((e) => e.getClientRects().length); b ? b.click() : setTimeout(press, 50); }; press()`, opened: `!!document.querySelector('.apd form.apf .aseg') && !!document.querySelector('.apd .u-sheet-f .btn, .apd.u-sheet-in .u-sheet-f .btn')` }),
    // The assistant's own chat, on a stand-in conversation: a message box of its own.
    chat: () => ({ name: "chat-box", ...HOME, open: `__pill.inApp.standIn({ feed: { rev: 1, thread: "thr_stand_in", typing: false, in_app_read_at: 1, messages: [{ message_id: "m1", side: "in", text: "Moved to Thursday, 15:00.", at: Date.now() - 60_000 }], reactions: {} } }).then(() => __pill.go({ project: null, screen: { kind: "in-app" } }))`, opened: `!!document.querySelector('.iac-field textarea')` }),
    roles: () => ({ ...route("roles"), name: "roles", ready: `!!document.querySelector('.rlp .nst') && !!document.querySelector('.rlp .rl-at .sel.pd-sel > select') && !!document.querySelector('.rlp .rla > .ib')` }),
    machine: () => ({ ...route("machine"), name: "machine" }),
    // Inbox history's filters, in a sheet where its page is narrow: a finger's dropdown lies over its whole row.
    filters: (_, finger) => (finger ? { name: "inbox-filters", hash: "#/inbox/history", ready: `!!document.querySelector('.main.ih .ih-fb')`, open: `document.querySelector('.main.ih .ih-fb').click()`, opened: `document.querySelectorAll('.ih-sheet .ih-f select').length >= 3` } : null),
    // A narrow pane keeps the list in a sheet of its own ("Docs"); a phone's list is a screen, its doc another.
    wiki: (phone) => (phone ? null : { name: "wiki", ...HOME, open: go({ project: ids.project, screen: { kind: "wiki", slug: "architecture" } }), opened: `!!document.querySelector('.wk .wk-md, .wk .wk-body, .wk h1')`, act: openDocs }),
    dock: (phone) => (phone ? { name: "dock", ...HOME, ready: `!!document.querySelector('.u-dock-b[data-tab=home][aria-current=page]') && !!document.querySelector('.u-dock-b[data-tab=more] > .u-dock-dot')` } : null),
    dockInbox: (phone) => (phone ? { name: "dock-inbox", ...HOME, open: go({ project: null, screen: { kind: "needs" } }), opened: `!!document.querySelector('.u-dock-b[data-tab=needs][aria-current=page] > .u-dock-n')` } : null),
    dockMore: (phone) => (phone ? { name: "dock-more", ...HOME, open: go({ project: null, screen: { kind: "usage" } }), opened: `!!document.querySelector('.u-dock-b[data-tab=more][aria-current=page] > .u-dock-dot')` } : null),
  };
}
async function openDocs(app) {
  const row = `!!document.querySelector('.wk-row[aria-current=page]')?.getClientRects().length`;
  if (await app.until(row, 1_500).then(() => true, () => false)) return;
  await app.run(`([...document.querySelectorAll('.wk button')].find((b) => b.getClientRects().length && /^Docs/.test((b.getAttribute('aria-label') ?? b.textContent).trim()))?.click(), true)`);
  await app.until(row, 10_000);
  await wait(500);
}

const KEYS = { Tab: 9, Enter: 13, Escape: 27, ArrowUp: 38, ArrowDown: 40, ArrowRight: 39 };
/** A key pressed as a keyboard presses it: the browser's own modality, and the app's (`data-kbd`). */
export async function key(app, k, modifiers = 0) {
  const vk = KEYS[k];
  const text = k === "Enter" ? { text: "\r" } : {};
  await app.send("Input.dispatchKeyEvent", { type: k === "Enter" ? "keyDown" : "rawKeyDown", key: k, code: k, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers, ...text });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: k, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers });
}
/** The focus moved by a keyboard to the first `selector` in sight: Tab first, so what follows is a keyboard's. */
export async function keyTo(app, selector) {
  await key(app, "Tab");
  const on = await app.run(`(() => { const e = [...document.querySelectorAll(${J(selector)})].find((x) => x.getClientRects().length); if (!e) return null; e.scrollIntoView({ block: 'nearest' }); e.focus({ focusVisible: true }); return document.activeElement === e && e.matches(':focus-visible'); })()`);
  if (!on) throw new Error(`${selector} did not take the keyboard's focus (${on})`);
  await wait(250);
}
/** The project's menu opened from the keyboard, on its second item. */
export async function openMenu(app) {
  await keyTo(app, ".pj [data-slot=menu-trigger]");
  await key(app, "Enter");
  await app.until(`!!document.querySelector('[data-slot=menu-content]:popover-open [role^=menuitem]')`, 5_000);
  await wait(250);
  await key(app, "ArrowDown");
  await wait(250);
}

/**
 * Page code: how the control the keyboard is on says so in High Contrast. `by` is a `ring` (its own, its face's or its
 * row's), a `line` (a field's 2px), a `fill` (a menu's item), a `caret`, or `none`; null with the focus nowhere. `fault`:
 * no mark on something pressed or typed in, a ring some list, strip or window cuts, or one in the ink of what it is drawn on.
 */
export const STOP = `(() => {
  const a = document.activeElement; if (!a || a === document.body) return null;
  const name = (e) => e.tagName.toLowerCase() + (typeof e.className === 'string' && e.className ? '.' + e.className.trim().split(/\\s+/).slice(0, 3).join('.') : '') + (e.getAttribute('role') ? '[' + e.getAttribute('role') + ']' : '');
  const what = name(a.parentElement) + '>' + name(a);
  if (a.tagName === 'IFRAME') return { by: 'frame', what };
  const sys = (c) => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:' + c; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; };
  const H = sys('Highlight'), HT = sys('HighlightText'), CT = sys('CanvasText');
  const ringOf = (e, p) => { const s = getComputedStyle(e, p); return s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) >= 2 ? { w: parseFloat(s.outlineWidth), off: parseFloat(s.outlineOffset), c: s.outlineColor === HT && HT !== CT ? 'HT' : s.outlineColor === CT ? 'CT' : s.outlineColor } : null; };
  const near = [a, a.nextElementSibling, ...a.children, a.parentElement, a.parentElement?.parentElement, a.closest('tr, label, .us-row')].filter(Boolean);
  const told = (r) => ['HT', 'CT'].includes(r?.c), ours = (x) => told(ringOf(x));
  // On a layer of its own: over it, or behind it where that is its face (New thread's place on a phone).
  const layer = ringOf(a, '::after') ? '::after' : !near.some(ours) && told(ringOf(a, '::before')) ? '::before' : null;
  const over = layer && ringOf(a, layer), e = over ? a : near.find(ours);
  // A message box's is an outline of the selection's colour, inside.
  const box = a.closest('.comp, .iac-field'), typed = !!box && a.matches('textarea, input, .rte') && ringOf(box)?.c === H;
  const line = typed || near.concat(a.closest('.u-search, .fld, .srch, .us-step, .lnnum, .um-secret-box, .nst') ?? []).some((x) => [undefined, '::after'].some((p) => getComputedStyle(x, p).boxShadow.startsWith(H + ' 0px 0px 0px 2px inset')));
  // A phone's choice that is its whole row: its select is over it, clear, and the row has the ring.
  if (line && getComputedStyle(a.closest('.sel') ?? a).opacity !== '0') return { by: 'line', what, fault: e ? 'a ring and a line' : null };
  if (getComputedStyle(a).backgroundColor === H && a.matches('[role^=menuitem], [role=option]')) return { by: 'fill', what };
  // What is typed into shows its caret alone only by a fault; what only scrolls or holds others has nothing.
  if (!e) return a.matches('textarea, [contenteditable], [role=textbox], input:not([type=checkbox], [type=radio], [type=range])') ? { by: 'caret', what, fault: 'no line' } : a.matches('button, a[href], select, summary, input, [role=button], [role=link], [role=tab], [role=radio], [role=checkbox], [role=switch], [role=slider], [role=separator], [role=treeitem], [role=option], [role^=menuitem]') ? { by: 'none', what, fault: 'no mark' } : { by: 'holder', what };
  const ring = over ?? ringOf(e), whole = e.getBoundingClientRect(), px = (v) => parseFloat(v) || 0, es = getComputedStyle(e);
  // On a layer of its own (a finger's button, a tab whose fill is less than its box): that layer's box, from its insets.
  const as = over && getComputedStyle(a, layer);
  const b = over ? { left: whole.left + px(es.borderLeftWidth) + px(as.left), top: whole.top + px(es.borderTopWidth) + px(as.top), right: whole.right - px(es.borderRightWidth) - px(as.right), bottom: whole.bottom - px(es.borderBottomWidth) - px(as.bottom) } : whole;
  const g = ring.off + ring.w, r = { l: b.left - g, t: b.top - g, r: b.right + g, b: b.bottom + g };
  const cut = [];
  // A ring on a layer of the element's own is cut by the element too.
  for (let p = over ? e : e.parentElement; p && p !== document.documentElement; p = p.parentElement) { const s = getComputedStyle(p); const q = p.getBoundingClientRect(); const x = { l: q.left + p.clientLeft, t: q.top + p.clientTop }; x.r = x.l + p.clientWidth; x.b = x.t + p.clientHeight; if (s.overflowX !== 'visible') { if (r.l < x.l - .5) cut.push('l' + (x.l - r.l).toFixed(0) + name(p)); if (r.r > x.r + .5) cut.push('r' + (r.r - x.r).toFixed(0) + name(p)); } if (s.overflowY !== 'visible') { if (r.t < x.t - .5) cut.push('t' + (x.t - r.t).toFixed(0) + name(p)); if (r.b > x.b + .5) cut.push('b' + (r.b - x.b).toFixed(0) + name(p)); } if (s.position === 'fixed') break; }
  if (r.l < -.5 || r.t < -.5 || r.r > innerWidth + .5 || r.b > innerHeight + .5) cut.push('window');
  const under = (() => { for (let p = e; p; p = p.parentElement) { const c = getComputedStyle(p).backgroundColor; if (c !== 'rgba(0, 0, 0, 0)') return c; if (ring.off >= 0) break; } return null; })();
  // Whether it stands on the fill, which may be painted short of the box.
  const painted = whole.top + (es.backgroundClip === 'border-box' ? 0 : px(es.borderTopWidth)) + (es.backgroundClip === 'content-box' ? px(es.paddingTop) : 0);
  const wrong = ring.off < 0 && r.t >= painted && ((under === H) !== (ring.c === 'HT'));
  return { by: 'ring', what, ring, cut: cut.slice(0, 2), fault: cut.length ? 'cut' : wrong ? 'its ink' : null };
})()`;

/** The iOS app as the page sees it: Capacitor's global and a `PillNative` with Face ID that never unlocks (notifications-shots.mjs). */
const IOS = `(() => { const plugin = { biometricsAvailable: async () => ({ kind: "face" }), biometricsAuthenticate: async () => ({ ok: false }), pushPermission: async () => ({ state: "prompt" }), qrScan: async () => ({ text: null }), keyboardInset: async () => ({ height: 0 }), appUrlOpen: async () => ({ url: null }), quickAnswersTake: async () => ({ answers: [] }), getPendingShare: async () => ({ share: null }), addListener: () => ({ remove() {} }) }; window.Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios", registerPlugin: () => plugin }; })();`;
/**
 * Every place the lockup stands: its element, and how the page is brought there (`o` as `at` takes it). `narrow` is the
 * sidebar at its least width, where the buddy stands alone. Each leaves the page as a fresh load finds it.
 */
export const LOCKUPS = {
  sidebar: { sel: ".sh > .wmk", go: (app, o) => at(app, { ...o, hash: "", ready: `!!document.querySelector('.sh > .wmk svg')` }) },
  narrow: {
    sel: ".sh > .wmk",
    wide: true,
    go: async (app, o) => {
      await app.run(`(localStorage.setItem("pill.sidebar.width.v1", "180"), true)`);
      await at(app, { ...o, hash: "", ready: `!!document.querySelector('.sh > .wmk svg')` });
      await app.run(`(localStorage.removeItem("pill.sidebar.width.v1"), document.querySelector('.app > .sh').setAttribute('data-pw', 'le460 le520 lt212 lt236 lt252 lt288'), true)`);
    },
  },
  lock: {
    sel: ".alk > .wmk",
    go: async (app, o) => {
      const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: IOS });
      try {
        await app.run(`(localStorage.setItem("pill.appLock", "1"), true)`);
        await load(app, o, `/?mode=${o.mode}`, `!!document.querySelector('.alk > .wmk svg')`);
      } finally {
        await app.run(`(localStorage.removeItem("pill.appLock"), true)`);
        await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
      }
    },
  },
  signin: {
    sel: ".gate .gth > .wmk",
    go: async (app, o) => {
      await app.run(`(sessionStorage.setItem("hc.hub", localStorage.getItem("pill.hub") ?? ""), localStorage.removeItem("pill.hub"), true)`);
      await app.send("Network.enable", {});
      await app.send("Network.setBlockedURLs", { urls: ["*/pill.json*"] });
      try {
        await load(app, o, `/?mode=${o.mode}`, `!!document.querySelector('.gate .gc') && !!document.querySelector('.gate .wmk svg')`);
      } finally {
        await app.send("Network.setBlockedURLs", { urls: [] });
        await app.run(`(() => { const h = sessionStorage.getItem("hc.hub"); if (h) localStorage.setItem("pill.hub", h); return true; })()`);
      }
    },
  },
  // The first sync's screen, put up by hand as the lint puts it up.
  sync: {
    sel: ".isg .gth > .wmk",
    go: async (app, o) => {
      await at(app, { ...o, hash: "", ready: `!!document.querySelector('.col, .main')` });
      await app.run(`__pill.showSync({ phase: "syncing", rows: 4200, totalRows: 9800 }).then(() => true)`);
      await app.until(`!!document.querySelector('.isg .gth > .wmk svg')`, 10_000);
      await wait(400);
    },
  },
  secret: { sel: ".vf-foot > .vf-wmk", go: (app, o) => load(app, o, `/secret?mode=${o.mode}`, `!!document.querySelector('.vf-page .vf-wmk svg')`) },
};
/** As `at`, for a page that is no screen of the app's: its address, and what says it is drawn. */
async function load(app, o, path, ready) {
  await app.send("Emulation.setTouchEmulationEnabled", o.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: media(o) });
  await app.send("Emulation.setDeviceMetricsOverride", { width: o.width, height: o.height, deviceScaleFactor: 0, mobile: o.width <= 600 });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}${path}` });
  await app.until(ready, 30_000);
  await wait(500);
}

/**
 * The page as it was: this wave's rules taken out of its stylesheets; how many went. Rule by rule: the build joins
 * neighbouring blocks of one media query, so a block of this wave's can hold an older rule too (the older field pills'
 * line, a page history's picked version, the setup guide's), which stays.
 */
export const BEFORE = `(() => {
  let gone = 0;
  const own = /\\.u-dock-new:focus-visible|\\.btn\\.pri|\\.sel\\.pd-sel|\\.nst\\b|\\.wk-row|\\.atabs|\\.wmk\\.wmk|\\.vf-wmk|\\.us-long|\\.rlp \\.rlm|\\.ntp-pill|\\.iac-send|\\.dlc-act/;
  const older = (sel) => /\\.pgr-vs/.test(sel) || (/\\.fld\\b|\\.slr\\b|\\.onb\\b/.test(sel) && !/focus-visible/.test(sel));
  const walk = (list) => { for (let i = list.cssRules.length - 1; i >= 0; i--) {
    const r = list.cssRules[i];
    if (!(r instanceof CSSMediaRule) || !/forced-colors: active/.test(r.conditionText)) continue;
    const all = own.test(r.cssText);
    for (let k = r.cssRules.length - 1; k >= 0; k--) {
      const sel = r.cssRules[k].selectorText ?? r.cssRules[k].cssText;
      if (all ? !older(sel) : /^(\\.u-dock-new > i|\\.u-dock-dot)$/.test(sel)) { r.deleteRule(k); gone++; }
    }
  } };
  for (const s of document.styleSheets) walk(s);
  // And the one it took away: a pager's shut press had an outline of its own.
  const was = document.createElement('style');
  was.textContent = '@media (forced-colors: active) { .us-page .ppg .ppn:is([aria-disabled="true"], [data-disabled], :disabled) { outline: 1px solid GrayText; outline-offset: -1px; } }';
  document.head.append(was);
  return gone;
})()`;

/** General's long choices read: until the hub answers they are shut, drawn grey. */
async function settled(app) {
  for (let still = 0, tries = 0; still < 3 && tries < 60; tries++) {
    still = (await app.run(`!document.querySelector('.us-page :is(.us-long, select):is(:disabled, [aria-disabled="true"])')`)) ? still + 1 : 0;
    await wait(250);
  }
}

/** Where a picture's controls are: every one in sight of `CLOSE`'s by the picture's name, else what has the focus. */
const CLOSE = {
  home: [".gl .gl-do"],
  "assistant-tabs": [".asx .atabs", ".asx .amh > :is(.btn, .ib)"],
  "assistant-access": [".asx .adp .aacs"],
  "assistant-senders": [".asx .adp .aopts"],
  "assistant-channel": [".asx .adp .sel.pd-sel:first-of-type", ".asx .lnsty .chip.styc"],
  "preapprove-sheet": [".u-sheet-in"],
  roles: [".rlp .rlm .u-mp-chip", ".rlp .rl-at .sel", ".rlp .nst", ".rlp .rla"],
  machine: [".us-page .nst", ".us-page .us-row-e .sel.pd-sel"],
  "inbox-filters": [".ih-sheet .ih-f"],
  wiki: [".wk .wk-search, .wk-search", ".wk-row"],
  dock: [".u-dock"],
  "dock-inbox": [".u-dock"],
  "dock-more": [".u-dock"],
  "place-pill": [".ntp-pill"],
  "inbox-pill": [".isp-pill"],
  "focus-chat-send": [".iac-comp"],
  "message-box": [".comp"],
  "chat-box": [".iac-comp"],
  "focus-chat-box": [".iac-comp"],
  "focus-chip": [".rlp .rlm .u-mp-chip", ".rlp .rl-at .sel"],
  "focus-message-box": [".comp"],
  "focus-at-list": [".mnp .mni[data-highlighted]", ".comp"],
  "focus-start-in": [".ntp-l", ".ntp-pill"],
  "focus-menu-item": ["[data-slot=menu-content]:popover-open"],
  "focus-sheet": [".u-sheet-in"],
  general: [".us-page .us-long > .us-row-e", ".us-page .us-row-e > .sel.pd-sel"],
  "focus-search": [".u-search"],
  "focus-dropdown": [".rlp .rl-at .sel", ".rlp .rlm .u-mp-chip", ".rlp .nst"],
  "focus-choice": [".us-page .hx-seg"],
  "focus-assistant-tab": [".asx .atabs"],
};
const BOXES = (sels) => `(() => {
  const all = ${J(sels)} ? ${J(sels)}.flatMap((s) => [...document.querySelectorAll(s)].filter((e) => { const r = e.getBoundingClientRect(); return e.getClientRects().length && r.top < innerHeight && r.bottom > 0; }).slice(0, 3)) : [document.activeElement];
  const b = all.map((e) => e.getBoundingClientRect());
  return b.length ? [Math.min(...b.map((r) => r.left)), Math.min(...b.map((r) => r.top)), Math.max(...b.map((r) => r.right)), Math.max(...b.map((r) => r.bottom))].map(Math.round) : null;
})()`;

/** A new discussion with nothing typed: the words a scene before left are kept as a draft. */
export async function compose(app) {
  await openComposer(app);
  await app.run(`(() => { document.querySelector('#msg').focus(); document.execCommand('selectAll'); document.execCommand('delete'); return true; })()`);
  await wait(200);
}

/** An app whose hub offers the pull request card, a thread with one in it, and that thread as a scene. */
export async function openPr(options) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = offering(had, "git_forges_pr_card");
  try {
    const app = await openApp(options);
    const w = seedPrDeliverables(app.hub);
    const act = `.dlc-list > .dlc[data-deliverable="${w.github.deliverable}"] > .dlc-head > .dlc-act`;
    return { app, act, scene: { name: "pr-card", ...HOME, open: go({ project: w.project, screen: { kind: "thread", id: w.thread } }), opened: `(() => { const e = document.querySelector(${J(act)}); e?.scrollIntoView({ block: "center" }); return !!e && !!e.closest(".dlc").querySelector(".fpr"); })()` } };
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

/** What the keyboard is shown on: the scene, and what is focused in it (`do` once it is open). */
function focusShots(phone, all, own) {
  const on = (sel) => (app) => keyTo(app, sel);
  return [
    ["button", HARNESS, on(".us-page .u-btn:not(:disabled)")],
    ["choice", HARNESS, on('.us-page .hx-seg > [aria-checked="true"]')],
    ["rail-tile", all.nav, on(".rail > button:not([aria-current])")],
    ["rail-tile-open", all.nav, on(".rail > button[aria-current]")],
    ...(phone ? [["dock-tab", all.nav, on(".u-dock-b[data-tab=search]")], ["dock-tab-open", all.nav, on('.u-dock-b[aria-current="page"]')], ["dock-inbox-open", own.dockInbox, on('.u-dock-b[aria-current="page"]')], ["dock-inbox-99", own.dockInbox, async (app) => (await app.run(`(document.querySelector('.u-dock-b[data-tab=needs] > .u-dock-n').textContent = '99+', true)`), await keyTo(app, '.u-dock-b[aria-current="page"]'))], ["dock-more-open", own.dockMore, on('.u-dock-b[aria-current="page"]')], ["dock-new", all.nav, on(".u-dock-new")]] : [["row", all.project, on(".col .row:not([aria-current])")], ["row-open", all.project, on(".col .row[aria-current]")]]),
    ["assistant-tab", own.tabs, on('.atabs [data-slot=tabs-tab][aria-selected="true"]')],
    ["dropdown", own.roles, on(".rlp .rl-at .sel.pd-sel > select")],
    ["search", all.search, async (app) => (await settled(app), await keyTo(app, ".u-search > .u-search-in"))],
    ["chip", own.roles, on(".rlp .rlm .u-mp-chip")],
    ["chat-box", own.chat, on(".iac-field textarea")],
    ["chat-send", own.chat, async (app) => (await keyTo(app, ".iac-field textarea"), await app.send("Input.insertText", { text: "Thanks" }), await wait(200), await keyTo(app, ".iac-send"))],
    ["message-box", COMPOSER, async (app) => (await compose(app), await keyTo(app, "#msg"))],
    ["at-list", COMPOSER, async (app) => {
      await compose(app);
      await app.run(`(document.querySelector('#msg').focus(), true)`);
      await app.send("Input.insertText", { text: "@" });
      await app.until(`!!document.querySelector('.mnp .mni:not([hidden])')`, 10_000);
      await key(app, "ArrowDown");
      await app.until(`!!document.querySelector('.mnp .mni[data-highlighted]')`, 5_000);
    }],
    ["start-in", COMPOSER, async (app) => {
      await compose(app);
      await app.until(`!!document.querySelector('.ntp-pill')`, 10_000);
      await app.run(`(document.querySelector('.ntp-pill').click(), true)`);
      await app.until(`!!document.querySelector('.ntp-l .ntp-o.on')`, 10_000);
    }],
    ["count", all.provider, on(".us-page .us-step > .us-step-n")],
    ["sheet-field", all.role, on(".rl-sh input.u-input")],
    ["menu-item", all.project, openMenu],
    ["sheet", SETUP, async (app) => { await openSetup(app); await key(app, "Tab"); await app.run(`(() => { const e = [...document.querySelectorAll('.u-sheet-in')].at(-1); e.tabIndex = -1; e.focus({ focusVisible: true }); return document.activeElement === e; })()`); }],
  ].map(([name, scene, act]) => ({ name: `focus-${name}`, scene, act }));
}

async function main() {
  // Roles as it was and Cloud sandboxes' Jobs section are what is pictured: drawn only on a hub that does not offer what took their place.
  process.env.PILL_DEMO_HUB_ENV ??= JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2,-sandbox_capacity_limits" });
  const out = resolve(process.argv[2] ?? "high-contrast-keyboard-shots");
  mkdirSync(out, { recursive: true });
  const only = new RegExp(process.argv[3] ?? "");
  const missed = [];
  let taken = 0;
  const boxes = {};
  const label = (scheme) => (scheme === "ink" ? "dark" : "light");
  // Each size its own app, all three at once.
  await Promise.all(VIEWS.map(async (v) => {
    const app = await openApp({ width: v.width, height: v.height, plugins: true, hover: !v.finger });
    const phone = v.view === "phone";
    const shoot = async (name, forced, close) => {
      await wait(350);
      boxes[name] = await app.run(BOXES(close ?? null));
      await app.shot(join(out, `${name}.png`));
      taken++;
      if (!forced) return;
      if (!(await app.run(BEFORE))) throw new Error("no rule of this wave in the page");
      await wait(350);
      await app.shot(join(out, `${name}-before.png`));
      taken++;
    };
    const trying = async (name, f) => only.test(name) && f().catch((e) => missed.push(`${name}: ${String(e.message).slice(0, 300)}`));
    try {
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      const ids = seedScenes(app);
      const all = Object.fromEntries(Object.entries({ ...scenes(ids) }).map(([k, f]) => [k, f(phone, v.finger)]));
      const own = Object.fromEntries(Object.entries(places(ids)).map(([k, f]) => [k, f(phone, v.finger)]));
      const mine = Object.values(own).filter(Boolean).map((scene) => ({ name: scene.name, scene }));
      for (const mode of MODES)
        for (const forced of [true, false]) {
          const as = `${v.view}-${forced ? "hc" : "normal"}-${label(mode)}`;
          for (const { name, scene, act } of [...mine, { name: "place-pill", scene: COMPOSER, act: async (a) => (await compose(a), await a.until(`!!document.querySelector('.ntp-pill')`, 10_000), await a.run(`(document.activeElement?.blur(), true)`)) }, { name: "inbox-pill", scene: { name: "inbox", ...HOME, open: go({ project: null, screen: { kind: "needs" } }), opened: `!!document.querySelector('.isp-pill')` } }, { name: "message-box", scene: COMPOSER, act: async (a) => (await compose(a), await a.run(`(document.activeElement?.blur(), true)`)) }, ...(phone ? [] : [{ name: "general", scene: all.search, act: async (a) => (await settled(a), await a.run(`(document.activeElement?.blur(), true)`)) }]), ...focusShots(phone, all, own)])
            await trying(`${name}-${as}`, async () => {
              await atScene(app, { ...v, mode, forced }, scene);
              // A View's frame is told the same media, or it would be drawn with no forced colors beside a page with them.
              if (scene.view) await openView(app, media({ ...v, mode, forced }));
              if (act) await act(app);
              else await app.run(`(document.activeElement?.blur(), true)`);
              await shoot(`${name}-${as}`, forced, CLOSE[name]);
            });
        }
      // The system's palette against Pill's own mode: the one the wordmark was lost in.
      for (const [mode, scheme] of [["ink", "paper"], ["paper", "ink"]])
        for (const [where, l] of Object.entries(LOCKUPS)) {
          if (l.wide && phone) continue;
          const name = `wordmark-${where}-${v.view}-hc-${label(scheme)}-pill-${label(mode)}`;
          await trying(name, async () => {
            await l.go(app, { ...v, mode, scheme, forced: true });
            await shoot(name, true, [l.sel]);
          });
        }
    } finally {
      await app.close();
    }
  }));
  // The pull request's card, its file closed and open beside the thread: an app of its own, its hub offering the card. On a
  // tablet its button is only marked as open, as the tests do it.
  const pr = await openPr({ width: 1440, height: 900, hover: true });
  try {
    for (const v of VIEWS.slice(0, 2))
      for (const [mode, forced, beside] of MODES.flatMap((m) => [true, false].flatMap((f) => [false, true].map((b) => [m, f, b])))) {
        const name = `pr-card${beside ? "-beside" : ""}-${v.view}-${forced ? "hc" : "normal"}-${label(mode)}`;
        if (!only.test(name)) continue;
        try {
          await atScene(pr.app, { ...v, mode, forced }, pr.scene);
          if (beside && v.finger) await pr.app.run(`(document.querySelector(${J(pr.act)}).setAttribute('aria-pressed', 'true'), true)`);
          else if (beside) {
            await pr.app.run(`(document.querySelector(${J(pr.act)}).click(), true)`);
            await pr.app.until(`document.querySelector(${J(pr.act)})?.getAttribute('aria-pressed') === 'true'`, 10_000);
          }
          await pr.app.run(`(document.activeElement?.blur(), document.querySelector(${J(pr.act)}).scrollIntoView({ block: 'center' }), true)`);
          for (const was of forced ? [false, true] : [false]) {
            if (was) await pr.app.run(BEFORE);
            await wait(500);
            if (!was) boxes[name] = await pr.app.run(BOXES([pr.act]));
            await pr.app.shot(join(out, `${name}${was ? "-before" : ""}.png`));
            taken++;
          }
        } catch (e) {
          missed.push(`${name}: ${String(e.message).slice(0, 300)}`);
        }
      }
  } finally {
    await pr.app.close();
  }
  writeFileSync(join(out, "boxes.json"), J(boxes));
  console.log(`high contrast keyboard shots: ${taken} in ${out}, ${missed.length} missed`);
  for (const m of missed) console.log(`MISS ${m}`);
  process.exit(missed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
