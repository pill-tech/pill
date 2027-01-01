// Settling and snoozing on a touch screen: a row swiped left keeps its title where it stands (lit, cut short at the
// pills, never slid away) and shows two pills, More and Settle; More opens a sheet with Pin, Snooze's presets, Rename and
// Copy ID; a long swipe settles, and a vertical drag still scrolls; there is no Select button (a swipe does its work on a touch screen, hover and
// Shift+click on one with a pointer). Discussions and threads alike, in the column, Needs you and a routine's runs, and a
// snoozed one is back the moment it wakes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { demoAtRest, openApp as openDemo, openAppWithRoom as openDemoWithRoom } from "./browser.mjs";
import { hubRead, registerKept } from "./deliverables-seed.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const cmdAs = (hub, name, args, thread) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--as-thread-id", thread, "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
let footProbe = null;
const step = async (what) => {
  // Where the phone column's foot stands as each step begins (`foot`): a step that moves it is named in the log.
  const at = footProbe ? await footProbe().catch(() => null) : null;
  console.log(`step: ${what}${at ? ` [foot ${J(at)}]` : ""}`);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const waitFor = async (what, ok, ms = 10_000) => {
  const end = Date.now() + ms;
  while (!ok()) {
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await sleep(100);
  }
};

/** The demo, a wait on a swipe that runs out saying what became of the row and its finger (`swipeSaid`). */
const openApp = async (opts) => telling(await openDemo(opts));
const openAppWithRoom = async (opts) => telling(await openDemoWithRoom(opts));
/**
 * The demo at rest, for a test that holds a row of the list: a thread whose turn starts leaves the list for Working, and
 * its row is taken off the page with the finger on it (the swipe is never heard again). So no seeded turn is left to
 * start or end while a row is measured and swiped.
 */
const openAtRest = async ({ signal, ...opts }) => {
  const app = await openAppWithRoom({ ...opts, quiet: true, signal });
  try {
    await demoAtRest(app);
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
};

const LIST = ".col section[aria-label=Discussions]";
const ROWS = `${LIST} li.trw`;
// Read with the list at the column's top: its rows are drawn a window at a time, those in view.
/** Scrolls only the element's own scroller (the column, a screen) to it: the app's frame never moves. */
const reveal = (el, top = false) => `((el) => { if (!el) return; let s = el.parentElement; while (s && !/(auto|scroll)/.test(getComputedStyle(s).overflowY)) s = s.parentElement; if (!s) return; const r = el.getBoundingClientRect(), b = s.getBoundingClientRect(); if (${top}) s.scrollTop += r.top - b.top; else if (r.bottom > b.bottom) s.scrollTop += r.bottom - b.bottom + 8; else if (r.top < b.top) s.scrollTop -= b.top - r.top + 8; })(${el})`;
const names = `(${reveal(`document.querySelector(${J(LIST)})`, true)}, [...document.querySelectorAll(${J(`${ROWS} .row .one`)})].map((e) => e.textContent))`;
/** How many a fold holds (Snoozed, Settled): 0 when it is not drawn. The list's own rows are drawn a window at a time. */
const held = (fold) => `Number(document.querySelector('.col .tfl[aria-label=${fold}] .rc')?.textContent ?? 0)`;
const rowOf = (name) => `[...document.querySelectorAll(${J(ROWS)})].find((l) => l.querySelector('.row .one')?.textContent === ${J(name)})`;
/** A row's actions a finger sees: those drawn (a swiped thread row's tray holds More and Settle or Restore alone). */
const shown = (li) => `[...(${li}).querySelectorAll(':scope > .ra button')].filter((b) => b.checkVisibility()).map((b) => { const r = b.getBoundingClientRect(); return { label: b.getAttribute('aria-label'), w: Math.round(r.width), h: Math.round(r.height), text: ((r) => (r && r.checkVisibility() ? r.textContent.trim() : ''))(b.querySelector('.ral')) }; })`;
/** The swiped row's geometry: its title's box, its face's end, the tray's and each pill's box, and whether it is lit. */
const geometry = (li) => `(() => { const l = ${li}; const face = l.querySelector(':scope > :is(.row,.ar,.rtr,.htr)'); const one = face.querySelector('.one') ?? face; const ra = l.querySelector(':scope > .ra'); const lb = l.getBoundingClientRect(); const o = one.getBoundingClientRect(); const pills = [...ra.querySelectorAll('button')].filter((b) => b.checkVisibility()).map((b) => { const r = b.getBoundingClientRect(); return { left: r.left, right: r.right }; }); return { li: { left: lb.left, right: lb.right }, one: { left: o.left, right: o.right, cut: one.scrollWidth > one.clientWidth + 1 }, face: { right: face.getBoundingClientRect().right, transform: getComputedStyle(face).transform }, tray: { left: ra.getBoundingClientRect().left, w: Math.round(ra.getBoundingClientRect().width), shift: new DOMMatrix(getComputedStyle(ra).transform).m41 }, pills, lit: getComputedStyle(l).backgroundColor !== 'rgba(0, 0, 0, 0)', h: Math.round(lb.height), lines: ((r) => (r.selectNodeContents(one), new Set([...r.getClientRects()].filter((x) => x.width > 0).map((x) => Math.round(x.top))).size))(document.createRange()), ink: ((p) => (l.append(p), ((c) => (p.remove(), c === getComputedStyle(one).color))(getComputedStyle(p).color)))(Object.assign(document.createElement('span'), { style: 'color:var(--text)' })) }; })()`;
/**
 * Each drawn pill of a swiped row's tray (`ra`) or leading tray (`sw-lead`), as drawn (its `::before`): its height, the
 * corner radius it is drawn with, any outline, and how far its label (if shown) stands inside its round ends.
 */
const capsules = (li, tray = ".ra") => `[...(${li}).querySelectorAll(':scope > ${tray} button')].filter((b) => b.checkVisibility()).map((b) => { const cs = getComputedStyle(b, '::before'); const r = b.getBoundingClientRect(); const h = parseFloat(cs.height); const l = b.querySelector('.ral'); const lr = l && l.checkVisibility() ? l.getBoundingClientRect() : null; return { label: b.getAttribute('aria-label'), h, radius: parseFloat(cs.borderTopLeftRadius), border: parseFloat(cs.borderTopWidth) + parseFloat(cs.borderLeftWidth), focus: parseFloat(getComputedStyle(b).borderTopLeftRadius), inset: lr ? Math.round(Math.min(lr.left - r.left, r.right - lr.right)) : null }; })`;
/** Every pill a full capsule (its radius half its height or more, the button's own focus ring too), no outline. */
const assertCapsules = (pills, inset = 0) => {
  assert.ok(pills.length > 0, "pills drawn");
  for (const p of pills) {
    assert.ok(p.radius >= p.h / 2 && p.focus >= p.h / 2, `a full capsule, never a 9px corner: ${J(p)}`);
    assert.equal(p.border, 0, `no outline, a flat tone step: ${J(p)}`);
    if (p.inset !== null) assert.ok(p.inset >= inset, `its label ${inset}px or more inside the round ends: ${J(p)}`);
  }
};
const SHEET = ".sw-sheet";
/** A row's height and how many lines its title takes, now. */
/** (A screen reader's words, `.sr`, clipped to a pixel, are no line of their own; nor are smaller words on the title's
 * own line, "3 behind": lines are told apart by their middles, over 6px from one to the next.) */
const heightNow = (li) => `(() => { const l = ${li}; const face = l.querySelector(':scope > :is(.row,.ar,.rtr,.htr)'); const one = face.querySelector(':is(.one,.mbi-t,.l1)') ?? face; const r = document.createRange(); r.selectNodeContents(one); const lines = [...r.getClientRects()].filter((x) => x.width > 1 && x.height > 1 && x.bottom <= face.getBoundingClientRect().bottom + 1).map((x) => (x.top + x.bottom) / 2).sort((a, b) => a - b).filter((m, i, all) => i === 0 || m - all[i - 1] > 6).length; return { sw: l.dataset.sw ?? null, h: Math.round(l.getBoundingClientRect().height), face: Math.round(face.getBoundingClientRect().height), lines, swh: l.style.getPropertyValue('--swh') || null }; })()`;
/**
 * A row whose title wraps to two lines at rest is swiped: held part of the way (`move`), then let go open. Its height
 * never changes, its title keeps to one line while swiped; then it is closed again.
 */
async function twoLines(app, f, sel, close) {
  await app.until(`!!(${sel})`, 10_000);
  await app.run(reveal(sel));
  await sleep(300);
  // Held by the element itself, found and measured in one step: the row measured is the row swiped.
  const li = `window.__tl`;
  const rest = await app.until(`(window.__tl = (${sel})) && ${heightNow(li)}`, 10_000);
  assert.ok(rest.lines >= 2, `a title on two lines at rest: ${J(rest)}`);
  const finger = await f.press(li);
  await finger.to(-100);
  await app.until(`${li}?.dataset.sw === 'move'`, 3000);
  const move = await app.run(heightNow(li));
  await finger.lift();
  await app.until(`${li}?.dataset.sw === 'open'`, 3000);
  await sleep(400);
  const open = await app.run(heightNow(li));
  // The row and its face both: the face is what is seen, the row what the list lays out.
  for (const [at, m] of [["move", move], ["open", open]]) assert.ok(m.h === rest.h && m.face === rest.face && m.lines === 1, `${at}: one line, at the height it had at rest: ${J({ rest, move, open })}`);
  await close(li);
  await app.until(`!document.querySelector('li[data-sw]')`, 3000);
  assert.equal((await app.run(heightNow(li))).h, rest.h, "closed, back as it was");
}
/**
 * A row swiped part of the way (`move`) and let go open keeps its height, row and face, whatever its further lines hold
 * (an ask's answer, why nothing is ready, a Settled row's "In <thread>"): then shut by a tap on its own face.
 */
async function holdsHeight(app, f, sel, { from = "left" } = {}) {
  await app.until(`(window.__hh = (${sel})) && !!window.__hh`, 15_000);
  await app.run(reveal("window.__hh"));
  await sleep(300);
  const li = "window.__hh";
  const rest = await app.run(heightNow(li));
  const finger = await f.press(li, { from });
  await finger.to(-100);
  await app.until(`${li}?.dataset.sw === 'move'`, 3000);
  const move = await app.run(heightNow(li));
  await finger.lift();
  await app.until(`${li}?.dataset.sw === 'open'`, 3000);
  await sleep(400);
  const open = await app.run(heightNow(li));
  for (const [at, m] of [["move", move], ["open", open]]) assert.ok(m.h === rest.h && m.face === rest.face, `${at}: the row keeps its height: ${J({ rest, move, open })}`);
  // A Settled row's own More hides while it is swiped (one `···`, the tray's), and takes no touch.
  const own = await app.run(`(() => { const m = ${li}.querySelector(':scope > .akd-more'); return m ? { vis: getComputedStyle(m).visibility, pe: getComputedStyle(m).pointerEvents } : null; })()`);
  assert.ok(own, "a Settled row has its own More (holdsHeight is given Settled rows)");
  assert.deepEqual(own, { vis: "hidden", pe: "none" }, "a Settled row's own More while swiped");
  await (await f.press(li, { from })).lift();
  await app.until(`!document.querySelector('li[data-sw]')`, 3000);
}
/**
 * A thread with a long title, an ask of its own, then settled: its ask's row in Settled says "In <that title>". The ask
 * is a proposal: settling a thread withdraws its other open asks, a proposal stays (ask-dismiss.test.mjs).
 */
function settledAsk(hub, project, title) {
  const thread = madeId(cmd(hub, "thread.create", { project, title })) ?? rows(hub, "thread").find((t) => t.project === project && t.title === title)?.id;
  cmdAs(hub, "outcome.propose", { title: "Hand-off notes sent" }, thread);
  const ask = rows(hub, "ask").find((a) => a.thread === thread && a.state === "open")?.id;
  assert.ok(ask, `a proposal from the thread: ${thread}`);
  cmd(hub, "thread.archive", { thread });
  assert.equal(rows(hub, "ask").find((a) => a.id === ask)?.state, "open", "the proposal stays when its thread is settled");
  return ask;
}
const LONG_THREAD = "Quarterly review of the release checklist, the dashboard proxy, the nightly rebuild and the hand-off notes";
const openAll = `(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.gp .sa')) b.click(); return true; })()`;

/** The open sheet's title, its rows (name, time at the end, height) and where it sits. */
const sheetNow = `(() => { const s = document.querySelector(${J(SHEET)}); if (!s) return null; const r = s.getBoundingClientRect(); return { title: s.querySelector('.sws-t')?.textContent, chip: s.querySelector('.sws-c')?.textContent ?? null, rows: [...s.querySelectorAll('.u-menu-i')].map((b) => ({ label: b.querySelector('.u-menu-l').textContent, at: b.querySelector('.u-menu-h')?.textContent ?? '', h: Math.round(b.getBoundingClientRect().height) })), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), vw: innerWidth, vh: innerHeight }; })()`;

/** An element by its class (an SVG's too), else its tag: an empty class names nothing. */
const named = `((e) => { const c = e?.className; return (typeof c === 'string' ? c : c?.baseVal) || e?.nodeName || String(e); })`;
/**
 * What the page received from a swipe, kept for a failure to print: the pointer events and scrolls, captured on the
 * document, the first 60 (`window.__ev`), each with its time since the finger came down, and where that was. A finger
 * still for 350 ms lifts the row to drag, for 420 ms opens its menu (a `pointercancel` of the page's own): neither is a
 * swipe any more. Each finger put down starts it afresh (`mark`).
 */
const trace = `(() => { window.__evOff?.(); const ev = (window.__ev = []); let t0 = performance.now(); const types = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'dragstart', 'scroll']; const on = (e) => { if (e.type === 'pointerdown' && window.__swiped) window.__swiped.at ??= [e.clientX, e.clientY]; if (e.type === 'pointerdown') t0 = performance.now(); if (ev.length < 60) ev.push(Math.round(performance.now() - t0) + 'ms ' + e.type + (e.isTrusted ? '' : ' (the page\\'s own)') + ':' + (e.pointerType || '') + ':' + ${named}(e.target)); }; for (const t of types) document.addEventListener(t, on, true); window.__evOff = () => { for (const t of types) document.removeEventListener(t, on, true); window.__evOff = null; }; return true; })()`;
/** Before a finger goes down on `el`: its row and where it stands kept (`window.__swiped`), the trace started. */
const mark = (el) => `(() => { const e = ${el}; const l = e?.closest?.('li') ?? e; const r = l?.getBoundingClientRect(); window.__swiped = { el: l, was: r && [r.left, r.top, r.width, r.height].map(Math.round), at: null }; return ${trace}; })()`;
/** The row the last finger went down on, as it is now; what lies where the finger came down; what the page received. */
const swipeSaid = `(() => { const s = window.__swiped; if (!s?.el) return { row: null, ev: window.__ev }; const l = s.el, r = l.getBoundingClientRect(), hit = s.at && document.elementFromPoint(...s.at); return { row: l.querySelector('.one,.l1,.mbi-t,.ags-t')?.textContent.slice(0, 40) ?? ${named}(l), isConnected: l.isConnected, sw: l.dataset.sw ?? null, swFull: l.dataset.swFull !== undefined, was: s.was, now: [r.left, r.top, r.width, r.height].map(Math.round), at: s.at, hit: hit ? ${named}(hit) : null, hitInRow: !!hit && l.contains(hit), dragging: document.documentElement.dataset.dragging ?? null, menu: !!document.querySelector('[data-slot=menu-content]'), ev: window.__ev }; })()`;
/** `app`, its waits on a swipe (`data-sw`, `data-sw-full`) saying `swipeSaid` when they run out. */
function telling(app) {
  const until = app.until;
  app.until = (expression, ...rest) =>
    until(expression, ...rest).catch(async (e) => {
      if (!/dataset\.sw|\[data-sw/.test(expression)) throw e;
      const said = await app.run(swipeSaid).then(J, (x) => `no diagnostics: ${x.message}`);
      throw new Error(`${e.message}\nthe swiped row: ${said}`, { cause: e });
    });
  return app;
}

/** How far a finger has gone once every reader of it (the drag's 8px, the swipe's 10px, the browser's own 15px) has heard it move. */
const MOVED_PX = 16;
/**
 * A finger put down at a point, moved by steps from there, and lifted. Its first moves are sent with the touch itself, not
 * after the page has answered it: an answer slow to come back would keep the first move back with it, and a finger still for
 * 350 ms holds the row (`trace`) rather than swipes it.
 */
function fingerAt(app, x, y) {
  const sent = [];
  const send = (type, px, py) => {
    const p = app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: px, y: py, id: 1 }] });
    // Waited for in `answered`: one that failed throws there.
    p.catch(() => {});
    sent.push(p);
  };
  const answered = () => Promise.all(sent.splice(0));
  let moved = false;
  send("touchStart", x, y);
  return {
    /** On to `dx`, `dy` from where it came down, by equal steps. */
    async to(dx, dy = 0, steps = 8) {
      for (let i = 1; i <= steps; i++) {
        const [mx, my] = [(dx * i) / steps, (dy * i) / steps];
        send("touchMove", x + mx, y + my);
        moved ||= Math.hypot(mx, my) >= MOVED_PX;
        if (!moved && i < steps) continue;
        await answered();
        await sleep(16);
      }
    },
    async lift() {
      send("touchEnd");
      await answered();
    },
  };
}

/** Fingers on the page's elements: put down on one, moved by steps, and lifted. */
function fingers(app) {
  const box = (el) => app.run(`(() => { const r = (${el}).getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
  return {
    box,
    /** A key pressed and let go, where the focus is. */
    async key(key, code = key, vk = 27) {
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode: vk });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
    },
    /** A finger put down on `el` and held: `to(dx)` moves it on, `lift()` lets it go. */
    async press(el, { from = "right" } = {}) {
      await app.run(reveal(el));
      await sleep(150);
      await app.run(mark(el));
      const b = await box(el);
      const x = from === "right" ? b.x + b.w - 24 : b.x + 16;
      const y = b.y + b.h / 2;
      const finger = fingerAt(app, x, y);
      return { to: (dx, steps) => finger.to(dx, 0, steps), lift: finger.lift };
    },
    async drag(el, dx, dy, { from = "right", steps = 10 } = {}) {
      // In view first: a row half under the column's foot is touched on the foot.
      await app.run(reveal(el));
      await sleep(150);
      await app.run(mark(el));
      const b = await box(el);
      const x = from === "right" ? b.x + b.w - 24 : b.x + 16;
      const y = b.y + b.h / 2;
      const finger = fingerAt(app, x, y);
      await finger.to(dx, dy, steps);
      await finger.lift();
    },
  };
}

test("settle and snooze by touch: swipe, a long swipe, no Select, Needs you, a routine's runs, a wake", async (t) => {
  const app = await openAtRest({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const f = fingers(app);
    const project = app.world.projects[0];
    const id = (title) => rows(app.hub, "thread").find((t) => t.project === project && t.title === title)?.id;
    const state = (tid) => rows(app.hub, "thread").find((t) => t.id === tid);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    // Every discussion drawn (Show 2 more): which six come first moves with their turns' timing.
    await app.until(`(() => { const all = document.querySelector(${J(`${LIST} [data-more-toggle=expand]`)}); if (all) all.click(); return !document.querySelector(${J(`${LIST} .row.sb-more`)}) || !!document.querySelector(${J(`${LIST} .row.sb-more[data-more-toggle=collapse]`)}); })()`, 20_000);
    // The list at the top of the column: the rows are drawn a window at a time, those in view.
    const toList = () => app.run(reveal(`document.querySelector(${J(LIST)})`, true));
    await toList();
    let first = await app.until(`(() => { const l = (${names}); return l.length >= 5 && l; })()`, 20_000);
    footProbe = () => app.run(`(() => { const c = document.querySelector('.app > .col'); const a = document.querySelector('.app'); if (!c || !a) return null; const r = c.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), room: parseFloat(getComputedStyle(a).paddingBottom), h: innerHeight, colH: getComputedStyle(c).height, ov: getComputedStyle(c).overflowY, self: getComputedStyle(c).alignSelf, mb: getComputedStyle(c).marginBottom }; })()`);
    // A short title (#20369's own case): the row once slid it out of sight; now it stays whole at the row's left edge.
    const SHORT = "Sync speed";
    cmd(app.hub, "thread.rename", { thread: id(first[0]), title: SHORT });
    first = await app.until(`(() => { const l = (${names}); return l.length >= 5 && l.includes(${J(SHORT)}) && l; })()`, 20_000);

    await step("a touch screen keeps a row's actions off screen, but a screen reader finds them");
    const hidden = await app.run(`(() => { const r = ${rowOf(first[0])}.querySelector('.ra'); const b = r.getBoundingClientRect(); const menu = r.querySelector('.row-more'); const stl = r.querySelector('.stl'); return { w: b.width, menu: menu?.getAttribute('aria-label') ?? null, menuShown: !!menu && getComputedStyle(menu).display !== 'none', more: getComputedStyle(r.querySelector('.sw-more')).display, settle: stl?.getAttribute('aria-label') ?? null, settleShown: !!stl && getComputedStyle(stl).display !== 'none', settleW: stl ? stl.getBoundingClientRect().width : -1 }; })()`);
    // The row's `···` menu (Settle, Snooze, Pin and the rest) is what a screen reader finds on a row at rest.
    assert.ok(hidden.w <= 1 && hidden.menu === `More actions for ${first[0]}` && hidden.menuShown, J(hidden));
    assert.equal(hidden.more, "none", "More is a swiped row's alone");
    // Settle beside it, as on hover: found by a screen reader, drawn nowhere (the tray is clipped to 1px).
    assert.equal(hidden.settle, `Settle ${first[0]}`, J(hidden));
    assert.ok(hidden.settleShown && hidden.settleW <= 1, `in the clipped tray alone: ${J(hidden)}`);

    await step("a vertical drag on a row scrolls; it never opens the row");
    await f.drag(rowOf(first[0]), -4, 60);
    await sleep(300);
    assert.equal(await app.run(`document.querySelectorAll('li[data-sw]').length`), 0, "a vertical drag opened a row");
    // The column back at its top once the drag's fling has run out (a scroll closes an open row).
    await sleep(1200);
    await toList();
    await sleep(300);

    await step("swiped left: the short title stays at the row's left edge, whole and lit; More and Settle slide in, each a touch target");
    const SETTLE = SHORT;
    const at = await app.run(`${rowOf(SETTLE)}.querySelector('.row .one').getBoundingClientRect().left`);
    const restH = await app.run(`Math.round(${rowOf(SETTLE)}.getBoundingClientRect().height)`);
    await f.drag(rowOf(SETTLE), -150, 0);
    await app.until(`${rowOf(SETTLE)}?.dataset.sw === 'open'`);
    const tiles = await app.run(shown(rowOf(SETTLE)));
    assert.deepEqual(tiles.map((t) => t.label), [`More actions for ${SETTLE}`, `Settle ${SETTLE}`], J(tiles));
    assert.deepEqual(tiles.map((t) => t.text), ["", "Settle"], J(tiles));
    assert.ok(tiles.every((t) => t.w >= 44 && t.h >= 44), `a pill under 44px: ${J(tiles)}`);
    // Pill geometry (the anti-boxy rule): full capsules, no 1px outline, Settle's label clear of its round ends.
    assertCapsules(await app.run(capsules(rowOf(SETTLE))), 10);
    // Once the tray's slide has run (a tray wider than the drag snaps open the rest of the way, over .22s).
    await sleep(400);
    const g = await app.run(geometry(rowOf(SETTLE)));
    assert.ok(Math.abs(g.one.left - at) <= 1, `the title stayed where it stood: ${at} -> ${J(g.one)}`);
    assert.equal(g.face.transform, "none", "the row's face never slides");
    assert.ok(!g.one.cut && g.one.right <= g.tray.left + 1, `the short title whole, clear of the pills: ${J(g)}`);
    // The face ends where the first pill starts (the tray's own 8px of padding before it is the row's lit ground).
    assert.ok(g.face.right <= g.pills[0].left + 1, `the face gives up its end to the pills: ${J(g)}`);
    // (Settle's label 10px inside its capsule's ends: a few px wider than the 6px it once had.)
    assert.ok(g.tray.w >= 100 && g.tray.w <= 144, `two compact pills, not four tiles: ${J(g.tray)}`);
    // Open, the tray stands fully home (no sub-pixel short of it, whatever its width at this browser's font metrics).
    assert.ok(Math.abs(g.tray.shift) < 0.01, `the open tray fully in: ${J(g.tray)}`);
    // The last pill stands 8px clear of the screen's edge (the UI gate's floor), whole.
    const vw = await app.run(`innerWidth`);
    assert.ok(vw - g.pills.at(-1).right >= 8, `8px clear of the screen's edge: ${vw} - ${g.pills.at(-1).right}`);
    assert.ok(g.pills.every((p) => p.left >= g.li.left - 0.5 && p.right <= g.li.right + 0.5), `no pill cut at the row's edge: ${J(g)}`);
    assert.ok(g.lit, "the row being acted on is lit");
    // Its lit ground's corners: the row's own 22px, all four (`--row-r`, sidebar-ux.css), its pills cut at them.
    assert.deepEqual(await app.run(`(() => { const cs = getComputedStyle(${rowOf(SETTLE)}); return [cs.borderTopLeftRadius, cs.borderTopRightRadius, cs.borderBottomRightRadius, cs.borderBottomLeftRadius, cs.overflow]; })()`), ["22px", "22px", "22px", "22px", "hidden"], "a swiped row's corners");
    assert.ok(g.lines === 1 && Math.abs(g.h - restH) <= 1 && g.ink, `one line, in the text's own colour, at the height it had at rest (${restH}): ${J(g)}`);

    await step("More opens the row's sheet from the foot: Pin, Snooze's presets with their times, Rename and Copy ID; the row stays open under it");
    // A finger's tap on More, as a person makes it: what lies under the finger is More itself.
    const under = await app.run(`(() => { const b = ${rowOf(SETTLE)}.querySelector('.ra .sw-more'); const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { more: !!hit && b.contains(hit), hit: hit ? ${named}(hit) : null, box: [Math.round(r.left), Math.round(r.right)] }; })()`);
    assert.ok(under.more, `More is what a finger on it touches: ${J(under)}`);
    await f.drag(`${rowOf(SETTLE)}.querySelector('.ra .sw-more')`, 0, 0, { steps: 1 });
    // Read once it has risen (the kit's sheet slides up from the foot over --u-sheet, 280ms).
    const sh = await app.until(`(() => { const s = ${sheetNow}; return s && s.rows.length > 0 && Math.abs(s.bottom - s.vh) <= 1 && s; })()`, 3000).catch(async (e) => {
      throw new Error(`${e.message}\n${J(await app.run(sheetNow))}`);
    });
    assert.equal(sh.title, SETTLE, J(sh));
    const labels = sh.rows.map((r) => r.label);
    assert.equal(labels[0], "Pin", J(labels));
    assert.deepEqual(labels.slice(-2), ["Rename", "Copy ID"], J(labels));
    assert.ok(labels.includes("Tomorrow morning") && sh.rows.find((r) => r.label === "Tomorrow morning").at, `presets inline, each with its time: ${J(sh.rows)}`);
    assert.ok(sh.rows.every((r) => r.h >= 44), `a sheet row under 44px: ${J(sh.rows)}`);
    assert.ok(Math.abs(sh.bottom - sh.vh) <= 1 && sh.left <= 0 && sh.right >= sh.vw, `a sheet from the phone's foot, edge to edge: ${J(sh)}`);
    assert.equal(await app.run(`${rowOf(SETTLE)}.dataset.sw`), "open", "the row stays open under its sheet");
    // Copy ID copies; the sheet and the row close.
    await app.run(`document.querySelector(${J(`${SHEET} .sws-cp`)}).click()`);
    await app.until(`!document.querySelector(${J(SHEET)}) && !document.querySelector('li[data-sw]')`, 3000);

    await step("Escape closes the sheet and the row with it; a tap elsewhere closes an open row; nothing is settled");
    await f.drag(rowOf(SETTLE), -150, 0);
    await app.until(`${rowOf(SETTLE)}?.dataset.sw === 'open'`);
    await app.run(`${rowOf(SETTLE)}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector(${J(`${SHEET} .u-menu-i`)})`);
    await f.key("Escape");
    await app.until(`!document.querySelector(${J(SHEET)}) && !document.querySelector('li[data-sw]')`, 3000);
    // The focus is back on the row itself, never left on the page (More is no longer drawn once the row is shut).
    await app.until(`document.activeElement === ${rowOf(SETTLE)}?.querySelector(':scope > .row')`, 2000).catch(async (e) => {
      throw new Error(`${e.message}: the focus is on ${await app.run(`document.activeElement?.className || document.activeElement?.nodeName`)}`);
    });
    await f.drag(rowOf(SETTLE), -150, 0);
    await app.until(`${rowOf(SETTLE)}?.dataset.sw === 'open'`);
    await f.drag(`document.querySelector('.col h3.cl')`, 0, 0, { steps: 1 });
    await app.until(`!${rowOf(SETTLE)}?.dataset.sw`);
    assert.notEqual(state(id(SETTLE))?.state, "archived");

    await step("a title on two lines: swiped part of the way and open, the row keeps its height, the title one line");
    const TWO = "Weekly sync on the release checklist, the dashboard proxy and the nightly rebuild plan";
    assert.ok(madeId(cmd(app.hub, "thread.create", { project, title: TWO })), "a thread of the test's own");
    await app.until(`(${names}).includes(${J(TWO)})`, 20_000);
    // Shut by a tap on its own face: a tap on a heading (`h3.cl`) folds its half, and would change what the list holds.
    await twoLines(app, f, rowOf(TWO), async (li) => (await f.press(li, { from: "left" })).lift());
    await toList();
    await sleep(300);

    await step("Pin from the sheet pins the thread; Rename from it renames the row in place");
    await f.drag(rowOf(SETTLE), -150, 0);
    await app.until(`${rowOf(SETTLE)}?.dataset.sw === 'open'`);
    await app.run(`${rowOf(SETTLE)}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector(${J(`${SHEET} .sws-pin`)})`);
    await app.run(`document.querySelector(${J(`${SHEET} .sws-pin`)}).click()`);
    await waitFor("pinned from its sheet", () => state(id(SETTLE))?.pinned === true);
    await app.until(`!document.querySelector(${J(SHEET)}) && !document.querySelector('li[data-sw]')`, 3000);
    // Pinned, the same sheet says Unpin, and unpins.
    await toList();
    await sleep(300);
    await f.drag(rowOf(SETTLE), -150, 0);
    await app.until(`${rowOf(SETTLE)}?.dataset.sw === 'open'`);
    await app.run(`${rowOf(SETTLE)}.querySelector('.ra .sw-more').click()`);
    await app.until(`document.querySelector(${J(`${SHEET} .sws-pin`)})?.textContent.trim() === 'Unpin'`);
    await app.run(`document.querySelector(${J(`${SHEET} .sws-pin`)}).click()`);
    await waitFor("unpinned from its sheet", () => state(id(SETTLE))?.pinned !== true);
    await app.until(`!document.querySelector(${J(SHEET)}) && !document.querySelector('li[data-sw]')`, 3000);
    await toList();
    await sleep(300);
    await f.drag(rowOf(SETTLE), -150, 0);
    await app.until(`${rowOf(SETTLE)}?.dataset.sw === 'open'`);
    await app.run(`${rowOf(SETTLE)}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector(${J(`${SHEET} .sws-rn`)})`);
    await app.run(`document.querySelector(${J(`${SHEET} .sws-rn`)}).click()`);
    await app.until(`!document.querySelector(${J(SHEET)}) && !!document.querySelector('.col li.trw[data-editing=true] input.row-rn') && document.activeElement?.matches?.('input.row-rn')`, 5000);
    // The row slides shut under the field (220ms, `data-sw=close`), then nothing is left swiped, the field still focused.
    await app.until(`document.querySelectorAll('li[data-sw]').length === 0 && document.activeElement?.matches?.('input.row-rn')`, 2000).catch(async (e) => {
      throw new Error(`${e.message}: a stray swiped row under the rename ${J(await app.run(`[...document.querySelectorAll('li[data-sw]')].map((l) => l.dataset.sw)`))}`);
    });
    await f.key("Escape");
    await app.until(`!document.querySelector('.col li.trw[data-editing=true]') && !!${rowOf(SETTLE)}`, 5000);
    assert.equal(state(id(SETTLE))?.title, SETTLE, "Escape kept the name");

    await step("Settle settles from its pill");
    await toList();
    await sleep(300);
    await f.drag(rowOf(SETTLE), -150, 0);
    await app.until(`${rowOf(SETTLE)}?.dataset.sw === 'open'`);
    await app.run(`${rowOf(SETTLE)}.querySelector('.ra .stl').click()`);
    await waitFor("settled from its swipe", () => state(id(SETTLE))?.state === "archived");
    await app.until(`!(${names}).includes(${J(SETTLE)}) && !!document.querySelector('.col .tfl[aria-label=Settled] .fh')`);

    await step("in Settled, a swipe gives Restore");
    await app.run(`document.querySelector('.col .tfl[aria-label=Settled] .fh').click()`);
    const settledRow = `[...document.querySelectorAll('.col .tfl[aria-label=Settled] li.trw')].find((l) => l.querySelector('.one')?.textContent === ${J(SETTLE)})`;
    await app.until(`!!${settledRow}`);
    await f.drag(settledRow, -150, 0);
    await app.until(`${settledRow}?.dataset.sw === 'open'`);
    assert.deepEqual((await app.run(shown(settledRow))).map((t) => [t.label, t.text]), [[`More actions for ${SETTLE}`, ""], [`Restore ${SETTLE}`, "Restore"]]);
    await sleep(400);
    const sg = await app.run(geometry(settledRow));
    assert.ok(Math.abs(sg.tray.shift) < 0.01, `the open Restore tray fully in: ${J(sg.tray)}`);
    assert.ok((await app.run(`innerWidth`)) - sg.pills.at(-1).right >= 8, `Restore 8px clear of the screen's edge: ${J(sg)}`);
    // A settled row's sheet: Rename and Copy ID alone (no Pin, no Snooze).
    await app.run(`${settledRow}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector(${J(`${SHEET} .u-menu-i`)})`);
    assert.deepEqual((await app.run(sheetNow)).rows.map((r) => r.label), ["Rename", "Copy ID"]);
    await f.key("Escape");
    await app.until(`!document.querySelector(${J(SHEET)}) && !document.querySelector('li[data-sw]')`, 3000);
    await f.drag(settledRow, -150, 0);
    await app.until(`${settledRow}?.dataset.sw === 'open'`);
    await app.run(`${settledRow}.querySelector('.ra .rst').click()`);
    await waitFor("restored from its swipe", () => state(id(SETTLE))?.state === "asleep");

    await step("from the sheet, a preset snoozes the discussion to Snoozed; there, its sheet says until when and Unsnooze brings it back");
    const now = await app.until(`(() => { const l = (${names}); return l.length >= 5 && l; })()`);
    const SNOOZE = now[1];
    await f.drag(rowOf(SNOOZE), -150, 0);
    await app.until(`${rowOf(SNOOZE)}?.dataset.sw === 'open'`);
    await app.run(`${rowOf(SNOOZE)}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector(${J(`${SHEET} .sws-snz[data-preset=tomorrow]`)})`);
    await app.run(`document.querySelector(${J(`${SHEET} .sws-snz[data-preset=tomorrow]`)}).click()`);
    await waitFor("snoozed from its sheet", () => Number(state(id(SNOOZE))?.snoozed_until) > Date.now());
    // Said as Snooze's own menu says it (`snoozeSaid`): a toast that names the thread, with Undo.
    const snoozeToast = `document.querySelector(${J(`.u-toast-item[data-toast^="snooze:"]:not([data-leaving])`)})`;
    await app.until(`(() => { const t = ${snoozeToast}; return !!t && /^Snoozed until /.test(t.querySelector('.u-toast-t')?.textContent ?? '') && t.textContent.includes(${J(SNOOZE)}) && [...t.querySelectorAll('.u-toast-a')].some((a) => /Undo/.test(a.textContent)); })()`, 5000).catch(async (e) => {
      throw new Error(`${e.message}: ${await app.run(`[...document.querySelectorAll('.u-toast-item')].map((t) => [t.dataset.toast, t.textContent.slice(0, 120)])`).then(J)}`);
    });
    await app.until(`!(${names}).includes(${J(SNOOZE)}) && !!document.querySelector('.col .tfl[aria-label=Snoozed] .fh')`);
    await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Snoozed] .fh'); if (f.getAttribute('aria-expanded') !== 'true') f.click(); })()`);
    const snoozedRow = `[...document.querySelectorAll('.col .tfl[aria-label=Snoozed] li.trw')].find((l) => l.querySelector('.one')?.textContent === ${J(SNOOZE)})`;
    await app.until(`!!${snoozedRow}`);
    await f.drag(snoozedRow, -150, 0);
    await app.until(`${snoozedRow}?.dataset.sw === 'open'`);
    await app.run(`${snoozedRow}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector(${J(`${SHEET} .sws-wake`)})`);
    const zs = await app.run(sheetNow);
    // Pin still leads (a snoozed thread keeps its pin, as its inline actions do); Snooze's group opens with Unsnooze.
    const zi = zs.rows.findIndex((r) => r.label === "Unsnooze");
    assert.ok(zs.chip && zi === zs.rows.findIndex((r) => r.label !== "Pin" && r.label !== "Unpin") && zs.rows[zi].at, `snoozed: the chip says until when, Unsnooze first in Snooze with its time: ${J(zs)}`);
    await app.run(`document.querySelector(${J(`${SHEET} .sws-wake`)}).click()`);
    await waitFor("woken from its sheet", () => !(Number(state(id(SNOOZE))?.snoozed_until) > Date.now()));
    await app.until(`${held("Snoozed")} === 0`, 20_000);
    await toList();
    await sleep(300);

    await step("a long swipe settles at once");
    const LONG = (await app.until(`(() => { const l = (${names}); return l.length >= 5 && l; })()`))[2];
    await f.drag(rowOf(LONG), -340, 0, { steps: 14 });
    await waitFor("a long swipe settled", () => state(id(LONG))?.state === "archived");
    await app.until(`${held("Settled")} === 1`, 20_000);
    cmd(app.hub, "thread.unarchive", { thread: id(LONG) });
    await app.until(`${held("Settled")} === 0`, 20_000);

    await step("away to another project (or Home) and back: Settled stays at none, never its last page's count over an empty fold");
    // The fold's page state outlives the screen that read it (Review 1 P2-1): the count is worked out afresh on return.
    const other = app.world.projects.find((p) => p !== project) ?? null;
    await app.run(`__pill.go({ project: ${J(other)}, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.col section[aria-label=${other ? "Discussions" : "Threads"}]')`, 10_000).catch(() => {});
    await sleep(600);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`(() => { const all = document.querySelector(${J(`${LIST} [data-more-toggle=expand]`)}); if (all) all.click(); return !document.querySelector(${J(`${LIST} .row.sb-more`)}) || !!document.querySelector(${J(`${LIST} .row.sb-more[data-more-toggle=collapse]`)}); })()`, 20_000);
    await app.until(`(() => { const l = (${names}); return l.length >= 5; })()`, 20_000);
    for (let i = 0; i < 3; i++) {
      await sleep(500);
      const settled = await app.run(`(() => { const f = document.querySelector('.col .tfl[aria-label=Settled]'); return { drawn: !!f, count: ${held("Settled")}, rows: f ? f.querySelectorAll('li.trw').length : 0 }; })()`);
      assert.ok(settled.count === 0 && !settled.drawn, `back in the project, Settled stays at none: ${J(settled)}`);
    }
    await toList();
    await sleep(300);

    await step("no Select beside +: swipes and the tick's sweep do its work; the column's foot sits on the bottom edge");
    assert.equal(await app.run(`document.querySelectorAll(${J(`${LIST} .cl-h .pk, ${LIST} .cl-h [aria-label=Select]`)}).length`), 0, "a Select button");
    // The half's head (S8, `HalfHead`): its fold button, then its tools in `.hh-e`, where New discussion stands.
    // New discussion stands there, and no Select (main draws Group discussions by outcome beside it in a project).
    const tools = await app.run(`[...document.querySelectorAll(${J(`${LIST} .cl-h .hh-e button:not(.hgr)`)})].map((b) => b.getAttribute('aria-label'))`);
    assert.ok(tools.includes("New discussion") && !tools.some((l) => /^Select\b/.test(l ?? "")), J(tools));
    assert.equal(await app.run(`document.querySelectorAll(${J(`${ROWS} > .tk, .col .pkb`)}).length`), 0);
    // No sidebar foot on the phone (the member and the health are More's): the column is the frame's last row.
    assert.equal(await app.run(`document.querySelectorAll('.app > .sft').length`), 0, "no sidebar foot on the phone");
    const foot = await app.run(`(() => { const f = document.querySelector('.app > .col').getBoundingClientRect(); const app = document.querySelector('.app'); const room = app.classList.contains('dock') ? parseFloat(getComputedStyle(app).paddingBottom) : 0; return { bottom: Math.round(f.bottom), h: innerHeight - room }; })()`);
    assert.ok(Math.abs(foot.bottom - foot.h) <= 1, J({ ...foot, moved: await app.run(`(() => { const a = document.querySelector('.app'), c = document.querySelector('.app > .col'), r = a.getBoundingClientRect(); return { doc: document.scrollingElement.scrollTop, body: document.body.scrollTop, app: a.scrollTop, col: c.scrollTop, appTop: Math.round(r.top), appBottom: Math.round(r.bottom), colTop: Math.round(c.getBoundingClientRect().top), vv: Math.round(visualViewport.height), vvTop: Math.round(visualViewport.offsetTop), focus: document.activeElement?.className || document.activeElement?.nodeName, kids: [...a.children].map((k) => { const r = k.getBoundingClientRect(); return [${named}(k).slice(0, 28), Math.round(r.top), Math.round(r.bottom), getComputedStyle(k).position]; }).filter((k) => k[2] > k[1]) }; })()`) }));

    await step("a snoozed discussion is back the moment it wakes, not at the clock's next move");
    const WAKE = (await app.run(names))[0];
    cmd(app.hub, "thread.snooze", { thread: id(WAKE), until: Date.now() + 2500 });
    await app.until(`${held("Snoozed")} === 1`, 20_000);
    const gone = Date.now();
    await app.until(`${held("Snoozed")} === 0`, 9000);
    assert.ok(Date.now() - gone < 9000);

    await step("Needs you: a thread's asks leave for Snoozed when it is snoozed; a swipe shows Snooze, the ticks are in sight, and a finger taps them (drawn down them at once, it scrolls)");
    const asks = rows(app.hub, "ask").filter((a) => a.state === "open" && !a.for_hive && !a.held && a.thread);
    const ask = asks.find((a) => state(a.thread)?.project === project) ?? asks[0];
    assert.ok(ask, "the seed has an open ask");
    const askThread = ask.thread;
    const askProject = state(askThread)?.project ?? null;
    await app.run(`__pill.go({ project: ${J(askProject)}, screen: { kind: "needs" } })`);
    const openGroups = `(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.gp .sa')) b.click(); return true; })()`;
    // The phone's own Inbox (MobileInbox.tsx): open asks in the groups that do not fold, Snoozed and Settled in folds.
    const askRow = `[...document.querySelectorAll('.main.mbi .mbi-g:not(.mbi-away) .ar')].find((r) => r.dataset.ask === ${J(ask.id)})`;
    await app.until(`${openGroups} && !!${askRow}`, 15_000);
    // The Asks tab's count: the Dock's (open asks and access requests).
    const count = () => app.run(`Number(document.querySelector('.main.mbi #mbi-tab-asks .mbi-tab-n')?.textContent)`);
    const before = await count();
    cmd(app.hub, "thread.snooze", { thread: askThread, until: Date.now() + 3_600_000 });
    await app.until(`!${askRow} && !!document.querySelector('.main.mbi .gp.mbi-away[data-group=snoozed]')`);
    const inThread = asks.filter((a) => a.thread === askThread).length;
    assert.equal(await count(), before - inThread, "the snoozed thread's asks leave the count");
    cmd(app.hub, "thread.snooze", { thread: askThread });
    await app.until(`${openGroups} && !!${askRow}`);
    // A swipe shows Snooze beside the row, and no Settle: an ask's row never settles its thread.
    const askRest = await app.run(heightNow(`${askRow}.closest('li')`));
    await f.drag(`${askRow}.closest('li')`, -150, 0, { from: "left" });
    await app.until(`${askRow}?.closest('li').dataset.sw === 'open'`);
    await sleep(400);
    const askOpen = await app.run(heightNow(`${askRow}.closest('li')`));
    assert.ok(askOpen.h === askRest.h && askOpen.lines === 1, `an ask's row keeps its height, its title one line: ${J({ askRest, askOpen })}`);
    const acts = (await app.run(shown(`${askRow}.closest('li')`))).map((t) => t.label ?? "");
    assert.ok(acts.length === 1 && acts[0].startsWith("Snooze"), `an ask's row: Snooze alone, never Settle: ${J(acts)}`);
    await sleep(400);
    const ag = await app.run(`(() => { const li = ${askRow}.closest('li'); return { face: getComputedStyle(${askRow}).transform, line1: getComputedStyle(li.querySelector('.mbi-m') ?? ${askRow}).transform, lit: getComputedStyle(li).backgroundColor !== 'rgba(0, 0, 0, 0)' }; })()`);
    assert.deepEqual(ag, { face: "none", line1: "none", lit: true }, "an ask's row stays put and is lit");
    await f.drag(`document.querySelector('.main h1')`, 0, 0, { steps: 1 });
    await app.until(`!${askRow}?.closest('li').dataset.sw`);
    // Two plain approvals in one group: their ticks are in sight, a finger's size, and what a finger there touches.
    const asker = ask.thread;
    for (const title of ["Restart the touch worker", "Restart the touch queue"]) cmdAs(app.hub, "ask.raise", { thread: asker, title, context: "The touch service on dev needs a restart before the demo; approving restarts it once and nothing else changes.", parts: [{ kind: "approve", action: title, does: "One service, briefly", where: "dev", undo: "Start it again" }] }, asker);
    const raised = () => rows(app.hub, "ask").filter((a) => a.title === "Restart the touch worker" || a.title === "Restart the touch queue");
    const TICK = (aid) => `document.querySelector('.main ul.mbi-l > li[data-ask-id="${aid}"] > .mbi-tick')`;
    await app.until(`${openGroups} && ${J(raised().map((a) => a.id))}.length === 2 && ${J(raised().map((a) => a.id))}.every((aid) => !!document.querySelector('.main ul.mbi-l > li[data-ask-id="' + aid + '"] > .mbi-tick'))`, 20_000);
    const ids = await app.run(`[...document.querySelectorAll('.main ul.mbi-l > li[data-ask-id]')].map((li) => li.dataset.askId).filter((aid) => ${J(raised().map((a) => a.id))}.includes(aid))`);
    assert.equal(ids.length, 2, J(ids));
    const ticks = [];
    for (const aid of ids) {
      ticks.push(await app.run(`(() => { const b = ${TICK(aid)}; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { w: Math.round(r.width), h: Math.round(r.height), hit: !!hit && b.contains(hit) }; })()`));
    }
    assert.ok(ticks.every((t) => t.w >= 44 && t.h >= 44 && t.hit), `the ticks in sight and a finger's size: ${J(ticks)}`);
    // A finger down on the first tick and drawn to the second at once scrolls the list: it sweeps only from a tick held
    // first (asks/inboxSweep.ts), so a swipe down the list's edge answers nothing it passes.
    const open = (aid) => rows(app.hub, "ask").find((a) => a.id === aid)?.state === "open";
    await app.run(`${TICK(ids[0])}.scrollIntoView({ block: 'center' })`);
    const t0 = await f.box(TICK(ids[0]));
    const t1 = await f.box(TICK(ids[1]));
    await f.drag(TICK(ids[0]), 0, t1.y + t1.h / 2 - (t0.y + t0.h / 2));
    await sleep(800);
    assert.ok(ids.every(open), "a finger drawn across the ticks answered nothing");
    // A tap on each tick answers that one; no thread is settled.
    for (const aid of ids) {
      await app.until(`!!${TICK(aid)}`, 5_000);
      await app.run(`${TICK(aid)}.scrollIntoView({ block: 'center' })`);
      await sleep(500);
      await f.drag(TICK(aid), 0, 0, { steps: 1 });
      await waitFor(`the tapped ask answered (${aid})`, () => !open(aid));
    }
    assert.notEqual(state(asker)?.state, "archived", "answering never settles the thread");

    await step("Inbox: a Settled ask's row, its thread's long title on its last line, keeps its height swiped part of the way and open");
    const settledAid = settledAsk(app.hub, project, LONG_THREAD);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    const settledLi = `document.querySelector('.main li.akd-st.swr[data-ask-id="${settledAid}"]')`;
    await app.until(`${openAll} && !!(${settledLi})`, 20_000);
    await holdsHeight(app, f, settledLi);

    await step("a routine's runs settle and snooze as any thread");
    const routines = rows(app.hub, "routine");
    const routine = routines.find((r) => r.scope?.project === project) ?? routines[0];
    const run = madeId(cmd(app.hub, "thread.create", { project, title: "A run to settle", origin: { kind: "routine", routine: routine.id } }));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs", id: ${J(routine.id)} } })`);
    // On the routine's own page (its runs' threads; the page lost its `#rt-<id>` wrapper with the routine page's redesign).
    const runRow = `document.querySelector(${J(`.main .rtr[data-thread-id="${run}"]`)})?.closest('li')`;
    await app.until(`!!${runRow}`, 20_000);
    await f.drag(runRow, -150, 0);
    await app.until(`${runRow}?.dataset.sw === 'open'`);
    assert.deepEqual((await app.run(shown(runRow))).map((t) => t.label), ["More actions for A run to settle", "Settle A run to settle"]);
    await sleep(400);
    assert.equal((await app.run(geometry(runRow))).face.transform, "none", "a run's row stays put");
    // A run's sheet: Snooze's presets and Copy ID (a routine's runs keep no pins, and are not renamed here).
    await app.run(`${runRow}.querySelector('.ra .sw-more').click()`);
    await app.until(`!!document.querySelector(${J(`${SHEET} .u-menu-i`)})`);
    const rl = (await app.run(sheetNow)).rows.map((r) => r.label);
    assert.ok(!rl.includes("Pin") && !rl.includes("Rename") && rl.includes("Tomorrow morning") && rl.at(-1) === "Copy ID", J(rl));
    await f.key("Escape");
    await app.until(`!document.querySelector(${J(SHEET)}) && !document.querySelector('li[data-sw]')`, 3000);
    await f.drag(runRow, -150, 0);
    await app.until(`${runRow}?.dataset.sw === 'open'`);
    await app.run(`${runRow}.querySelector('.ra .stl').click()`);
    await waitFor("the run settled", () => state(run)?.state === "archived");
    await app.until(`${runRow}?.dataset.held === 'settled'`);
    await app.run(`${runRow}.querySelector('.ra .rst').click()`);
    await waitFor("the run restored", () => state(run)?.state === "asleep");
    cmd(app.hub, "thread.snooze", { thread: run, until: Date.now() + 3_600_000 });
    await app.until(`${runRow}?.dataset.held === 'snoozed' && !!${runRow}.querySelector('.rwk')`);
  } finally {
    footProbe = null;
    await app.close();
  }
});

// The column at its narrowest (180) under a finger, on a tablet: a row slides no further than its own width, so a long
// swipe once never reached its mark there (`fullAt`, shell/swipe.ts). A swipe part of the way only opens the two pills
// (icons alone, 44px targets) beside the title, which stays put; one across the row settles.
test("a long swipe settles on the column at its narrowest, where the actions fill the row; a shorter one opens them", async (t) => {
  const app = await openAtRest({ width: 834, height: 1194, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    await app.run(`(localStorage.setItem('pill.sidebar.width.v1', '180'), true)`);
    await app.send("Page.reload", {});
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27 > .col')`, 30_000);
    const f = fingers(app);
    const project = app.world.projects[0];
    const id = (title) => rows(app.hub, "thread").find((t) => t.project === project && t.title === title)?.id;
    const state = (tid) => rows(app.hub, "thread").find((t) => t.id === tid);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`Math.round(document.querySelector('.app.r27 > .col').getBoundingClientRect().width) === 180`, 10_000);
    // Threads of this test's own, quiet: the seed's node works its own threads as it likes (“Manager update”'s turn
    // raises an ask while it runs, which gives that row its time back and wraps its title at 180px, 44px to 52px), so a
    // seeded row's height could change between being read at rest and the swipe that holds it (#27834).
    const [OPEN, LONG, TWO] = ["Tablet notes", "Tablet cleanup", "Weekly sync on the release checklist"];
    for (const title of [TWO, LONG, OPEN]) assert.ok(madeId(cmd(app.hub, "thread.create", { project, title })) ?? id(title), `made: ${title}`);
    // Every discussion drawn (All), so the three are in the list whatever comes before them.
    await app.until(`(() => { const all = document.querySelector(${J(`${LIST} .row.mo`)}); if (all && /^All/.test(all.textContent)) all.click(); const l = (${names}); return ${J([OPEN, LONG, TWO])}.every((t) => l.includes(t)); })()`, 20_000);

    await step("a title on two lines in the narrowest column: part of the way and open, the row keeps its height");
    // Shut by a tap on its own face: a tap on a heading (`h3.cl`) folds its half, and would change what the list holds.
    await twoLines(app, f, rowOf(TWO), async (li) => (await f.press(li, { from: "left" })).lift());

    await step("part of the way: the two pills open beside the title, which stays put; nothing settles");
    const at = await app.run(`${rowOf(OPEN)}.querySelector('.row .one').getBoundingClientRect().left`);
    const restH = await app.run(`Math.round(${rowOf(OPEN)}.getBoundingClientRect().height)`);
    await f.drag(rowOf(OPEN), -110, 0);
    await app.until(`${rowOf(OPEN)}?.dataset.sw === 'open'`);
    const tiles = await app.run(shown(rowOf(OPEN)));
    assert.deepEqual(tiles.map((t) => [t.label, t.text]), [[`More actions for ${OPEN}`, ""], [`Settle ${OPEN}`, ""]], J(tiles));
    assert.ok(tiles.every((t) => t.w >= 44 && t.h >= 44), `a pill under 44px: ${J(tiles)}`);
    // The tablet's icon-only pills: capsules too, no outline.
    assertCapsules(await app.run(capsules(rowOf(OPEN))));
    await sleep(400);
    const g = await app.run(geometry(rowOf(OPEN)));
    assert.ok(Math.abs(g.one.left - at) <= 1 && g.face.transform === "none", `the title stayed put: ${at} -> ${J(g)}`);
    assert.ok(g.lines === 1 && Math.abs(g.h - restH) <= 1 && g.ink, `one line, in the text's own colour, at the height it had at rest (${restH}): ${J(g)}`);
    // The room the column keeps for a row's time is given back while it is swiped: the title runs to the pills.
    assert.ok(g.tray.left - g.one.right <= 12 || !g.one.cut, `the title gives up no more room than the pills take: ${J(g)}`);
    assert.ok(g.tray.w <= 130 && g.pills.every((p) => p.left >= g.li.left - 0.5 && p.right <= g.li.right + 0.5), `two pills within the row: ${J(g)}`);
    await sleep(400);
    assert.notEqual(state(id(OPEN))?.state, "archived", "a swipe part of the way settled");

    await step("an ask raised on the open row: its mark comes, the row stays open, at its height, on one line");
    await app.run(`(window.__op = ${rowOf(OPEN)}, true)`);
    cmdAs(app.hub, "ask.raise", { thread: id(OPEN), title: "Check the tablet notes", context: "The notes need a look before they go out.", parts: [{ kind: "approve", action: "Send the tablet notes", does: "One message", where: "dev", undo: "Recall it" }] }, id(OPEN));
    await app.until(`!!${rowOf(OPEN)}?.querySelector(':scope > .row .mk.ny')`, 10_000);
    await sleep(400);
    const asked = await app.run(`({ same: window.__op === ${rowOf(OPEN)}, ...${geometry(rowOf(OPEN))}, now: ${heightNow(rowOf(OPEN))} })`);
    assert.ok(asked.same && asked.now.sw === "open", `the row stays open, drawn as it was, as its thread asks: ${J(asked)}`);
    assert.ok(asked.lines === 1 && asked.h === restH && asked.now.h === restH, `one line, at the height it had at rest (${restH}), while its thread asks: ${J(asked)}`);

    await step("across the row: Settle takes the room, and settles when let go (the open row closes as another is swiped)");
    await app.run(`(window.__full = false, new MutationObserver((ms) => { for (const m of ms) if (m.target.dataset?.swFull !== undefined) window.__full = true; }).observe(${rowOf(LONG)}, { attributes: true, attributeFilter: ['data-sw-full'] }), true)`);
    await f.drag(rowOf(LONG), -176, 0, { steps: 14 });
    await waitFor("the long swipe settled", () => state(id(LONG))?.state === "archived");
    assert.equal(await app.run(`window.__full`), true, "Settle took the whole room before the finger lifted");
    cmd(app.hub, "thread.unarchive", { thread: id(LONG) });
    // The row swiped open, closed by the other's swipe: back at its height at rest, its ask's mark beside its title.
    await app.until(`!${rowOf(OPEN)}?.dataset.sw`, 3000);
    const shut = await app.run(heightNow(rowOf(OPEN)));
    assert.ok(shut.h === restH && shut.lines === 1 && shut.swh === null, `closed, back as it was (${restH}): ${J(shut)}`);

    await step("Needs you on a tablet: a row's tray never crosses its tick, held part of the way, open, or sliding shut");
    const asker = id(LONG);
    const raised = madeId(cmdAs(app.hub, "ask.raise", { thread: asker, title: "Restart the tablet worker", context: "The worker on dev needs a restart; approving restarts it once.", parts: [{ kind: "approve", action: "Restart the tablet worker", does: "One service, briefly", where: "dev", undo: "Start it again" }] }, asker)) ?? rows(app.hub, "ask").find((a) => a.title === "Restart the tablet worker")?.id;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    const tkRow = `[...document.querySelectorAll('.main ul.al > li.tk.swr[data-ask-id]')].find((l) => l.dataset.askId === ${J(raised)})`;
    await app.until(`(() => { for (const b of document.querySelectorAll('.gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.gp .sa')) b.click(); return !!(${tkRow}); })()`, 20_000);
    /** What a finger on the tick's middle touches: the tick itself, never the tray. */
    const tickHit = `(() => { const l = ${tkRow}; const t = l.querySelector(':scope > .apr'); const r = t.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { sw: l.dataset.sw ?? null, tick: !!hit && t.contains(hit), hit: hit ? ${named}(hit) : null }; })()`;
    const finger = await f.press(tkRow, { from: "left" });
    // Part of the way (under the tray's width): the tray half drawn, its clipped part beside the tick.
    await finger.to(-25);
    await app.until(`${tkRow}?.dataset.sw === 'move'`, 3000);
    const partway = await app.run(tickHit);
    await finger.to(-60);
    const held = await app.run(tickHit);
    await finger.lift();
    await app.until(`${tkRow}?.dataset.sw === 'open'`, 3000);
    await sleep(400);
    const opened = await app.run(tickHit);
    // A tap on the open row's own face shuts it (nothing scrolls under the finger, so the tick stays where it was).
    const tap = await f.press(tkRow, { from: "left" });
    await tap.lift();
    const closing = await app.run(tickHit);
    for (const [at, m] of [["part of the way", partway], ["move", held], ["open", opened], ["close", closing]]) assert.ok(m.tick, `${at}: the tick, not the tray, under a finger: ${J({ partway, held, opened, closing })}`);
    assert.equal(closing.sw, "close", "read while the row slides shut");
    await app.until(`!document.querySelector('li[data-sw]')`, 3000);

    await step("Needs you on a tablet: a Settled ask's row, its thread's long title on its second line, keeps its height swiped");
    const settledAid = settledAsk(app.hub, project, LONG_THREAD);
    const settledLi = `document.querySelector('.main ul.al > li.akd-st.swr[data-ask-id="${settledAid}"]')`;
    await app.until(`${openAll} && !!(${settledLi})`, 20_000);
    await holdsHeight(app, f, settledLi);
  } finally {
    await app.close();
  }
});

// A name far longer than the row, swiped: its box once took the whole name's width and ran on under the pills with no "…"
// (the sidebar's RTL polish, Review 1, waves/reviews #64413). In either script, on a page of either direction.
for (const [what, width, height] of [["phone", 390, 844], ["iPad in portrait", 834, 1194]]) {
  test(`a long name in either script on ${what === "phone" ? "a" : "an"} ${what}, swiped: inside its row, cut with an ellipsis, clear of More and Settle, left to right and right to left`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await touchOnly(app);
      const project = app.world.projects[0];
      const made = [
        ["ltr", `${LONG_THREAD}, then the notes for everyone who was away`],
        ["rtl", "إعادة بناء خط توقيع الإصدارات بحيث يشحن كل ملف مع مجموع اختباري وسجل تدقيق كامل قبل أن يصل إلى أي جهاز"],
      ].map(([way, title]) => {
        const id = madeId(cmd(app.hub, "thread.create", { project, title }));
        assert.ok(id, `made: ${title}`);
        cmd(app.hub, "thread.pin", { thread: id, on: true });
        return { way, id };
      });
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      const li = (id) => `document.querySelector('${ROWS}[data-row-id="${id}"]')`;
      await app.until(made.map(({ id }) => `!!${li(id)}`).join(" && "), 20_000);
      for (const dir of ["ltr", "rtl"]) {
        const rtl = dir === "rtl";
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await sleep(1_300);
        for (const { way, id } of made) {
          await step(`${what} ${dir}: a long ${way} name swiped open`);
          const row = li(id);
          await app.run(reveal(row));
          await sleep(200);
          const rest = await app.run(heightNow(row));
          const b = await app.run(`(() => { const r = (${row}).getBoundingClientRect(); return { left: r.left, right: r.right }; })()`);
          await swipeAt(app, row, rtl ? b.left + 24 : b.right - 24, rtl ? 110 : -110);
          const g = await app.run(geometry(row));
          const n = await app.run(`(() => {
            const l = ${row}, one = l.querySelector('.row .one'), t = one.firstChild, s = getComputedStyle(one), f = l.querySelector(':scope > .row'), fs = getComputedStyle(f), fb = f.getBoundingClientRect(), b = one.getBoundingClientRect(), col = l.closest('.col');
            const at = (k) => { const r = document.createRange(); r.setStart(t, k); r.setEnd(t, k + 1); const q = r.getBoundingClientRect(); return q.left >= b.left - 1 && q.right <= b.right + 1; };
            return { way: s.direction, how: s.textOverflow, first: at(0), last: at(t.length - 1), end: ${rtl} ? fb.left + parseFloat(fs.paddingLeft) : fb.right - parseFloat(fs.paddingRight), wide: col.scrollWidth - col.clientWidth };
          })()`);
          const at = `${dir} page, ${way} name: ${J({ rest, g, n })}`;
          assert.equal(n.way, way, at);
          assert.ok(rest.lines === 2 && g.lines === 1 && g.h === rest.h, `two lines at rest, one swiped, the row's height kept: ${at}`);
          assert.ok(g.one.left >= g.li.left - 0.5 && g.one.right <= g.li.right + 0.5, `inside its row: ${at}`);
          assert.ok(rtl ? g.one.left >= n.end - 0.5 : g.one.right <= n.end + 0.5, `within its face's words: ${at}`);
          assert.ok(g.one.cut && n.how === "ellipsis" && n.first && !n.last, `cut at its own end with an ellipsis, its first letter kept: ${at}`);
          assert.equal(g.pills.length, 2, `More and Settle: ${at}`);
          assert.ok(g.pills.every((p) => (rtl ? g.one.left >= p.right : g.one.right <= p.left)), `clear of both pills: ${at}`);
          assert.equal(n.wide, 0, `the column no wider: ${at}`);
          await shutRow(app);
        }
      }
      for (const { id } of made) assert.notEqual(rows(app.hub, "thread").find((t) => t.id === id)?.state, "archived", "nothing settled");
    } finally {
      await app.close();
    }
  });
}

// A phone Inbox row, swiped (the polish round's delta review, waves/active #56196): its band and its words end at the
// screen's edge together, and what waits on the ask is never cut for its title.
test("the phone Inbox, a row swiped: right, its title runs to where the lit band ends; left, \"3 behind\" stays whole and the title gives way", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const f = fingers(app);
    // The seed's blocking ask that other work waits on.
    const TITLE = "Restart the dashboard proxy on dev";
    const ask = await (async () => { let a; await waitFor("the seed's ask", () => (a = rows(app.hub, "ask").find((x) => x.title === TITLE && x.state === "open"))); return a; })();
    const project = rows(app.hub, "thread").find((t) => t.id === ask.thread)?.project ?? null;
    const li = `document.querySelector('.main.mbi li.mbi-r[data-ask-id="${ask.id}"]')`;
    const swiped = async (dx, x) => {
      await app.run(mark(li));
      const b = await f.box(li);
      const finger = fingerAt(app, x, b.y + b.h / 2);
      await finger.to(dx, 0, 10);
      await finger.lift();
      await app.until(`${li}?.dataset.sw === 'open'`, 3000);
      await sleep(400);
    };
    const shut = async () => {
      await app.run(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }))`);
      await app.until(`!document.querySelector('li[data-sw]')`, 3000);
    };
    for (const dir of ["ltr", "rtl"]) {
      const rtl = dir === "rtl";
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.until(`!!(${li})?.querySelector('.mbi-wt')`, 20_000);
      await sleep(600);

      await step(`${dir}: toward the row's end: the title is cut where the band ends, not at the list's edge`);
      await swiped(rtl ? -110 : 110, rtl ? 210 : 180);
      const far = await app.run(`(() => {
        const l = ${li}; const t = l.querySelector('.mbi-t > .pal-t'); const r = document.createRange(); r.selectNodeContents(t);
        const w = r.getBoundingClientRect(), b = l.getBoundingClientRect(), s = l.closest('.mbi-scroll');
        const x = ${rtl} ? 12 : innerWidth - 12;
        const hit = document.elementFromPoint(x, w.top + w.height / 2);
        const c = l.querySelector('.mbi-t').getBoundingClientRect();
        // The face's tap area lies over its words: what is touched there is the row, only where the row is drawn.
        return { reaches: ${rtl} ? w.left <= x && c.left <= x : w.right >= x && c.right >= x, drawn: !!hit && l.contains(hit), inList: ${rtl} ? x < b.left : x > b.right, band: getComputedStyle(l).boxShadow, sideways: getComputedStyle(s).overflowX, at: s.scrollLeft, sw: l.dataset.sw };
      })()`);
      assert.ok(far.reaches && far.inList, `a title long enough to reach the screen's gutter: ${J(far)}`);
      assert.ok(far.drawn, `drawn there, over the band, not cut at the list's edge: ${J(far)}`);
      assert.match(far.band, /-16px 0px 0px 0px.*16px 0px 0px 0px/, `the band to both edges: ${J(far)}`);
      assert.ok(far.sideways === "hidden" && far.at === 0 && far.sw === "open", `the list never scrolls sideways, the row stays open: ${J(far)}`);
      await shut();

      await step(`${dir}: toward the row's start: what waits stays whole beside Snooze, the title cut with an ellipsis`);
      await swiped(rtl ? 150 : -150, rtl ? 180 : 210);
      const near = await app.run(`(() => {
        const l = ${li}; const t = l.querySelector('.mbi-t > .pal-t'), w = l.querySelector('.mbi-wt'); const a = w.getBoundingClientRect(), p = l.querySelector(':scope > .ra button').getBoundingClientRect(), q = t.getBoundingClientRect(), f = l.querySelector('.mbi-face').getBoundingClientRect();
        const c = l.querySelector('.mbi-t').getBoundingClientRect(), r = document.createRange(); r.selectNodeContents(w); const n = r.getBoundingClientRect();
        return { words: w.textContent.trim(), whole: n.width > 0 && n.left >= c.left - 0.5 && n.right <= c.right + 0.5, inFace: a.left >= f.left - 0.5 && a.right <= f.right + 0.5, clear: ${rtl} ? a.left - p.right : p.left - a.right, gap: ${rtl} ? q.left - a.right : a.left - q.right, cut: t.scrollWidth > t.clientWidth + 1, how: getComputedStyle(t).textOverflow, one: q.height <= 30 };
      })()`);
      assert.equal(near.words, "3 behind");
      assert.ok(near.whole && near.inFace && near.clear >= 0, `whole, and clear of Snooze: ${J(near)}`);
      assert.ok(near.cut && near.how === "ellipsis" && near.one, `the title gives way, on one line: ${J(near)}`);
      assert.ok(Math.abs(near.gap - 8) <= 1, `8px between them: ${J(near)}`);
      await shut();
    }
  } finally {
    await app.close();
  }
});

/** A finger alone, as a touch screen's: no pointer that hovers. */
async function touchOnly(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}
/** A finger down at `x` on the row's middle, moved by `dx`; held where it is with `hold` (its `back` and `lift` given), else let go and the row waited open. */
async function swipeAt(app, li, x, dx, { hold = false } = {}) {
  await app.run(mark(li));
  const b = await app.run(`(() => { const r = (${li}).getBoundingClientRect(); return { y: r.top + r.height / 2 }; })()`);
  const finger = fingerAt(app, x, b.y);
  await finger.to(dx, 0, 12);
  if (hold) return { back: (to) => finger.to(to, 0, 1), lift: finger.lift };
  await finger.lift();
  await app.until(`${li}?.dataset.sw === 'open'`, 3000);
  await sleep(400);
}
/** An open row shut, as a touch elsewhere shuts it. */
async function shutRow(app) {
  await app.run(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }))`);
  await app.until(`!document.querySelector('li[data-sw]')`, 3000);
}
/** The page in a mode (Ink, Paper), loaded anew. */
async function inMode(app, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.bd .app')`, 30_000);
}
/**
 * A lit ask's row as seen: its answer's chip (Approve; a button of its own where the hub offers the row's menu) and Snooze's pill, each one's contrast against the lit row (every
 * ground under it painted in turn), the chip's own words on it, and its shape: a capsule, no outline, no shadow.
 */
const chipTones = (li) => `(() => {
  const l = ${li}, chip = l.querySelector(':is(:scope > .ar .rt, .akr-ch-p)'), snooze = l.querySelector(':scope > .ra button');
  const cv = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
  const under = (e) => { const all = []; for (let x = e; x; x = x.parentElement) all.unshift(getComputedStyle(x).backgroundColor); return all; };
  const seen = (all) => { cv.fillStyle = '#fff'; cv.fillRect(0, 0, 1, 1); for (const c of all) { cv.fillStyle = c; cv.fillRect(0, 0, 1, 1); } return [...cv.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const lum = (c) => { const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m); return Math.round(((x + 0.05) / (y + 0.05)) * 1000) / 1000; };
  const row = seen(under(l)), face = seen(under(chip)), pill = seen([...under(snooze), getComputedStyle(snooze, '::before').backgroundColor]);
  const cs = getComputedStyle(chip), r = chip.getBoundingClientRect();
  return { sw: l.dataset.sw, says: chip.textContent.trim(), row, face, pill, chip: ratio(face, row), snooze: ratio(pill, row), words: ratio(seen([...under(chip), cs.color]), face), capsule: parseFloat(cs.borderTopLeftRadius) >= r.height / 2, border: parseFloat(cs.borderTopWidth) + parseFloat(cs.borderLeftWidth), shadow: cs.boxShadow };
})()`;
/** Approve reads apart from the lit row, as Snooze beside it does (it was 1.04:1, the row's own tone), and is drawn flat. */
const assertChip = (m, at) => {
  assert.equal(m.says, "Approve", `${at}: ${J(m)}`);
  assert.ok(m.chip >= 1.12 && Math.abs(m.chip - m.snooze) <= 0.01, `${at}: Approve stands off the lit row as Snooze does: ${J(m)}`);
  assert.ok(m.words >= 4.5, `${at}: its word on it: ${J(m)}`);
  assert.ok(m.capsule && m.border === 0 && m.shadow === "none", `${at}: a flat capsule, no outline, no shadow: ${J(m)}`);
};
const WAITED = "Restart the dashboard proxy on dev";
/** The seed's blocking ask that other work waits on, and its project. */
async function waitedAsk(app) {
  let ask;
  await waitFor("the seed's ask", () => (ask = rows(app.hub, "ask").find((x) => x.title === WAITED && x.state === "open")));
  return { id: ask.id, project: rows(app.hub, "thread").find((t) => t.id === ask.thread)?.project ?? null };
}

test("the phone Inbox, lit: Approve reads apart from the row, as Snooze does, in Ink and Paper", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await touchOnly(app);
    const ask = await waitedAsk(app);
    const li = `document.querySelector('.main.mbi li.mbi-r[data-ask-id="${ask.id}"]')`;
    for (const mode of ["ink", "paper"]) {
      await step(`${mode}: swiped open`);
      await inMode(app, mode);
      await app.run(`__pill.go({ project: ${J(ask.project)}, screen: { kind: "needs" } })`);
      await app.until(`!!(${li})?.querySelector(':is(:scope > .ar .rt, .akr-ch-p)')`, 20_000);
      await sleep(600);
      await swipeAt(app, li, 210, -150);
      const m = await app.run(chipTones(li));
      console.log(`tones phone ${mode} ${J(m)}`);
      await picture(app, `6-phone-${mode}-inbox-open`);
      assert.ok(await app.run(`(${li}).querySelector(':is(:scope > .ar .rt, .akr-ch-p)').checkVisibility({ visibilityProperty: true })`), `phone ${mode}: the answer still read, swiped`);
      assertChip(m, `phone ${mode}`);
      await shutRow(app);
    }
  } finally {
    await app.close();
  }
});

// A tablet's Inbox draws an ask as the desktop's row does (ask-gist.css), narrow in portrait and wide in landscape.
// Swiped, its words stay where they stand at rest: the columns of Snooze and the tick are the tray's room already.
test("the tablet Inbox: \"3 behind\" 8px after the title, at rest and swiped; a swiped row's words where they stood, none newly cut; its corners 16px, no hairline along them; Approve apart from the lit row", async (t) => {
  for (const [width, height] of [[834, 1194], [1194, 834]]) {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await touchOnly(app);
      const ask = await waitedAsk(app);
      const li = `document.querySelector('.main.akn ul.akrl > li.akr[data-ask-id="${ask.id}"]')`;
      // Between the title and what waits: at rest from its last words, on its last line (a wrapped title's box is wider
      // than they are); swiped, from its one-line box's end, where a cut title's ellipsis stands (its words end before it).
      const gap = (rtl) => `(() => { const l = ${li}, t = l.querySelector(':scope > .ar > .l1 > .pal-t'), w = l.querySelector(':scope > .ar > .l1 > .akr-wt'); const r = document.createRange(); r.selectNodeContents(t); const last = [...r.getClientRects()].filter((x) => x.width > 1).at(-1), b = t.getBoundingClientRect(), a = w.getBoundingClientRect(); const e = l.dataset.sw ? b : last; return { words: w.textContent.trim(), gap: Math.round((${rtl} ? e.left - a.right : a.left - e.right) * 10) / 10, oneLine: Math.abs((a.top + a.bottom) / 2 - (last.top + last.bottom) / 2) <= 6, radius: getComputedStyle(l).borderTopLeftRadius + ' ' + getComputedStyle(l).borderBottomRightRadius, clip: getComputedStyle(l).overflow, line: getComputedStyle(l, '::before').opacity }; })()`;
      /** Each of the row's words: its start edge from the row's, whether it is cut, and whether it takes one line. */
      const words = (rtl) => `(() => { const l = ${li}, b = l.getBoundingClientRect(); const o = {}; for (const [k, sel] of [['title', '.l1 > .pal-t'], ['gist', '.akr-g'], ['who', '.l2'], ['when', '.akr-at']]) { const e = l.querySelector(':scope > .ar ' + sel); if (!e) continue; const r = e.getBoundingClientRect(); o[k] = { start: Math.round(${rtl} ? b.right - r.right : r.left - b.left), cut: e.scrollWidth > e.clientWidth + 1, one: r.height <= 26 }; } return o; })()`;
      /** The face's end against the first thing of the tray, and how wide the tray is. */
      const room = (rtl) => `(() => { const l = ${li}, f = l.querySelector(':scope > .ar').getBoundingClientRect(), t = l.querySelector(':scope > .ra'), p = [...t.querySelectorAll('button')].filter((x) => x.checkVisibility())[0].getBoundingClientRect(); return { face: Math.round(f.width * 10) / 10, clear: Math.round((${rtl} ? f.left - p.right : p.left - f.right) * 10) / 10, tray: Math.round(t.getBoundingClientRect().width * 10) / 10, sw: l.dataset.sw, full: l.dataset.swFull !== undefined }; })()`;
      const stay = (was, is, at) => {
        for (const k of Object.keys(was)) {
          assert.ok(Math.abs(is[k].start - was[k].start) <= 1, `${at}: ${k} where it stood: ${J({ was, is })}`);
          if (was[k].one && !was[k].cut) assert.ok(!is[k].cut, `${at}: ${k}, whole at rest, is not cut: ${J({ was, is })}`);
        }
        assert.ok(was.title && was.gist && was.who && was.when && was.title.one && !was.title.cut, `${at}: a title whole on one line at rest: ${J(was)}`);
      };
      for (const [mode, dir] of [["ink", "ltr"], ["paper", "ltr"], ["ink", "rtl"]]) {
        const rtl = dir === "rtl";
        const at = `${width} ${mode} ${dir}`;
        await step(`${at}: at rest, then swiped open`);
        await inMode(app, mode);
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await app.run(`__pill.go({ project: ${J(ask.project)}, screen: { kind: "needs" } })`);
        await app.until(`!!(${li})?.querySelector('.akr-wt') && !!(${li})?.querySelector(':is(:scope > .ar .rt, .akr-ch-p)')`, 20_000);
        await sleep(600);
        const rest = await app.run(gap(rtl)), was = await app.run(words(rtl));
        const b = await app.run(`(() => { const r = (${li}).getBoundingClientRect(); return { left: r.left, right: r.right }; })()`);
        // From its words, clear of Snooze and the tick; toward the row's start.
        const way = rtl ? 1 : -1, from = rtl ? b.right - 220 : b.left + 220;
        await swipeAt(app, li, from, way * 110);
        const open = await app.run(gap(rtl)), is = await app.run(words(rtl)), r = await app.run(room(rtl));
        const m = await app.run(chipTones(li));
        await picture(app, `6-tablet-${width}-${mode}-${dir}-inbox-open`);
        console.log(`tablet ${at} ${J({ rest, open, was, is, r, m })}`);
        for (const [when, g] of [["at rest", rest], ["swiped", open]]) assert.ok(g.words === "3 behind" && g.oneLine && Math.abs(g.gap - 8) <= 1, `${at}, ${when}: 8px after the title, on its line: ${J(g)}`);
        assert.ok(open.radius === "16px 16px" && open.clip === "hidden", `${at}: a swiped row's corners: ${J(open)}`);
        assert.ok(rest.line === "1" && open.line === "0", `${at}: no hairline along a lit row's corners: ${J({ rest, open })}`);
        assertChip(m, `tablet ${at}`);
        stay(was, is, `${at}, open`);
        // The 58px the face gives up at most (settle-touch.css) is the tray's own width: were it wider, its pill would cover words.
        assert.ok(r.tray <= 58.5 && r.clear >= 0, `${at}: the words end before Snooze: ${J(r)}`);
        await shutRow(app);
        // Back once its fade has run (.22s, from the row's own shutting).
        await app.until(`getComputedStyle(${li}, '::before').opacity === '1'`, 3000);
        await step(`${at}: a long swipe held: its words still where they stood`);
        // (`from` leaves 220px and the gutter toward the row's start: the finger goes past it, over the sidebar.)
        const finger = await swipeAt(app, li, from, way * 200, { hold: true });
        await app.until(`${li}?.dataset.sw === 'move'`, 3000);
        await sleep(100);
        const far = await app.run(words(rtl)), fr = await app.run(room(rtl));
        await finger.back(way * 14);
        await finger.lift();
        await app.until(`!document.querySelector('li[data-sw]')`, 3000);
        console.log(`tablet ${at} held ${J({ far, fr })}`);
        stay(was, far, `${at}, held`);
        if (mode === "ink" && !rtl) {
          // Where nothing opens in a window of its own the row keeps one column for Snooze, 44px: the face gives up the rest.
          await step(`${at}: with no Open in new window`);
          await app.run(`(document.querySelectorAll('.main.akn .akr-pop').forEach((e) => e.remove()), true)`);
          const wide = (await app.run(`(${li}).querySelector(':scope > .ar').getBoundingClientRect().width`));
          await swipeAt(app, li, from, way * 110);
          const bare = await app.run(room(rtl));
          console.log(`tablet ${at} no pop-out ${J({ wide, bare })}`);
          assert.ok(bare.clear >= 0 && wide - bare.face <= 11, `${at}: the words end before Snooze, giving up 10px: ${J({ wide, bare })}`);
          await shutRow(app);
        }
      }
    } finally {
      await app.close();
    }
  }
});

/**
 * An Agent Activity row: its title's start edge from the screen's, its width, whether it is cut; the state word, Pin and
 * the time, drawn or not; how far the words end before the first pill; the row's and its list's widths.
 */
const activityNow = (li, rtl) => `(() => {
  const l = ${li}, t = l.querySelector('.ags-t'), w = l.querySelector(':scope > .ags-w'), pin = l.querySelector(':scope > .ags-pin'), at = l.querySelector('.ags-at'), by = l.querySelector('.ags-by');
  const r = t.getBoundingClientRect(), s = w.getBoundingClientRect(), pane = l.closest('.main').getBoundingClientRect();
  const pills = [...l.querySelectorAll(':scope > .ra button')].filter((b) => l.dataset.sw && b.checkVisibility()).map((b) => b.getBoundingClientRect());
  const near = pills.length ? (${rtl} ? Math.max(...pills.map((p) => p.right)) : Math.min(...pills.map((p) => p.left))) : null;
  const end = (b) => (near === null ? null : Math.round(${rtl} ? b.left - near : near - b.right));
  return { start: Math.round(${rtl} ? pane.right - r.right : r.left - pane.left), w: Math.round(r.width), cut: t.scrollWidth > t.clientWidth + 1, how: getComputedStyle(t).textOverflow, clear: end(r), word: w.textContent.trim(), wordShown: w.checkVisibility(), wordClear: s.width ? end(s) : null, pin: pin ? pin.checkVisibility() : null, at: at ? at.checkVisibility() : null, by: getComputedStyle(by).textOverflow, h: Math.round(l.getBoundingClientRect().height), row: Math.round(l.getBoundingClientRect().width * 10) / 10, list: Math.round(l.parentElement.getBoundingClientRect().width * 10) / 10, sw: l.dataset.sw ?? null };
})()`;
/** The row as it would be this far along with its long swipe's mark not yet crossed. */
const beforeMark = (li, rtl) => `(() => { const l = ${li}; l.removeAttribute('data-sw-full'); const m = ${activityNow(li, rtl)}; l.setAttribute('data-sw-full', ''); return m; })()`;

// Agent Activity's two-line rows once slid whole under a swipe left, the title's first words off the screen. On an iPad in
// portrait the pane is under 640px, so its rows are the phone's two lines with Pin at their end (agents.css).
for (const [what, width, height] of [["phone", 390, 844], ["iPad in portrait", 834, 1194]]) {
  test(`Agent Activity on ${what === "phone" ? "a" : "an"} ${what}, a row swiped left: its title stays at the start edge, cut at the end; the state word clear of the tray; a long swipe gives the title the room`, async (t) => {
    // With room for its turn to run: a thread still queued has no time on its second line, and the long swipe hides it.
    const app = await openAppWithRoom({ width, height, quiet: true, signal: t.signal });
    try {
      await touchOnly(app);
      const project = app.world.projects[0];
      const TITLE = "Quarterly review of the release checklist and the nightly rebuild";
      // A thread of the test's own, its one turn told and the demo at rest: no row changes place under the finger.
      const id = ownAgentThread(app, project, "Release checklist");
      const thread = () => rows(app.hub, "thread").find((t) => t.id === id);
      cmd(app.hub, "thread.send", { thread: id, text: "Go through the checklist." });
      await waitFor("its turn told", () => thread()?.last_turn && !thread().turn && thread().state !== "running" && thread().state !== "queued", 60_000);
      cmd(app.hub, "thread.rename", { thread: id, title: TITLE });
      await demoAtRest(app);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "agent-discussions" } })`);
      const li = `document.querySelector('.main.ags li.ags-r2[data-id="${id}"]')`;
      await app.until(`!!${li}?.querySelector('.ra .stl') && !!${li}.querySelector('.ags-at')`, 40_000);
      // Idle, then with an ask of its own open: its longest state word, which leaves the title and the pills the least room.
      for (const [word, dir] of ["Idle", "Waiting on you"].flatMap((w) => [[w, "ltr"], [w, "rtl"]])) {
        const rtl = dir === "rtl";
        const asking = word !== "Idle";
        if (asking && dir === "ltr") {
          await step(`${what}: an ask raised on the row`);
          cmdAs(app.hub, "ask.raise", { thread: id, title: "Send the checklist", context: "The checklist is ready and the release waits on it.", parts: [{ kind: "approve", action: "Send the checklist", does: "One message", where: "The release channel", undo: "Recall it" }] }, id);
        }
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await app.until(`${li}?.querySelector('.ags-t')?.textContent === ${J(TITLE)} && ${li}.querySelector(':scope > .ags-w')?.textContent.trim() === ${J(word)}`, 20_000);
        await app.run(reveal(li));
        await sleep(1200);
        const now = activityNow(li, rtl);
        const way = rtl ? 1 : -1;
        const b = await app.run(`(() => { const r = (${li}).getBoundingClientRect(); return { left: r.left, right: r.right, width: r.width }; })()`);
        /** `px` in from the row's end, where the finger is put down. */
        const from = (px) => (rtl ? b.left + px : b.right - px);
        await step(`${what} ${dir}, ${word}: swiped open`);
        const rest = await app.run(now);
        assert.equal(rest.at, true, `a time on its second line: ${J(rest)}`);
        assert.equal(rest.pin, what === "phone" ? null : true, `Pin at the row's end off the phone alone: ${J(rest)}`);
        await swipeAt(app, li, from(160), way * 150);
        const open = await app.run(now);
        console.log(`agents ${what} ${dir} ${word} ${J({ rest, open })}`);
        await picture(app, `6-${what === "phone" ? "phone" : "tablet"}-ink-${dir}-agents-open${asking ? "-asking" : ""}`);
        assert.ok(rest.start >= 8 && Math.abs(open.start - rest.start) <= 1, `the title stayed where it stood: ${J({ rest, open })}`);
        assert.ok(open.w >= 120 && open.cut && open.how === "ellipsis" && open.clear >= 4, `its start legible, cut before the pills: ${J(open)}`);
        assert.ok(open.word === word && open.wordShown && open.wordClear >= 4, `the state word whole, clear of the pills: ${J(open)}`);
        assert.equal(open.h, rest.h, "the row keeps its height");
        await shutRow(app);
        await step(`${what} ${dir}, ${word}: a long swipe held: the title still starts there, with the state word's room, and Pin's`);
        const finger = await swipeAt(app, li, from(6), way * Math.round(b.width * 0.69), { hold: true });
        await app.until(`${li}?.dataset.swFull !== undefined`, 3000);
        const full = await app.run(now);
        const before = await app.run(beforeMark(li, rtl));
        // On across nearly the whole row: neither it nor its list grows wider than they were.
        await finger.back(way * Math.round(b.width - 8));
        await sleep(100);
        const across = await app.run(now);
        await finger.back(way * 14);
        await finger.lift();
        await app.until(`!document.querySelector('li[data-sw]')`, 3000);
        console.log(`agents ${what} ${dir} ${word} full ${J({ before, full, across })}`);
        assert.ok(Math.abs(full.start - rest.start) <= 1 && full.w >= 60 && !full.wordShown && !full.pin, `held long, the title alone: ${J(full)}`);
        assert.ok(full.w > before.w, `the title gains room as the mark is crossed: ${J({ before, full })}`);
        // (18px: the tray's 6, and Settle's pill standing in from it.)
        assert.ok(full.clear >= 0 && full.clear <= 24, `no empty column between it and the tray: ${J(full)}`);
        assert.ok(full.at === false && full.by === "ellipsis", `the second line ends once: ${J(full)}`);
        assert.ok(across.row === rest.row && across.list === rest.list, `dragged right across, the row and the list keep their width: ${J({ rest, across })}`);
        const back = await app.run(now);
        assert.ok(back.start === rest.start && back.h === rest.h && back.wordShown && back.at && back.pin === rest.pin && back.sw === null, `shut, back as it was: ${J({ rest, back })}`);
      }
      assert.notEqual(thread()?.state, "archived", "nothing settled");
    } finally {
      await app.close();
    }
  });
}

// A tablet's pills are icons alone, 6px inside: the one a long swipe gives the whole room keeps its icon 20px from the
// pill's round end, as a phone's does (Review 1, waves/active #53746: the 6px once outranked it).
test("a tablet's long swipe, held: Settle's and Pin's icons stand 20px inside the pill, left to right and right to left", async (t) => {
  const app = await openAtRest({ width: 834, height: 1194, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    const f = fingers(app);
    const project = app.world.projects[0];
    const TITLE = "Tablet long swipe";
    const made = madeId(cmd(app.hub, "thread.create", { project, title: TITLE }));
    assert.ok(made, "a thread of the test's own");
    const thread = () => rows(app.hub, "thread").find((t) => t.id === made);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`(() => { const all = document.querySelector(${J(`${LIST} .row.mo`)}); if (all && /^All/.test(all.textContent)) all.click(); return !!${rowOf(TITLE)}; })()`, 20_000);
    /** The pill drawn alone in a held long swipe, and its icon's room from the pill's left and right ends. */
    const held = (tray) => `(() => { const l = ${rowOf(TITLE)}; const drawn = [...l.querySelectorAll(':scope > ${tray} button')].filter((b) => b.checkVisibility()); const b = drawn[0]; const r = b.getBoundingClientRect(); const i = b.querySelector('svg').getBoundingClientRect(); return { n: drawn.length, label: b.getAttribute('aria-label'), w: Math.round(r.width), left: Math.round((i.left - r.left) * 10) / 10, right: Math.round((r.right - i.right) * 10) / 10 }; })()`;
    for (const dir of ["ltr", "rtl"]) {
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      await sleep(400);
      const rtl = dir === "rtl";
      for (const [tray, label, from, dx, side] of [
        // Toward the row's start: Settle, its icon at the pill's start.
        [".ra", "Settle", rtl ? "left" : "right", rtl ? 200 : -200, rtl ? "right" : "left"],
        // Toward the row's end: Pin, its icon at the pill's end.
        [".sw-lead", "Pin", rtl ? "right" : "left", rtl ? -200 : 200, rtl ? "left" : "right"],
      ]) {
        await step(`${dir}: a long swipe held on ${label}`);
        const finger = await f.press(rowOf(TITLE), { from });
        await finger.to(dx, 14);
        await app.until(`${rowOf(TITLE)}?.dataset.swFull !== undefined`, 3000);
        await sleep(100);
        const m = await app.run(held(tray));
        // Back under its mark before the finger lifts: nothing is settled or pinned.
        await finger.to(Math.sign(dx) * 24);
        await finger.lift();
        await app.until(`!document.querySelector('li[data-sw]')`, 3000);
        assert.ok(m.n === 1 && m.label.startsWith(label), `${dir}: ${label} alone takes the room: ${J(m)}`);
        assert.ok(m.w > 100, `${dir}: the pill grown with the swipe: ${J(m)}`);
        assert.ok(Math.abs(m[side] - 20) <= 1, `${dir}: ${label}'s icon 20px from the pill's ${side} end: ${J(m)}`);
      }
    }
    await sleep(400);
    assert.notEqual(thread()?.state, "archived", "nothing settled");
    assert.ok(!thread()?.pinned, "nothing pinned");
  } finally {
    await app.close();
  }
});

/** A finger's screen: a coarse pointer that never hovers. */
async function underFinger(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}
/** A discussion of the test's own that the project's Hive opened, so Agent Activity lists it: its id. */
function ownAgentThread(app, project, title) {
  const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project)?.id;
  const from = rows(app.hub, "thread").find((t) => t.project === project && t.role === hive && t.state !== "archived")?.id;
  assert.ok(hive && from, J({ hive, from }));
  const made = madeId(cmdAs(app.hub, "thread.create", { project, title, role: hive }, from));
  const row = rows(app.hub, "thread").find((t) => t.id === made);
  assert.ok(row?.role === hive && row?.origin?.kind === "thread", `an agent's own discussion: ${J(row)}`);
  return made;
}
/** A touch elsewhere, which shuts any row left open. */
async function shutRows(app) {
  await app.run(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }))`);
  await app.until(`!document.querySelector('li[data-sw]')`, 3000);
}

// An iPad on its side (1240 and over): the Inbox keeps its list beside what is open (inbox-split.css), its rows' actions
// out of sight there. Swiped, a row has them all the same: a swipe never opens onto an empty tray.
test("the wide Inbox beside an open ask, by finger: a row swiped shows Snooze, a Settled one More and Restore, clear of the row's own button", async (t) => {
  const app = await openApp({ width: 1366, height: 1024, signal: t.signal });
  try {
    await underFinger(app);
    const f = fingers(app);
    const project = madeId(cmd(app.hub, "project.create", { name: "Wide swipe" }));
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Plan the wide move" }));
    assert.ok(project && thread, J({ project, thread }));
    const raise = (title) => {
      cmdAs(app.hub, "ask.raise", { thread, title, context: "The move is on Friday and this has to be settled before the van is booked.", parts: [{ kind: "approve", action: title, does: "Books it.", where: "The booking page", undo: "Cancel within a day." }] }, thread);
      return rows(app.hub, "ask").find((a) => a.title === title)?.id;
    };
    const van = raise("Book the van");
    const boxes = raise("Order the boxes");
    const away = settledAsk(app.hub, project, LONG_THREAD);
    assert.ok(van && boxes, J({ van, boxes }));
    const li = (id) => `document.querySelector('.main.akn ul.al > li.swr[data-ask-id="${id}"]')`;
    /** The drawn actions, each with whether a finger on its middle touches it; and the row's own button at its end. */
    const tray = (id) => `(() => { const l = ${li(id)}; const at = (b) => { const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { label: b.getAttribute('aria-label'), left: r.left, right: r.right, w: Math.round(r.width), h: Math.round(r.height), hit: !!hit && b.contains(hit) }; }; const own = l.querySelector(':scope > .apr'); const m = l.closest('.main').getBoundingClientRect(); return { sw: l.dataset.sw ?? null, acts: [...l.querySelectorAll(':scope > .ra button')].filter((b) => b.checkVisibility()).map(at), own: own && at(own), list: [m.left, m.right] }; })()`;
    /** Drawn over the page as the row and its first pill are, in each mode: the pill's contrast on the row; whether the
        quiet action's icon is in the title's colour; the room after the last action to the row's end, and from the face to the tray. */
    const drawn = (id) => `(() => { const l = ${li(id)}; const css = (e, p) => getComputedStyle(e, p); const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
      const over = (v) => { c.fillStyle = v; c.fillRect(0, 0, 1, 1); const [r, g, b] = [...c.getImageData(0, 0, 1, 1).data].map((n) => ((n /= 255) <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
      const acts = [...l.querySelectorAll(':scope > .ra button')].filter((b) => b.checkVisibility()); const modes = [document.documentElement, ...document.querySelectorAll('.pd[data-mode]')]; const was = modes.map((e) => e.dataset.mode); const pill = {}, ink = {};
      for (const m of ['ink', 'paper']) { modes.forEach((e) => (e.dataset.mode = m)); over(css(document.body).backgroundColor); const row = over(css(l).backgroundColor), p = over(css(acts[0], '::before').backgroundColor); pill[m] = Math.round(((Math.max(row, p) + 0.05) / (Math.min(row, p) + 0.05)) * 1000) / 1000; ink[m] = css(acts[0]).color === css(l.querySelector('.akr-t')).color; }
      modes.forEach((e, i) => (e.dataset.mode = was[i])); const rtl = css(l).direction === 'rtl'; const r = l.getBoundingClientRect(), a = acts.at(-1).getBoundingClientRect(), f = l.querySelector(':scope > .ar').getBoundingClientRect(), t = l.querySelector(':scope > .ra').getBoundingClientRect();
      return { pill, ink, end: Math.round(rtl ? a.left - r.left : r.right - a.right), gap: Math.round(rtl ? f.left - t.right : t.left - f.right) }; })()`;
    for (const dir of ["ltr", "rtl"]) {
      const rtl = dir === "rtl";
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      // The settled one once it stands under Settled: until its thread's settling reaches the page it is among the open asks.
      await app.until(`${openAll} && !!${li(van)} && !!${li(boxes)} && !!${li(away)}?.classList.contains('akd-st')`, 20_000);
      await app.run(`${li(van)}.querySelector(':scope > .ar').click()`);
      await app.until(`!!document.querySelector('.app.ib-on > .main.akv[data-ask="${van}"]') && ${li(van)}?.classList.contains('akr-op')`, 15_000);
      await sleep(500);
      for (const [id, what, want] of [[boxes, "another ask's row", ["Snooze"]], [van, "the open ask's own row", ["Snooze"]], [away, "a Settled ask's row", ["More actions", "Restore"]]]) {
        await step(`${dir}: ${what} swiped beside the open ask`);
        const rest = { ...(await app.run(heightNow(li(id)))), ...(await app.run(tray(id))) };
        assert.deepEqual(rest.acts, [], `at rest its actions stay out of sight there: ${J(rest)}`);
        // From its words, not its end: the row's own button there keeps the touch.
        await f.drag(li(id), rtl ? 150 : -150, 0, { from: rtl ? "right" : "left" });
        await app.until(`${li(id)}?.dataset.sw === 'open'`, 3000);
        await sleep(400);
        const open = { ...(await app.run(heightNow(li(id)))), ...(await app.run(tray(id))) };
        assert.deepEqual(open.acts.map((a) => want.find((w) => a.label?.startsWith(w)) ?? a.label), want, `${what}: ${J(open)}`);
        assert.ok(open.acts.every((a) => a.hit && a.w >= 44 && a.h >= 44 && a.left >= open.list[0] && a.right <= open.list[1]), `each a finger's size, in the list, under the finger: ${J(open)}`);
        if (open.own) assert.ok(open.own.hit && open.acts.every((a) => (rtl ? a.left >= open.own.right : a.right <= open.own.left)), `clear of the row's own button: ${J(open)}`);
        assert.equal(open.h, rest.h, `the row keeps its height: ${J({ rest, open })}`);
        const look = await app.run(drawn(id));
        assert.ok(look.pill.ink >= 1.12 && look.pill.paper >= 1.12, `the pill a step off its row in Dark and Light, the open ask's too: ${J(look)}`);
        assert.ok(look.ink.ink && look.ink.paper, `its icon in the title's colour, not the quieter one: ${J(look)}`);
        // A Settled row's own More hides while swiped: the tray takes its column, and the title the room before it.
        if (id === away) assert.ok(Math.abs(look.end - 8) <= 1 && Math.abs(look.gap) <= 1, `the tray at the row's end, the title up to it: ${J(look)}`);
        await shutRows(app);
      }
    }
    assert.ok([van, boxes].every((id) => rows(app.hub, "ask").find((a) => a.id === id)?.state === "open"), "nothing answered");
  } finally {
    await app.close();
  }
});

// Agent Activity keeps a row listed as its thread settles, or comes back: what its swipe showed is then gone (Pin and
// Unread) or another action (Restore where Settle stood), so the row closes, open or still under the finger.
for (const [width, height] of [[390, 844], [834, 1194]])
  test(`Agent Activity at ${width}: a row whose thread settles, or comes back, while swiped closes; it is never left on an empty tray`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await underFinger(app);
      const f = fingers(app);
      const project = app.world.projects[0];
      const made = ownAgentThread(app, project, "Settled under a finger");
      const thread = () => rows(app.hub, "thread").find((t) => t.id === made);
      const li = `document.querySelector('.main.ags li.ags-r2[data-id="${made}"]')`;
      const word = `${li}?.querySelector('.ags-w')?.textContent`;
      const settle = async (on) => {
        cmd(app.hub, on ? "thread.archive" : "thread.unarchive", { thread: made });
        await app.until(on ? `${word} === 'Settled'` : `!!${li} && ${word} !== 'Settled'`, 10_000);
      };
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "agent-discussions" } })`);
      await app.until(`!!${li}`, 20_000);
      // The page lays out its rows as their threads come: a moment for it to stand still.
      await sleep(1200);
      const hash = await app.run(`location.hash`);
      /** Shut, whole again: no swipe left on it, its words back at the row's start, and the same row all along. */
      const shut = async (why) => {
        await app.until(`!${li}?.dataset.sw`, 3000).catch(async (e) => {
          throw new Error(`${why}: still swiped: ${J(await app.run(`({ ...${li}?.dataset, lead: !!${li}?.querySelector('.sw-lead'), sx: ${li}?.style.getPropertyValue('--sx') })`))} (${e.message})`);
        });
        const at = await app.run(`({ same: ${li} === window.__ag, moved: getComputedStyle(${li}.querySelector('.ags-a')).translate, hash: location.hash })`);
        assert.deepEqual(at, { same: true, moved: "none", hash }, why);
      };
      const swipe = async (dx, dir) => {
        await app.run(`(window.__ag = ${li}, true)`);
        await f.drag(li, dx, 0, { from: dx > 0 ? "left" : "right" });
        await app.until(`${li}?.dataset.sw === 'open' && ${li}.dataset.swDir === ${J(dir)}`, 3000);
        await sleep(300);
      };
      // Begun clear of the screen's own edge, where a rightward touch is the swipe back's.
      const right = async (lift = true) => {
        await app.run(`(window.__ag = ${li}, true)`);
        const b = await f.box(li);
        await app.run(mark(li));
        const finger = fingerAt(app, b.x + b.w / 3, b.y + b.h / 2);
        await finger.to(110, 0, 10);
        if (lift) await finger.lift();
        await app.until(`${li}?.dataset.sw === ${J(lift ? "open" : "move")} && ${li}.dataset.swDir === 'right'`, 3000);
        return { on: (dx) => finger.to(110 + dx, 0, 1), lift: finger.lift };
      };

      await step("swiped right, open on Pin and Unread: settled elsewhere, it closes");
      await right();
      assert.equal(await app.run(`[...${li}.querySelectorAll('.sw-lead button')].filter((b) => b.checkVisibility()).length`), 2, "Pin and Unread");
      await settle(true);
      await shut("open on Pin and Unread as it settled");
      assert.equal(await app.run(`!!${li}.querySelector('.sw-lead')`), false, "a settled row has no Pin tray");

      await step("swiped left, open on Restore: back from Settled elsewhere, it closes");
      await swipe(-150, "left");
      await settle(false);
      await shut("open on Restore as it came back");

      await step("swiped left, open on Settle: settled elsewhere, it closes, never left with Restore under the finger");
      await swipe(-150, "left");
      await settle(true);
      await shut("open on Settle as it settled");
      await settle(false);
      await sleep(300);

      await step("still under the finger: settled, it closes there; moved on and let go, nothing opens, nothing is pinned");
      const finger = await right(false);
      await settle(true);
      await shut("under the finger as it settled");
      await finger.on(40);
      await finger.on(120);
      await sleep(100);
      await finger.lift();
      await sleep(500);
      await shut("let go");
      assert.ok(thread()?.state === "archived" && !thread()?.pinned, J({ state: thread()?.state, pinned: thread()?.pinned }));
      await settle(false);
      await sleep(300);

      await step("Settle pressed in its own tray: settled, and the row closes");
      await swipe(-150, "left");
      await app.run(`${li}.querySelector(':scope > .ra .stl').click()`);
      await waitFor("settled from its tray", () => thread()?.state === "archived");
      await shut("Settle pressed in its tray");
    } finally {
      await app.close();
    }
  });

// A routine's run rows stay listed too: Settle becomes Restore in place, so a row left swiped, or still held in a long
// swipe, closes as its thread settles or comes back. And its Latest is a thread's own row: a run that starts brings a new
// one, never the swiped row with another run under it.
for (const [width, height] of [[390, 844], [834, 1194]])
  test(`a routine's runs at ${width}: a row whose thread settles, or comes back, while swiped closes; a new run never takes the swiped Latest row's place`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await underFinger(app);
      const f = fingers(app);
      const project = app.world.projects[0];
      const routine = madeId(cmd(app.hub, "routine.create", { scope: { kind: "project", project }, name: "Weekly look", when: { kind: "manual" }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } } }));
      const start = (title) => madeId(cmd(app.hub, "thread.create", { project, title, origin: { kind: "routine", routine } }));
      const older = start("Weekly look 1");
      const first = start("Weekly look 2");
      assert.ok(routine && older && first, J({ routine, older, first }));
      const settledNow = (id) => rows(app.hub, "thread").find((t) => t.id === id)?.state === "archived";
      const li = (id) => `document.querySelector(${J(`.main .rtr[data-thread-id="${id}"]`)})?.closest('li')`;
      const settle = async (id, on) => {
        cmd(app.hub, on ? "thread.archive" : "thread.unarchive", { thread: id });
        await app.until(`!!${li(id)} && (${li(id)}.dataset.held === 'settled') === ${on}`, 10_000);
      };
      /** The threads under Latest and under History, as listed. */
      const under = (label) => `(() => { const p = [...document.querySelectorAll('.main .rth > .rtk')].find((e) => e.textContent.trim() === ${J(label)}); return p ? [...document.querySelectorAll('ul[aria-labelledby="' + p.id + '"] .rtr')].map((b) => b.dataset.threadId) : []; })()`;
      const latestIs = (id, history) => app.until(`JSON.stringify([${under("Latest")}, ${under("History")}]) === ${J(J([[id], history]))}`, 20_000);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs", id: ${J(routine)} } })`);
      await latestIs(first, [older]);
      await sleep(1200);
      const hash = await app.run(`location.hash`);
      /** Shut, whole again, and the same row all along; the page not left. */
      const shut = async (id, why) => {
        await app.until(`!!${li(id)} && !${li(id)}.dataset.sw`, 3000).catch(async (e) => {
          throw new Error(`${why}: still swiped: ${J(await app.run(`({ ...${li(id)}?.dataset })`))} (${e.message})`);
        });
        const at = await app.run(`({ same: ${li(id)} === window.__rr, moved: getComputedStyle(${li(id)}.querySelector('.rtr')).translate, hash: location.hash })`);
        assert.deepEqual(at, { same: true, moved: "none", hash }, why);
      };
      const swipe = async (id) => {
        await app.run(`(window.__rr = ${li(id)}, true)`);
        await f.drag(li(id), -150, 0);
        await app.until(`${li(id)}?.dataset.sw === 'open'`, 3000);
        await sleep(300);
      };
      /** Held past a long swipe's mark: let go there, it would settle, or restore. */
      const hold = async (id) => {
        await app.run(`(window.__rr = ${li(id)}, true)`);
        const finger = await f.press(li(id));
        await finger.to(-Math.round((await f.box(li(id))).w * 0.8), 14);
        await app.until(`${li(id)}?.dataset.sw === 'move' && 'swFull' in ${li(id)}.dataset`, 3000);
        return finger;
      };

      await step("swiped, it is lit past its words: to the screen's edges on a phone, 12px outside them on a tablet; the title stays put");
      const wordsAt = `${li(first)}.querySelector('.one').getBoundingClientRect().left`;
      const restAt = await app.run(wordsAt);
      await swipe(first);
      const lit = await app.run(geometry(li(first)));
      const inside = { words: Math.round(lit.one.left - lit.li.left), pills: Math.round(lit.li.right - Math.max(...lit.pills.map((p) => p.right))), moved: Math.round(lit.one.left - restAt) };
      assert.ok(lit.lit, J(lit));
      assert.deepEqual(inside, width === 390 ? { words: 16, pills: 16, moved: 0 } : { words: 12, pills: 8, moved: 0 }, J(lit));
      if (width === 390) assert.deepEqual(lit.li, { left: 0, right: width }, "edge to edge");
      await app.run(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }))`);
      await shut(first, "a touch elsewhere");

      // Latest's row and one of History's: the same row drawn in two lists.
      for (const [id, where] of [[first, "Latest"], [older, "History"]]) {
        await step(`${where}, open on Settle: settled elsewhere, it closes; open on Restore: back elsewhere, it closes`);
        await swipe(id);
        await settle(id, true);
        await shut(id, `${where}: open on Settle as it settled`);
        await swipe(id);
        await settle(id, false);
        await shut(id, `${where}: open on Restore as it came back`);
      }

      await step("held in a long swipe as it settles elsewhere: let go, it stays settled");
      let finger = await hold(first);
      await settle(first, true);
      await shut(first, "held as it settled");
      await finger.lift();
      await sleep(600);
      assert.ok(settledNow(first), "let go, it is not restored");
      await shut(first, "let go after it settled");

      await step("held in a long swipe as it comes back elsewhere: let go, it is not settled again");
      finger = await hold(first);
      await settle(first, false);
      await finger.lift();
      await sleep(600);
      assert.ok(!settledNow(first), "let go, it is not settled");
      await shut(first, "let go after it came back");

      await step("Settle pressed in its own tray: settled, and the row closes");
      await swipe(first);
      await app.run(`${li(first)}.querySelector(':scope > .ra .stl').click()`);
      await waitFor("settled from its tray", () => settledNow(first));
      await shut(first, "Settle pressed in its tray");
      await settle(first, false);
      await sleep(300);

      await step("Latest open on Settle as a new run starts: the new run has a row of its own, at rest");
      await swipe(first);
      const second = start("Weekly look 3");
      await latestIs(second, [first, older]);
      const now = await app.run(`({ reused: ${li(second)} === window.__rr, open: [...document.querySelectorAll('.main .rth li[data-sw]')].length })`);
      assert.deepEqual(now, { reused: false, open: 0 }, "no row left swiped, and the new run's is not the one that was");

      await step("Latest held in a long swipe as a new run starts: let go, neither run is settled");
      finger = await hold(second);
      const third = start("Weekly look 4");
      await latestIs(third, [second, first, older]);
      await finger.lift();
      await sleep(600);
      assert.deepEqual([third, second, first, older].map(settledNow), [false, false, false, false], "nothing settled");
      assert.equal(await app.run(`document.querySelectorAll('.main .rth li[data-sw]').length`), 0, "nothing left swiped");
      assert.equal(await app.run(`location.hash`), hash, "nothing opened");
    } finally {
      await app.close();
    }
  });

// A mouse (desktop, 1440): a row's hover shows its `···` menu and Settle beside it (owner, 2026-12-22); More is a swiped
// row's alone and never shows here.
test("with a mouse a row's hover shows its `···` menu and Settle: no tray More", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    assert.equal(await app.run(`matchMedia('(any-hover: hover)').matches`), true, "a mouse that hovers");
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const list = await app.until(`(() => { const l = (${names}); return l.length >= 3 && l; })()`, 20_000);
    // Reading the names scrolled the column, which puts its own scroll back for a second after a project opens
    // (`RESTORE_FOR_MS`, shell/sidebarScroll.ts): past that the row stands still, and the mouse is moved to where it is.
    await sleep(1_300);
    const ROW = list[0];
    // Aimed once the row has stood still for 200ms, and again only if it moved from under the mouse all the same: the
    // sidebar may still be filling in above the list as it is read (a section's 46px). A row that stood still and shows
    // nothing fails.
    const middle = `(() => { const r = ${rowOf(ROW)}?.querySelector('.row')?.getBoundingClientRect(); return r ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`;
    for (let aim = 1; ; aim++) {
      const b = await app.until(`(() => { const g = ${middle}; const k = JSON.stringify(g); const w = (window.__aim ??= { k: null, t: 0 }); if (w.k !== k) { w.k = k; w.t = performance.now(); } return !!g && performance.now() - w.t >= 200 && g; })()`, 10_000);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x, y: b.y });
      const seen = await app.until(`getComputedStyle(${rowOf(ROW)}.querySelector(':scope > .ra')).display !== 'none'`, 5000).then(() => true, () => false);
      if (seen) break;
      const at = await app.run(middle);
      assert.ok(aim < 4 && J(at) !== J(b), `the row under the mouse shows its actions (aim ${aim}): ${J({ aimed: b, now: at })}`);
      console.log(`step: the row moved from under the mouse, aimed again: ${J({ aimed: b, now: at })}`);
    }
    const tiles = await app.run(shown(rowOf(ROW)));
    assert.deepEqual(tiles.map((t) => t.label), [`More actions for ${ROW}`, `Settle ${ROW}`], J(tiles));
    assert.equal(await app.run(`!!${rowOf(ROW)}.querySelector('.ra .row-more')?.checkVisibility()`), true, "the row's menu on hover");
    assert.equal(await app.run(`getComputedStyle(${rowOf(ROW)}.querySelector('.ra .sw-more')).display`), "none", "no tray More on hover");
    assert.equal(await app.run(`document.querySelectorAll('li[data-sw]').length`), 0);
  } finally {
    await app.close();
  }
});

// ---- The Inbox under a mouse and an iPad's trackpad, its lit rows, and Agent Activity in a narrow pane ----

/** An iPad with a trackpad: its primary pointer, the finger, does not hover; the trackpad beside it does. */
const TRACKPAD = ["--blink-settings=primaryHoverType=1,availableHoverTypes=3,primaryPointerType=2,availablePointerTypes=6"];
/** Pictures of what is measured, into the folder `SETTLE_SHOTS` names (none without it); `clip` in the page's px. */
async function picture(app, name, clip = null, scale = 1) {
  const dir = process.env.SETTLE_SHOTS;
  if (!dir) return;
  mkdirSync(dir, { recursive: true });
  const { data } = await app.send("Page.captureScreenshot", { format: "png", ...(clip ? { clip: { ...clip, scale } } : {}) });
  writeFileSync(resolve(dir, `${name}.png`), Buffer.from(data, "base64"));
}
/** The box round an element, `by` px more on each side, for a picture close up. */
const around = (el, by = 12) => `(() => { const r = (${el}).getBoundingClientRect(); return { x: Math.max(0, r.left - ${by}), y: Math.max(0, r.top - ${by}), width: r.width + ${2 * by}, height: r.height + ${2 * by} }; })()`;
/**
 * The pointer over an element, brought into view. In a thread, a wheel up comes first, as the reader's own scroll does:
 * a thread just opened holds its end every frame until then (follow.ts) and would scroll the element away again. Where
 * it stands is read a frame later, once the scroll has settled.
 */
const pointAt = async (app, el, block = "nearest") => {
  const at = await app.run(`(async () => { const e = ${el}; e.closest('.th .msgs')?.dispatchEvent(new WheelEvent('wheel', { deltaY: -1, bubbles: true })); e.scrollIntoView({ block: ${J(block)}, inline: 'nearest' }); await new Promise((f) => requestAnimationFrame(f)); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
  await sleep(350);
};
const pointAway = async (app) => {
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
  await sleep(300);
};
/** An element's own fill as seen, against what it stands on: the contrast, its words', the page's ground, its shape. */
const fillOf = (el) => `(() => {
  const e = ${el}, cs = getComputedStyle(e), r = e.getBoundingClientRect();
  const cv = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
  const seen = (all) => { cv.fillStyle = '#fff'; cv.fillRect(0, 0, 1, 1); for (const c of all) { cv.fillStyle = c; cv.fillRect(0, 0, 1, 1); } return [...cv.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const under = (x) => { const all = []; for (; x; x = x.parentElement) all.unshift(getComputedStyle(x).backgroundColor); return all; };
  const lum = (c) => { const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m); return Math.round(((x + 0.05) / (y + 0.05)) * 1000) / 1000; };
  const px = (k) => parseFloat(cs[k]) || 0, clip = cs.backgroundClip;
  const inset = (s) => (clip === 'border-box' ? 0 : px('border' + s + 'Width') + (clip === 'content-box' ? px('padding' + s) : 0));
  const face = seen(under(e)), on = seen(under(e.parentElement)), probe = document.createElement('i');
  probe.style.cssText = 'display:none;color:var(--u-text);background-color:var(--u-ground)';
  e.parentElement.append(probe);
  const ink = seen([getComputedStyle(probe).color]), ground = seen([getComputedStyle(probe).backgroundColor]);
  probe.remove();
  return { hover: e.matches(':hover'), face, on, ground, off: ratio(face, on), words: ratio(seen([...under(e), cs.color]), face), lit: String(seen([cs.color])) === String(ink), box: [r.width, r.height].map(Math.round), paint: [r.width - inset('Left') - inset('Right'), r.height - inset('Top') - inset('Bottom')].map(Math.round), capsule: px('borderTopLeftRadius') >= r.height / 2, border: px('borderTopWidth'), shadow: cs.boxShadow, bg: cs.backgroundColor };
})()`;

test("the desktop Inbox under a mouse and the keys: a lit row's Approve stands off it as at rest, never the page's own colour", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const ask = await waitedAsk(app);
    const li = `document.querySelector('.main.akn ul.akrl > li.akr[data-ask-id="${ask.id}"]')`;
    // Its answer's pill: in the row's button, or (where the hub offers the row's menu) a button of its own beside it.
    const chip = `${li}.querySelector(':is(:scope > .ar .rt, .akr-ch-p)')`;
    const over = `(${li}.querySelector('[data-choose]') ?? ${li}.querySelector(':scope > .ar'))`;
    for (const mode of ["ink", "paper"]) {
      await inMode(app, mode);
      await app.run(`__pill.go({ project: ${J(ask.project)}, screen: { kind: "needs" } })`);
      await app.until(`!!${li} && !!${chip}`, 20_000);
      await sleep(600);
      const rest = await app.run(fillOf(chip));
      await pointAt(app, over);
      const hovered = await app.run(fillOf(chip));
      assert.ok(await app.run(`${over}.matches(':hover')`), `${mode}: the pointer is on what lights the pill`);
      await picture(app, `1-desktop-${mode}-inbox-hover`);
      await picture(app, `1-zoom-${mode}-after`, await app.run(around(li, 8)));
      if (process.env.SETTLE_SHOTS) {
        // The same row as it was before: the pill in --u-control.
        await app.run(`(() => { const s = document.createElement('style'); s.id = 'was'; s.textContent = '.bd .akr>.ar:hover .rt.rt{background:var(--u-control)}'; document.head.append(s); return true; })()`);
        await picture(app, `1-zoom-${mode}-before`, await app.run(around(li, 8)));
        console.log(`was ${mode} ${J(await app.run(fillOf(chip)))}`);
        await app.run(`(document.getElementById('was').remove(), true)`);
      }
      await pointAway(app);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      for (let i = 0; i < 12 && !(await app.run(`${li}.classList.contains('cur')`)); i++) {
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "j", code: "KeyJ", windowsVirtualKeyCode: 74, text: "j" });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "j", code: "KeyJ", windowsVirtualKeyCode: 74 });
        await sleep(80);
      }
      assert.ok(await app.run(`${li}.classList.contains('cur')`), "J reaches the row");
      const picked = await app.run(fillOf(chip));
      console.log(`lit pill ${mode} ${J({ rest, hovered, picked })}`);
      for (const [what, m] of [["hovered", hovered], ["picked", picked]]) {
        assert.ok(m.off >= 1.12 && m.off >= rest.off - 0.01, `${mode} ${what}: off its row as at rest: ${J({ rest, m })}`);
        assert.notDeepEqual(m.face, m.ground, `${mode} ${what}: not the page's colour, a hole in the row: ${J(m)}`);
        assert.ok(m.words >= 4.5 && m.capsule && !m.border && m.shadow === "none", `${mode} ${what}: a flat capsule, its word read: ${J(m)}`);
      }
    }
  } finally {
    await app.close();
  }
});

// What stands on a lit row keeps a fill of its own there: a notice's file, and the letter of a project with no icon, once
// were the row's own colour (1.00:1), so the name and the letter floated with nothing round them.
test("the desktop Inbox, a project with no icon: its letter's tile, an answer's pill and a notice's file stand off a hovered, picked, swept and open row", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = madeId(cmd(app.hub, "project.create", { name: "Fieldwork" }));
    const thread = madeId(cmd(app.hub, "thread.create", { project, title: "Site visit", harness: "claude-code" }));
    assert.ok(project && thread, J({ project, thread }));
    const deliverable = registerKept(app.hub, { project, thread, name: "Site visit notes.md", mime: "text/markdown", bytes: Buffer.from("# Site visit notes\n\n- The north gate opens at 08:00\n- Two crates still to be signed for\n- The ramp needs a second coat before Friday\n") });
    cmdAs(app.hub, "ask.raise", { title: "Book the second visit", context: "The crew is free on Friday morning, and the ramp has to be dry by then.", parts: [{ kind: "approve", action: "Book Friday 09:00", does: "Books the crew.", where: "The booking page", undo: "Cancel within a day." }] }, thread);
    const posted = cmdAs(app.hub, "notice.post", { project, thread, text: "The site visit notes are ready\n\nThree things to settle before Friday.", key: "lit-file" }, thread);
    const notice = J(posted).match(/"(ntc_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
    assert.ok(notice, `the notice: ${J(posted)}`);
    const revision = hubRead(app.hub, "deliverables.get", { deliverable })?.deliverable?.head_revision;
    cmd(app.hub, "deliverable.pin", { notice, deliverables: [{ deliverable, ...(revision ? { revision } : {}) }] });
    const asked = `document.querySelector('.main.akn ul.akrl > li.akr[data-ask-id]')`;
    const told = `document.querySelector('.main.akn li.akno[data-notice-id="${notice}"]')`;
    const tile = (li) => `${li}.querySelector(':scope > .ar > .akr-pi .pic.ltr')`;
    const chip = `${asked}.querySelector(':is(:scope > .ar .rt, .akr-ch-p)')`, file = `${told}.querySelector('.akno-att')`;
    const faults = [];
    for (const mode of ["ink", "paper"]) {
      await inMode(app, mode);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.until(`!!${asked} && !!${chip} && !!${told} && !!${file} && !!${tile(asked)} && !!${tile(told)}`, 20_000);
      await sleep(600);
      await pointAway(app);
      const at = { rest: { letter: await app.run(fillOf(tile(asked))), pill: await app.run(fillOf(chip)), file: await app.run(fillOf(file)) } };
      await pointAt(app, `${asked}.querySelector(':scope > .ar')`);
      at.hovered = { letter: await app.run(fillOf(tile(asked))) };
      await picture(app, `7-zoom-${mode}-letter-hovered`, await app.run(around(asked, 8)));
      // The pill lights with the row's button it is in, or under the pointer itself where it is a button of its own.
      await pointAt(app, `(${asked}.querySelector('[data-choose]') ?? ${asked}.querySelector(':scope > .ar'))`);
      at.hovered.pill = await app.run(fillOf(chip));
      await pointAt(app, `${told}.querySelector(':scope > .ar')`);
      at["notice hovered"] = { letter: await app.run(fillOf(tile(told))), file: await app.run(fillOf(file)) };
      await pointAway(app);
      // The keys' cursor, then a sweep's mark (the class alone, as a drag down the ticks gives it).
      for (let i = 0; i < 6 && !(await app.run(`${asked}.classList.contains('cur')`)); i++) {
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "j", code: "KeyJ", windowsVirtualKeyCode: 74, text: "j" });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "j", code: "KeyJ", windowsVirtualKeyCode: 74 });
        await sleep(80);
      }
      assert.ok(await app.run(`${asked}.classList.contains('cur')`), "J reaches the row");
      at.picked = { letter: await app.run(fillOf(tile(asked))), pill: await app.run(fillOf(chip)) };
      await app.run(`(${asked}.classList.remove('cur'), ${asked}.classList.add('swept'), true)`);
      await sleep(300);
      at.swept = { letter: await app.run(fillOf(tile(asked))), pill: await app.run(fillOf(chip)) };
      await app.run(`(${asked}.classList.remove('swept'), true)`);
      // The notice opened beside the list, the pointer off its row.
      await app.run(`(${told}.querySelector(':scope > .ar').click(), true)`);
      await app.until(`!!document.querySelector('.app.ib-on > .main.akv') && ${told}?.classList.contains('akr-op') && !!${file}`, 15_000);
      await pointAway(app);
      await sleep(1500);
      at.open = { letter: await app.run(fillOf(tile(told))), file: await app.run(fillOf(file)) };
      const off = await app.run(`!${told}.matches(':hover')`);
      console.log(`lit row ${mode} ${J(at)}`);
      await picture(app, `7-split-notice-file-${mode}`);
      await picture(app, `7-zoom-${mode}-notice-file-open`, await app.run(around(told, 8)));
      if (!off) faults.push(`${mode}: the pointer is off the open row`);
      for (const [when, parts] of Object.entries(at)) {
        for (const [what, m] of Object.entries(parts)) {
          if (!(m.off >= (when === "rest" ? 1.11 : 1.12) && m.words >= 4.5 && !m.border && m.shadow === "none")) faults.push(`${mode} ${when}, the ${what}: ${J(m)}`);
          // The page's own colour stands far enough off a lit row in Paper to pass the ratio, and is a hole in it.
          if (String(m.face) === String(m.ground)) faults.push(`${mode} ${when}, the ${what} is the page's colour, a hole in the row: ${J(m)}`);
        }
      }
      await app.run(`(document.querySelector('.main.akv .akv-x').click(), true)`);
      await app.until(`!document.querySelector('.app.ib-on')`, 10_000);
    }
    assert.deepEqual(faults, []);
  } finally {
    await app.close();
  }
});

/**
 * A swiped ask's row: its box, Snooze's button and its pill as drawn (`::before`), the clock's and the tick's middles, and
 * how much of Snooze's height a finger reaches (what answers at its middle column, a pixel at a time).
 */
const snoozeNow = (li) => `(() => {
  const l = ${li}, b = [...l.querySelectorAll(':scope > .ra button')].find((x) => x.checkVisibility()), ap = l.querySelector(':scope > .apr');
  const r1 = (n) => Math.round(n * 10) / 10, mid = (e) => { const r = e.getBoundingClientRect(); return r1(r.top + r.height / 2); };
  const row = l.getBoundingClientRect(), r = b.getBoundingClientRect(), p = getComputedStyle(b, '::before'), h = parseFloat(p.height), y = r.top + parseFloat(p.top) + (parseFloat((p.translate.split(' ')[1] ?? '0')) / 100) * h;
  let reach = 0;
  for (let at = Math.ceil(row.top); at < row.bottom; at++) if (b.contains(document.elementFromPoint(r.left + r.width / 2, at))) reach++;
  return { label: b.getAttribute('aria-label'), row: r1(row.height), button: [r1(r.top - row.top), r1(r.height), r1(r.width)], pill: { h: r1(h), over: r1(y - row.top), under: r1(row.bottom - y - h), mid: r1(y + h / 2) }, clock: mid(b.querySelector('svg')), tick: mid(ap.querySelector('svg')), chip: mid(l.querySelector(':is(:scope > .ar .rt, .akr-ch-p)')), reach };
})()`;

// The wide row is 48px, its tick at its middle: Snooze, a tap's 44 from the row's top, once stood 2px over it.
for (const [what, width, height] of [["desktop", 1440, 900], ["a landscape tablet", 1194, 834], ["a portrait tablet", 834, 1194]]) {
  test(`the Inbox on ${what}, a row swiped: Snooze's pill is 36px on the tick's own line, a finger's 44px or more to press`, async (t) => {
    const app = await openAppWithRoom({ width, height, signal: t.signal });
    try {
      await touchOnly(app);
      const ask = await waitedAsk(app);
      const li = `document.querySelector('.main.akn ul.akrl > li.akr[data-ask-id="${ask.id}"]')`;
      for (const mode of ["ink", "paper"]) {
        await inMode(app, mode);
        await app.run(`__pill.go({ project: ${J(ask.project)}, screen: { kind: "needs" } })`);
        await app.until(`!!${li}?.querySelector(':is(:scope > .ar .rt, .akr-ch-p)')`, 20_000);
        await app.run(reveal(li));
        await sleep(600);
        const left = await app.run(`(${li}).getBoundingClientRect().left`);
        await swipeAt(app, li, left + 220, -110);
        const m = await app.run(snoozeNow(li));
        console.log(`snooze ${what} ${mode} ${J(m)}`);
        await picture(app, `9-${width}-${mode}-snooze`);
        await picture(app, `9-zoom-${width}-${mode}-snooze`, await app.run(around(li, 8)));
        const end = await app.run(`(() => { const r = (${li}).getBoundingClientRect(); return { x: r.right - 200, y: r.top - 4, width: 208, height: r.height + 8 }; })()`);
        await picture(app, `9-close-${width}-${mode}-snooze`, end, 3);
        const at = `${what} ${mode}: ${J(m)}`;
        assert.ok(/^Snooze/.test(m.label) && m.pill.h === 36, `36px as drawn, ${at}`);
        assert.ok(Math.abs(m.pill.mid - m.tick) <= 1 && Math.abs(m.clock - m.tick) <= 1, `on the tick's line, ${at}`);
        assert.ok(m.reach >= 44 && m.button[2] >= 44, `a finger's room, ${at}`);
        if (what === "desktop") assert.ok(Math.abs(m.pill.over - m.pill.under) <= 1, `at the row's middle, ${at}`);
        await shutRow(app);
      }
    } finally {
      await app.close();
    }
  });
}

// The same letter on a row under a finger: swiped either way it once kept its tile's resting colour, 1.04:1 on the lit row.
for (const [what, width, height] of [["desktop", 1440, 900], ["tablet", 834, 1194], ["phone", 390, 844]]) {
  test(`the Inbox by finger, a project with no icon: its letter's tile stands off a swiped row, either way, on a ${what === "desktop" ? "desktop's width" : what}, in Ink and Paper; back as it was once shut`, async (t) => {
    const faults = [];
    const app = await openAppWithRoom({ width, height, quiet: true, signal: t.signal });
    try {
      await touchOnly(app);
      const project = madeId(cmd(app.hub, "project.create", { name: "Fieldwork" }));
      const ids = ["Order the ramp's second coat", "Book the second visit", "Hire the crate lift for Friday"].map((title) => {
        const thread = madeId(cmd(app.hub, "thread.create", { project, title: `${title}: plan`, harness: "claude-code" }));
        cmdAs(app.hub, "ask.raise", { title, context: "The crew is free on Friday morning, and the ramp has to be dry by then.", parts: [{ kind: "approve", action: title, does: "Books the crew.", where: "The booking page", undo: "Cancel within a day." }] }, thread);
        return rows(app.hub, "ask").find((a) => a.title === title && a.thread === thread)?.id;
      });
      assert.ok(ids.every(Boolean), J(ids));
      await demoAtRest(app);
      const li = `document.querySelector('.main :is(li.akr, li.mbi-r)[data-ask-id="${ids[1]}"]')`;
      const tile = `${li}?.querySelector(':scope > :is(.ar, .mbi-m) > :is(.akr-pi, .mbi-pi) > .pic.ltr')`;
      for (const mode of ["ink", "paper"]) {
        const at = `${what} ${mode}`;
        await step(at);
        await inMode(app, mode);
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
        await app.until(`!!${tile}`, 20_000);
        await app.run(reveal(li));
        await sleep(800);
        const rest = await app.run(fillOf(tile));
        const b = await app.run(`(() => { const r = (${li}).getBoundingClientRect(); return { left: r.left, width: r.width }; })()`);
        const seen = { rest };
        for (const [way, x, dx] of [["left", b.left + Math.min(220, b.width * 0.6), -110], ["right", b.left + Math.min(220, b.width / 3), 110]]) {
          await swipeAt(app, li, x, dx);
          assert.equal(await app.run(`${li}.dataset.swDir`), way, `${at}: swiped ${way}`);
          const m = (seen[way] = await app.run(fillOf(tile)));
          await picture(app, `8-${what}-${mode}-letter-swiped-${way}`);
          await picture(app, `8-zoom-${what}-${mode}-letter-swiped-${way}`, await app.run(around(li, 8)));
          if (process.env.SETTLE_SHOTS && way === "left") {
            // The same row as it was before: the tile in its resting colour.
            await app.run(`(() => { const s = document.createElement('style'); s.id = 'was'; s.textContent = '.bd .app li[data-sw]>.ar.ar.ar .pic.ltr.ltr,.bd .app li[data-sw]>.mbi-m.mbi-m.mbi-m .pic.ltr.ltr{background:var(--control-g)}'; document.head.append(s); return true; })()`);
            await picture(app, `8-zoom-${what}-${mode}-letter-before`, await app.run(around(li, 8)));
            seen.before = await app.run(fillOf(tile));
            await app.run(`(document.getElementById('was').remove(), true)`);
          }
          if (!(m.off >= 1.12 && m.words >= 4.5 && !m.border && m.shadow === "none")) faults.push(`${at}, swiped ${way}: ${J(m)}`);
          if (String(m.face) === String(m.ground)) faults.push(`${at}, swiped ${way}: the page's colour, a hole in the row: ${J(m)}`);
          await shutRow(app);
        }
        await app.until(`getComputedStyle(${tile}).backgroundColor === ${J(rest.bg)}`, 3000);
        console.log(`swiped letter ${at} ${J(seen)}`);
      }
      assert.ok(ids.every((id) => rows(app.hub, "ask").find((a) => a.id === id)?.state === "open"), "nothing answered");
      assert.deepEqual(faults, []);
    } finally {
      await app.close();
    }
  });
}

// Every kit icon button under an iPad's trackpad: the fill a mouse's hover has, in the circle it paints, its icon bright.
test("an iPad's trackpad over the kit's icon buttons: Find, Dismiss, Approve, Wrap and Copy fill to their own circle and brighten; under a finger alone nothing sticks", async (t) => {
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "inbox_history" });
  const app = await openAppWithRoom({ width: 834, height: 1194, chrome: TRACKPAD, signal: t.signal }).finally(() => {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
  });
  try {
    await app.send("DOM.enable");
    await app.send("CSS.enable");
    const pointers = `['(hover: hover)', '(pointer: coarse)', '(any-hover: hover)', '(any-pointer: fine)'].map((q) => matchMedia(q).matches)`;
    assert.deepEqual(await app.run(pointers), [false, true, true, true], "an iPad with a trackpad");
    const ask = await waitedAsk(app);
    const task = rows(app.hub, "item").find((i) => i.outcome && i.claim?.thread) ?? rows(app.hub, "item").find((i) => (i.past_claims ?? []).length);
    assert.ok(task, "a task a thread has or had: its head has Find");
    const WIKI = "runbooks/trackpad";
    cmd(app.hub, "wiki.write", { project: ask.project, slug: WIKI, title: "Release config", summary: "Where the release reads its channel", body: "# Release config\n\n```ts\nexport const channel = \"redpill\";\n```\n", expected_version: 0, change_summary: "New doc" });
    const thread = madeId(cmd(app.hub, "thread.create", { project: ask.project, title: "Trackpad", harness: "claude-code" }));
    const say = async (text, drawn) => {
      cmd(app.hub, "thread.send", { thread, text });
      await app.until(drawn, 90_000);
    };
    await app.run(`__pill.go({ project: ${J(ask.project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
    await say("Show me the canvas", `!!document.querySelector('.th .cbhd .u-ib.u-copy')`);
    await say("Where does the gateway log the caller's address?", `!!document.querySelector('.th [data-markdown="code-header"] button.u-copy')`);
    const q = (sel) => `document.querySelector(${J(sel)})`;
    const NOTICE = ".main.akn li.akno > .akno-x";
    const SCREENS = [
      { name: "task", go: { project: task.project, screen: { kind: "outcome", id: task.outcome, item: task.id } }, of: [["find", ".tkd > .ih > .tf-open", 32]] },
      { name: "inbox", go: { project: ask.project, screen: { kind: "needs" } }, of: [["approve", `.main.akn li.akr[data-ask-id="${ask.id}"] > .apr`, 32], ["dismiss", NOTICE, 32]] },
      { name: "wiki", go: { project: ask.project, screen: { kind: "wiki", slug: WIKI } }, of: [["wrap", '.wk-md [data-markdown="code-header"] button.u-wrap', 32], ["copy", '.wk-md [data-markdown="code-header"] button.u-copy', 32]] },
      { name: "thread", go: { project: ask.project, screen: { kind: "thread", id: thread } }, of: [["wrap", ".th .cbhd .u-ib.u-wrap", 32], ["copy", ".th .cbhd .u-ib.u-copy", 32], ["reply-wrap", '.th [data-markdown="code-header"] button.u-wrap', 32], ["reply-copy", '.th [data-markdown="code-header"] button.u-copy', 32]] },
    ];
    // Every button is measured before any fault is said, so one never hides the rest.
    const faults = [];
    const hold = (ok, why) => void (ok || faults.push(why));
    for (const mode of ["ink", "paper"]) {
      await inMode(app, mode);
      for (const s of SCREENS) {
        await app.run(`__pill.go(${J(s.go)})`);
        await app.until(s.of.map(([, sel]) => `!!${q(sel)}`).join(" && "), 30_000);
        await sleep(600);
        for (const [what, sel, disc] of s.of) {
          await pointAway(app);
          const rest = await app.run(fillOf(q(sel)));
          // A thread's blocks to its middle: at its top edge one stands under the head that floats there.
          await pointAt(app, q(sel), s.name === "thread" ? "center" : "nearest");
          const m = await app.run(fillOf(q(sel)));
          console.log(`trackpad ${mode} ${s.name} ${what} ${J({ rest, m })}`);
          await picture(app, `2-zoom-${mode}-${s.name}-${what}`, await app.run(around(q(sel), 40)), 2);
          hold(m.hover && m.off >= 1.08, `${mode} ${s.name} ${what}: its fill shows: ${J(m)}`);
          hold(m.lit, `${mode} ${s.name} ${what}: its icon in the text's own colour: ${J(m)}`);
          hold(J([m.box, m.paint]) === J([[44, 44], [disc, disc]]), `${mode} ${s.name} ${what}: a ${disc}px circle in a finger's 44: ${J(m)}`);
          hold(m.shadow === "none", `${mode} ${s.name} ${what}: ${J(m)}`);
          // On a code block the fill steps off the block, never to the page's own colour under it.
          if (/wrap|copy/.test(what)) hold(J(m.face) !== J(m.ground), `${mode} ${s.name} ${what}: not a hole: ${J(m)}`);
          if (s.name === "wiki") hold(J(m.face) === J(mode === "ink" ? [42, 43, 39] : [222, 222, 217]), `${mode} wiki ${what}: the tone a thread's code has: ${J(m)}`);
          if (what === s.of[0][0]) await picture(app, `2-ipad-trackpad-${mode}-${s.name}-${what}`);
        }
      }
      // A session ID's Copy takes the sheet's tone in its pill (a probe of its markup, on the page itself).
      await app.run(`(() => { document.getElementById('sid')?.remove(); const d = document.createElement('div'); d.id = 'sid'; d.style.cssText = 'position:fixed;top:200px;left:300px;z-index:999'; d.innerHTML = '<div class="um-int-session"><code>ab12</code><button type="button" class="u-ib" aria-label="Copy session ID"></button></div>'; document.querySelector('.bd .app').append(d); return true; })()`);
      await pointAt(app, q("#sid .u-ib"));
      const sid = await app.run(fillOf(q("#sid .u-ib")));
      console.log(`trackpad ${mode} session ${J(sid)}`);
      hold(sid.off >= 1.08 && sid.paint[0] === 28 && sid.paint[1] === 28, `${mode} a session ID's Copy: a disc in its pill: ${J(sid)}`);
      await app.run(`(document.getElementById('sid').remove(), true)`);
      // History's filters, against the page's edge: the ink alone.
      await app.run(`__pill.go(${J(SCREENS[1].go)})`);
      await app.until(`!!${q(".main.akn .mh-hist")}`, 20_000);
      await app.run(`(${q(".main.akn .mh-hist")}.click(), true)`);
      await app.until(`!!${q(".main.ih .ih-find > .ih-fb")}`, 20_000);
      await sleep(400);
      await pointAt(app, q(".main.ih .ih-find > .ih-fb"));
      const fb = await app.run(fillOf(q(".main.ih .ih-find > .ih-fb")));
      console.log(`trackpad ${mode} history ${J(fb)}`);
      hold(fb.hover && fb.off === 1 && fb.lit, `${mode} History's filters: ink, no fill at the page's edge: ${J(fb)}`);
    }
    assert.deepEqual(faults, []);
    // A finger alone: a tap's `:hover` that stays behind paints nothing (Find's icon is in the text's own colour at rest).
    await touchOnly(app);
    await pointAway(app);
    await app.run(`__pill.go(${J(SCREENS[0].go)})`);
    await app.until(`!!${q(SCREENS[0].of[0][1])}`, 20_000);
    const { root } = await app.send("DOM.getDocument", { depth: 0 });
    const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: SCREENS[0].of[0][1] });
    await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["hover"] });
    await sleep(300);
    const stuck = await app.run(fillOf(q(SCREENS[0].of[0][1])));
    console.log(`finger alone ${J(stuck)}`);
    assert.ok(stuck.hover && stuck.off === 1, `no fill stuck after a tap: ${J(stuck)}`);
  } finally {
    await app.close();
  }
});

/**
 * In the page: what `go` does at once, the rows it lets go kept closing (`data-sw="close"`, 220 ms, kit/swipeRow.ts)
 * until `shut()`. A busy page draws too few frames in 220 ms to read; the row's own fades still run on their own time.
 */
const keepClosing = `((go) => { const real = window.setTimeout, kept = []; window.setTimeout = (fn, ms, ...args) => (ms === 220 ? kept.push(() => fn(...args)) : real(fn, ms, ...args)); try { go(); } finally { window.setTimeout = real; } return { rows: kept.length, since: performance.now(), shut: () => { for (const f of kept.splice(0)) f(); } }; })`;

test("the tablet Inbox: a row swiped while its neighbour still closes shows no hairline between them, either way round; it fades back once both are shut", async (t) => {
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    await touchOnly(app);
    const ask = await waitedAsk(app);
    await app.run(`__pill.go({ project: ${J(ask.project)}, screen: { kind: "needs" } })`);
    const pair = await app.until(`(() => { const l = [...document.querySelectorAll('.main.akn ul.akrl > li.akr[data-ask-id]:not(.akd-st)')]; const i = l.findIndex((x, n) => x.nextElementSibling === l[n + 1] && [x, l[n + 1]].every((y) => y?.querySelector(':scope > .ra') && getComputedStyle(l[n + 1], '::before').content === '""')); return i < 0 ? null : [l[i].dataset.askId, l[i + 1].dataset.askId]; })()`, 20_000);
    await sleep(600);
    const row = (id) => `document.querySelector('.main.akn li.akr[data-ask-id="${id}"]')`;
    const [over, under] = pair.map(row);
    const line = `getComputedStyle(${under}, '::before').opacity`;
    assert.equal(await app.run(line), "1", "a hairline between them at rest");
    for (const [what, first, then] of [["the one over it closing", over, under], ["the one under it closing", under, over]]) {
      const b = await app.run(`(() => { const r = (${first}).getBoundingClientRect(); return { left: r.left }; })()`);
      await swipeAt(app, first, b.left + 220, -110);
      // The next row taken up at once, each frame read until the first has shut: its .22s, and four frames at least.
      const { rows: closingRows, seen: frames } = await app.run(`(async () => {
        const a = ${first}, l = ${then}, r = l.getBoundingClientRect(), y = r.top + r.height / 2, x = r.left + 220, seen = [];
        const at = (type, px) => l.querySelector(':scope > .ar').dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 77, pointerType: 'touch', isPrimary: true, clientX: px, clientY: y }));
        const read = async () => { await new Promise((f) => requestAnimationFrame(f)); seen.push([a.dataset.sw ?? null, l.dataset.sw ?? null, ${line}]); };
        const kept = ${keepClosing}(() => { at('pointerdown', x); at('pointermove', x - 14); at('pointermove', x - 40); });
        while (seen.length < 4 || performance.now() - kept.since < 220) await read();
        kept.shut();
        await read();
        window.__up = () => { at('pointermove', x - 4); at('pointerup', x - 4); return true; };
        return { rows: kept.rows, seen };
      })()`);
      console.log(`hairline, ${what}: ${J(frames)}`);
      if (what.startsWith("the one over")) await picture(app, "4-tablet-hairline-while-neighbour-closed", await app.run(around(then, 60)));
      assert.equal(closingRows, 1, `${what}: the first row's close kept (kit/swipeRow.ts closes in 220 ms)`);
      const both = frames.filter(([a, l]) => a === "close" && l === "move");
      assert.ok(both.length >= 3, `${what}: read while one closes under the other's swipe: ${J(frames)}`);
      assert.ok(frames.every(([, l, o]) => l !== "move" || o === "0"), `${what}: no hairline along the lit row: ${J(frames)}`);
      await app.run(`window.__up()`);
      await app.until(`!document.querySelector('li[data-sw]')`, 3000);
      await app.until(`${line} === '1'`, 3000);
      // Both let go, one just after the other: neither is lit, so the line comes back as they close, not after.
      await swipeAt(app, first, b.left + 220, -110);
      const { rows: letGo, delay, seen: closing } = await app.run(`(async () => {
        const a = ${first}, l = ${then}, r = l.getBoundingClientRect(), y = r.top + r.height / 2, x = r.left + 220, seen = [];
        const at = (type, px) => l.querySelector(':scope > .ar').dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 78, pointerType: 'touch', isPrimary: true, clientX: px, clientY: y }));
        const read = async () => { await new Promise((f) => requestAnimationFrame(f)); seen.push([a.dataset.sw ?? null, l.dataset.sw ?? null, ${line}]); };
        const one = ${keepClosing}(() => { at('pointerdown', x); at('pointermove', x - 14); at('pointermove', x - 40); });
        await new Promise((f) => requestAnimationFrame(f));
        const two = ${keepClosing}(() => { at('pointermove', x - 4); at('pointerup', x - 4); });
        const delay = getComputedStyle(${under}, '::before').transitionDelay;
        // Both kept closing for their .22s and until the line is seen on its way, 40 frames at most.
        while (seen.length < 40 && (seen.length < 4 || performance.now() - two.since < 220 || !(Number(seen.at(-1)[2]) > 0))) await read();
        one.shut(); two.shut();
        await read();
        return { rows: one.rows + two.rows, delay, seen };
      })()`);
      console.log(`hairline, both closing, ${what}: ${J(closing)}`);
      assert.equal(letGo, 2, `${what}: both rows' closes kept (kit/swipeRow.ts closes in 220 ms)`);
      assert.equal(delay, "0s", `${what}: the line starts back as the rows are let go`);
      const shut = closing.filter(([a, l]) => a === "close" && l === "close");
      assert.ok(shut.length >= 3 && Number(shut.at(-1)[2]) > 0, `${what}: the line fades back while both close: ${J(closing)}`);
      await app.until(`!document.querySelector('li[data-sw]') && ${line} === '1'`, 3000);
    }
  } finally {
    await app.close();
  }
});

for (const [what, width, height] of [["phone", 390, 844], ["tablet", 834, 1194]]) {
  test(`Agent Activity in Paper on a ${what}, a row swiped left: its title from the start edge, clear of the tray, the pills drawn on Paper's own ground`, async (t) => {
    const app = await openAppWithRoom({ width, height, quiet: true, signal: t.signal });
    try {
      await touchOnly(app);
      const project = app.world.projects[0];
      const TITLE = "Quarterly review of the release checklist and the nightly rebuild";
      // A thread of the test's own, its one turn told and the demo at rest: no row changes place under the finger.
      const id = ownAgentThread(app, project, TITLE);
      const thread = () => rows(app.hub, "thread").find((t) => t.id === id);
      cmd(app.hub, "thread.send", { thread: id, text: "Go through the checklist." });
      await waitFor("its turn told", () => thread()?.last_turn && !thread().turn && thread().state !== "running" && thread().state !== "queued", 60_000);
      await demoAtRest(app);
      await inMode(app, "paper");
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "agent-discussions" } })`);
      const li = `document.querySelector('.main.ags li.ags-r2[data-id="${id}"]')`;
      await app.until(`${li}?.querySelector('.ags-t')?.textContent === ${J(TITLE)} && !!${li}.querySelector('.ags-at')`, 40_000);
      await app.run(reveal(li));
      await sleep(1200);
      const now = activityNow(li, false);
      const rest = await app.run(now);
      const b = await app.run(`(() => { const r = (${li}).getBoundingClientRect(); return { right: r.right }; })()`);
      await swipeAt(app, li, b.right - 160, -150);
      const open = await app.run(now);
      const { ground, on } = await app.run(fillOf(`${li}.querySelector('.ags-t')`));
      console.log(`agents paper ${what} ${J({ rest, open, ground, on })}`);
      await picture(app, `6-${what}-paper-ltr-agents-open`);
      assert.deepEqual(ground, [244, 244, 241], "Paper's ground, the frame's own");
      assert.ok(on.every((c) => c > 200), `the lit row is Paper's too: ${J(on)}`);
      assert.ok(Math.abs(open.start - rest.start) <= 1 && open.w >= 120 && open.clear >= 4 && open.wordShown && open.wordClear >= 4 && open.h === rest.h, J({ rest, open }));
    } finally {
      await app.close();
    }
  });
}

// An iPad's Split View with the sidebar beside a list under 305px: the open tray left the title nothing, and Pin and the
// state word stood under More. A wider window's pane keeps the word, Pin alone giving way; an iPad's in portrait both.
test("Agent Activity in an iPad's Split View, a row swiped open: no Pin or word under More, its title read; Pin back once shut", async (t) => {
  const app = await openAppWithRoom({ width: 601, height: 1194, quiet: true, signal: t.signal });
  try {
    await touchOnly(app);
    const project = app.world.projects[0];
    const TITLE = "Quarterly review of the release checklist and the nightly rebuild";
    // A thread of the test's own, its one turn told and the demo at rest: no row changes place or state under the finger,
    // so whatever changes on this one is the swipe's doing.
    const id = ownAgentThread(app, project, TITLE);
    const thread = () => rows(app.hub, "thread").find((t) => t.id === id);
    cmd(app.hub, "thread.send", { thread: id, text: "Go through the checklist." });
    await waitFor("its turn told", () => thread()?.last_turn && !thread().turn && thread().state !== "running" && thread().state !== "queued", 60_000);
    await demoAtRest(app);
    const { state } = thread();
    const li = `document.querySelector('.main.ags li.ags-r2[data-id="${id}"]')`;
    for (const [width, mode, dir] of [[601, "ink", "ltr"], [601, "paper", "ltr"], [601, "ink", "rtl"], [680, "ink", "ltr"]]) {
      const rtl = dir === "rtl", way = rtl ? 1 : -1, at = `${width} ${mode} ${dir}`;
      await step(at);
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 1194, deviceScaleFactor: 0, mobile: false });
      await inMode(app, mode);
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "agent-discussions" } })`);
      await app.until(`${li}?.querySelector('.ags-t')?.textContent === ${J(TITLE)}`, 40_000);
      await app.run(reveal(li));
      await sleep(1200);
      const now = activityNow(li, rtl);
      const b = await app.run(`(() => { const r = (${li}).getBoundingClientRect(); return { left: r.left, right: r.right, width: r.width }; })()`);
      const from = (px) => (rtl ? b.left + px : b.right - px);
      const rest = await app.run(now);
      await swipeAt(app, li, from(100), way * 110);
      const open = await app.run(now);
      const over = await app.run(`(() => { const l = ${li}, hit = (a, c) => a.left < c.right - 0.5 && c.left < a.right - 0.5; const pills = [...l.querySelectorAll(':scope > .ra button')].filter((e) => e.checkVisibility()).map((e) => e.getBoundingClientRect()); return [...l.querySelectorAll(':scope > .ags-pin, :scope > .ags-w, .ags-t')].filter((e) => e.checkVisibility() && pills.some((p) => hit(e.getBoundingClientRect(), p))).map((e) => e.className); })()`);
      console.log(`split view ${at} ${J({ rest, open, over })}`);
      await picture(app, `5-ipad-splitview-${width}-${mode}-${dir}-agents-open`);
      if (width === 601) assert.ok(rest.list < 305, `a list under 305px: ${J(rest)}`);
      assert.ok(rest.pin && rest.at && rest.word !== "Settled", `Pin, a time and an open thread's word at rest: ${J(rest)}`);
      assert.deepEqual(over, [], `${at}: nothing under the pills`);
      assert.ok(!open.pin && open.w >= 100 && open.clear >= 4, `${at}: the title read, clear of More: ${J(open)}`);
      assert.equal(open.wordShown, width !== 601, `${at}: the state word: ${J(open)}`);
      assert.ok(Math.abs(open.start - rest.start) <= 1 && open.h === rest.h && open.row === rest.row, `${at}: where it stood: ${J({ rest, open })}`);
      await shutRow(app);
      const finger = await swipeAt(app, li, from(6), way * Math.round(b.width - 10), { hold: true });
      await app.until(`${li}?.dataset.swFull !== undefined`, 3000);
      const full = await app.run(now);
      await finger.back(way * 14);
      await finger.lift();
      await app.until(`!document.querySelector('li[data-sw]')`, 3000);
      const back = await app.run(now);
      console.log(`split view ${at} full ${J({ full, back })}`);
      assert.ok(!full.pin && !full.wordShown && !full.at && full.row === rest.row, `${at}: held long, the title alone: ${J(full)}`);
      // Time for a settle to reach the hub, were the long swipe not taken back.
      await sleep(400);
      assert.equal(thread()?.state, state, `${at}: nothing settled`);
      assert.ok(back.pin && back.wordShown && back.word === rest.word && back.w === rest.w, `${at}: shut, as it was: ${J({ rest, back })}`);
    }
  } finally {
    await app.close();
  }
});
