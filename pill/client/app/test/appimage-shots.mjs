// "Add to Applications" (wiki design/linux-appimage-integration, section 6): the card on Home, Settings → General's
// Applications and the Updates page's way there, drawn by the real app against real demo hubs, with the desktop shell's
// AppImage and updater stood in (`__PILL_TEST_APPIMAGE__`, `__PILL_TEST_UPDATER__`, read only under a test harness).
//
// Every state of the spec's matrix (P1–P11, S1–S11, U1) in Ink and Paper at its sizes: Desktop 1440×900 and a narrow
// window 390×600 (a mouse), Tablet 834×1194 and Phone 390×844 (a finger). On the realistic workspace; P2 on a bare one.
// Each shot is measured: nothing past the screen's edges, nothing of Home under the card (`elementFromPoint` at every
// control), a finger's controls 44px tall, the card's own size and where its parts stand, no path that loses its
// `.AppImage`, and no other word cut anywhere: each label, note, value, second line and button is as wide as it needs.
//
// And what no picture says: no card and no section with no bridge or on a hub that does not offer it; no card where the
// menu has Pill already, over an open sheet, while the person types or presses; the focus never taken, Tab through its
// actions; × and `Don't ask again`; a restart by itself only where it interrupts nothing, and never a running thread
// stopped without the confirm. Not a test:
//
//   CHROME=… node test/appimage-shots.mjs <folder> [--dist <built app>] [--only P1,S4,checks] [--views desktop,phone]
//
// Writes <folder>/png/*.png and <folder>/notes.json. Exit 0 only when every shot was taken and nothing was missed.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { cmd, demoAtRest, openApp, rows } from "./browser.mjs";
import { LIVE_ASK } from "../demo/seed.mjs";

const args = process.argv.slice(2);
const opt = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : "");
const dist = opt("--dist") ? resolve(opt("--dist")) : "";
const only = opt("--only") ? new Set(opt("--only").split(",")) : null;
const views = opt("--views") ? new Set(opt("--views").split(",")) : null;
const root = resolve(args.find((a, i) => !a.startsWith("--") && !args[i - 1]?.startsWith("--")) ?? "appimage-shots");
const out = join(root, "png");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const notes = [];
const missed = [];
const taken = [];
const checked = [];

// ---------------------------------------------------------------- the shell, stood in

const HOME = "/home/maya";
const LONG = `${HOME}/Downloads/Pill-v1.0.1-linux-aarch64.AppImage`;
const NOT_ADDED = {
  state: "not_added", move_mode: "move", home: HOME, running_from: LONG, canonical_path: `${HOME}/.local/bin/Pill.AppImage`, current_version: "1.0.1", other_copy: false, copy_there: false, other_version: null,
  can_replace: false, external_entry: null, bytes_done: null, bytes_total: null, bytes_needed: null, bytes_free: null, error_code: null, error_folder: null, prompt: true, busy: false, just_added: false, original_kept: null,
};
const IN_PLACE = { move_mode: "in_place", running_from: NOT_ADDED.canonical_path };
const ADDED = { ...IN_PLACE, state: "added", prompt: false };
const ADDING = { state: "adding", bytes_done: 206_000_000, bytes_total: 490_000_000 };
const PENDING = { state: "restart_pending", bytes_done: null, bytes_total: null };
const NO_SPACE = { state: "error", error_code: "no_space", bytes_needed: 490_000_000, bytes_free: 212_000_000, bytes_done: null, bytes_total: null };
const NOT_WRITABLE = { state: "error", error_code: "not_writable", error_folder: `${HOME}/.local/bin` };
/** As AppImageLauncher names one. */
const ENTRY = "appimagekit_9f86d081884c7d659a2feaa0c55ad015-Pill.desktop";
const EXTERNAL = { state: "external", external_entry: ENTRY, running_from: `${HOME}/AppImages/pill.appimage`, move_mode: "copy", prompt: false };
const OTHER = { state: "other_copy", other_copy: true, other_version: "1.0.1", current_version: "1.0.2", can_replace: true, running_from: `${HOME}/Downloads/Pill-v1.0.2-linux-aarch64.AppImage`, prompt: false };

const LONG_REASON = { state: "error", error_code: "not_writable", error_folder: `${HOME}/.local/share/applications` };
const NOT_REPLACED = { ...OTHER, ...NO_SPACE };
/** After `Remove from Applications`, a newer copy still there. */
const COPY_THERE = { copy_there: true, other_version: "1.0.3", prompt: false };

/** Both stand-ins, put in before every page: the AppImage's state from sessionStorage (none: no bridge), the updater's too. */
const SHELL = `(() => {
  if (window.top !== window) return;
  const kept = (k) => { try { return JSON.parse(sessionStorage.getItem(k) || "null"); } catch (e) { return null; } };
  const a = kept("pill.test.appimage");
  if (a) {
    const heard = new Set();
    const s = (window.__ai = { state: a, sent: [], hold: false, move(to) { Object.assign(s.state, to); for (const cb of heard) cb({ ...s.state }); return { ...s.state }; } });
    const asked = (name, to, arg) => { s.sent.push(arg === undefined ? name : name + ":" + arg); return Promise.resolve(s.move(to())); };
    window.__PILL_TEST_APPIMAGE__ = {
      version: 1,
      getState: () => Promise.resolve({ ...s.state }),
      add: () => asked("add", () => ({ state: "adding", bytes_done: 0, bytes_total: 490000000, error_code: null })),
      restart: () => asked("restart", () => ({ state: "restarting" })),
      remove: () => asked("remove", () => ({ state: "not_added", prompt: false })),
      undoRemove: () => asked("undoRemove", () => ({ state: "added" })),
      dismiss: (mode) => asked("dismiss", () => ({ prompt: false }), mode),
      ackNotice: () => asked("ack", () => ({ just_added: false, original_kept: null })),
      onState: (cb) => (heard.add(cb), () => heard.delete(cb)),
    };
  }
  const u = kept("pill.test.updater");
  if (u) {
    const heard = new Set();
    const s = (window.__up = { state: { current_version: "1.0.1", channel: "stable", channel_pinned: true, install_mode: "self_update", phase: "idle", version: null, published_at: null, notes: null, bytes_done: null, bytes_total: null, checked_at: 1797000000, error_code: null, ...u }, move(to) { Object.assign(s.state, to); for (const cb of heard) cb({ ...s.state }); return { ...s.state }; } });
    const as = () => Promise.resolve({ ...s.state });
    window.__PILL_TEST_UPDATER__ = { version: 1, getState: as, checkNow: as, download: as, cancel: as, restartToUpdate: as, setChannel: as, onState: (cb) => (heard.add(cb), () => heard.delete(cb)) };
  }
})();`;

// ---------------------------------------------------------------- the page

const VIEWS = {
  desktop: { width: 1440, height: 900, finger: false, tag: "desktop-1440x900" },
  narrow: { width: 390, height: 600, finger: false, tag: "narrow-390x600-mouse" },
  tablet: { width: 834, height: 1194, finger: true, tag: "tablet-834x1194-coarse" },
  phone: { width: 390, height: 844, finger: true, tag: "phone-390x844-coarse" },
};
const MODES = { ink: "dark", paper: "light" };

async function view(app, name) {
  const v = VIEWS[name];
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: false });
}

let loads = 0;
/** The page loaded anew on `hash` with that shell; `appimage` null: no bridge at all. */
async function open(app, mode, hash, appimage, updater = null) {
  const keep = (k, v) => (v ? `sessionStorage.setItem(${J(k)}, ${J(J(v))})` : `sessionStorage.removeItem(${J(k)})`);
  await app.run(`(${keep("pill.test.appimage", appimage && { ...NOT_ADDED, ...appimage })}, ${keep("pill.test.updater", updater)}, true)`);
  const load = `s${++loads}`;
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}&load=${load}${hash}` });
  await app.until(`location.search.includes(${J(load)}) && typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!__pill.the?.()?.status?.caughtUp`, 40_000);
  await app.run(`document.fonts.ready.then(() => true)`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
}
const move = (app, to) => app.run(`(__ai.move(${J(to)}), true)`);
const sent = (app) => app.run(`[...__ai.sent]`);
const CARD = `document.querySelector('.aip:not([data-out])')`;
const cardIs = (state) => `${CARD}?.dataset.appimage === ${J(state)}`;
const press = (within, label) => `(() => { const b = [...(${within}?.querySelectorAll('button') ?? [])].find((b) => b.checkVisibility() && (b.textContent.trim() === ${J(label)} || b.getAttribute('aria-label') === ${J(label)})); if (!b) throw new Error('no button ' + ${J(label)}); b.click(); return true; })()`;
const CONFIRM = `document.querySelector('.pcf')`;
const SECTION = `document.querySelector('[data-applications]')`;

/** The card, once it has come up: by itself, a moment after the page is still. */
async function card(app, state = "not_added") {
  await app.until(cardIs(state), 20_000);
  await wait(400);
}

/** In the page: what stands where, for every shot. */
const MEASURE = `(() => {
  const box = (e) => { const r = e.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map((n) => Math.round(n)); };
  const doc = document.scrollingElement;
  const card = document.querySelector('.aip');
  const section = document.querySelector('[data-applications]');
  const out = { pointer: ['(pointer: fine)', '(pointer: coarse)'].filter((q) => matchMedia(q).matches).join(' '), at: document.documentElement.dataset.uAt, hOverflow: doc.scrollWidth > innerWidth + 1 };
  const modal = !!document.querySelector('.pcf');
  const cut = (e) => { const r = e.getBoundingClientRect(); for (let p = e.parentElement; p; p = p.parentElement) { const c = getComputedStyle(p); if (/(auto|scroll|hidden|clip)/.test(c.overflowY + c.overflowX)) { const q = p.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; if (x < q.left || x > q.right || y < q.top || y > q.bottom) return true; } } return false; };
  // Whatever shows and is no path: cut where it holds more than it is wide.
  const words = [...document.querySelectorAll('.aip :is(h2, p, button), .pcf :is(h2, p, button, .us-row-n, .us-row-s, .us-row-v), [data-applications] :is(.us-sec-h > h2, .us-sec-note, .us-sec-a, .us-sec-al, .us-row-n, .us-row-s, .us-row-v, .upg-n, .upg-p), section[data-desktop] :is(.us-row-n, .us-row-s, .us-row-v)')];
  out.cut = words.filter((e) => e.checkVisibility() && !e.querySelector('.apl-p') && e.clientWidth > 0 && e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent.trim().slice(0, 80));
  if (card) {
    const inner = card.querySelector('.aip-c');
    const shown = [...document.querySelectorAll('button, a[href], input, textarea, select, [role=button]')].filter((e) => e.checkVisibility({ opacityProperty: true, visibilityProperty: true }) && !e.closest('[inert]') && !cut(e));
    const inView = shown.filter((e) => { const r = e.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return r.width && r.height && x > 0 && y > 0 && x < innerWidth && y < innerHeight; });
    const hit = (e) => { const r = e.getBoundingClientRect(); return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); };
    const name = (e) => (e.getAttribute('aria-label') || e.textContent.trim() || e.tagName).slice(0, 40);
    const toast = document.querySelector('.u-toast-item:not([data-leaving])');
    out.card = {
      state: card.dataset.appimage, box: box(inner), text: [...card.querySelectorAll('.aip-t > :is(h2, p)')].filter((e) => e.checkVisibility()).map((e) => e.textContent).join('\\n'), buttons: [...card.querySelectorAll('button')].map(name),
      titleAt: Math.round(card.querySelector('h2').getBoundingClientRect().top - inner.getBoundingClientRect().top), closeAt: card.querySelector('.aip-x') ? Math.round(card.querySelector('.aip-x').getBoundingClientRect().top - inner.getBoundingClientRect().top) : null,
      under16: (() => { const at = document.querySelector('.home-th > .thh'); return at && card === card.parentElement.firstElementChild ? Math.round((inner.getBoundingClientRect().top - at.getBoundingClientRect().bottom) * 2) / 2 : null; })(),
      bar: (() => { const b = card.querySelector('.aip-bar')?.getBoundingClientRect(), r = inner.getBoundingClientRect(), x = card.querySelector('.aip-x')?.getBoundingClientRect(); return b ? { start: Math.round(b.left - r.left), end: Math.round(r.right - b.right), middle: Math.round(b.top + b.height / 2 - r.top), high: b.height, clear: !x || x.left >= b.right || x.bottom <= b.top } : null; })(),
      radius: getComputedStyle(inner).borderTopLeftRadius, border: getComputedStyle(inner).borderTopWidth, shadow: getComputedStyle(inner).boxShadow,
      covers: modal ? [] : inView.filter((e) => !card.contains(e) && card.contains(hit(e))).map(name),
      coveredBy: modal || toast ? [] : inView.filter((e) => card.contains(e) && !card.contains(hit(e))).map((e) => name(e) + ' < ' + (hit(e)?.className ?? '')),
      controls: inView.length,
      short: [...card.querySelectorAll('button')].filter((b) => b.getBoundingClientRect().height < 43.5).map(name),
      out: (() => { const r = inner.getBoundingClientRect(); return r.left < -1 || r.right > innerWidth + 1 || r.bottom > innerHeight + 1; })(),
      under: (() => { const gs = document.querySelector('.gs'); return gs && gs.checkVisibility() ? { gs: box(gs), after: gs.getBoundingClientRect().bottom <= inner.getBoundingClientRect().top + 1 } : null; })(),
      focused: card.contains(document.activeElement),
    };
  }
  if (section) {
    out.section = {
      state: section.dataset.applications, box: box(section), rows: [...section.querySelectorAll('.us-rows .us-row')].map((r) => [...r.querySelectorAll('.us-row-n, .us-row-s, .us-row-v')].map((e) => e.textContent.trim()).join(' | ')),
      buttons: [...section.querySelectorAll('button')].filter((b) => b.checkVisibility()).map((b) => b.textContent.trim()), plus: [...section.querySelectorAll('.us-add')].filter((b) => b.checkVisibility()).length,
      // Whatever is cut of a path, the end of its file's name is there, in the row, and the whole of it is its title.
      paths: [...section.querySelectorAll('.apl-p, .apl-l')].map((p) => { const e = p.querySelector('.apl-e') ?? p; const r = e.getBoundingClientRect(), row = p.closest('.us-row').getBoundingClientRect(); return { title: p.title, text: p.textContent, whole: e.scrollWidth <= e.clientWidth + 1 && r.right <= row.right + 1 && r.left >= row.left - 1 }; }),
      wraps: [...section.querySelectorAll('.us-row-n')].filter((n) => n.getBoundingClientRect().height > 24).map((n) => n.textContent),
      out: (() => { const r = section.getBoundingClientRect(); return r.left < -1 || r.right > innerWidth + 1; })(),
    };
  }
  out.toasts = [...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].map((c) => c.innerText.replace(/\\s*\\n\\s*/g, ' | ').trim());
  out.confirm = document.querySelector('.pcf')?.innerText.replace(/\\s*\\n\\s*/g, ' | ').trim() ?? null;
  return out;
})()`;

/** What a shot must measure, whatever it shows. */
function faults(m, v, id) {
  const bad = [];
  if (m.pointer !== (v.finger ? "(pointer: coarse)" : "(pointer: fine)")) bad.push(`the pointer is ${m.pointer}`);
  if (m.hOverflow) bad.push("the page scrolls sideways");
  if (m.cut.length) bad.push(`cut words: ${J(m.cut)}`);
  const c = m.card;
  if (id.startsWith("P") && id !== "P9" && !c) bad.push("the card is not drawn");
  if (c) {
    if (c.covers.length) bad.push(`the card stands over ${J(c.covers)}`);
    if (c.coveredBy.length) bad.push(`its controls are under something: ${J(c.coveredBy)}`);
    if (c.out) bad.push(`the card runs off the screen ${J(c.box)}`);
    if (c.under16 !== null && Math.abs(c.under16 - 16) > 0.5) bad.push(`${c.under16} under the header's line, not 16`);
    if (v.finger && c.short.length) bad.push(`under 44px for a finger: ${J(c.short)}`);
    if (c.radius !== "12px" || c.border !== "0px" || c.shadow !== "none") bad.push(`its surface: ${c.radius} ${c.border} ${c.shadow}`);
    // The same place in every state: nothing in the card moves as it changes.
    const tall44 = v.width <= 600 || v.finger;
    const [titleAt, closeAt] = tall44 ? [10, 8] : [8, 12];
    if (Math.abs(c.titleAt - titleAt) > 1) bad.push(`its title stands ${c.titleAt} from its top, not ${titleAt}`);
    if (c.closeAt !== null && c.closeAt !== closeAt) bad.push(`its × stands ${c.closeAt} from its top, not ${closeAt}`);
    if (c.under && !c.under.after) bad.push(`it is not under Set up Pill: ${J(c.under)}`);
    const phone = v.width <= 600;
    const two = c.box[2] < 560;
    const tall = phone ? 116 : two ? (v.finger ? 116 : 100) : 56;
    if (Math.abs(c.box[3] - tall) > 1) bad.push(`${c.box[3]} tall, not ${tall}`);
    if (c.bar) {
      // In the second line's place in one row, in the middle of the buttons' in two; 16 from an edge with nothing by it.
      const middle = two || phone ? tall - 12 - (tall44 ? 22 : 16) : 38;
      if (c.bar.start !== 16 || c.bar.high !== 4 || !c.bar.clear || Math.abs(c.bar.middle - middle) > 1) bad.push(`its bar: ${J(c.bar)}, not in the middle at ${middle}`);
      if ((two || phone || c.state === "restarting") && c.bar.end !== 16) bad.push(`its bar ends ${c.bar.end} from the edge`);
    }
    if (phone && c.box[2] !== v.width - 24) bad.push(`${c.box[2]} wide, not ${v.width - 24}`);
    if (!phone && c.under && (c.box[2] > 680 || Math.abs(c.box[0] - c.under.gs[0]) > 1)) bad.push(`not as wide and centred as Set up Pill: ${J([c.box, c.under.gs])}`);
  }
  const s = m.section;
  if (id.startsWith("S") && !s) bad.push("the section is not drawn");
  if (s) {
    if (s.out) bad.push(`the section runs off the screen ${J(s.box)}`);
    if (s.plus) bad.push("its action is drawn as a last row");
    if (s.wraps.length) bad.push(`a row's name wraps: ${J(s.wraps)}`);
    for (const p of s.paths) {
      if (!p.whole) bad.push(`a path loses its end: ${p.text}`);
      if (!p.title.startsWith("/") && p.title !== ENTRY) bad.push(`a path's title is not the whole of it: ${p.title}`);
    }
  }
  return bad;
}

async function snap(app, id, name, mode, more = () => []) {
  const v = VIEWS[name];
  const tag = `${id}-${v.tag}-${MODES[mode]}`;
  await wait(350);
  const m = await app.run(MEASURE);
  const file = join(out, `${tag}.png`);
  await app.shot(file);
  taken.push(tag);
  notes.push({ shot: tag, ...m });
  for (const why of [...faults(m, v, id), ...more(m, name)]) missed.push(`${tag}: ${why}`);
}
const says = (what, got, want) => (J(got) === J(want) ? [] : [`${what}: ${J(got)}, not ${J(want)}`]);

/** Every place "Set up Pill" and the card under it have had, frame by frame: `[its top, its height, its steps, the card's top, left and width]`. */
const PLACES = `(() => {
  const w = (window.__places = []);
  const look = () => {
    const gs = document.querySelector('.gs'), card = document.querySelector('.aip');
    const now = [gs && gs.offsetTop, gs && gs.offsetHeight, gs && gs.querySelectorAll('.gs-steps > li').length, card && [card.offsetTop, card.offsetLeft, card.offsetWidth]];
    if ((gs || card) && JSON.stringify(now) !== JSON.stringify(w.at(-1))) w.push(now);
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
})()`;
/** The card comes under "Set up Pill" once that is whole, and is where it stays. `late`: steps came to it after it was drawn. */
const still = (places, late = false) => {
  const with_ = places.filter((p) => p[3] !== null);
  return with_.length > 0 && with_.every((p) => p[0] !== null && J(p) === J(with_[0])) && (!late || places.some((p) => p[3] === null && p[2] !== null && p[2] < with_[0][2]));
};

/**
 * What the machines have installed, said `after` ms as sessionStorage asks: the demo's machine is a stand-in that never
 * says, and the hub gives one 30 s. Without it, that wait is the page's.
 */
const MACHINES = `(() => {
  const kept = sessionStorage.getItem("pill.test.machines");
  if (!kept) return;
  const { after, has } = JSON.parse(kept);
  const timer = setInterval(() => {
    let p;
    try { p = window.__pill.the(); } catch { return; }
    if (!p) return;
    clearInterval(timer);
    const read = p.read.bind(p);
    p.read = (name, args) => (name === "memory.detect" ? new Promise((done) => setTimeout(() => done({ machines: [{ harnesses: has.map((harness) => ({ harness, installed: true })) }] }), after)) : read(name, args));
  }, 5);
})()`;
const machines = (app, say) => app.run(`(${say ? `sessionStorage.setItem("pill.test.machines", ${J(J(say))})` : `sessionStorage.removeItem("pill.test.machines")`}, true)`);

/** One thing no picture says: `ok`, or why not. */
function check(what, ok, why = "") {
  checked.push({ what, ok: !!ok });
  if (!ok) missed.push(`check: ${what}${why ? ` (${why})` : ""}`);
}

// ---------------------------------------------------------------- the matrix

const ALL = ["desktop", "tablet", "phone", "narrow"];
const THREE = ["desktop", "tablet", "phone"];
const HASH = "#/";
const GENERAL = "#/settings/general";
const prompt = (line, buttons = ["Add to Applications", "Don't ask again", "Close"]) => (m) => [...says("words", m.card?.text, `Pill isn't in Applications\n${line}`), ...says("actions", m.card?.buttons, buttons)];
const words = (text, buttons) => (m) => [...says("words", m.card?.text, text), ...says("actions", m.card?.buttons, buttons)];
const section = (rowsAre, buttons) => (m) => [...says("rows", m.section?.rows, rowsAre), ...says("actions", m.section?.buttons, buttons)];
const RUNNING = "~/Downloads/Pill-v1.0.1-linux-aarch64.AppImage";
const TO = "~/.local/bin/Pill.AppImage";

/** The card up, then moved on. */
const from = (to, state) => async (app, mode) => {
  await open(app, mode, HASH, {});
  await card(app);
  await move(app, to);
  await card(app, state);
};
const settings = (state) => async (app, mode) => {
  await open(app, mode, GENERAL, state);
  await app.until(`!!${SECTION}`, 20_000);
  await app.run(`(${SECTION}.scrollIntoView({ block: 'center' }), true)`);
  await wait(300);
};

/** Three threads at work, and no other: each is held open for half a minute (demo/seed.mjs, `liveWork`). */
const WORKING = ["Reading list", "Tax documents", "Garden layout"];
async function three(app) {
  await demoAtRest(app, { ms: 90_000 });
  const threads = rows(app.hub, "thread");
  for (const title of WORKING) cmd(app.hub, "thread.send", { thread: threads.find((t) => t.title === title).id, text: LIVE_ASK });
  for (const end = Date.now() + 15_000; rows(app.hub, "thread").filter((t) => t.state === "running").length !== 3; await wait(250)) if (Date.now() > end) throw new Error("not three threads at work");
}

const SHOTS = [
  { id: "P1", at: ALL, on: "quiet", go: async (app, mode) => (await open(app, mode, HASH, {}), await card(app)), more: prompt("Moves to ~/.local/bin and restarts Pill") },
  { id: "P2", at: ALL, on: "bare", go: async (app, mode) => (await open(app, mode, HASH, {}), await app.until(`!!document.querySelector('.gs')?.checkVisibility()`, 20_000), await card(app)), more: (m) => [...prompt("Moves to ~/.local/bin and restarts Pill")(m), ...(m.card?.under ? [] : ["Set up Pill is not shown"])] },
  { id: "P3", at: ["desktop"], on: "quiet", go: async (app, mode) => (await open(app, mode, HASH, { move_mode: "copy", running_from: `${HOME}/Applications/Pill-v1.0.1-linux-aarch64.AppImage` }), await card(app)), more: prompt("Copies to ~/.local/bin and restarts Pill") },
  { id: "P4", at: THREE, on: "quiet", go: from(ADDING, "adding"), more: (m, name) => words(name === "desktop" ? "Adding to Applications" : "Adding to Applications\nMoves to ~/.local/bin and restarts Pill", ["Close"])(m) },
  { id: "P5", at: THREE, on: "quiet", go: from({ state: "restarting" }, "restarting"), more: words("Restarting Pill", []) },
  { id: "P6", at: THREE, on: "quiet", go: from(PENDING, "restart_pending"), more: words("Added to Applications\nRestart to finish", ["Restart", "Close"]) },
  { id: "P7", at: ALL, on: "quiet", go: from(NO_SPACE, "error"), more: words("Not added to Applications\nNot enough free disk space", ["Retry", "Close"]) },
  { id: "P8", at: ["desktop"], on: "quiet", go: from(NOT_WRITABLE, "error"), more: words("Not added to Applications\nCan't write to ~/.local/bin", ["Retry", "Close"]) },
  {
    id: "P9", at: ["desktop", "phone"], on: "quiet",
    go: async (app, mode) => {
      await open(app, mode, HASH, { ...ADDED, just_added: true, original_kept: `${HOME}/Downloads` });
      await app.until(`[...document.querySelectorAll('.u-toast-card')].some((c) => c.textContent.includes('Added to Applications'))`, 20_000);
    },
    more: (m) => [...(m.card ? ["the card is still there"] : []), ...(m.toasts.some((t) => t.includes("Added to Applications") && t.includes("Original still in ~/Downloads")) ? [] : [`the toast says ${J(m.toasts)}`])],
  },
  {
    id: "P10", at: THREE, on: "quiet",
    go: async (app, mode) => {
      await open(app, mode, HASH, {}, {});
      await card(app);
      await app.run(`(__up.move({ phase: "ready", version: "1.0.2" }), true)`);
      await app.until(`[...document.querySelectorAll('.u-toast-card')].some((c) => c.textContent.includes('1.0.2 ready to install'))`, 10_000);
    },
    more: prompt("Moves to ~/.local/bin and restarts Pill"),
  },
  {
    id: "P11", at: ALL, on: "quiet",
    go: async (app, mode) => {
      await three(app);
      await open(app, mode, HASH, {});
      await card(app);
      await move(app, PENDING);
      await card(app, "restart_pending");
      await app.run(press(CARD, "Restart"));
      // Up, and its fade done.
      await app.until(`(() => { const c = ${CONFIRM}; return !!c && getComputedStyle(c).opacity === '1' && !c.getAnimations().length; })()`, 10_000);
    },
    more: (m) => [
      ...(/^Restart Pill\? \| Pill closes and opens again\. \| Running threads \| Resume after the restart: .* \| \d+ \| Cancel \| Restart$/.test(m.confirm ?? "") ? [] : [`the confirm says ${J(m.confirm)}`]),
      ...(/\| 3 \| Cancel/.test(m.confirm ?? "") ? [] : [`not three running threads: ${J(m.confirm)}`]),
    ],
  },
  { id: "S1", at: ALL, on: "quiet", go: settings({}), more: section([`Applications menu | Not added`, `Running from | ${RUNNING}`, `Moves to | ${TO}`], ["Add to Applications"]) },
  { id: "S2", at: THREE, on: "quiet", go: settings(ADDING), more: (m) => [...section([`Location | ${TO}`], [])(m)] },
  { id: "S3", at: THREE, on: "quiet", go: settings(PENDING), more: section(["Applications menu | Added", "Restart | Pending", `Running from | ${RUNNING}`], ["Restart"]) },
  { id: "S4", at: ALL, on: "quiet", go: settings(ADDED), more: section(["Applications menu | Added", `Location | ${TO}`], ["Remove from Applications"]) },
  {
    id: "S5", at: THREE, on: "quiet",
    go: async (app, mode) => {
      await settings(ADDED)(app, mode);
      await app.run(press(SECTION, "Remove from Applications"));
      await app.until(`[...document.querySelectorAll('.u-toast-card')].some((c) => c.textContent.includes('Removed from Applications'))`, 10_000);
    },
    more: (m) => [...section(["Applications menu | Not added", `Location | ${TO}`], ["Add to Applications"])(m), ...(m.toasts.some((t) => /Removed from Applications.*Pill stays in ~\/\.local\/bin.*Undo/.test(t)) ? [] : [`the toast says ${J(m.toasts)}`]), ...(m.confirm ? ["it asked first"] : [])],
  },
  { id: "S6", at: THREE, on: "quiet", go: settings(EXTERNAL), more: section(["Applications menu | Externally managed", `Menu entry | ${ENTRY}`, "Location | ~/AppImages/pill.appimage"], []) },
  { id: "S7", at: THREE, on: "quiet", go: settings(OTHER), more: section(["Applications menu | Added", `Location | ${TO}`, "Version there | 1.0.1", "Running from | ~/Downloads/Pill-v1.0.2-linux-aarch64.AppImage", "This version | 1.0.2"], ["Replace"]) },
  { id: "S8", at: THREE, on: "quiet", go: settings(NO_SPACE), more: section(["Applications menu | Not added", "Reason | Not enough free disk space", "Needed | 490 MB", "Free | 212 MB"], ["Retry"]) },
  { id: "S9", at: THREE, on: "quiet", go: settings(LONG_REASON), more: section(["Applications menu | Not added", "Reason | Can't write to ~/.local/share/applications"], ["Retry"]) },
  { id: "S10", at: THREE, on: "quiet", go: settings(NOT_REPLACED), more: section(["Applications menu | Not replaced", "Reason | Not enough free disk space", "Needed | 490 MB", "Free | 212 MB", "Version there | 1.0.1", "This version | 1.0.2"], ["Retry"]) },
  { id: "S11", at: THREE, on: "quiet", go: settings(COPY_THERE), more: section(["Applications menu | Not added", `Location | ${TO}`, "Version there | 1.0.3", `Running from | ${RUNNING}`, "This version | 1.0.1"], ["Add to Applications"]) },
  {
    id: "U1", at: THREE, on: "quiet",
    go: async (app, mode) => {
      await open(app, mode, "#/settings/updates", {}, { install_mode: "read_only", phase: "available", version: "1.0.2", bytes_total: 490_000_000 });
      await app.until(`!!document.querySelector('section[data-desktop]')`, 20_000);
      await app.run(`(document.querySelector('section[data-desktop]').scrollIntoView({ block: 'center' }), true)`);
    },
    more: () => [],
  },
];

// ---------------------------------------------------------------- what no picture says

const quietly = 2_500;
/** No card within a while, though everything else has settled. */
const none = async (app) => (await wait(6_000), !(await app.run(`!!document.querySelector('.aip')`)));

async function checks(app, busyApp) {
  await view(app, "desktop");
  const type = async (text) => { for (const c of text) await app.send("Input.dispatchKeyEvent", { type: "char", text: c }); };
  const mouse = (t, x, y) => app.send("Input.dispatchMouseEvent", { type: t, x, y, button: "left", clickCount: 1 });

  await open(app, "ink", HASH, null);
  check("no card with no bridge (the web, a PWA, macOS, Windows, .deb, .rpm)", await none(app));
  await open(app, "ink", GENERAL, null);
  await app.until(`!!document.querySelector('[data-sec-name="About"]')`, 20_000);
  check("no section with no bridge", !(await app.run(`!!${SECTION}`)));
  for (const [what, state] of [["external", EXTERNAL], ["other_copy", OTHER], ["added", ADDED], ["a copy already there", { copy_there: true, other_version: "1.0.3" }], ["turned off", { prompt: false }], ["not up yet", { busy: true }]]) {
    await open(app, "ink", HASH, state);
    check(`no card in ${what}`, await none(app));
  }

  // The focus: Home's composer's, before and after; and announced once.
  await open(app, "ink", HASH, {});
  await app.run(`(window.__said = [], new MutationObserver(() => { const t = document.querySelector('[data-announcer=polite]')?.textContent; if (t) __said.push(t); }).observe(document.querySelector('[data-announcer=polite]'), { childList: true, subtree: true, characterData: true }), true)`);
  await card(app);
  const at = await app.run(`document.activeElement?.closest('.aip') ? 'card' : document.activeElement?.tagName`);
  check("the card takes no focus", at !== "card", at);
  check("announced once, politely", (await app.run(`__said.filter((t) => t.includes("Pill isn't in Applications")).length`)) === 1, J(await app.run(`__said`)));
  // Tab through its actions.
  await app.run(`(${CARD}.querySelector('button').focus(), true)`);
  const tabbed = [];
  for (let i = 0; i < 3; i++) {
    tabbed.push(await app.run(`document.activeElement.getAttribute('aria-label') || document.activeElement.textContent.trim()`));
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  }
  check("Tab reaches every action, in order", J(tabbed) === J(["Add to Applications", "Don't ask again", "Close"]), J(tabbed));
  check("and leaves the card", !(await app.run(`!!document.activeElement?.closest('.aip')`)));

  // Leaving Home is no ×; × is one, kept by the shell; a week on it asks again, and × is said again.
  await app.run(`(location.hash = '#/settings/general', true)`);
  await app.until(`!document.querySelector('.aip')`, 5_000);
  await app.run(`(location.hash = '#/', true)`);
  await app.until(cardIs("not_added"), 10_000);
  check("leaving Home is not a ×", J(await sent(app)) === "[]", J(await sent(app)));
  await app.run(press(CARD, "Close"));
  await app.until(`!document.querySelector('.aip')`, 5_000);
  check("× puts it off", J(await sent(app)) === J(["dismiss:later"]), J(await sent(app)));
  await app.run(`(__ai.move({ prompt: true }), true)`);
  check("closed, it is not back on this page", await none(app));
  await open(app, "ink", HASH, {});
  await card(app);
  await app.run(press(CARD, "Don't ask again"));
  await app.until(`!document.querySelector('.aip')`, 5_000);
  check("Don't ask again turns it off", J(await sent(app)) === J(["dismiss:never"]), J(await sent(app)));

  // Held off: a sheet open, words typed, a press under way.
  const late = async (hold, let_go, what) => {
    await open(app, "ink", HASH, { busy: true });
    await wait(1_500);
    await hold();
    await move(app, { busy: false });
    await wait(quietly);
    check(`no card arrives ${what}`, !(await app.run(`!!document.querySelector('.aip')`)));
    await let_go();
    check(`and it comes once that ends (${what})`, await app.until(cardIs("not_added"), 10_000).then(() => true, () => false));
  };
  await late(() => app.run(`(document.body.insertAdjacentHTML('beforeend', '<div role="dialog" id="held" style="position:fixed;inset:0 auto auto 0;width:9px;height:9px"></div>'), true)`), () => app.run(`(document.getElementById('held').remove(), true)`), "over an open sheet");
  const FIELD = `[...document.querySelectorAll('.home-th textarea, .home-th [contenteditable=true], .home-th [role=textbox]')].find((e) => e.checkVisibility())`;
  await late(async () => { await app.run(`(${FIELD}.focus(), true)`); await type("Plan"); }, () => app.run(`(document.activeElement.blur(), true)`), "while a field is typed in");
  // On the page's bare ground, between the sidebar and Home's column.
  await late(() => mouse("mousePressed", 420, 600), () => mouse("mouseReleased", 420, 600), "under a press");

  // Pressed here with nothing in the way: it restarts by itself. Not once closed, nor once Home is left.
  const added = async (between) => {
    await open(app, "ink", HASH, {});
    await card(app);
    await app.run(press(CARD, "Add to Applications"));
    await app.until(cardIs("adding"), 5_000);
    await between();
    await move(app, PENDING);
    await wait(1_500);
    return sent(app);
  };
  let did = await added(async () => {});
  check("added with nothing in the way, Pill restarts by itself", J(did) === J(["add", "restart"]), J(did));
  did = await added(() => app.run(press(CARD, "Close")));
  check("closed while it adds, Pill never restarts by itself, and nothing is put off", J(did) === J(["add"]), J(did));
  did = await added(() => app.run(`(location.hash = '#/settings/general', true)`));
  check("Home left while it adds, nor then", J(did) === J(["add"]), J(did));
  await app.until(`!!${SECTION}`, 10_000);
  await app.run(press(SECTION, "Restart"));
  await wait(500);
  check("Settings' Restart, with nothing running, asks nothing", J(await sent(app)) === J(["add", "restart"]) && !(await app.run(`!!${CONFIRM}`)));

  // An update under way: neither button can be pressed; and the card waits for its toast.
  await open(app, "ink", HASH, {}, { phase: "ready", version: "1.0.2" });
  check("no card while an update waits", await none(app));
  await open(app, "ink", GENERAL, {}, { phase: "downloading", version: "1.0.2", bytes_done: 1, bytes_total: 9 });
  await app.until(`!!${SECTION}`, 20_000);
  check("Add waits for a download", await app.run(`[...${SECTION}.querySelectorAll('button')].every((b) => b.disabled)`));
  await app.run(`(__up.move({ phase: "idle", version: null }), true)`);
  check("and no longer than it", await app.until(`[...${SECTION}.querySelectorAll('button')].every((b) => !b.disabled)`, 3_000).then(() => true, () => false));

  // The other way round: the updater's own buttons wait for an add, and no longer.
  const OWN = `document.querySelector('section[data-desktop]')`;
  const waits = `(() => { const b = [...${OWN}.querySelectorAll('button.us-sec-a')]; return b.length ? b.every((x) => x.disabled) : null; })()`;
  for (const [phase, label] of [["available", "Update"], ["error", "Retry"], ["ready", "Restart to update"]]) {
    await open(app, "ink", "#/settings/updates", {}, { phase, version: "1.0.2", bytes_total: 490_000_000, error_code: phase === "error" ? "fetch_failed" : null });
    await app.until(`!!${OWN}`, 20_000);
    const before = await app.run(waits);
    await move(app, ADDING);
    await wait(300);
    const during = await app.run(waits);
    await move(app, ADDED);
    await wait(300);
    check(`${label} waits while Pill is added to Applications`, before === false && during === true && (await app.run(waits)) === false, J([before, during]));
  }
  await open(app, "ink", HASH, {}, {});
  await card(app);
  await app.run(`(__up.move({ phase: "ready", version: "1.0.2" }), true)`);
  const TOASTED = `[...document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card')].find((c) => c.textContent.includes('1.0.2 ready to install'))`;
  await app.until(`!!${TOASTED}`, 10_000);
  const restartOff = `[...(${TOASTED}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Restart')?.disabled`;
  const offBefore = await app.run(restartOff);
  await move(app, ADDING);
  check("so does the toast's Restart", offBefore === false && (await app.until(`${restartOff} === true`, 3_000).then(() => true, () => false)), J(offBefore));

  // By keyboard: the focus goes to the card while it works, so a second Enter closes nothing; then to the next step.
  const key = async (k, vk, text) => {
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code: k, windowsVirtualKeyCode: vk });
    if (text) await app.send("Input.dispatchKeyEvent", { type: "char", key: k, text });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: k, windowsVirtualKeyCode: vk });
  };
  const focused = `(() => { const a = document.activeElement; return a?.matches('.aip') ? 'card' : a?.closest('.aip') ? a.getAttribute('aria-label') || a.textContent.trim() : a?.tagName; })()`;
  await open(app, "ink", HASH, {});
  await card(app);
  await app.run(`(${CARD}.querySelector('.aip-a .pri').focus(), true)`);
  await key("Enter", 13, "\r");
  await app.until(cardIs("adding"), 5_000);
  await wait(200);
  check("while it adds, the focus is on the card", (await app.run(focused)) === "card", await app.run(focused));
  await key("Enter", 13, "\r");
  await wait(300);
  check("a second Enter closes nothing", (await app.run(`!!${CARD}`)) && J(await sent(app)) === J(["add"]), J(await sent(app)));
  await move(app, NO_SPACE);
  await wait(300);
  check("then on Retry", (await app.run(focused)) === "Retry", await app.run(focused));

  // A copy already there, in no menu: Add gives it its entry, says so, and restarts nothing. One of no known version too.
  await open(app, "ink", GENERAL, { ...COPY_THERE, other_version: null });
  await app.until(`!!${SECTION}`, 20_000);
  check("a copy of no known version is said to be so", await app.run(`${SECTION}.textContent.includes('Version thereUnknown')`), await app.run(`${SECTION}.textContent`));
  await app.run(press(SECTION, "Add to Applications"));
  await app.until(`${SECTION}.dataset.applications === 'adding'`, 5_000);
  await move(app, { ...OTHER, can_replace: false, other_version: null, copy_there: false, just_added: true, bytes_done: null, bytes_total: null });
  check("Add says so for the copy there", await app.until(`[...document.querySelectorAll('.u-toast-card')].some((c) => c.textContent.includes('Added to Applications'))`, 5_000).then(() => true, () => false));
  await wait(500);
  check("and restarts nothing", J(await sent(app)) === J(["add", "ack"]), J(await sent(app)));

  // Changed outside Pill, with no word from the shell: the section asks as it opens.
  await open(app, "ink", HASH, { prompt: false });
  await app.run(`(Object.assign(__ai.state, ${J(EXTERNAL)}), location.hash = '#/settings/general', true)`);
  check("the section asks again as it opens", await app.until(`${SECTION}?.dataset.applications === 'external'`, 10_000).then(() => true, () => false));

  // Updates' way there, and Settings' search.
  await open(app, "ink", "#/settings/updates", {}, { install_mode: "read_only", phase: "available", version: "1.0.2" });
  await app.until(`!!document.querySelector('section[data-desktop]')`, 20_000);
  await app.run(`([...document.querySelectorAll('section[data-desktop] button.us-row')].find((b) => /Install/.test(b.textContent)).click(), true)`);
  check("Updates' Install opens Applications", await app.until(`location.hash.startsWith('#/settings/general') && !!${SECTION} && ${SECTION}.getBoundingClientRect().top < innerHeight`, 10_000).then(() => true, () => false));

  // Undo.
  await open(app, "ink", GENERAL, ADDED);
  await app.until(`!!${SECTION}`, 20_000);
  await app.run(press(SECTION, "Remove from Applications"));
  await app.until(`${SECTION}.dataset.applications === 'not_added'`, 5_000);
  await app.until(`[...document.querySelectorAll('.u-toast-card button')].some((b) => /^Undo/.test(b.textContent.trim()))`, 5_000);
  await app.run(`([...document.querySelectorAll('.u-toast-card button')].find((b) => /^Undo/.test(b.textContent.trim())).click(), true)`);
  check("Undo puts it back", await app.until(`${SECTION}.dataset.applications === 'added'`, 5_000).then(() => true, () => false), J(await sent(app)));

  // Reduced motion: it closes at once.
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  await open(app, "ink", HASH, {});
  await card(app);
  await app.run(press(CARD, "Close"));
  await wait(60);
  check("reduced motion: closed at once", !(await app.run(`!!document.querySelector('.aip')`)));
  await app.send("Emulation.setEmulatedMedia", { features: [] });

  // Threads run: never stopped without the confirm.
  await view(busyApp, "desktop");
  await open(busyApp, "ink", HASH, {});
  await card(busyApp);
  check("while threads run, the line promises no restart", (await busyApp.run(`${CARD}.querySelector('p').textContent`)) === "Moves to ~/.local/bin");
  await busyApp.run(press(CARD, "Add to Applications"));
  await busyApp.until(cardIs("adding"), 5_000);
  await move(busyApp, PENDING);
  await wait(1_500);
  check("nor does Pill restart by itself", J(await sent(busyApp)) === J(["add"]), J(await sent(busyApp)));
  await busyApp.run(press(CARD, "Restart"));
  await busyApp.until(`!!${CONFIRM}`, 5_000);
  check("Restart asks first", J(await sent(busyApp)) === J(["add"]));
  await busyApp.run(press(CONFIRM, "Cancel"));
  await busyApp.until(`!${CONFIRM}`, 5_000);
  check("Cancel restarts nothing", J(await sent(busyApp)) === J(["add"]));
  await busyApp.run(press(CARD, "Restart"));
  await busyApp.until(`!!${CONFIRM}`, 5_000);
  await busyApp.run(press(CONFIRM, "Restart"));
  await busyApp.until(cardIs("restarting"), 5_000);
  check("agreed to, it restarts", J(await sent(busyApp)) === J(["add", "restart"]));
}

// ---------------------------------------------------------------- the demos

/** A demo and its Chrome: a workspace, and a mouse or a finger. */
async function start(on, finger, features = "redpill") {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  const app = await openApp({ width: finger ? 834 : 1440, height: finger ? 1194 : 900, hover: !finger, dist, ...(on === "bare" ? { bare: true } : { realistic: true, quiet: on === "quiet" }) });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SHELL });
  if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  // The setup guide was closed here before: on a bare workspace it would open by itself, over Home.
  await app.run(`(localStorage.setItem('pill.welcome-seen', '1'), true)`);
  if (on === "bare") {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: MACHINES });
    await machines(app, { after: 0, has: [] });
  }
  if (on === "quiet") await demoAtRest(app, { ms: 240_000 });
  return app;
}

for (const on of ["quiet", "bare"]) {
  for (const finger of [false, true]) {
    const shots = SHOTS.filter((s) => s.on === on && (!only || only.has(s.id)) && s.at.some((a) => VIEWS[a].finger === finger && (!views || views.has(a))));
    if (!shots.length) continue;
    let app;
    try {
      app = await start(on, finger);
      for (const name of Object.keys(VIEWS).filter((n) => VIEWS[n].finger === finger && (!views || views.has(n)))) {
        await view(app, name);
        for (const s of shots.filter((x) => x.at.includes(name))) {
          for (const mode of Object.keys(MODES)) {
            const tag = `${s.id}-${VIEWS[name].tag}-${MODES[mode]}`;
            try {
              await s.go(app, mode);
              await snap(app, s.id, name, mode, s.more);
            } catch (e) {
              missed.push(`${tag}: ${String(e?.message ?? e).split("\n")[0]}`);
              await app.shot(join(out, `FAILED-${tag}.png`)).catch(() => {});
            }
            console.log(tag);
          }
        }
      }
    } catch (e) {
      missed.push(`${on} ${finger ? "finger" : "mouse"}: ${e?.stack ?? e}`);
    } finally {
      await app?.close();
    }
  }
}
if (!only || only.has("checks")) {
  let app, busy, off;
  try {
    app = await start("quiet", false);
    busy = await start("busy", false);
    await checks(app, busy);
  } catch (e) {
    missed.push(`checks: ${e?.stack ?? e}`);
  } finally {
    await app?.close();
    await busy?.close();
  }
  try {
    // A hub that does not offer it, on either track: the bridge is there, and nothing of it is drawn.
    for (const features of ["redpill,-linux_appimage_integration", "-linux_appimage_integration"]) {
      off = await start("quiet", false, features);
      await open(off, "ink", HASH, {});
      check(`no card on a hub that does not say it (${features})`, await none(off));
      await open(off, "ink", GENERAL, {});
      await off.until(`!!document.querySelector('[data-sec-name="About"]')`, 20_000);
      check(`no section there (${features})`, !(await off.run(`!!${SECTION}`)));
      await off.close();
    }
    // A new workspace's Home: "Set up Pill" is fetched after the first screen, and what a machine has installed is read
    // after that. Over a slow line too, and back on Home, the card waits for both.
    off = await start("bare", false);
    await off.send("Page.addScriptToEvaluateOnNewDocument", { source: PLACES });
    await machines(off, { after: 1_500, has: ["codex", "opencode"] });
    for (const name of ["desktop", "phone"]) {
      await view(off, name);
      for (const slow of [false, true]) {
        await off.send("Network.enable");
        await off.send("Network.setCacheDisabled", { cacheDisabled: slow });
        await off.send("Network.emulateNetworkConditions", { offline: false, latency: slow ? 250 : 0, downloadThroughput: slow ? 2_500_000 : -1, uploadThroughput: -1 });
        await open(off, "ink", HASH, {});
        await card(off);
        await wait(2_500);
        const places = await off.run(`window.__places`);
        check(`the card never moves under Set up Pill (${name}${slow ? ", a slow line" : ""})`, still(places, true), J(places));
      }
      await off.run(`(location.hash = ${J(GENERAL)}, true)`);
      await off.until(`!!${SECTION}`, 20_000);
      await off.run(`(window.__places.length = 0, location.hash = ${J(HASH)}, true)`);
      await card(off);
      await wait(2_500);
      const places = await off.run(`window.__places`);
      check(`nor as Home is come back to (${name})`, still(places, true), J(places));
    }
    // The hub heard from again and again, nothing different: what is on Home stays as it is.
    await off.run(`(window.__places.length = 0, true)`);
    for (let i = 0; i < 6; i++) await off.run(`(void window.__pill.the().send("member.whats_new_seen", { version: "0.0.${i + 1}" }), true)`), await wait(300);
    const said = await off.run(`window.__places`);
    check("nor as the hub is heard from again", said.length === 1 && still(said), J(said));
    await off.send("Network.setCacheDisabled", { cacheDisabled: false });
    await off.send("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    await view(off, "desktop");
    // A machine that never says what it has: the hub's word that it did not, and the card with it.
    await machines(off, null);
    await open(off, "ink", HASH, {});
    check("the card comes, and never moves, where a machine does not answer", await off.until(cardIs("not_added"), 45_000).then(() => wait(1_000)).then(() => off.run(`window.__places`)).then((p) => still(p), () => false), J(await off.run(`window.__places`)));
    // The setup guide open: nothing over it, and nothing before it opens by itself.
    // It does only while nothing can run: the demo's one account goes.
    for (const a of rows(off.hub, "account")) cmd(off.hub, "account.remove", { account: a.name });
    await off.run(`(localStorage.removeItem('pill.welcome-seen'), sessionStorage.setItem('pill.test.appimage', ${J(J(NOT_ADDED))}), true)`);
    await off.send("Page.navigate", { url: `http://127.0.0.1:${off.port}/?mode=ink&load=guide#/` });
    await off.until(`location.search.includes('guide') && !!window.__pill`, 30_000);
    const seen = [];
    for (let i = 0; i < 40; i++) seen.push(await off.run(`[!!document.querySelector('.aip'), !!document.querySelector('.onbw')]`).catch(() => [false, false])), await wait(200);
    check("no card before or over the setup guide", !seen.some(([c]) => c) && seen.some(([, g]) => g), J(seen.at(-1)));
  } catch (e) {
    missed.push(`checks, other hubs: ${e?.stack ?? e}`);
  } finally {
    await off?.close();
  }
}

writeFileSync(join(root, "notes.json"), J({ taken, checked, missed, notes }, null, 1));
console.log(`${taken.length} shots, ${checked.filter((c) => c.ok).length} of ${checked.length} checks`);
for (const why of missed) console.log(`MISSED ${why}`);
process.exitCode = missed.length ? 1 : 0;
