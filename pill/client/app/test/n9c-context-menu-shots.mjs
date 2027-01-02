// Screenshots of Wave N9c's context menus, for a look, in Dark (ink) and Light (paper):
//   Desktop 1440x900 (a mouse): a thread's right-click menu with Snooze's times open beside it (the workspace
//   auto-settling, the thread kept out: Don't auto settle ticked; Copy link and Copy ID); a file's; a message's; an
//   entity chip's.
//   Tablet 834x1194 and Phone 390x844 (a finger): a thread held at the top of the list (its preview on the row's own
//   spot over the blurred page, its menu below) and one at the foot (its menu above), Snooze's times in the menu's
//   place there; on the phone (its notch and home indicator said as an iPhone's) a middle row, the one that has to move,
//   and a file held too. Each phone row has its list as it stood just before (`-before`), to lay beside.
//   Tablet on its side 1194x834 (a finger): a sidebar row at the top and at the foot of the list, before and held, its
//   card and menu from the row's own leading edge.
//   A phone on its side, a project held by the window's top and by its foot: its keyboard up (667x220), the card's counts
//   given up for the menu; shorter still (160), its chips too, its name whole; shorter than both need (140), the menu
//   over the card; the keyboard gone (375), the chips and the counts back. A reference held by its foot too (220, and 160,
//   where its ID goes as the chips do).
//   A menu taller than its window: a reference held on a phone on its side (863x307), and a thread's menu with Snooze's
//   times open in a short window with a mouse (1100x280), each at its top, half way down and at its foot: rounded corners
//   whole, no bar, a fade where there is more.
//   Motion (Phone, Dark): a top, a middle and a bottom row held, Snooze and Back, as context-menu-motion.mp4 (ffmpeg).
// facts.json says of each: the side the menu took, where the held thing stood and its preview stands (`deltaY`, 0 for a
// row), the 10px between the two, how far the preview is from where it should stand across (`offX`: the held thing's
// leading edge where that is narrower, else its middle), and that all of it is inside the window.
// sheet-<screen>.png: each screen's shots side by side, named.
//   node test/n9c-context-menu-shots.mjs [out dir]     (a release pill-hub built, CHROME set)
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { seedTextDeliverable } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
// A year: auto-settle on (Don't auto settle offered), but no seeded thread is quiet that long.
const YEAR = 365 * 86_400_000;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const out = process.argv[2] ?? "/tmp/n9c-shots";
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const facts = [];
let failed = 0;

// Where to press, as the tests pick it: kept the same as n9c-context-menu.test.mjs's (its test checks the two match).
/** Frames a point must stand still for before it is pressed. */
const STILL_FRAMES = 10;
/**
 * Where to press on `expr`: the point `find` (a page function's source: the element to `{ on, x, y }`, or null) gives
 * for it, once the same thing stood on screen at the same point for STILL_FRAMES frames; brought into view whenever it
 * is not. The app moves a scroll the test makes: a list just shown is put back where it was every frame for a second
 * (shell/sidebarScroll.ts), a thread still opening at its foot (thread/follow.ts), so a point read once may be another
 * row's by the press. One that never stands still fails here, saying where it was, never a press on something else.
 */
async function stillPoint(app, expr, find, what) {
  const got = await app.run(`new Promise((done) => {
    const find = ${find};
    const end = performance.now() + 10_000;
    let last = null, still = 0;
    const look = () => {
      const e = ${expr};
      const now = e ? find(e) : null;
      still = now && last && now.on === last.on && now.x === last.x && now.y === last.y ? still + 1 : 0;
      last = now;
      if (still >= ${STILL_FRAMES}) return done({ x: now.x, y: now.y });
      if (performance.now() > end) {
        const r = e?.getBoundingClientRect();
        return done({ lost: { point: now && { x: now.x, y: now.y }, box: r ? [r.left, r.top, r.right, r.bottom].map(Math.round) : null, vw: innerWidth, vh: innerHeight } });
      }
      if (e && !now) e.scrollIntoView({ block: "center" });
      requestAnimationFrame(look);
    };
    look();
  })`);
  if (got.lost) assert.fail(`${what} never stood still on screen: ${J(got.lost)}`);
  return got;
}

/** The middle of an element (80px in at most), with the element itself, or something in it, under the point. */
const centre = (app, expr) =>
  stillPoint(app, expr, `(e) => {
    const r = e.getBoundingClientRect();
    const x = Math.round(r.left + Math.min(r.width / 2, 80)), y = Math.round(r.top + r.height / 2);
    const at = document.elementFromPoint(x, y);
    return at && e.contains(at) ? { on: e, x, y } : null;
  }`, expr);

/** A point on a message's own words: never a link, code, a chip or a time (the browser's menu wins there). */
const textAt = (app, scope) =>
  stillPoint(app, scope, `(root) => {
    const bad = "a, code, pre, button, time, .txs, .sr, [data-entity], [aria-hidden=true], input, textarea, [contenteditable]";
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let n = w.nextNode(); n; n = w.nextNode()) {
      const s = n.textContent.search(/\\S/);
      if (s < 0 || n.textContent.trim().length < 4 || n.parentElement.closest(bad)) continue;
      const r = document.createRange();
      r.setStart(n, s);
      r.setEnd(n, Math.min(n.length, s + 3));
      const b = r.getBoundingClientRect();
      if (!b.width || !b.height) continue;
      const x = Math.round(b.left + b.width / 2), y = Math.round(b.top + b.height / 2);
      const at = document.elementFromPoint(x, y);
      if (at && root.contains(at) && !at.closest(bad)) return { on: n, x, y };
    }
    return null;
  }`, "the message's words");
/**
 * M3: whether a right click that opened no menu may be tried once more at a fresh point. Only a layout shift between
 * the point picked and the press is: nothing of the five under it (`no target`), or the browser's own menu for where it
 * landed (a field or code, `native`; a link, `link`), with nothing of the person's (Shift, selected words, a handler
 * that took it). Any other miss is the product's: the test fails on it, never retries past it. Kept the same as
 * n9c-context-menu.test.mjs's (its test checks the two match).
 */
function retryableMiss(why) {
  if (why === "no target") return true;
  const m = /^browser's: [a-z]+ (\{.*\})$/.exec(String(why ?? ""));
  if (!m) return false;
  let f;
  try {
    f = JSON.parse(m[1]);
  } catch {
    return false;
  }
  return f.shift === false && f.selected === false && f.taken === false && (f.native === true || f.link === true);
}
async function rightClick(app, x, y) {
  await app.run(`(window.__cm = 0, window.__cmOff?.(), (() => { const on = () => window.__cm++; document.addEventListener('contextmenu', on, true); window.__cmOff = () => document.removeEventListener('contextmenu', on, true); })(), true)`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "right", buttons: 2, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "right", buttons: 0, clickCount: 1 });
  await wait(120);
  if (!(await app.run(`window.__cm`))) await app.run(`document.elementFromPoint(${x}, ${y}).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, composed: true, clientX: ${x}, clientY: ${y}, button: 2 }))`);
  await app.until(`!!document.querySelector('.cxm[data-placed]')`, 5000).catch(async (e) => {
    const seen = await app.run(`(() => { const e = document.elementFromPoint(${x}, ${y}); return { at: [${x}, ${y}], tag: e?.tagName, cls: String(e?.className ?? "").slice(0, 80), why: __pillContextMenu.why(), sent: window.__cm, screen: location.hash }; })()`);
    throw new Error(`${e.message}; ${JSON.stringify(seen)}`);
  });
  await wait(260);
}
const touch = (app, type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
/** Threads enough to fill a list past the window's foot, all of them shown (Show more), named as people name them. */
const TITLES = ["Refund flow copy", "Nightly backup check", "Invoice export to CSV", "Search ranking tweaks", "Onboarding email draft", "Rate limits for the API", "Dark mode for receipts", "Slow query on orders", "Release notes for March", "Webhook retry policy", "Team page photos", "Currency rounding", "Password reset wording", "Audit log filters", "Mobile checkout spacing", "Import from Trello", "Status page incidents", "Usage report by team", "Cookie banner review", "Archive old branches", "Pricing table on tablet", "Keyboard shortcuts list"];
async function fillList(app, project) {
  for (const title of TITLES) cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  await app.until(`(() => { const b = document.querySelector('.col section[aria-label="Discussions"] [data-more-toggle=expand]'); if (b) b.click(); return document.querySelectorAll('.col li.trw[data-row-id]').length >= 16; })()`, 20_000);
}
/** Where the held thing stood as its menu opened, read in that frame (the menu's state is written a turn after the haptic). */
const watchAnchor = (app) => app.run(`(window.addEventListener('pill:context-menu-haptic', () => requestAnimationFrame(() => { const t = __pillContextMenu.state()?.target; const e = !t ? null : t.kind === 'thread' ? document.querySelector(\`.col li.trw[data-row-id="\${t.id}"]\`) : t.kind === 'deliverable' ? document.querySelector(\`[data-deliverable="\${t.id}"]\`) : window.__heldEl ?? null; const r = e?.getBoundingClientRect(); window.__anchor = r ? { top: r.top, height: r.height, left: r.left, width: r.width } : null; })), true)`);
/** An iPhone's notch and home indicator (390x844). */
const NOTCH = { insets: { top: 47, topMax: 47, bottom: 34, bottomMax: 34 } };
/** The menu's and its preview's heights, from one held and let go: what decides which rows have room on neither side. */
async function middleOf(app) {
  await holdAt(app, await edgeRow(app, "top"));
  const h = await app.run(`({ pv: document.querySelector('.cxm-pv').offsetHeight, menu: document.querySelector('.cxm').offsetHeight })`);
  await closeMenu(app);
  await wait(950);
  const { top, bottom } = NOTCH.insets;
  // The lowest a card can stand with its menu below, and the highest with it above: half way, a row moves the furthest.
  return Math.round((844 - 8 - bottom - h.pv - 10 - h.menu + (8 + top + h.menu + 10)) / 2);
}
/**
 * The first or last row of the list all in view with nothing over it (the phone's dock), the discussions filling the
 * column. `middle`: the list set so that a row stands just there, and `middle` that row.
 */
async function edgeRow(app, which, middle = null) {
  // A list just shown puts its scroll back for a second (sidebarScroll.ts): past that, it stands still.
  await wait(1300);
  await app.run(`(() => { const c = document.querySelector('.col'), li = c.querySelector('section[aria-label="Discussions"] li.trw[data-row-id]'); c.scrollTop += li.getBoundingClientRect().top - c.getBoundingClientRect().top - 56;
    const mid = ${middle}; if (mid === null) return true;
    const tops = [...c.querySelectorAll('section[aria-label="Discussions"] li.trw[data-row-id]')].map((e) => e.getBoundingClientRect().top - mid).sort((a, b) => Math.abs(a) - Math.abs(b));
    c.scrollTop += tops[0]; return true; })()`);
  await wait(300);
  const at = await app.run(`(() => {
    const clear = [...document.querySelectorAll('.col li.trw[data-row-id]')].map((li) => ({ li, r: li.getBoundingClientRect() }))
      .filter(({ li, r }) => r.height > 0 && r.top >= 0 && r.bottom <= innerHeight && [r.top + 3, r.top + r.height / 2, r.bottom - 3].every((y) => li.contains(document.elementFromPoint(r.left + 80, y))))
      .sort((a, b) => a.r.top - b.r.top);
    const it = ${which === "top" ? "clear[0]" : which === "middle" ? `clear.toSorted((a, b) => Math.abs(a.r.top - ${middle}) - Math.abs(b.r.top - ${middle}))[0]` : "clear.at(-1)"};
    return it ? { x: Math.round(it.r.left + 80), y: Math.round(it.r.top + it.r.height / 2), top: it.r.top } : null;
  })()`);
  if (!at) throw new Error(`no row in view at the list's ${which}`);
  return at;
}
/**
 * A row held at the top or the foot of the list, its preview expected on its spot and its menu on `side`. With
 * `before` (always with `middle`), the list just before it too (`-before`); the middle row itself is expected to have
 * moved.
 */
async function rowShot(app, name, which, side, middle = null, before = middle !== null) {
  const at = await edgeRow(app, which, middle);
  if (before) {
    await app.shot(`${out}/${name.replace(/-hold$/, "-before")}.png`);
    console.log(`shot ${name.replace(/-hold$/, "-before")}.png`);
  }
  await holdAt(app, at);
  await shot(app, name, which === "middle" ? { moved: true, was: at.top } : { side, inPlace: true, was: at.top });
}
/** Snooze's times in the menu's place: the preview where it was. */
async function snoozeShot(app, name, side) {
  await app.run(`document.querySelector('.cxm-i[data-id=snooze]').click()`);
  await app.until(`!!document.querySelector('.cxm .cxm-back')`, 5000);
  await wait(200);
  await shot(app, name, { side, inPlace: true });
}
async function hold(app, expr) {
  const at = await centre(app, expr);
  await wait(250);
  await holdAt(app, at, expr);
}
async function holdAt(app, at, expr = "null") {
  await app.run(`(window.__anchor = null, true)`);
  await touch(app, "touchStart", at.x, at.y);
  await wait(560);
  await touch(app, "touchEnd");
  await app.until(`!!document.querySelector('.cxm-touch .cxm[data-placed]')`, 5000).catch(async (e) => {
    // What was under the finger, and why no menu opened: a failure says so.
    const seen = await app.run(`(() => { const e = document.elementFromPoint(${at.x}, ${at.y}); const t = (${expr}); return { at: [${at.x}, ${at.y}], tag: e?.tagName, cls: String(e?.className ?? "").slice(0, 80), inTarget: !!t?.contains(e), target: t ? { cls: String(t.className).slice(0, 60), sw: t.closest('[data-sw]')?.dataset.sw ?? null, editing: !!t.closest('[data-editing]') } : null, why: __pillContextMenu.why(), state: __pillContextMenu.state(), screen: location.hash }; })()`);
    throw new Error(`${e.message}; ${JSON.stringify(seen)}`);
  });
  await wait(450);
}
async function closeMenu(app) {
  await app.run(`__pillContextMenu.close()`);
  await wait(200);
}
/**
 * What a shot shows, measured: the menu inside the window, its rows' heights, the preview 10px clear of it on the side
 * it took, and how far the preview is from the held thing's spot. `want`: the side expected, and the spot kept; `short`,
 * a window where the menu scrolls; `overlaps`, one too short for both, the menu over the card; `gap`, the least room
 * between the two where the menu's own least height takes some of the 10px; `chips` and `id`, whether the card's are shown.
 */
async function measure(app, name, want = {}) {
  const f = await app.run(`(() => {
    const m = document.querySelector('.cxm:not(.cxm-sub)'), sub = document.querySelector('.cxm-sub'), pv = document.querySelector('.cxm-pv');
    const r = m.getBoundingClientRect(), p = pv?.getBoundingClientRect();
    const all = p ? { left: Math.min(r.left, p.left), top: Math.min(r.top, p.top), right: Math.max(r.right, p.right), bottom: Math.max(r.bottom, p.bottom) } : r;
    const side = document.querySelector('.cxm-layer:not([data-u-leave])').dataset.side ?? null;
    const px = (n) => Math.round(n * 10) / 10;
    // Inside the window's own insets too (a notch, a home indicator), as the layer is padded by them.
    const pad = getComputedStyle(document.querySelector('.cxm-layer:not([data-u-leave])')), inset = (k) => 8 + (parseFloat(pad[k]) || 0);
    // Across: from the held thing's leading edge where it is narrower than the card, else on its middle, held inside.
    const a = window.__anchor, lo = inset('paddingLeft'), hi = innerWidth - inset('paddingRight') - (p?.width ?? 0);
    const across = p && a ? Math.max(lo, Math.min(hi, a.width < p.width ? a.left : a.left + a.width / 2 - p.width / 2)) : null;
    // Every row of the menu on screen now, whole or in part: what is under its middle, the card made to take a press for
    // the look (it never does), so a card over the menu would be found there.
    if (pv) pv.style.pointerEvents = 'auto';
    const covered = [...m.querySelectorAll('.cxm-i')].filter((b) => { const q = b.getBoundingClientRect(), y = (Math.max(q.top, r.top) + Math.min(q.bottom, r.bottom)) / 2; return Math.min(q.bottom, r.bottom) - Math.max(q.top, r.top) > 8 && !m.contains(document.elementFromPoint(q.left + q.width / 2, y)); }).map((b) => b.dataset.id);
    if (pv) pv.style.pointerEvents = '';
    return { side, overlaps: document.querySelector('.cxm-layer:not([data-u-leave])').dataset.overlap === '', covered, offX: across === null ? null : px(p.left - across), startsAt: p ? parseFloat(document.querySelector('.cxm-layer:not([data-u-leave])').style.getPropertyValue('--cxm-dy')) || 0 : null, anchorTop: p && window.__anchor ? px(window.__anchor.top) : null, previewTop: p ? px(p.top) : null, deltaY: p && window.__anchor ? px(p.top - window.__anchor.top) : null,
      rows: [...m.querySelectorAll('.cxm-i')].map((b) => [b.dataset.id, Math.round(b.getBoundingClientRect().height)]),
      inside: all.left >= inset('paddingLeft') && all.top >= inset('paddingTop') && all.right <= innerWidth - inset('paddingRight') && all.bottom <= innerHeight - inset('paddingBottom'),
      sub: sub ? [...sub.querySelectorAll('.cxm-i')].map((b) => b.textContent.trim()) : null,
      checked: [...m.querySelectorAll('.cxm-i[aria-checked]')].map((b) => [b.dataset.id, b.getAttribute('aria-checked'), !!b.querySelector('.cxm-chk')]),
      chips: pv ? pv.querySelector('.cxm-pv-h').offsetHeight > 0 : null,
      id: pv?.querySelector('.cxm-id') ? pv.querySelector('.cxm-id').offsetHeight > 0 : null,
      counts: pv?.querySelector('.cxm-pv-n') ? pv.querySelector('.cxm-pv-n').offsetHeight > 0 : null,
      preview: pv ? { gap: px(side === 'above' ? p.top - r.bottom : r.top - p.bottom), words: pv.textContent } : null,
      scrolls: (({ scrollHeight, clientHeight }) => scrollHeight > clientHeight)(m.querySelector(':scope > .cxm-rows')),
      dot: document.querySelector('.cxm-layer').textContent.includes('\\u00b7') };
  })()`);
  const wrong = [
    !f.inside && "outside the window",
    f.dot && "a dot",
    f.scrolls && !want.short && "scrolls",
    f.preview && !want.overlaps && !(f.preview.gap >= (want.gap ?? 10) - 1 && f.preview.gap <= 11) && `not ${want.gap ?? 10}px clear`,
    want.chips !== undefined && f.chips !== want.chips && `the card's chips ${f.chips ? "" : "not "}shown`,
    want.id !== undefined && f.id !== want.id && `the card's ID ${f.id === null ? "never came" : f.id ? "shown" : "not shown"}`,
    f.overlaps !== !!want.overlaps && `the menu ${f.overlaps ? "" : "not "}marked over the card`,
    want.counts !== undefined && f.counts !== want.counts && `the card's counts ${f.counts === null ? "never came" : f.counts ? "shown" : "not shown"}`,
    f.covered.length && `rows under the card: ${f.covered.join(", ")}`,
    f.offX !== null && Math.abs(f.offX) > 1 && "not from the held thing's leading edge, nor on its middle",
    want.side && f.side !== want.side && `its menu not ${want.side}`,
    want.inPlace && !(f.deltaY !== null && Math.abs(f.deltaY) <= 2) && "moved off its spot",
    want.moved && !(f.deltaY !== null && Math.abs(f.deltaY) > 2 && Math.abs(f.deltaY + f.startsAt) <= 1) && "a middle row that did not move, or not from its own spot",
    want.was !== undefined && !(f.anchorTop !== null && Math.abs(f.anchorTop - want.was) <= 1) && "the list moved between before and held",
  ].filter(Boolean);
  facts.push({ shot: name, ...f, wrong });
  if (wrong.length) failed++;
}
/** Nothing of an open menu still on its way in, and two frames drawn since: a busy machine may draw none of it for half a second. */
async function atRest(app) {
  await app.until(`(() => { const l = document.querySelector('.cxm-layer:not([data-u-leave])'); return !l || (!l.querySelector('.cxm:not([data-placed])') && l.getAnimations({ subtree: true }).every((a) => a.timeline !== document.timeline || a.playState !== 'running' || a.effect.getComputedTiming().endTime === Infinity)); })()`, 10_000);
  await app.run(`new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))))`);
}
async function shot(app, name, want) {
  await atRest(app);
  await measure(app, name, want);
  await app.shot(`${out}/${name}.png`);
  console.log(`shot ${name}.png`);
}
async function navigate(app, mode, hash) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && typeof __pillContextMenu === 'object' && !!document.querySelector('.col, .th')`, 30_000);
  await wait(900);
}
async function byTouch(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
}

const ROW = `document.querySelector('.col li.trw[data-row-id]')`;

/** The sidebar at its top, past the second a list just shown puts its own scroll back (sidebarScroll.ts). */
async function sideTop(app) {
  await wait(1300);
  await app.run(`(document.querySelector('.col').scrollTop = 0, true)`);
  await wait(200);
}
/** The middle of an element where it stands, never scrolled to. */
const spotOn = (app, expr) => app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: Math.round(r.left + Math.min(r.width / 2, 90)), y: Math.round(r.top + r.height / 2) }; })()`);
/** The seeded discussion's answer told to its end: the same words at the same place, Dark and Light. */
async function told(app, id) {
  await app.until(`((r) => !!r?.last_turn && !r.turn && r.state !== 'running' && r.state !== 'queued')(__pill.the().row('thread', ${J(id)}))`, 90_000);
  await app.until(`!!document.querySelector('.th article.ag[data-k] .txb')`, 20_000);
  await wait(1200);
}

async function desktop(mode) {
  const app = await openApp({ width: 1440, height: 900, hover: true });
  await app.listen();
  try {
    const project = app.world.projects[0];
    const seeded = seedTextDeliverable(app.hub, { title: "Draft the launch plan", name: "Launch plan.md", mime: "text/markdown", text: "# Launch plan\n\n- Context menus on every row\n- A held finger's preview\n- Snooze from the menu\n" });
    const disc = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
    // A thread's menu, Snooze's times open beside it: a discussion kept out of auto-settle, its toggle ticked.
    cmd(app.hub, "workspace.set_auto_settle", { after_ms: YEAR });
    const kept = madeId(cmd(app.hub, "thread.create", { project, title: "Ship the context menus", harness: "claude-code" }));
    cmd(app.hub, "thread.set_auto_settle", { thread: kept, auto_settle: false });
    await navigate(app, mode, `#/p/${project}/`);
    await app.until(`document.querySelectorAll('.col li.trw[data-row-id]').length >= 3 && __pill.the().row('thread', ${J(kept)})?.no_auto_settle === true`, 20_000);
    await sideTop(app);
    let at = await spotOn(app, `document.querySelector('.col li.trw[data-row-id="${kept}"]')`);
    await rightClick(app, at.x, at.y);
    const sn = await app.run(`(() => { const b = document.querySelector('.cxm-i[data-id=snooze]'); if (!b) return null; const r = b.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
    if (sn) {
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: sn.x, y: sn.y });
      await app.until(`!!document.querySelector('.cxm-sub[data-placed]')`, 5000);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: sn.x + 140, y: sn.y + 2 });
      await wait(300);
    }
    await shot(app, `desktop-${mode}-thread-snooze`);
    await closeMenu(app);
    // A project's menu, from the rail.
    at = await centre(app, `document.querySelector('.rail button[data-project]')`);
    await rightClick(app, at.x, at.y);
    await shot(app, `desktop-${mode}-project`);
    await closeMenu(app);
    // A file's menu, in its thread.
    await navigate(app, mode, `#/p/${seeded.project}/t/${seeded.thread}`);
    await app.until(`!!document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-head')`, 30_000);
    await sideTop(app);
    at = await spotOn(app, `document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-head')`);
    await rightClick(app, at.x, at.y);
    await shot(app, `desktop-${mode}-deliverable`);
    await closeMenu(app);
    // A message's menu, and an entity chip's.
    await navigate(app, mode, `#/p/${disc.project}/t/${disc.id}`);
    await told(app, disc.id);
    await sideTop(app);
    await app.run(`(document.querySelector('.th article.ag[data-k] .txb').scrollIntoView({ block: "start" }), document.querySelector('.th .msgs').scrollTop -= 48, true)`);
    // A message's own words (as the tests pick them), a fresh point once if the first landed where the browser's menu wins.
    const words = `document.querySelector('.th article.ag[data-k] .txb')`;
    at = await textAt(app, words);
    await rightClick(app, at.x, at.y).catch(async (e) => {
      // M3: why first, said; a miss of the product's own fails the shot, never hidden by the second try.
      const why = await app.run(`__pillContextMenu.why()`);
      console.warn(`n9c shots: no menu on a message at the first right click (${why}); once more at a fresh point`);
      if (!retryableMiss(why)) throw new Error(`no menu on a message, and not for a layout shift: ${J({ why, at })}; ${e.message}`);
      at = await textAt(app, words);
      await rightClick(app, at.x, at.y);
    });
    await shot(app, `desktop-${mode}-message`);
    await closeMenu(app);
    await app.run(`(() => { const c = document.querySelector('.th .comp'); const w = document.createElement('div'); w.id = 'cxw'; w.className = 'pz-w'; w.style.cssText = 'padding:12px 16px'; c.before(w); __pillWords.mount(w, { text: ${J(`Picked up from ${disc.id} and ${project}: the address card ships with the menus.`)}, thread: ${J(disc.id)} }); return true; })()`);
    await app.until(`!!document.querySelector('#cxw .ech[data-entity]')`, 10_000);
    at = await centre(app, `document.querySelector('#cxw .ech[data-entity]')`);
    await rightClick(app, at.x, at.y);
    await shot(app, `desktop-${mode}-entity`);
    await closeMenu(app);
  } finally {
    await app.close();
  }
}

async function tablet(mode) {
  const app = await openApp({ width: 834, height: 1194 });
  await app.listen();
  try {
    await byTouch(app);
    const project = app.world.projects[0];
    cmd(app.hub, "workspace.set_auto_settle", { after_ms: YEAR });
    await navigate(app, mode, `#/p/${project}/`);
    await watchAnchor(app);
    await fillList(app, project);
    await rowShot(app, `tablet-${mode}-thread-top-hold`, "top", "below");
    await closeMenu(app);
    await rowShot(app, `tablet-${mode}-thread-bottom-hold`, "foot", "above");
    await snoozeShot(app, `tablet-${mode}-thread-bottom-snooze`, "above");
    await closeMenu(app);
  } finally {
    await app.close();
  }
}

/** A tablet on its side: the list a narrow column beside a wide page, its rows narrower than the card. */
async function tabletWide(mode) {
  const app = await openApp({ width: 1194, height: 834 });
  await app.listen();
  try {
    await byTouch(app);
    const project = app.world.projects[0];
    const disc = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
    cmd(app.hub, "workspace.set_auto_settle", { after_ms: YEAR });
    // A discussion open beside the list, as on a tablet in use.
    await navigate(app, mode, `#/p/${disc.project}/t/${disc.id}`);
    await told(app, disc.id);
    await watchAnchor(app);
    await fillList(app, project);
    await rowShot(app, `tablet-wide-${mode}-thread-top-hold`, "top", "below", null, true);
    await closeMenu(app);
    await rowShot(app, `tablet-wide-${mode}-thread-bottom-hold`, "foot", "above", null, true);
    await closeMenu(app);
  } finally {
    await app.close();
  }
}

/**
 * A phone on its side: a project held by the window's top and by its foot, its keyboard up (220 high), in windows
 * shorter still (160, and 140, too short for both), and once the keyboard is gone (375). Opened as a held finger opens
 * it, by the app's own hook, on an unseen button of that project where each needs one: the app's own are all by the top.
 * A reference too, by the window's foot: its card has an ID under its name.
 */
async function shortWindow(mode) {
  const app = await openApp({ width: 667, height: 375 });
  await app.listen();
  const metrics = async (height) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 667, height, screenWidth: 667, screenHeight: 375, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerHeight === ${height}`, 3000);
    await wait(500);
  };
  /** Its menu opened as a held finger opens it: `as` says what the button is of. */
  const held = (as, top) => app.run(`(() => { document.getElementById('cxm-at')?.remove(); const e = document.createElement('button'); e.id = 'cxm-at'; ${as}; e.style.cssText = 'position:fixed;z-index:5;left:64px;top:${top}px;width:44px;height:44px;opacity:0'; document.body.append(e); const r = e.getBoundingClientRect(); window.__anchor = { top: r.top, height: r.height, left: r.left, width: r.width }; return __pillContextMenu.open(e, { touch: true }); })()`);
  try {
    await metrics(375);
    await byTouch(app);
    const project = app.world.projects[0];
    await navigate(app, mode, `#/p/${project}/`);
    await app.until(`!!${ROW}`, 20_000);
    await metrics(220);
    await app.shot(`${out}/short-${mode}-before.png`);
    for (const [side, top] of [["below", 8], ["above", 170]]) {
      await metrics(220);
      await held(`e.dataset.project = ${J(project)}`, top);
      await app.until(`!!document.querySelector('.cxm-touch .cxm[data-placed]') && !!document.querySelector('.cxm-pv-n li')`, 10_000);
      await wait(450);
      await shot(app, `short-${mode}-220-${side}`, { side, short: true, counts: false, chips: true });
      await metrics(160);
      await shot(app, `short-${mode}-160-${side}`, { side, short: true, gap: 6, counts: false, chips: false });
      await metrics(140);
      await shot(app, `short-${mode}-140-${side}`, { side, short: true, overlaps: true, counts: false, chips: false });
      await metrics(375);
      await shot(app, `short-${mode}-375-${side}`, { side, counts: true, chips: true });
      await closeMenu(app);
    }
    const ref = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard").id;
    await metrics(220);
    await held(`e.dataset.entity = ${J(ref)}; e.dataset.kind = 'thread'`, 170);
    await app.until(`!!document.querySelector('.cxm-touch .cxm[data-placed]') && !!document.querySelector('.cxm-pv .cxm-id')`, 10_000);
    await wait(450);
    await shot(app, `short-${mode}-220-reference-above`, { side: "above", short: true, gap: 6, chips: true, id: true });
    await metrics(160);
    await shot(app, `short-${mode}-160-reference-above`, { side: "above", short: true, gap: 6, chips: false, id: false });
    await closeMenu(app);
  } finally {
    await app.close();
  }
}

/** The open menu's rows scrolled: to their top (0), half way (0.5) or their foot (1). */
async function scrollRows(app, share) {
  await app.run(`(() => { const l = document.querySelector('.cxm:not(.cxm-sub) > .cxm-rows'); l.scrollTop = (l.scrollHeight - l.clientHeight) * ${share}; return true; })()`);
  await wait(200);
}
const SCROLLED = [["top", 0], ["middle", 0.5], ["foot", 1]];

/** A phone on its side, its keyboard down: a reference's menu, taller than what is left of the window. */
async function tallMenu(mode) {
  const app = await openApp({ width: 863, height: 307 });
  await app.listen();
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 863, height: 307, screenWidth: 863, screenHeight: 384, deviceScaleFactor: 2, mobile: true });
    await byTouch(app);
    const ref = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
    await navigate(app, mode, `#/p/${ref.project}/`);
    await app.until(`!!${ROW}`, 20_000);
    await app.run(`(() => { const e = document.createElement('button'); e.id = 'cxm-at'; e.dataset.entity = ${J(ref.id)}; e.dataset.kind = 'thread'; e.style.cssText = 'position:fixed;z-index:5;left:64px;top:8px;width:44px;height:44px;opacity:0'; document.body.append(e); const r = e.getBoundingClientRect(); window.__anchor = { top: r.top, height: r.height, left: r.left, width: r.width }; return __pillContextMenu.open(e, { touch: true }); })()`);
    await app.until(`!!document.querySelector('.cxm-touch .cxm[data-placed]')`, 10_000);
    await wait(450);
    for (const [at, share] of SCROLLED) {
      await scrollRows(app, share);
      await shot(app, `tall-${mode}-phone-${at}`, { short: true });
    }
  } finally {
    await app.close();
  }
}

/** A short window with a mouse: a thread's menu taller than it, Snooze's times beside their row wherever it is. */
async function tallDesktop(mode) {
  const app = await openApp({ width: 1100, height: 280, hover: true });
  await app.listen();
  try {
    await navigate(app, mode, `#/p/${app.world.projects[0]}/`);
    await app.until(`!!${ROW}`, 20_000);
    for (const [at, share] of SCROLLED) {
      await app.run(`__pillContextMenu.open(${ROW}, { x: 300, y: 20 })`);
      await app.until(`!!document.querySelector('.cxm[data-placed]')`, 5000);
      await wait(300);
      await scrollRows(app, share);
      const sn = await app.run(`(() => { const r = document.querySelector('.cxm-i[data-id=snooze]').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: sn.x, y: sn.y });
      await app.until(`!!document.querySelector('.cxm-sub[data-placed]')`, 5000);
      await wait(300);
      await shot(app, `tall-${mode}-desktop-${at}`, { short: true });
      await closeMenu(app);
    }
  } finally {
    await app.close();
  }
}

async function phoneCell(mode) {
  const app = await openApp({ width: 390, height: 844 });
  await app.listen();
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setSafeAreaInsetsOverride", NOTCH);
    await byTouch(app);
    const project = app.world.projects[0];
    cmd(app.hub, "workspace.set_auto_settle", { after_ms: YEAR });
    const seeded = seedTextDeliverable(app.hub, { title: "Draft the launch plan", name: "Launch plan.md", mime: "text/markdown", text: "# Launch plan\n\n- Context menus on every row\n- A held finger's preview\n" });
    await navigate(app, mode, `#/p/${project}/`);
    await watchAnchor(app);
    await fillList(app, project);
    const middle = await middleOf(app);
    await rowShot(app, `phone-${mode}-thread-top-hold`, "top", "below", middle);
    await closeMenu(app);
    await rowShot(app, `phone-${mode}-thread-middle-hold`, "middle", null, middle);
    await closeMenu(app);
    await rowShot(app, `phone-${mode}-thread-bottom-hold`, "foot", "above", middle);
    await snoozeShot(app, `phone-${mode}-thread-bottom-snooze`, "above");
    await closeMenu(app);
    await navigate(app, mode, `#/p/${seeded.project}/t/${seeded.thread}`);
    await watchAnchor(app);
    await app.until(`!!document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-head')`, 30_000);
    await wait(1200);
    await hold(app, `document.querySelector('[data-deliverable=${seeded.deliverable}] .dlc-name')`);
    await shot(app, `phone-${mode}-deliverable-hold`);
    await closeMenu(app);
  } finally {
    await app.close();
  }
}

/**
 * The motion, as a clip at its real speed: rows held at the top, half way down and at the foot, Snooze and Back. The
 * live app, slowed SLOW times (its animations by the browser, its timers by a scaled `setTimeout`) and drawn frame by
 * frame, then played back that much faster: each frame as designed, whatever this machine can draw in time. It shows
 * the design's motion, never a device's frame rate. The ring is the finger, drawn by this script.
 */
async function motion() {
  const SLOW = 8;
  const app = await openApp({ width: 390, height: 844 });
  const dir = mkdtempSync(join(tmpdir(), "n9c-motion-"));
  const beat = (ms) => wait(ms * SLOW);
  const frames = [];
  let drawing = true;
  let took;
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `
      (() => { const st = window.setTimeout; window.__slow = 1; window.setTimeout = (f, ms, ...a) => st(f, (ms || 0) * window.__slow, ...a);
      // The browser's own long press comes by the wall's clock, ahead of the slowed hold.
      window.addEventListener('contextmenu', (e) => { if (window.__slow > 1) { e.preventDefault(); e.stopImmediatePropagation(); } }, true); })();` });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setSafeAreaInsetsOverride", NOTCH);
    await byTouch(app);
    const project = app.world.projects[0];
    cmd(app.hub, "workspace.set_auto_settle", { after_ms: YEAR });
    await navigate(app, "ink", `#/p/${project}/`);
    await watchAnchor(app);
    await fillList(app, project);
    const middle = await middleOf(app);
    const at = {};
    for (const which of ["top", "middle", "foot"]) at[which] = await edgeRow(app, which, middle);
    await app.run(`(() => { const e = document.createElement('div'); e.id = 'n9c-finger'; e.style.cssText = 'position:fixed;z-index:2147483647;width:44px;height:44px;margin:-22px 0 0 -22px;border-radius:999px;pointer-events:none;box-sizing:border-box;background:rgba(255,255,255,.22);border:2px solid rgba(255,255,255,.7);display:none'; document.body.append(e); window.__finger = (x, y) => { e.style.display = x === null ? 'none' : 'block'; if (x !== null) { e.style.left = x + 'px'; e.style.top = y + 'px'; } return true; }; window.__slow = ${SLOW}; return true; })()`);
    await app.send("Animation.enable");
    await app.send("Animation.setPlaybackRate", { playbackRate: 1 / SLOW });
    const start = performance.now();
    took = (async () => {
      while (drawing) {
        const t0 = performance.now();
        const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 92 });
        const file = join(dir, `c${frames.length}.jpg`);
        writeFileSync(file, Buffer.from(g.data, "base64"));
        frames.push({ at: ((t0 + performance.now()) / 2 - start) / SLOW, file });
      }
    })();
    const finger = (p) => app.run(`__finger(${p ? `${p.x}, ${p.y}` : "null"})`);
    const tap = async (p) => {
      await finger(p);
      await beat(110);
      await touch(app, "touchStart", p.x, p.y);
      await touch(app, "touchEnd");
      await beat(90);
      await finger(null);
    };
    const sides = [];
    const held = async (p) => {
      await finger(p);
      await touch(app, "touchStart", p.x, p.y);
      await beat(900);
      await touch(app, "touchEnd");
      await finger(null);
      sides.push(await app.run(`({ side: document.querySelector('.cxm-layer:not([data-u-leave])')?.dataset.side ?? null, from: document.querySelector('.cxm-layer:not([data-u-leave])')?.style.getPropertyValue('--cxm-dy') ?? null })`));
    };
    const away = async () => {
      await tap(await app.run(`(() => { const rs = [...document.querySelectorAll('.cxm, .cxm-pv')].map((e) => e.getBoundingClientRect()); const top = Math.min(...rs.map((r) => r.top)), room = innerHeight - Math.max(...rs.map((r) => r.bottom)); return { x: Math.round(innerWidth / 2), y: Math.round(top > room ? top / 2 : innerHeight - room / 2) }; })()`));
      await app.until(`__pillContextMenu.state() === null`, 5000);
      await beat(650);
    };
    const row = (sel) => app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()`);
    await beat(600);
    for (const which of ["top", "middle"]) {
      await held(at[which]);
      await beat(1000);
      await away();
    }
    await held(at.foot);
    await beat(800);
    await tap(await row(".cxm-i[data-id=snooze]"));
    await app.until(`!!document.querySelector('.cxm .cxm-back')`, 5000);
    await beat(1000);
    await tap(await row(".cxm .cxm-back"));
    await app.until(`!!document.querySelector('.cxm-i[data-id=snooze]')`, 5000);
    await beat(900);
    await away();
    drawing = false;
    await took;
    // Sixty a second, each the newest drawn by then.
    const seconds = frames.at(-1).at / 1000;
    let i = 0;
    let n = 0;
    for (; n / 60 < seconds; n++) {
      while (i + 1 < frames.length && frames[i + 1].at <= (n * 1000) / 60) i++;
      symlinkSync(frames[i].file, join(dir, `f${String(n).padStart(5, "0")}.jpg`));
    }
    execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-framerate", "60", "-i", join(dir, "f%05d.jpg"), "-vf", "scale=out_range=tv,format=yuv420p", "-c:v", "libx264", "-preset", "slow", "-crf", "17", "-movflags", "+faststart", `${out}/context-menu-motion.mp4`]);
    const gaps = frames.slice(1).map((f, k) => f.at - frames[k].at).sort((a, b) => a - b);
    const px = (v) => Math.round(v * 10) / 10;
    const wrong = [
      !(sides[0]?.side === "below" && sides[0].from === "0px") && "the top row's menu not below, on its spot",
      !(Math.abs(parseFloat(sides[1]?.from)) > 2) && "the middle row did not move",
      !(sides[2]?.side === "above" && sides[2].from === "0px") && "the bottom row's menu not above, on its spot",
      gaps[Math.floor(gaps.length * 0.95)] > 1000 / 30 && "drawn too seldom to be smooth",
    ].filter(Boolean);
    facts.push({ clip: "context-menu-motion.mp4", seconds: px(seconds), drawn: frames.length, slowed: SLOW, msBetweenFrames: { middle: px(gaps[Math.floor(gaps.length / 2)]), p95: px(gaps[Math.floor(gaps.length * 0.95)]), most: px(gaps.at(-1)) }, sides, wrong });
    if (wrong.length) failed++;
    console.log(`clip context-menu-motion.mp4 ${J(facts.at(-1))}`);
  } finally {
    drawing = false;
    await took?.catch(() => {});
    await app.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Each screen's shots on one sheet, named in plain words: a row for each thing held, Dark then Light. */
const MODES = [["ink", "Dark"], ["paper", "Light"]];
const both = (rows) => rows.flatMap((tiles) => MODES.flatMap(([mode, name]) => tiles.map(([file, words]) => [file.replace("*", mode), `${name}: ${words}`])));
const SHEETS = [
  { name: "desktop", tile: 720, columns: 2, tiles: both([[["desktop-*-thread-snooze", "a thread, Snooze open"]], [["desktop-*-project", "a project"]], [["desktop-*-deliverable", "a file"]], [["desktop-*-message", "a message"]], [["desktop-*-entity", "a reference"]]]) },
  { name: "tablet-portrait", tile: 420, columns: 3, tiles: MODES.flatMap(([mode, name]) => [["thread-top-hold", "a row at the top"], ["thread-bottom-hold", "a row at the foot"], ["thread-bottom-snooze", "its Snooze times"]].map(([file, words]) => [`tablet-${mode}-${file}`, `${name}: ${words}`])) },
  { name: "tablet-landscape", tile: 720, columns: 2, tiles: MODES.flatMap(([mode, name]) => ["top", "bottom"].flatMap((at) => [["before", "before"], ["hold", "held"]].map(([file, words]) => [`tablet-wide-${mode}-thread-${at}-${file}`, `${name}: a row at the ${at === "top" ? "top" : "foot"}, ${words}`]))) },
  { name: "phone", tile: 300, columns: 4, tiles: MODES.flatMap(([mode, name]) => [["thread-top-before", "a row at the top, before"], ["thread-top-hold", "held"], ["thread-middle-before", "a row half way, before"], ["thread-middle-hold", "held"], ["thread-bottom-before", "a row at the foot, before"], ["thread-bottom-hold", "held"], ["thread-bottom-snooze", "its Snooze times"], ["deliverable-hold", "a file"]].map(([file, words]) => [`phone-${mode}-${file}`, `${name}: ${words}`])) },
  { name: "short-window", tile: 600, columns: 2, tiles: both([[["short-*-before", "keyboard up, before"]], ...[["below", "its menu below"], ["above", "its menu above"]].flatMap(([side, words]) => [[[`short-*-220-${side}`, `keyboard up, a project held, ${words}`]], [[`short-*-160-${side}`, `an even shorter window, ${words}, the name alone`]], [[`short-*-140-${side}`, `the shortest, ${words}, over the card`]], [[`short-*-375-${side}`, `keyboard gone, ${words}, chips and counts back`]]]), [["short-*-220-reference-above", "keyboard up, a reference held, its menu above"]], [["short-*-160-reference-above", "an even shorter window, its name alone"]]]) },
  { name: "tall-menu", tile: 600, columns: 2, tiles: both([["phone", "a phone on its side"], ["desktop", "a short window, Snooze open"]].flatMap(([where, words]) => SCROLLED.map(([at]) => [[`tall-*-${where}-${at}`, `${words}, its menu at its ${at}`]]))) },
];
async function sheets() {
  const app = await openApp({ bare: true });
  try {
    for (const { name, tile, columns, tiles } of SHEETS) {
      const width = columns * tile + (columns + 1) * 24;
      const figures = tiles.map(([file, words]) => `<figure><img src="data:image/png;base64,${readFileSync(join(out, `${file}.png`)).toString("base64")}"><figcaption>${words}</figcaption></figure>`).join("");
      const html = `<!doctype html><style>body{margin:0;padding:24px;box-sizing:border-box;width:${width}px;display:grid;grid-template-columns:repeat(${columns},${tile}px);gap:24px;align-items:end;background:#8b8983;color:#111;font:600 15px/20px system-ui,sans-serif}figure{margin:0}img{display:block;width:100%;border-radius:12px}figcaption{padding-top:8px}</style>${figures}`;
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 2, mobile: false });
      await app.send("Page.navigate", { url: "about:blank" });
      const { frameTree } = await app.send("Page.getFrameTree");
      await app.send("Page.setDocumentContent", { frameId: frameTree.frame.id, html });
      await app.until(`document.images.length === ${tiles.length} && [...document.images].every((i) => i.complete && i.naturalWidth)`, 30_000);
      const height = await app.run(`document.documentElement.scrollHeight`);
      const g = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width, height, scale: 1 } });
      writeFileSync(join(out, `sheet-${name}.png`), Buffer.from(g.data, "base64"));
      console.log(`shot sheet-${name}.png`);
    }
  } finally {
    await app.close();
  }
}

try {
  await motion();
} catch (e) {
  failed++;
  console.error(`FAIL motion: ${e.stack ?? e}`);
}
for (const mode of ["ink", "paper"]) {
  for (const cell of [desktop, tablet, tabletWide, phoneCell, shortWindow, tallMenu, tallDesktop]) {
    try {
      await cell(mode);
    } catch (e) {
      failed++;
      console.error(`FAIL ${cell.name} ${mode}: ${e.stack ?? e}`);
    }
  }
}
try {
  await sheets();
} catch (e) {
  failed++;
  console.error(`FAIL sheets: ${e.stack ?? e}`);
}
writeFileSync(`${out}/facts.json`, J(facts, null, 1));
console.log(J(facts, null, 1));
console.log(`N9C_SHOTS ${failed ? "FAIL" : "PASS"} measured=${facts.length} failed=${failed}`);
process.exit(failed ? 1 : 0);
