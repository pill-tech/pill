// Wave N2's visual pass (the 4-layer UI gate): the desktop app's Menu Bar companion, drawn by the real app against a
// real demo hub, with the shell's companion stood in (`__PILL_TEST_COMPANION__`, read only under a test harness):
//
// - Settings → General, "Menu bar & shortcut": Desktop 1440×900 (a mouse) Off, Configured, Hover (the pointer on the
//   recorder), Recording, Conflict, Unsupported and Residuals; Tablet 834×1194 and Phone 390×844 (a finger) Configured,
//   Recording, Conflict, Unsupported and Residuals; and the Phone with no desktop shell, where the section is not drawn
//   at all. Unsupported: a Linux desktop on Wayland. Residuals: the Menu bar turned off because its icon could not be
//   made (`Tray unavailable`) and a shortcut macOS 15.0–15.1 refused for want of ⌘ or ⌃ (`Requires ⌘ or ⌃`). No
//   Keyboard Settings button on the keys' row, in conflict or refused (owner sign-off).
// - The Menu Bar popover (`#/tray`, 380×520): Active (threads running, an ask its Inbox row would tick, one it would
//   not, and a spend, which only opens), the same with the pointer on that ask's row, on its answer and on where a
//   thought goes, and with the keyboard (Tab, from the field) on that row and on its answer, Quiet (a bare workspace:
//   All clear), Draft (a Quick-Capture draft kept from before the window went, restored with the caret after it, sent
//   to the default destination) and Sent (that draft sent with Enter: said in the destination's place, from the words'
//   own start edge).
//
// Each in Ink and Paper, with the DOM measured: nothing past the screen's edges, no control over another, a finger's
// controls 44px tall, no focus ring on what was pressed, no status dot, no mid-dot (·) in what either says, and no
// border on the capture field or the shortcut recorder (in conflict too), no `inset` ring on the section (`.dcs`), the
// popover (`.tpop`) or anything in either (flat tone steps only), the Quick-Capture surface at 16px, and status as
// tokens (`Conflict: Spotlight`, `Unsupported: Wayland`) rather than prose (`Used by …`, `Unsupported on …`). The page's
// own pointer is read in every shot (`(pointer: fine)` on Desktop and in the popover, `(pointer: coarse)` on Tablet and
// Phone), so none is taken with the wrong one. A control with no ring stands on its tone alone, so each filled
// one is measured against what is painted under it: at least `LEAST_STEP` apart, in both modes, and the recorder
// further from the page while it listens than under the pointer, and further there than at rest. Not a test:
//
//   CHROME=… node test/wave-n2-companion-shots.mjs <folder> [--dist <built app>] [--prefix <name prefix>]
//
// Writes <folder>/png/<prefix>*.png and <folder>/notes.json (what each shot measured, and anything missed). Exit 0 only when
// every shot was taken and nothing was missed.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { WAKE_ROOM, openApp } from "./browser.mjs";

const args = process.argv.slice(2);
const distAt = args.indexOf("--dist");
const dist = distAt >= 0 ? resolve(args[distAt + 1]) : "";
const prefixAt = args.indexOf("--prefix");
const prefix = prefixAt >= 0 ? args[prefixAt + 1] : "";
const root = resolve(args.find((a, i) => !a.startsWith("--") && args[i - 1] !== "--dist" && args[i - 1] !== "--prefix") ?? "wave-n2-companion-shots");
const out = join(root, "png");
mkdirSync(out, { recursive: true });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, a) => JSON.parse(execFileSync(HUB, ["cmd", name, J(a), "--data", hub]).toString());
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** The companion as the shell would say it (`tray::State`), on a Mac. */
const BASE = { platform: "macos", hotkey_supported: true, tray_enabled: false, close_to_tray: true, hotkey_enabled: false, hotkey_accelerator: null, hotkey_action: "quick_capture", tray_active: false, tray_reason: null, hotkey: { state: "off" }, recording: false };
const CONFIGURED = { ...BASE, tray_enabled: true, tray_active: true, hotkey_enabled: true, hotkey_accelerator: "Alt+Space", hotkey: { state: "active" } };
/** The residuals: the tray build failed (turned off, why said) and macOS 15.0–15.1 refused Option alone. */
const RESIDUALS = { ...CONFIGURED, tray_enabled: false, tray_active: false, tray_reason: "failed", hotkey: { state: "error", reason: "macos_modifier_required" } };
/** A Linux desktop on Wayland, as the shell says it once the shortcut is turned on (`hotkey::support`). */
const UNSUPPORTED = { ...CONFIGURED, platform: "linux", hotkey_supported: false, hotkey_accelerator: "Ctrl+Alt+Space", hotkey: { state: "unsupported", reason: "wayland" } };
/** What the Menu bar row says when its icon could not be made and it was turned off. */
const TRAY_FAILED = "Tray unavailable";
const DRAFT = "Ask Delta which venue holds 120 for the launch";

/** The stand-in companion, put in before every page from what the shot left in sessionStorage; none without it. */
const STAND_IN = `(() => {
  let st = null;
  try { st = JSON.parse(sessionStorage.getItem("pill.test.companion") || "null"); } catch (e) {}
  if (!st) return;
  const listeners = new Set();
  const calls = (globalThis.__companionCalls = []);
  const set = (patch) => { st = { ...st, ...patch }; for (const l of listeners) l(st); return Promise.resolve(st); };
  const rest = () => (st.hotkey_enabled ? (st.hotkey_accelerator ? { state: "active" } : { state: "invalid", problem: { code: "empty" } }) : { state: "off" });
  globalThis.__PILL_TEST_COMPANION__ = {
    version: 1,
    // As the popover's own window says it (\`script.rs\`): \`main.tsx\` draws the popover at #/tray only then.
    isTray: true,
    getState: () => Promise.resolve(st),
    setTray: (on) => (calls.push(["setTray", on]), set({ tray_enabled: on, tray_active: on })),
    setCloseToTray: (on) => (calls.push(["setCloseToTray", on]), set({ close_to_tray: on })),
    setHotkey: (r) => {
      calls.push(["setHotkey", r]);
      const acc = r.accelerator === undefined ? st.hotkey_accelerator : r.accelerator || null;
      st = { ...st, hotkey_enabled: r.enabled, hotkey_accelerator: acc, hotkey_action: r.action || st.hotkey_action };
      return set({ hotkey: rest() });
    },
    setRecording: (on) => (calls.push(["setRecording", on]), set({ recording: on, hotkey: on && st.hotkey_enabled ? { state: "paused" } : rest() })),
    openSystemSettings: (p) => (calls.push(["openSystemSettings", p]), Promise.resolve(true)),
    setStatus: (s) => (calls.push(["setStatus", s]), Promise.resolve()),
    openMain: (r) => (calls.push(["openMain", r]), Promise.resolve()),
    hide: () => (calls.push(["hide"]), Promise.resolve()),
    quit: () => (calls.push(["quit"]), Promise.resolve()),
    onState: (cb) => (listeners.add(cb), () => listeners.delete(cb)),
    onFocusComposer: () => () => {},
    onNavigate: () => () => {},
  };
})();`;

/**
 * The least a filled control's tone may stand from what is under it (a contrast ratio): the app's own smallest step is
 * a panel on the ground, 1.11 in Ink and 1.13 in Paper. 1.00 is a control no one can see.
 */
const LEAST_STEP = 1.06;

/** In the page: how far a control's fill stands from what is painted under it (each fill laid over the ones below). */
const STEP_OF = `
  const paint = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const rgba = (c) => { paint.clearRect(0, 0, 1, 1); paint.fillStyle = c; paint.fillRect(0, 0, 1, 1); const d = paint.getImageData(0, 0, 1, 1).data; return [d[0], d[1], d[2], d[3] / 255]; };
  const over = (a, b) => [0, 1, 2].map((i) => a[i] * a[3] + b[i] * (1 - a[3]));
  const under = (el) => { const fills = []; for (let e = el; e; e = e.parentElement) { const c = rgba(getComputedStyle(e).backgroundColor); if (c[3] > 0) fills.push(c); if (c[3] >= 0.999) break; } return fills.reverse().reduce((b, a) => over(a, b), [255, 255, 255]); };
  const lum = (c) => { const [r, g, b] = c.map((v) => ((v /= 255), v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const apart = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return Math.round(((x + 0.05) / (y + 0.05)) * 100) / 100; };
  const stepOf = (el) => (el ? apart(under(el), under(el.parentElement)) : null);
`;

/** In the page: the pointer its media queries say it has. */
const POINTER = `['(pointer: fine)', '(pointer: coarse)'].filter((q) => matchMedia(q).matches).join(' ')`;

/** What a Settings shot measures. */
const SETTINGS_MEASURE = `(() => {
  ${STEP_OF}
  const sec = document.querySelector('.dcs');
  const box = (el) => { const r = el.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]; };
  const doc = document.scrollingElement;
  const out = { pointer: ${POINTER}, section: !!sec, hOverflow: doc.scrollWidth > innerWidth + 1 };
  if (!sec) return out;
  const r = sec.getBoundingClientRect();
  out.box = box(sec);
  out.inside = r.left >= -1 && r.right <= innerWidth + 1;
  out.rows = [...sec.querySelectorAll('.us-row-n')].map((n) => n.textContent.trim());
  out.lines = [...sec.querySelectorAll('.us-row-s')].map((n) => n.textContent.trim());
  const presses = [...sec.querySelectorAll('.dcs-rec, .dcs-act, .dcs-clear')];
  out.presses = presses.map((b) => ({ text: b.textContent.trim(), box: box(b) }));
  out.overlap = presses.some((a, i) => presses.some((b, j) => { if (j <= i) return false; const x = a.getBoundingClientRect(), y = b.getBoundingClientRect(); return !(x.right <= y.left || y.right <= x.left || x.bottom <= y.top || y.bottom <= x.top); }));
  out.pastRow = presses.some((b) => { const row = b.closest('.us-row').getBoundingClientRect(), x = b.getBoundingClientRect(); return x.left < row.left - 1 || x.right > row.right + 1; });
  out.short = presses.filter((b) => b.getBoundingClientRect().height < 44).map((b) => b.textContent.trim());
  out.caps = [...sec.querySelectorAll('.dcs-cap')].map((k) => k.textContent);
  out.midDots = (sec.innerText.match(/\\u00b7/g) ?? []).length;
  out.faultLines = [...sec.querySelectorAll('.us-row-s')].filter((n) => n.closest('[data-fault]') || n.classList.contains('fault') || n.closest('.fault')).map((n) => n.textContent.trim());
  const rec = sec.querySelector('.dcs-rec');
  out.recBorder = rec ? getComputedStyle(rec).borderTopWidth : null;
  out.recStep = stepOf(rec);
  out.capBoxes = [...sec.querySelectorAll('.dcs-cap')].filter((k) => { const cs = getComputedStyle(k); return cs.boxShadow !== 'none' || cs.borderTopWidth !== '0px' || (cs.backgroundColor !== 'rgba(0, 0, 0, 0)' && cs.backgroundColor !== 'transparent'); }).length;
  // Anti-boxy: flat tone steps only, no \`inset\` ring on the section itself or any of its controls (recording and conflict
  // too), its app-wide switches (\`.u-switch\`, unified.css) among them.
  out.rings = [sec, ...sec.querySelectorAll('*')].filter((e) => /inset/.test(getComputedStyle(e).boxShadow)).map((e) => e.getAttribute('class') || e.tagName.toLowerCase()).slice(0, 8);
  // Tokens, not prose: no \`Used by …\`, no \`Unsupported on/here\`.
  out.prose = [...sec.querySelectorAll('.us-row-s, .dcs-rec, .dcs-rec-none')].map((n) => n.textContent.trim()).filter((t) => /Used by|Unsupported (on|here)/.test(t));
  const a = document.activeElement;
  out.ring = a && a !== document.body ? getComputedStyle(a).outlineStyle !== 'none' && parseFloat(getComputedStyle(a).outlineWidth) > 0 : false;
  return out;
})()`;

const TRAY_MEASURE = `(() => {
  ${STEP_OF}
  const p = document.querySelector('.tpop');
  const pointer = ${POINTER};
  if (!p) return { popover: false, pointer };
  const box = (el) => { const r = el.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]; };
  const rowsOf = (sel) => [...p.querySelectorAll(sel)];
  const asks = rowsOf('.tpop-row[data-ask]');
  const threads = rowsOf('.tpop-row[data-thread]');
  const all = [...asks, ...threads];
  const field = p.querySelector('.tpop-field');
  const body = p.querySelector('.tpop-body').getBoundingClientRect();
  return {
    popover: true,
    pointer,
    box: box(p),
    fills: Math.abs(p.getBoundingClientRect().height - innerHeight) <= 1,
    // Its body scrolls by itself, so what is too wide in it is never seen on the page or on the popover.
    hOverflow: [document.scrollingElement, p, p.querySelector('.tpop-body')].some((e) => e.scrollWidth > e.clientWidth),
    dots: rowsOf('.tpop-dot').length,
    chips: rowsOf('.tpop-chip, .tpop-tag').length,
    midDots: (p.innerText.match(/\\u00b7/g) ?? []).length,
    // Anti-boxy: flat tone steps only, no \`inset\` ring on the popover itself or anything in it; the capture surface at 16px.
    rings: [p, ...p.querySelectorAll('*')].filter((e) => /inset/.test(getComputedStyle(e).boxShadow)).map((e) => e.getAttribute('class') || e.tagName.toLowerCase()).slice(0, 8),
    capRadius: (() => { const c = p.querySelector('.tpop-cap'); return c ? getComputedStyle(c).borderTopLeftRadius : null; })(),
    prose: (p.innerText.match(/Used by|Unsupported (on|here)/g) ?? []).length,
    steps: { cap: stepOf(p.querySelector('.tpop-cap')), answer: stepOf(p.querySelector('.tpop-act')), send: stepOf(p.querySelector('.tpop-send')), dest: stepOf(p.querySelector('.tpop-dest-wrap')), row: stepOf(p.querySelector('.tpop-row:has(.tpop-act)')) },
    // What the keyboard is on: the row with a one-press answer, or that answer.
    keyed: (() => { const a = document.activeElement; return a?.matches(':focus-visible') ? (a.matches('.tpop-row:has(.tpop-act) > .tpop-row-hit') ? 'row' : a.matches('.tpop-act') ? 'answer' : '') : ''; })(),
    fieldBorder: field ? getComputedStyle(field).borderTopWidth : null,
    empty: p.querySelector('.tpop-empty')?.innerText.replace(/\\s+/g, ' ').trim() ?? '',
    asks: asks.map((r) => ({ title: r.querySelector('.tpop-row-n').textContent, answers: !!r.querySelector('[data-answer]'), opens: !!r.querySelector('.tpop-row-hit'), meta: r.querySelector('.tpop-row-m')?.textContent ?? '' })),
    threads: threads.length,
    footer: rowsOf('.tpop-f-b').map((b) => b.textContent.trim()),
    overlap: all.some((a, i) => all.some((b, j) => { if (j <= i) return false; const x = a.getBoundingClientRect(), y = b.getBoundingClientRect(); return !(x.bottom <= y.top || y.bottom <= x.top); })),
    clipped: rowsOf('.tpop-act, .tpop-ib, .tpop-send, .tpop-chev').some((b) => { const r = b.getBoundingClientRect(); return r.right > innerWidth - 4 || r.left < 4; }),
    cutRows: all.filter((r) => { const x = r.getBoundingClientRect(); return x.top < body.bottom && x.bottom > body.bottom + 1; }).length,
    focused: document.activeElement?.className ?? '',
    draft: field ? { value: field.value, caret: [field.selectionStart, field.selectionEnd], kept: (() => { try { return localStorage.getItem('pill.tray.draft'); } catch (e) { return 'locked'; } })() } : null,
    said: (() => { const s = p.querySelector('.tpop-say.ok'); if (!s || !field) return null; const from = (e) => e.getBoundingClientRect().left + parseFloat(getComputedStyle(e).paddingLeft); return { text: s.innerText.replace(/\\s+/g, ' ').trim(), off: Math.round(from(s) - from(field)) }; })(),
    dest: p.querySelector('.tpop-sel')?.value ?? null,
    destName: p.querySelector('.tpop-dest-v')?.textContent ?? '',
    icons: [...p.querySelectorAll('.tpop-ib > svg')].map((svg) => { const cs = getComputedStyle(svg); const r = svg.getBoundingClientRect(); return { fill: cs.fill, stroke: cs.stroke, size: [Math.round(r.width), Math.round(r.height)] }; }),
    // The chevrons as drawn: the kit's own icon size (20px at this width) must not win over the popover's.
    chevrons: rowsOf('.tpop-chev, .tpop-sel-ic').map((svg) => Math.round(svg.getBoundingClientRect().width)),
    mode: document.documentElement.dataset.mode,
    wide: [...document.querySelectorAll('body *')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.right > innerWidth + 1; }).slice(0, 8).map((e) => e.tagName.toLowerCase() + (typeof e.className === 'string' && e.className ? '.' + e.className.split(' ').join('.') : '') + ' ' + Math.round(e.getBoundingClientRect().right)),
    scroll: [document.scrollingElement, p, p.querySelector('.tpop-body')].map((e) => [e.scrollWidth, e.clientWidth]),
    ring: (() => { const a = document.activeElement; return a && a !== document.body ? getComputedStyle(a).outlineStyle !== 'none' && parseFloat(getComputedStyle(a).outlineWidth) > 0 : false; })(),
  };
})()`;

const taken = [];
const missed = [];
const notes = [];

async function open(app, mode, hash, companion, tag) {
  await app.run(`(sessionStorage.${companion ? `setItem("pill.test.companion", ${J(J(companion))})` : `removeItem("pill.test.companion")`}, true)`);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&shot=${tag}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`document.fonts.ready.then(() => true)`);
}

const key = (app, type, k, code, modifiers, vk) => app.send("Input.dispatchKeyEvent", { type, key: k, code, modifiers, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk });

async function snap(app, tag, measure, check) {
  await wait(350);
  const file = join(out, `${prefix}${tag}.png`);
  await app.shot(file);
  taken.push(file);
  const m = await app.run(measure);
  notes.push({ shot: tag, ...m });
  for (const why of check(m)) missed.push(`${tag}: ${why}`);
}

/** The view's own pointer took (touch emulation for a finger, `openApp`'s `hover` for a mouse), and no other: or why not. */
function pointerFaults(m, finger) {
  const pointer = finger ? "(pointer: coarse)" : "(pointer: fine)";
  return m.pointer === pointer ? [] : [`the pointer is ${J(m.pointer)}, not ${J(pointer)}`];
}

/** The recorder's step from the page by view, mode and state: at rest, under the pointer, listening. */
const recSteps = new Map();

function settingsChecks(finger, hidden, state = "") {
  const residuals = state === "residuals";
  return (m) => {
    const bad = pointerFaults(m, finger);
    if ((residuals || state === "conflict") && m.presses?.some((p) => p.text === "Keyboard Settings")) bad.push("a Keyboard Settings button is drawn");
    if (residuals) {
      if (!m.lines.includes(TRAY_FAILED)) bad.push(`the Menu bar row does not say ${J(TRAY_FAILED)}: ${J(m.lines)}`);
      if (!m.lines.includes("Requires ⌘ or ⌃")) bad.push(`the Shortcut key row does not say "Requires ⌘ or ⌃": ${J(m.lines)}`);
      if (m.lines.includes("Not registered")) bad.push("Not registered said as well");
    }
    if (m.hOverflow) bad.push("the page scrolls sideways");
    if (hidden) return m.section ? [...bad, "drawn with no desktop shell"] : bad;
    if (!m.section) return [...bad, "the section is not drawn"];
    if (!m.inside) bad.push(`the section runs off the screen ${J(m.box)}`);
    if (m.overlap) bad.push("two of its controls overlap");
    if (m.pastRow) bad.push("a control runs past its row");
    if (finger && m.short.length) bad.push(`under 44px for a finger: ${J(m.short)}`);
    if (m.ring) bad.push("a focus ring is drawn");
    if (m.midDots) bad.push(`${m.midDots} mid-dot(s) in the section`);
    if (m.rings?.length) bad.push(`an inset ring is drawn: ${J(m.rings)}`);
    if (m.prose?.length) bad.push(`prose where a token belongs: ${J(m.prose)}`);
    if (m.recBorder && m.recBorder !== "0px") bad.push(`the recorder has a border (${m.recBorder})`);
    if (m.recStep !== null && m.recStep < LEAST_STEP) bad.push(`the recorder is the colour of the page under it (${m.recStep}:1)`);
    if (state === "unsupported" && !m.lines.includes("Unsupported: Wayland")) bad.push(`the Global shortcut row does not say "Unsupported: Wayland": ${J(m.lines)}`);
    if (m.capBoxes) bad.push(`${m.capBoxes} key(s) drawn in a box`);
    return bad;
  };
}

// ---------------------------------------------------------------- Settings → General

const VIEWS = [
  ["desktop", 1440, 900, false, ["off", "configured", "hover", "recording", "conflict", "unsupported", "residuals"]],
  ["tablet", 834, 1194, true, ["configured", "recording", "conflict", "unsupported", "residuals"]],
  ["phone", 390, 844, true, ["configured", "recording", "conflict", "unsupported", "residuals", "hidden"]],
];

/** The pointer over the middle of what `selector` finds; off every control without one. */
async function point(app, selector) {
  const at = selector ? await app.run(`(() => { const r = document.querySelector(${J(selector)}).getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`) : { x: 1, y: 1 };
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
}

for (const [view, width, height, finger, states] of VIEWS) {
  let app;
  try {
    app = await openApp({ width, height, hover: !finger, dist });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STAND_IN });
    // The page's pointer is the launch flags' mouse (`hover`) or the emulated touch: `Emulation.setEmulatedMedia` takes no
    // hover or pointer in Chrome, so none is asked of it.
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      for (const state of states) {
        const tag = `settings-${state}-${view}-${width}x${height}${finger ? "-coarse" : ""}-${mode === "ink" ? "dark" : "light"}`;
        try {
          const companion = state === "hidden" ? null : state === "off" ? BASE : state === "residuals" ? RESIDUALS : state === "unsupported" ? UNSUPPORTED : CONFIGURED;
          await open(app, mode, "#/settings/general", companion, tag);
          if (state === "hidden") {
            await app.until(`!!document.querySelector('.us-sec')`, 20_000);
            // This device and About on screen, where the section would stand: its absence is what the shot shows.
            await app.run(`(document.querySelector('[data-sec-name="This device"]')?.scrollIntoView({ block: 'start' }), true)`);
            await wait(600);
            await snap(app, tag, SETTINGS_MEASURE, settingsChecks(finger, true));
            continue;
          }
          await app.until(`!!document.querySelector('.dcs')`, 20_000);
          await app.run(`(document.querySelector('.dcs').scrollIntoView({ block: 'center' }), true)`);
          if (state === "recording" || state === "conflict") {
            await app.run(`(document.querySelector('.dcs-rec').click(), true)`);
            await app.until(`document.querySelector('.dcs-row')?.hasAttribute('data-recording')`, 5_000);
            if (state === "recording") {
              // Option held: drawn live while it listens.
              await key(app, "rawKeyDown", "Alt", "AltLeft", 1, 18);
              await app.until(`[...document.querySelectorAll('.dcs-cap')].some((k) => k.textContent === '⌥')`, 5_000);
            } else {
              // ⌘Space: Spotlight's. Said at once, never saved.
              await key(app, "rawKeyDown", "Meta", "MetaLeft", 4, 91);
              await key(app, "rawKeyDown", " ", "Space", 4, 32);
              await key(app, "keyUp", " ", "Space", 4, 32);
              await key(app, "keyUp", "Meta", "MetaLeft", 0, 91);
              await app.until(`document.querySelector('.dcs-row')?.hasAttribute('data-fault')`, 5_000);
              const saved = await app.run(`globalThis.__companionCalls.some((c) => c[0] === 'setHotkey')`);
              if (saved) missed.push(`${tag}: a conflicting shortcut was sent to the shell`);
            }
          }
          await app.run(`(document.querySelector('.dcs').scrollIntoView({ block: 'center' }), true)`);
          if (!finger) await point(app, state === "hover" ? ".dcs-rec" : null);
          await snap(app, tag, SETTINGS_MEASURE, settingsChecks(finger, false, state));
          recSteps.set(`${view} ${mode} ${state}`, notes.at(-1).recStep);
          if (state === "recording") {
            await key(app, "keyUp", "Alt", "AltLeft", 0, 18);
            await key(app, "rawKeyDown", "Escape", "Escape", 0, 27);
          }
        } catch (e) {
          missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
        }
      }
      // Three tones, told apart without a ring: at rest, under the pointer (a mouse's alone), listening.
      const [rest, hover, listening] = ["configured", "hover", "recording"].map((s) => recSteps.get(`${view} ${mode} ${s}`));
      const order = finger ? [rest, listening] : [rest, hover, listening];
      if (order.some((v, i) => typeof v !== "number" || (i && v <= order[i - 1]))) missed.push(`settings ${view} ${mode}: the recorder's tones do not step from the page: ${J({ rest, hover, listening })}`);
    }
  } catch (e) {
    missed.push(`settings ${view}: ${String(e.stack ?? e).slice(0, 400)}`);
  } finally {
    await app?.close();
  }
}

// ---------------------------------------------------------------- the popover

function trayChecks(active, draft = false, pointed = "") {
  return (m) => {
    const bad = pointerFaults(m, false);
    if (!m.popover) return [...bad, "the popover is not drawn"];
    for (const part of ["cap", "send", ...(active ? ["answer"] : []), ...(pointed === "dest" ? ["dest"] : [])]) if (!(m.steps[part] >= LEAST_STEP)) bad.push(`${part} is the colour of what is under it (${m.steps[part]}:1)`);
    if (draft) {
      if (m.draft?.value !== DRAFT) bad.push(`the draft was not restored: ${J(m.draft)}`);
      else if (m.draft.caret[0] !== DRAFT.length || m.draft.caret[1] !== DRAFT.length) bad.push(`the caret is not after the draft (selected over it?): ${J(m.draft.caret)}`);
      if (m.draft?.kept !== DRAFT) bad.push(`the draft is not kept: ${J(m.draft?.kept)}`);
      if (m.dest === null || !m.destName) bad.push(`no destination: ${J([m.dest, m.destName])}`);
    } else if (m.draft?.value) bad.push(`a draft shown where none was kept: ${J(m.draft.value)}`);
    if (!m.fills) bad.push("it does not fill its window");
    if (m.hOverflow) bad.push(`it scrolls sideways ${J(m.scroll)} ${J(m.wide)}`);
    if (m.overlap) bad.push("two rows overlap");
    if (m.clipped) bad.push("a button touches the window's edge");
    if (m.ring) bad.push("a focus ring is drawn");
    if (J(m.footer) !== J(["Inbox", "Quit"])) bad.push(`the footer says ${J(m.footer)}`);
    if (m.dots) bad.push(`${m.dots} status dot(s)`);
    if (m.chips) bad.push(`${m.chips} chip(s)`);
    if (m.midDots) bad.push(`${m.midDots} mid-dot(s)`);
    if (m.rings?.length) bad.push(`an inset ring is drawn: ${J(m.rings)}`);
    if (m.capRadius !== "16px") bad.push(`the capture surface's radius is ${m.capRadius}`);
    if (m.prose) bad.push(`${m.prose} prose status fragment(s)`);
    if (m.fieldBorder !== "0px") bad.push(`the capture field has a border (${m.fieldBorder})`);
    if (m.cutRows) bad.push(`${m.cutRows} row(s) cut at the fold`);
    if (m.asks.some((a) => !a.opens)) bad.push("an ask row that does not open");
    if (m.chevrons.some((w) => w !== 14)) bad.push(`a chevron is not 14px: ${J(m.chevrons)}`);
    // The header's icons are drawn as lines in the text's colour: never a black fill on Ink.
    if (m.icons.length !== 2) bad.push(`header icons: ${J(m.icons)}`);
    for (const ic of m.icons) {
      if (ic.fill !== "none") bad.push(`a header icon is filled (${ic.fill})`);
      const rgb = (ic.stroke.match(/\d+(\.\d+)?/g) ?? []).slice(0, 3).map(Number);
      if (ic.stroke === "none" || rgb.length < 3) bad.push(`a header icon has no stroke (${ic.stroke})`);
      else if (m.mode === "ink" && Math.max(...rgb) < 90) bad.push(`a header icon is too dark on Ink (${ic.stroke})`);
      if (ic.size[0] > 24 || ic.size[1] > 24) bad.push(`a header icon is ${J(ic.size)}`);
    }
    if (active) {
      if (!m.asks.some((a) => a.answers)) bad.push("no ask its row would tick");
      if (!m.asks.some((a) => !a.answers)) bad.push("no ask that only opens");
      // A spend is opened, never answered in one press here (no Undo in the popover).
      const spend = m.asks.find((a) => a.title === SPEND);
      if (spend?.answers) bad.push("the spend answers in one press");
      if (m.threads < 1) bad.push("no thread running");
      if (m.empty) bad.push(`All clear shown with work: ${m.empty}`);
    } else if (m.empty !== "All clear Nothing running or waiting") bad.push(`the quiet state says ${J(m.empty)}`);
    return bad;
  };
}

/**
 * The keyboard on the row with a one-press answer, or on that answer: there by Tab, the row filled as under the pointer
 * (else the answer would only be measured on the bare ground), and the answer told from the fill, or in the primary one.
 */
function keyedChecks(on) {
  return (m) => {
    const bad = trayChecks(true)(m);
    if (m.keyed !== on) bad.push(`the keyboard is not on the ${on}: ${J([m.keyed, m.focused])}`);
    if (on === "row" && !(m.steps.row > 1)) bad.push(`the keyboard's row is not filled (${m.steps.row}:1)`);
    if (on === "answer" && !(m.steps.answer > 10)) bad.push(`the keyboard's answer is not in the primary fill (${m.steps.answer}:1)`);
    return bad;
  };
}

/** The draft sent: the field empty, and "Sent to …" from the words' own start edge. */
function sentChecks(m) {
  const bad = pointerFaults(m, false);
  if (!m.said?.text.startsWith("Sent to ")) bad.push(`it does not say where it went: ${J(m.said)}`);
  else if (Math.abs(m.said.off) > 1) bad.push(`"Sent to" stands ${m.said.off}px off the words' start edge`);
  if (m.draft?.value || m.draft?.kept) bad.push(`the draft is still there: ${J(m.draft)}`);
  if (m.hOverflow) bad.push("it scrolls sideways");
  if (m.rings?.length) bad.push(`an inset ring is drawn: ${J(m.rings)}`);
  if (m.midDots) bad.push(`${m.midDots} mid-dot(s)`);
  return bad;
}

const SPEND = "Buy six press photos";

for (const [active, draft] of [[true, false], [false, false], [false, true]]) {
  let app;
  try {
    app = await openApp({ width: 380, height: 520, hover: true, dist, bare: !active, room: active ? WAKE_ROOM : 0 });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STAND_IN });
    let threads = [];
    if (active) {
      const project = app.world.projects[0];
      cmd(app.hub, "thread.create", { project, title: "Release review", harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Release review").id;
      cmd(app.hub, "ask.raise", { thread, title: "Ship the release notes", context: "The notes are ready.", blocking: false, parts: [{ id: "go", kind: "approve", action: "Ship the release notes", does: "Publishes the notes with the build.", where: "the release page", undo: "Unpublish before the build goes out" }] });
      cmd(app.hub, "ask.raise", { thread, title: SPEND, context: "For the launch post.", blocking: false, parts: [{ id: "pay", kind: "spend", vendor: "Northlight Images", item: "Six press photos", amount: 18400, currency: "AED", how_often: "once" }] });
      cmd(app.hub, "ask.raise", { thread, title: "Pick the launch venue", context: "Two venues are free on Friday.", blocking: true, parts: [{ id: "venue", kind: "choice", question: "Which venue?", options: [{ id: "a", label: "Harbor Hall", consequence: "Seats 200." }, { id: "b", label: "Cobalt Loft", consequence: "Seats 80." }] }] });
      threads = rows(app.hub, "thread").filter((t) => t.project && t.title !== "Release review").slice(0, 2);
    }
    for (const mode of ["ink", "paper"]) {
      const tag = `tray-${draft ? "draft" : active ? "active" : "quiet"}-380x520-${mode === "ink" ? "dark" : "light"}`;
      try {
        // A draft kept from before the popover's window went (60s hidden), or none.
        await app.run(`(${draft ? `localStorage.setItem("pill.tray.draft", ${J(DRAFT)})` : `localStorage.removeItem("pill.tray.draft")`}, true)`);
        await open(app, mode, "#/tray", CONFIGURED, tag);
        await app.until(`!!document.querySelector('.tpop')`, 20_000);
        if (active) {
          // Held open for 20s by the stand-in node (`LIVE_ASK`): threads running while the shot is taken.
          for (const t of threads) cmd(app.hub, "thread.send", { thread: t.id, text: "show me live work" });
          await app.until(`document.querySelectorAll('.tpop-row[data-ask]').length >= 2`, 20_000);
          await app.until(`document.querySelectorAll('.tpop-row[data-thread]').length >= 1`, 20_000).catch(() => {});
        } else {
          await wait(1200);
        }
        await point(app, null);
        await snap(app, tag, TRAY_MEASURE, trayChecks(active, draft));
        if (active) {
          // The pointer on a row with a one-press answer (the pill steps on from the row's fill), on the answer itself
          // (the primary fill) and on where a thought goes.
          for (const [name, selector] of [["row", ".tpop-row:has(.tpop-act) .tpop-row-n"], ["answer", ".tpop-act"], ["dest", ".tpop-dest-wrap"]]) {
            await point(app, selector);
            await snap(app, tag.replace("tray-active", `tray-active-hover-${name}`), TRAY_MEASURE, trayChecks(active, draft, name));
          }
          await point(app, null);
          // The keyboard there, from the field: Tab to that ask's row, then once more to its answer.
          await app.run(`(document.querySelector('.tpop-field').focus(), true)`);
          for (const [name, selector] of [["row", ".tpop-row:has(.tpop-act) > .tpop-row-hit"], ["answer", ".tpop-act"]]) {
            for (let i = 0; i < 12 && !(await app.run(`document.activeElement?.matches(${J(selector)}) ?? false`)); i++) {
              await key(app, "rawKeyDown", "Tab", "Tab", 0, 9);
              await key(app, "keyUp", "Tab", "Tab", 0, 9);
            }
            await snap(app, tag.replace("tray-active", `tray-active-keyboard-${name}`), TRAY_MEASURE, keyedChecks(name));
          }
        }
      } catch (e) {
        missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
    }
    // Last, as a sent draft makes a thread and the workspace is quiet no more.
    for (const mode of draft ? ["ink", "paper"] : []) {
      const tag = `tray-sent-380x520-${mode === "ink" ? "dark" : "light"}`;
      try {
        await app.run(`(localStorage.setItem("pill.tray.draft", ${J(DRAFT)}), true)`);
        await open(app, mode, "#/tray", CONFIGURED, tag);
        await app.until(`document.activeElement?.classList.contains('tpop-field') && document.activeElement.value === ${J(DRAFT)}`, 20_000);
        await wait(600);
        await key(app, "rawKeyDown", "Enter", "Enter", 0, 13);
        await key(app, "keyUp", "Enter", "Enter", 0, 13);
        await app.until(`!!document.querySelector('.tpop-say.ok')`, 20_000);
        await snap(app, tag, TRAY_MEASURE, sentChecks);
      } catch (e) {
        missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
    }
  } catch (e) {
    missed.push(`tray ${draft ? "draft" : active ? "active" : "quiet"}: ${String(e.stack ?? e).slice(0, 400)}`);
  } finally {
    await app?.close();
  }
}

writeFileSync(join(root, "notes.json"), J({ taken: taken.length, missed, notes }, null, 2));
console.log(`shots: ${taken.length} taken, ${missed.length} missed`);
for (const m of missed) console.log(`missed: ${m}`);
process.exit(taken.length && !missed.length ? 0 : 1);
