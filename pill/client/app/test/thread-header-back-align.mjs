// What `thread-header-back-align.test.mjs` and `thread-header-back-align-shots.mjs` share: the views, how a view and a
// screen are opened, the seed, and the probe that measures a thread's head in the page (first itm_01MAFH6DS4TW91V7GZ0ZMC9SND,
// waves/active #52545, when Back stood there; now the trail, wiki ux/structured-breadcrumbs, "visual spec" 4).
//
// A head is measured as the eye reads it: the middle of a crumb's box, of the title's first line (its words' line box:
// the words' top plus half their line height, so a wrap or a 44px press cannot move it), of New discussion's place pill,
// of Home's New thread, of the head's own buttons at its end (Find, Lineage, More) and of the sync's calm words, put up
// by hand (`SYNCING`). A thread's and a run's trail is a row over the title: with a mouse a row of its own, the buttons
// on the title's first line; under a finger the buttons are on the trail's row and the title has the next one whole.
// New discussion's trail is on its title's own row; on a phone its head is the one its thread will have (App.tsx
// `NewThread`): the trail over the title, the place pill on the 20px state line right under the title's words. With them,
// how far under the trail's row the title starts and under the title's words the line below it, and a finger's 44px on
// the title.
//
// Off the phone a calm New discussion or New thread (`data-calm`, design/new-start.css) is one composition in the middle
// of the pane, two lines instead of one: the title and its place pill on theirs, over the composer; the trail and the
// sync's words in the pane's top corners, on its top line. Each is held to its own line.

import { PHONE_MAX } from "./browser.mjs";
import { newThread, told } from "./deliverables-inline-seed.mjs";
import { cmd } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** A middle within this of its line's is on it (the spec's 1px). */
export const TOLERANCE = 1.0;
/** A finger's target, and what a fork's link reaches over its own line (`.sub .lk`). */
export const TAP = 44;
/** How far under the pane's top edge a calm screen's top line starts, a button high (design/new-start.css). */
export const CORNER = 12;
/** How tall a head's state line is: a phone's New discussion says where it starts on it. */
export const STATE_LINE = 20;
/** The sync's words put up by hand: "Syncing 64%". */
export const SYNCING = { phase: "history", initial: false, rows: 6512, totalRows: 10175 };

export const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "ipad-landscape", width: 1376, height: 1032, finger: true },
  { name: "ipad-portrait", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
export const MODES = ["dark", "light"];

/** The demo's turn told in the action language, a sub-agent's run (`run_al1`, "Audit the summaries") among it. */
const ACTION_LANGUAGE_ASK = "show me the action language";
export const SHORT_TITLE = "Release checklist";
// Past the widest head's room (1440 with the sidebar folded away: about 1300px of 18px words): two lines on every frame.
export const LONG_TITLE =
  "Reconcile the quarterly revenue export with the finance ledger, the legal appendix tables and the auditors' sampling notes, then flag every row that moved since the board pack went out on Friday so the review can start from the differences alone";

/** Titles as they stand, no suffix (each run has a hub of its own): the short one must keep to one line on a phone.
 * The project, a one-line thread, a wrapped one, one with a sub-agent's run and a fork of that one (its "Forked from"
 * link right under its title), all in the demo's first project. */
export async function seed(app) {
  const project = app.world.projects[0];
  const short = await newThread(app.hub, project, SHORT_TITLE);
  const long = await newThread(app.hub, project, LONG_TITLE);
  const run = await newThread(app.hub, project, "Summaries audit");
  await told(app.hub, run, ACTION_LANGUAGE_ASK);
  const fork = cmd(app.hub, "thread.fork", { thread: run, title: "Audit, again" }).result.output.row.id;
  return { project, short, long, run, fork };
}

/** The screens a head is measured on: `go` the places stepped through (the last one measured), `ready` its head; `split`
 * a thread opened beside it, whose own head (the second pane's) is the one measured. */
export function screens(s) {
  const list = { project: s.project, screen: { kind: "none" } };
  return [
    { name: "new-discussion", kind: "fresh", go: [list, { project: s.project, screen: { kind: "new" } }], ready: `!!document.querySelector('.app.r27>.th.fresh>.thh #nt-t')` },
    { name: "new-thread", kind: "fresh", go: [{ project: null, screen: { kind: "none" } }, { project: null, screen: { kind: "new" } }], ready: `!!document.querySelector('.app.r27>.th.fresh>.thh #nt-t')` },
    // Home's Threads is a pane of its own off the phone; the phone's Home is its list screen, with no such head.
    { name: "home", kind: "home", wide: true, go: [{ project: null, screen: { kind: "none" } }], ready: `!!document.querySelector('.app.r27>.th.home-th>.thh #ht-t')` },
    { name: "thread", kind: "thread", single: true, go: [list, { project: s.project, screen: { kind: "thread", id: s.short } }], ready: `!!document.querySelector('.app.r27>.th>.thh #th-title .th-title-tx')` },
    { name: "thread-wrapped", kind: "thread", wrapped: true, go: [list, { project: s.project, screen: { kind: "thread", id: s.long } }], ready: `!!document.querySelector('.app.r27>.th>.thh #th-title .th-title-tx')` },
    { name: "thread-forked", kind: "thread", single: true, link: true, go: [list, { project: s.project, screen: { kind: "thread", id: s.fork } }], ready: `!!document.querySelector('.app.r27>.th>.thh .sub>.lk')` },
    // Two panes need a wide frame: the desktop and an iPad held sideways.
    { name: "thread-split", kind: "thread", single: true, split: s.run, go: [list, { project: s.project, screen: { kind: "thread", id: s.short } }], ready: `!!document.querySelector('.app.r27>.th>.thh #th-title .th-title-tx')` },
    { name: "run", kind: "run", go: [list, { project: s.project, screen: { kind: "thread", id: s.run } }, { project: s.project, screen: { kind: "thread", id: s.run, run: "run_al1" } }], ready: `!!document.querySelector('.app.r27>.th>.thh.th-run #th-run-title .th-title-tx')` },
  ];
}

/** The screens a view can show: Home's Threads off the phone, two panes only on a wide frame. */
export const shownIn = (view, list) => list.filter((s) => !(s.wide && view.width <= PHONE_MAX) && !(s.split && view.width < 1200));

/** The view's size and pointer, said outright; a finger's view with touch on. The page is loaded again after. */
export async function setView(app, view) {
  if ((app.touch ?? false) !== view.finger) {
    // Sent only when it changes: a second `enabled: false` in one Chrome leaves it with no pointer at all.
    await app.send("Emulation.setTouchEmulationEnabled", view.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    app.touch = view.finger;
  }
  const m = (hover, pointer) => [
    { name: "hover", value: hover },
    { name: "pointer", value: pointer },
    { name: "any-hover", value: hover },
    { name: "any-pointer", value: pointer },
  ];
  await app.send("Emulation.setEmulatedMedia", { features: view.finger ? m("none", "coarse") : m("hover", "fine") });
  await app.send("Emulation.setDeviceMetricsOverride", { width: view.width, height: view.height, deviceScaleFactor: 2, mobile: view.width <= PHONE_MAX });
}

/** The page again in `mode`, the sidebar folded away off the phone (so a desktop's and an iPad's trail shows). */
export async function reload(app, view, mode) {
  await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), localStorage.setItem("pill.sidebar.collapsed.v1", "1"), true)`);
  await app.send("Page.reload", { ignoreCache: false });
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.bd .app.r27')", 30_000);
  await app.until(`document.documentElement.dataset.mode === ${J(mode === "dark" ? "ink" : "paper")}`, 10_000);
  await sleep(300);
}

/** Steps through the screen's places and waits for its head; the pointer (a mouse's) moved away from it. */
export async function open(app, view, s, { dir = "ltr" } = {}) {
  for (const at of s.go) {
    await app.run(`(__pill.go(${J(at)}), true)`);
    await sleep(350);
  }
  await app.until(s.ready, 30_000);
  if (s.split) {
    await app.until(`!!window.__pill?.split`, 5_000);
    await app.run(`(__pill.split.open(${J(s.split)}, __pill.the().row('thread', ${J(s.split)})?.project ?? null), true)`);
    await app.until(`!!document.querySelector('.app.r27>.th.pane[data-split-role=secondary]>.thh #th-title-split .th-title-tx')`, 20_000);
  }
  await app.run(`(document.documentElement.dir = ${J(dir)}, document.activeElement?.blur?.(), true)`);
  await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
  if (!view.finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: view.width - 2, y: view.height - 2 });
  await sleep(250);
}

/** Leaves a screen as it was found: the second pane closed. */
export async function leave(app, s) {
  if (s.split) await app.run(`(__pill.split.close(), true)`);
}

/** The sync's words put up in the head on screen, or taken down. A split's are in its first pane, the only one with them. */
export async function syncWords(app, on) {
  await app.run(`__pill.showSync(${on ? J(SYNCING) : "null"}).then(() => true)`);
  const shown = `[...document.querySelectorAll('.app.r27>.th>.thh>.sy-st')].some((e) => !e.hidden && e.getClientRects().length > 0)`;
  await app.until(on ? shown : `!(${shown})`, 5_000);
  await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
}

/**
 * The head's measures: each thing's middle (y) and its delta from the line it stands on: the trail's under a finger and
 * on a title's own row, else the title's first line. `calm`: a fresh screen composed in the middle of its pane, off the
 * phone; there the place pill is measured from the title, all else from the pane's top line (`CORNER`). A phone's fresh
 * screen has a thread's head: its place pill is measured from the state line's middle, `STATE_LINE` under the title's words.
 * `second`: the second pane's head. `{ kind, phone, coarse, calm, dir, head, trail, from, title, over, under, press, link,
 * out: [{ what, from, mid, delta }], missing: [] }`; `over` is how far under the trail's row the title's words start (a
 * trail over the title alone), `under` how far below them the next line's box does.
 */
export const probe = (second = false) => `(() => {
  const shown = (el) => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden' && el.getBoundingClientRect().width > 0;
  const r1 = (n) => Math.round(n * 100) / 100;
  const mid = (el) => { const b = el.getBoundingClientRect(); return b.top + b.height / 2; };
  /** The first line's middle of an element's words: their top plus half their line height. */
  const line1 = (el) => { const b = el.getBoundingClientRect(); const lh = parseFloat(getComputedStyle(el).lineHeight) || b.height; return { mid: b.top + Math.min(lh, b.height) / 2, top: b.top, bottom: b.bottom, lines: Math.max(1, Math.round(b.height / lh)) }; };
  const pane = [...document.querySelectorAll('.app.r27>.th')].find((p) => shown(p) && shown(p.querySelector(':scope>.thh')) && (p.dataset.splitRole === 'secondary') === ${second});
  if (!pane) return { missing: ['no thread pane with a head'] };
  const head = pane.querySelector(':scope>.thh');
  const phone = !!document.querySelector('.app.r27.phn');
  const coarse = matchMedia('(pointer: coarse)').matches;
  const kind = head.classList.contains('th-run') ? 'run' : pane.classList.contains('fresh') ? 'fresh' : pane.classList.contains('home-th') ? 'home' : 'thread';
  const calm = kind === 'fresh' && !phone && pane.hasAttribute('data-calm');
  const missing = [];
  const crumbs = [...head.querySelectorAll(':scope>.u-cr .u-cr-a')].filter(shown);
  const cr = crumbs[crumbs.length - 1];
  const stacked = head.dataset.trail === 'stacked';
  const tx = head.querySelector(kind === 'run' ? '#th-run-title .th-title-tx' : kind === 'thread' ? '${second ? "#th-title-split" : "#th-title"} .th-title-tx' : kind === 'fresh' ? '#nt-t' : '#ht-t');
  if (!tx) return { kind, missing: ['no title'] };
  const t = line1(tx);
  let from = 'the title', base = t.mid;
  if (calm) (from = 'the top line', base = pane.getBoundingClientRect().top + ${CORNER} + (parseFloat(getComputedStyle(head).getPropertyValue('--u-tap')) || 32) / 2);
  else if (cr && (!stacked || phone || coarse)) (from = 'the trail', base = mid(cr));
  // The sidebar is folded away (reload): a thread, a run and a phone's New discussion say what they stand under.
  // (Two panes name the threads above alone: each one's bar says the project.)
  if (!cr && document.querySelectorAll('.app.r27>.th.pane').length < 2 && (kind === 'thread' || kind === 'run')) missing.push('no trail');
  const out = [];
  if (stacked && !cr) missing.push('no crumb in the trail');
  const put = (what, m, of = from, at = base) => out.push({ what, from: of, mid: r1(m), delta: at === null ? null : r1(m - at) });
  // On the title's own row the title is on the trail's line; over it, a row below.
  if (from === 'the trail' && !stacked) put('title', t.mid);
  if (calm && cr) put('trail', mid(cr));
  if (kind === 'fresh') { const p = head.querySelector('.ntp-pill'); shown(p) ? (calm ? put('pill', mid(p), 'the title', t.mid) : phone ? put('pill', mid(p), 'the state line', t.bottom + ${STATE_LINE} / 2) : put('pill', mid(p))) : missing.push('no place pill'); }
  if (kind === 'home') { const b = head.querySelector(':scope>.btn'); shown(b) ? put('new-thread', mid(b)) : missing.push('no New thread'); }
  for (const b of head.querySelectorAll(':scope>.ib, :scope>* >.ib, :scope>.te-ab, :scope>.tf-open, :scope>[aria-label=More]')) if (shown(b)) put('button:' + (b.getAttribute('aria-label') || b.className), mid(b));
  if (coarse && (kind === 'thread' || kind === 'run') && !out.some((o) => o.what.startsWith('button:Find'))) missing.push('no Find');
  const sy = head.querySelector(':scope>.sy-st');
  // Under a live session's pill in a calm screen's corner, the sync's words are a line (their own height) further down.
  const under = calm && shown(head.querySelector(':scope>.scp-at>.scp'));
  if (shown(sy)) put('sync', mid(sy) - (under ? parseFloat(getComputedStyle(sy).lineHeight) : 0));
  const next = kind === 'thread' || kind === 'run' ? [...head.querySelectorAll('.who>.sub')].find(shown) : null;
  // The title's press: its box, and whether a finger on its first and last pixel lands on it.
  const btn = kind === 'thread' ? tx.closest('button.th-title-btn') : null;
  const at = (x, y) => document.elementFromPoint(x, y);
  let press = null, link = null;
  if (btn) {
    const b = btn.getBoundingClientRect(), x = tx.getBoundingClientRect().left + 12;
    press = { h: r1(b.height), top: at(x, b.top + 1)?.closest('button') === btn, bottom: at(x, b.bottom - 1)?.closest('button') === btn };
    const lk = head.querySelector('.sub>.lk');
    if (shown(lk)) { const l = lk.getBoundingClientRect(), lx = l.left + l.width / 2; link = { clear: r1(l.top - b.bottom), h: r1(l.height), top: at(lx, l.top + 1)?.closest('button') === lk }; }
  }
  const hb = head.getBoundingClientRect();
  return {
    kind,
    phone,
    coarse,
    calm,
    dir: getComputedStyle(head).direction,
    head: { top: r1(hb.top), height: r1(hb.height), align: getComputedStyle(head).alignItems },
    trail: cr ? { mid: r1(mid(cr)), h: r1(cr.getBoundingClientRect().height), words: crumbs.map((c) => c.getAttribute('aria-label') || c.textContent.trim()) } : null,
    from,
    title: { mid: r1(t.mid), lines: t.lines },
    over: cr && stacked ? r1(t.top - cr.getBoundingClientRect().bottom) : null,
    under: next ? r1(next.getBoundingClientRect().top - t.bottom) : null,
    press,
    link,
    out,
    missing,
  };
})()`;
export const PROBE = probe();

/** The frames a mouse meets a title on: a desktop and a narrow window (the phone's layout). */
export const HOVERS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "narrow-window", width: 390, height: 844, finger: false },
];
/** An iPad with a trackpad: a coarse pointer that hovers. Said at Chrome's launch (hover 2, coarse 2): CDP's emulation has
 * a finger that never hovers or a mouse, not both. */
export const TRACKPAD = { name: "ipad-trackpad", width: 1376, height: 1032, finger: false, coarse: true };
export const TRACKPAD_FLAGS = ["--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=2,availablePointerTypes=2"];

/** The ground under a hovered title: how far it reaches over its words and under them (3px each, on every frame). */
export async function hoverGround(app) {
  const at = await app.run(`(() => { const b = document.querySelector('#th-title .th-title-tx').getBoundingClientRect(); return [b.left + 20, b.top + b.height / 2]; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at[0], y: at[1] });
  await app.until(`document.querySelector('#th-title>.th-title-btn').matches(':hover')`, 5_000);
  return app.run(`(() => {
    const btn = document.querySelector('#th-title>.th-title-btn'), b = btn.getBoundingClientRect(), t = btn.querySelector('.th-title-tx').getBoundingClientRect(), g = getComputedStyle(btn, '::before');
    return { coarse: matchMedia('(pointer: coarse)').matches, press: b.height, over: t.top - (b.top + parseFloat(g.top)), under: b.bottom - parseFloat(g.bottom) - t.bottom, drawn: g.content !== 'none' };
  })()`);
}

/**
 * The title renamed, its field left open: the head's height before and with the field, the field's, and the lines still
 * drawn that it lies over by more than the 3px a mouse's capsule reaches past its words (a line's words start 5px down).
 * `done` gives the title back, unchanged.
 */
export async function renaming(app, second = false) {
  const h1 = second ? "#th-title-split" : "#th-title";
  const head = `document.querySelector('${h1}').closest('.thh').getBoundingClientRect().height`;
  const before = await app.run(head);
  await app.run(`(document.querySelector('${h1}>.th-title-btn').click(), true)`);
  await app.until(`document.activeElement?.matches('${h1}>.th-title-in')`, 5_000);
  const m = await app.run(`(() => {
    const f = document.querySelector('${h1}>.th-title-in'), b = f.getBoundingClientRect();
    const under = [...f.closest('.who').querySelectorAll(':scope>.sub')].filter((e) => getComputedStyle(e).visibility !== 'hidden' && e.getBoundingClientRect().top < b.bottom - 3.5);
    return { field: b.height, over: under.map((e) => e.textContent.trim()) };
  })()`);
  return {
    before,
    head: await app.run(head),
    ...m,
    done: async () => {
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await app.until(`!!document.querySelector('${h1}>.th-title-btn')`, 5_000);
    },
  };
}

/**
 * What is off in a probe's result, as lines; `wrapped` asks for a title of two lines at least. `synced`: the sync's
 * words are up, so they must be measured (a phone's title may wrap beside them).
 */
export function offs(m, s, { synced = false } = {}) {
  const bad = [...(m.missing ?? [])];
  for (const r of m.out ?? []) if (r.delta !== null && Math.abs(r.delta) > TOLERANCE) bad.push(`${r.what} ${r.delta > 0 ? "+" : ""}${r.delta}px from ${r.from}`);
  if (synced && !(m.out ?? []).some((r) => r.what === "sync")) bad.push("the sync's words are not in the head");
  // A trail over the title: 4px of air under a finger's row; with a mouse the row's 2px and what the head gives its title.
  if (m.over !== null && m.over !== undefined && (m.over < -0.5 || m.over > 8)) bad.push(`the title starts ${m.over}px under the trail's row`);
  // The line under the title starts right under its words, on every frame; under a link's title, clear of the link.
  if (!m.link && m.under !== null && m.under !== undefined && Math.abs(m.under) > TOLERANCE) bad.push(`the line under the title starts ${m.under}px below its words`);
  if ((m.kind === "thread" || m.kind === "run") && m.under === null) bad.push("no line under the title");
  if (m.press && m.coarse && m.press.h < TAP) bad.push(`the title's press is ${m.press.h}px high`);
  if (m.press && !(m.press.top && m.press.bottom)) bad.push(`the title's press is covered: ${JSON.stringify(m.press)}`);
  if (m.link && m.coarse && !(m.link.clear >= -0.5 && m.link.top)) bad.push(`the title's press meets the link under it: ${JSON.stringify(m.link)}`);
  if (s?.link && m.kind === "thread" && !m.link) bad.push("no link under the title");
  if (s?.wrapped && (m.title?.lines ?? 0) < 2) bad.push(`the title is ${m.title?.lines} line(s), not wrapped`);
  if (s?.single && !synced && m.title?.lines !== 1) bad.push(`the title is ${m.title?.lines} line(s), not one`);
  if (s && m.kind && m.kind !== s.kind) bad.push(`a ${m.kind} head, not ${s.kind}`);
  return bad;
}

/** The head's box, 12px round it, for a close-up (whole-page coordinates, the screen's scale). */
export const headClip = (second = false) => `(() => {
  const pane = [...document.querySelectorAll('.app.r27>.th')].find((p) => p.getClientRects().length && p.querySelector(':scope>.thh') && (p.dataset.splitRole === 'secondary') === ${second});
  const b = pane?.querySelector(':scope>.thh')?.getBoundingClientRect();
  if (!b) return null;
  const x = Math.max(0, b.left - 12), y = Math.max(0, b.top - 12);
  return { x, y, width: Math.min(innerWidth - x, b.width + 24), height: b.height + 24, scale: 1 };
})()`;
