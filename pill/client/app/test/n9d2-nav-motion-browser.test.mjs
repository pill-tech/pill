// Wave N9d-2, going somewhere, in the real app (a demo hub, Chrome): the mark of the place open glides down the sidebar,
// along the rail and across the phone's dock, on from where it is when pressed again, under the words, and its row is
// never bare on any frame; the screen gone to comes up from the side the mark went to, what stands in both stays still, and
// nothing moves twice (a phone's push, a sheet going away). With less motion, High Contrast, or no hand, none of it plays.
// After each, nothing is left on the page.
//
//   CHROME=… node --test test/n9d2-nav-motion-browser.test.mjs   (needs ../../../target/release/pill-hub)

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { TRACKPAD_FLAGS } from "./message-actions-geometry.mjs";
import { CLEAN, HOLD, LINES, LIST_STILL, RECORD, RGB, TWO_LINES, inked } from "./n9d-motion-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const skip = !(existsSync(HUB) && !!process.env.CHROME) && "no release pill-hub or CHROME";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const SEEN = `JSON.parse(JSON.stringify(window.__n9d))`;
const FORGET = `(window.__n9d.length = 0, true)`;
const LAWFUL = new Set(["translate", "scale", "opacity", "clipPath", "offset", "easing"]);
function lawful(anims) {
  for (const a of anims) {
    assert.equal(a.fill, "none", J(a));
    for (const f of a.kf) for (const p of Object.keys(f)) assert.ok(LAWFUL.has(p), `${p} is animated on ${a.on}`);
  }
}
const isMark = (a) => a.tag === "SPAN" && a.kf.some((f) => "translate" in f);
/** A screen's own coming up: half there at first, whole at the end. */
const comesUp = (a) => a.ms === 110 && a.kf[0].opacity === 0.5 && a.kf.at(-1).opacity === 1;
const settles = (a) => a.ms === 150 && "translate" in a.kf[0];

async function moving({ signal, ...opts }, { touch = false, features = [] } = {}) {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: !touch, realistic: true, ...opts, signal });
  if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  const m = (name, value) => ({ name, value });
  await app.send("Emulation.setEmulatedMedia", { features: [...(touch ? [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] : []), m("prefers-reduced-motion", "no-preference"), ...features] });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: RECORD });
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HOLD });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
  await app.until(`typeof __pill !== 'undefined' && !!window.__n9d && !!document.querySelector('.app.r27')`, 30_000);
  await sleep(1500);
  return app;
}
/** One desktop app for every test beside a sidebar: each goes where it starts, and leaves nothing behind (`clean`). */
let desk = null;
const stop = new AbortController();
const desktop = () => (desk ??= moving({ signal: stop.signal }));
after(async () => {
  await (await desk?.catch(() => null))?.close();
  stop.abort();
});
const go = async (app, where, until) => {
  await app.run(`(__pill.go(${J(where)}), true)`);
  await app.until(until, 20_000);
  await sleep(1700); // past the moment a move still answers a hand
  await app.run(FORGET);
};
const clean = (app, ms = 3000) => app.until(`${CLEAN}.ok`, ms).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
/** A real press, on what is in sight: a list another test left scrolled is brought back to it first. */
async function press(app, expr, { touch = false } = {}) {
  await app.run(`((${expr}).scrollIntoView({ block: 'nearest' }), new Promise((r) => requestAnimationFrame(() => r(true))))`);
  const at = await app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + Math.min(r.width / 2, 50), y: r.top + r.height / 2 }; })()`);
  if (touch) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    return;
  }
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
}
const row = (name) => `[...document.querySelectorAll('.col .row')].find((b) => b.getClientRects().length && b.querySelector('.one')?.textContent.trim() === ${J(name)})`;
const tile = (i) => `document.querySelectorAll('.rail > button[data-project]')[${i}]`;
const boxOf = (expr) => `(() => { const r = (${expr}).getBoundingClientRect(); return { top: r.top, left: r.left, width: r.width, height: r.height }; })()`;
const near = (a, b, px = 1) => ["top", "left", "width", "height"].every((k) => Math.abs(a[k] - b[k]) <= px);
const MARK = `document.querySelector('[data-u-mark="mark"]')`;
/**
 * What each frame showed, from now until the row `to` is the place open and at rest (ten frames with no mark): whether the
 * mark was there, and what the row wore itself. Ended by what happens, never by a time: a busy machine starts a move late.
 * Read right after the frame is painted (a message sent from it), never at its start: a mark is put on in the frame that
 * first shows it. `cur`: the row was the place open as the frame began, so this frame drew it so (a press may land between
 * a frame's paint and its reading, and is the next one's to show).
 */
const watch = (to) => `(() => { window.__frames = []; window.__framesDone = false; let rest = 0; const t0 = performance.now(), { port1, port2 } = new MessageChannel(); const frame = () => port2.postMessage(!!(${to})?.hasAttribute('aria-current')); port1.onmessage = (e) => { const el = ${to}, mark = !!${MARK}; if (el) __frames.push({ t: performance.now() - t0, cur: e.data, mark, bg: getComputedStyle(el).backgroundColor }); rest = e.data && !mark ? rest + 1 : 0; if (rest < 10) requestAnimationFrame(frame); else window.__framesDone = true; }; requestAnimationFrame(frame); return true; })()`;

/** How many pixels of two pictures (base64 PNGs) are apart by more than `by` of 255 in any colour. */
const apart = (app, a, b, by = 6) => app.run(`(async () => { const [x, y] = await Promise.all([${J(a)}, ${J(b)}].map(async (d) => { const m = await createImageBitmap(await (await fetch('data:image/png;base64,' + d)).blob()); const c = new OffscreenCanvas(m.width, m.height).getContext('2d'); c.drawImage(m, 0, 0); return c.getImageData(0, 0, m.width, m.height).data; })); let n = x.length === y.length ? 0 : 1e9; for (let i = 0; i < x.length; i += 4) if ([0, 1, 2].some((k) => Math.abs(x[i + k] - y[i + k]) > ${by})) n++; return n; })()`);
const picture = async (app, clip) => (await app.send("Page.captureScreenshot", { format: "png", clip: { x: clip.left, y: clip.top, width: clip.width, height: clip.height, scale: 1 } })).data;

/** The columns of a picture `at` px in from its left, each from top to foot: how far the furthest two are apart (of 255). */
const columns = (app, png, at) => app.run(`(async () => { const m = await createImageBitmap(await (await fetch('data:image/png;base64,${png}')).blob()); const c = new OffscreenCanvas(m.width, m.height).getContext('2d'); c.drawImage(m, 0, 0); const k = devicePixelRatio; const cols = ${J(at)}.map((x) => c.getImageData(Math.round(x * k), 0, 1, m.height).data); let far = 0; for (let i = 0; i < cols[0].length; i++) far = Math.max(far, Math.max(...cols.map((d) => d[i])) - Math.min(...cols.map((d) => d[i]))); return far; })()`);

/** How many pixels of a picture have a colour of their own (words Chrome smooths in colour; the sidebar's tones have next to none). */
const coloured = (app, png) => app.run(`(async () => { const m = await createImageBitmap(await (await fetch('data:image/png;base64,${png}')).blob()); const c = new OffscreenCanvas(m.width, m.height).getContext('2d'); c.drawImage(m, 0, 0); const d = c.getImageData(0, 0, m.width, m.height).data; let n = 0; for (let i = 0; i < d.length; i += 4) if (Math.max(d[i], d[i + 1], d[i + 2]) - Math.min(d[i], d[i + 1], d[i + 2]) > 24) n++; return n; })()`);
const drawnTwice = "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))";
/** How far past `row`'s own shape its actions' ground stands, px of the screen: the row and all round it, without its words and icons, with that ground and with none. */
async function overhang(app, row) {
  const clip = await app.run(`(() => { const r = (${row}).getBoundingClientRect(); return { top: Math.floor(r.top) - 8, left: Math.floor(r.left) - 8, width: Math.ceil(r.width) + 16, height: Math.ceil(r.height) + 16 }; })()`);
  const css = (text) => app.run(`((document.getElementById('overhang') ?? document.head.appendChild(Object.assign(document.createElement('style'), { id: 'overhang' }))).textContent = ${J(text)}, ${drawnTwice})`);
  const bare = "li.trw>.ra>.ib{visibility:hidden!important}li.trw>.row>*{opacity:0!important}";
  await css(bare);
  const on = await picture(app, clip);
  await css(`${bare}li.trw>.ra{background:none!important}`);
  const off = await picture(app, clip);
  await css("");
  return apart(app, on, off);
}

/** The watch's own end, or what it saw last. */
const watched = (app) => app.until(`window.__framesDone`, 30_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(`({ n: __frames.length, last: __frames.slice(-3), marks: document.querySelectorAll('[data-u-mark], [data-u-marked]').length, at: location.hash, running: document.getAnimations().filter((a) => a.id === 'n9d').map((a) => a.playState), hidden: document.hidden })`))}`));

test("the sidebar: the mark glides from row to row under the words, the row never bare on any frame; the screen comes up from that side", { skip }, async () => {
  const app = await desktop();
  const project = app.world.projects[0];
  await go(app, { project, screen: { kind: "runs" } }, `!!${row("Wiki")} && ${row("Routines")}.hasAttribute('aria-current')`);
  const [from, to] = [await app.run(boxOf(row("Routines"))), await app.run(boxOf(row("Wiki")))];
  const ink = await app.run(`getComputedStyle(${row("Routines")}).backgroundColor`);
  assert.notEqual(ink, "rgba(0, 0, 0, 0)");
  await app.run(watch(row("Wiki")));
  await press(app, row("Wiki"));
  await watched(app);
  const seen = await app.run(SEEN);
  lawful(seen);
  const mark = seen.filter(isMark);
  assert.equal(mark.length, 1, J(seen));
  assert.ok(Math.abs(parseFloat(mark[0].kf[0].translate.split(" ")[1]) - (from.top - to.top)) <= 1, `from the row it left: ${J(mark[0].kf)}`);
  assert.equal(mark[0].kf.at(-1).translate, "0px 0px");
  const frames = await app.run(`window.__frames`);
  const on = frames.filter((f) => f.cur);
  assert.ok(on.length > 0, "the row was seen as the place open");
  for (const f of on) assert.ok(f.mark || f.bg === ink, `a bare row at ${Math.round(f.t)} ms: ${J(f)}`);
  assert.equal(on.at(-1).bg, ink, "at rest the row wears its own fill");
  // The pane: up from below, as the mark went down.
  assert.equal(seen.filter(comesUp).length, 1, J(seen));
  assert.deepEqual(seen.filter(settles).map((a) => a.kf[0].translate), ["0px 4px"]);
  await clean(app);
  assert.equal(await app.run(`getComputedStyle(document.querySelector('.col')).isolation`), "auto", "the list is as it was");

  // Held part way: under the words, in the row's own colour, taking no press.
  await app.run(FORGET);
  await app.run(`__hold(() => ${row("Inbox")}.click())`);
  await app.run(`__seek(0.2)`);
  const mid = await app.run(`(() => { const m = ${MARK}, r = m.getBoundingClientRect(), c = getComputedStyle(m); const hit = document.elementFromPoint(r.left + 40, r.top + r.height / 2); return { box: ${boxOf(MARK)}, bg: c.backgroundColor, z: c.zIndex, onMark: hit === m, own: getComputedStyle(${row("Inbox")}).backgroundColor }; })()`);
  assert.equal(mid.bg, ink);
  assert.equal(mid.z, "-1");
  assert.equal(mid.onMark, false, "a press goes through to the row under it");
  assert.equal(mid.own, "rgba(0, 0, 0, 0)", "the row stands its own fill aside");
  // Pressed again part way: on from where it is.
  await app.run(FORGET);
  await app.run(`(${row("Roles")}.click(), new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
  const again = (await app.run(SEEN)).filter(isMark);
  await app.run(`__let()`);
  assert.equal(again.length, 1, J(again));
  const roles = await app.run(boxOf(row("Roles")));
  const start = roles.top + parseFloat(again[0].kf[0].translate.split(" ")[1]);
  assert.ok(Math.abs(start - mid.box.top) <= 3, `it goes on from ${mid.box.top}, not ${start}`);
  await clean(app);
  assert.equal(await app.run(`document.querySelectorAll('.col .row[aria-current]').length`), 1);

  // Pressed part way to somewhere no row stands for (a new discussion): the mark stops where it is and goes softly, never on
  // to a row that is not open.
  await go(app, { project, screen: { kind: "runs" } }, `${row("Routines")}.hasAttribute('aria-current')`);
  await app.run(`__hold(() => ${row("Roles")}.click())`);
  await app.run(`__seek(0.1)`);
  const stopped = await app.run(boxOf(MARK));
  await app.run(FORGET);
  await app.run(`(document.querySelector('.sh .ib[aria-label="New discussion"]').click(), true)`);
  await app.until(`window.__n9d.some((a) => a.tag === 'SPAN')`, 10_000);
  assert.equal(await app.run(`document.querySelectorAll('.col .row[aria-current]').length`), 0, "no row is open");
  assert.ok(near(await app.run(boxOf(MARK)), stopped), `it stands where it was: ${J({ stopped, now: await app.run(boxOf(MARK)) })}`);
  assert.equal(await app.run(`${row("Roles")}.hasAttribute('data-u-marked')`), false, "the row it was going to is its own again");
  const gone = (await app.run(SEEN)).filter((a) => a.tag === "SPAN");
  lawful(gone);
  assert.ok(gone.every((a) => a.ms === 140 && a.kf[0].opacity === 1 && a.kf.at(-1).opacity === 0), J(gone));
  await app.run(`__let()`);
  await clean(app);
});

test("the rail: the tile's fill and its bar go together; the column comes up as one, the workspace from the side the mark went to", { skip }, async () => {
  const app = await desktop();
  await go(app, { project: app.world.projects[0], screen: { kind: "none" } }, `!!${tile(3)} && ${tile(0)}.hasAttribute('aria-current')`);
  const [from, to] = [await app.run(boxOf(tile(0))), await app.run(boxOf(tile(3)))];
  const bar = `(() => { const c = getComputedStyle(X, '::before'); return [c.content, c.width, c.height, c.left, c.top, c.backgroundColor, c.borderRadius].join('|'); })()`;
  const own = await app.run(bar.replace("X", tile(0)));
  await app.run(watch(tile(3)));
  const n = await app.run(`__hold(() => ${tile(3)}.click())`);
  assert.ok(n > 0);
  await app.run(`__seek(0)`);
  assert.ok(near(await app.run(boxOf(MARK)), from), `on the tile it left: ${J({ mark: await app.run(boxOf(MARK)), from })}`);
  assert.equal(await app.run(bar.replace("X", MARK)), own, "with the bar the tile wears");
  assert.equal(await app.run(`getComputedStyle(${tile(3)}, '::before').opacity`), "0", "one bar on the rail");
  const seen = await app.run(SEEN);
  lawful(seen);
  const up = seen.filter(comesUp);
  assert.ok(up.some((a) => a.on === "col"), `the column, whole: ${J(up.map((a) => a.on))}`);
  assert.equal(up.length, 2, `the column and the workspace: ${J(up.map((a) => a.on))}`);
  assert.deepEqual(seen.filter(settles).map((a) => a.kf[0].translate), ["0px 4px"], "the workspace alone settles, from below");
  await app.run(`__let()`);
  await clean(app);
  const ink = await app.run(`getComputedStyle(${tile(3)}).backgroundColor`);
  await watched(app);
  for (const f of (await app.run(`window.__frames`)).filter((x) => x.cur)) assert.ok(f.mark || f.bg === ink, `a bare tile: ${J(f)}`);
  assert.ok(near(await app.run(boxOf(tile(3))), to), "no tile moved");
  // Up the rail: from above.
  await app.run(FORGET);
  await sleep(300);
  await press(app, tile(1));
  await app.until(`window.__n9d.length > 2`, 20_000);
  assert.deepEqual((await app.run(SEEN)).filter(settles).map((a) => a.kf[0].translate), ["0px -4px"]);
  await clean(app);
});

test("threads: from one to another the head and the composer stand, a new one comes up whole; a row scrolled out of sight sends its mark in over the edge", { skip }, async () => {
  const app = await desktop();
  // A short window, so that the list scrolls.
  await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 620, deviceScaleFactor: 0, mobile: false });
  try {
    const { rows } = await import("./deliverables-seed.mjs");
    const project = app.world.projects[0];
    const id = rows(app.hub, "thread").find((t) => t.project === project && t.state !== "archived").id;
    await go(app, { project, screen: { kind: "thread", id } }, `!!document.querySelector('.th .msgs') && document.querySelectorAll('.col li.trw > .row').length > 3`);
    const rowsOf = `[...document.querySelectorAll('.col li.trw > .row')].filter((b) => b.getClientRects().length)`;
    await app.run(`(${rowsOf}[0].click(), true)`);
    await app.until(`${rowsOf}[0].hasAttribute('aria-current') && !!document.querySelector('.th .msgs')`, 10_000);
    await sleep(1700);
    await app.run(FORGET);
    // The row left is put out of sight above; the one pressed is in view.
    await app.run(`(() => { const c = document.querySelector('.col'); c.scrollTop = c.scrollHeight; return true; })()`);
    await sleep(300);
    const gone = await app.run(`${rowsOf}[0].getBoundingClientRect().bottom < document.querySelector('.col').getBoundingClientRect().top`);
    const at = await app.run(`document.querySelector('.col').scrollTop`);
    await app.run(`__hold(() => ${rowsOf}.at(-1).click())`);
    await app.run(`__seek(0)`);
    const seen = await app.run(SEEN);
    lawful(seen);
    const parts = seen.filter(comesUp).map((a) => a.on);
    assert.ok(parts.some((c) => /\bwho\b/.test(c)) && parts.some((c) => /\bmsgs\b/.test(c)), J(parts));
    assert.ok(!parts.some((c) => /\b(comp|cmp|thh|pane|th-foot)\b/.test(c)), `the head and the composer stand: ${J(parts)}`);
    if (gone) {
      const m = await app.run(`(() => { const m = ${MARK}.getBoundingClientRect(), c = document.querySelector('.col').getBoundingClientRect(); return { foot: m.bottom, top: c.top }; })()`);
      assert.ok(Math.abs(m.foot - m.top) <= 1.5, `just past the edge: ${J(m)}`);
    }
    assert.equal(await app.run(`document.querySelector('.col').scrollTop`), at, "the list is scrolled as it was");
    await app.run(`__let()`);
    await clean(app);
    // A new one stands in the middle of its pane, not where a thread's parts do: it comes up whole, and so does a thread
    // gone to from it.
    const whole = async (act, there) => {
      await sleep(300);
      await app.run(FORGET);
      await press(app, act);
      await app.until(there, 10_000);
      await app.until(`window.__n9d.some((a) => a.ms === 110)`, 20_000);
      await clean(app);
      return (await app.run(SEEN)).filter(comesUp).map((a) => a.on);
    };
    const calm = await whole(`document.querySelector('.sh .ib[aria-label="New discussion"]')`, `!!document.querySelector('.th.fresh[data-calm]')`);
    assert.ok(calm.length === 1 && /\bpane\b/.test(calm[0]), J(calm));
    // In sight first: what is below the fold takes no press.
    await app.run(`(${rowsOf}[0].scrollIntoView({ block: 'center' }), true)`);
    const back = await whole(`${rowsOf}[0]`, `!!document.querySelector('.th:not(.fresh) .msgs')`);
    assert.ok(back.length === 1 && /\bpane\b/.test(back[0]), J(back));
  } finally {
    await app.send("Emulation.clearDeviceMetricsOverride");
  }
});

test("a thread's row pressed under the mouse: it stays lit until the mark is over it, and the mark goes under its actions as under the rest of it", { skip }, async () => {
  const app = await desktop();
  const { rows } = await import("./deliverables-seed.mjs");
  const project = app.world.projects[0];
  const id = rows(app.hub, "thread").find((t) => t.project === project && t.state !== "archived").id;
  await go(app, { project, screen: { kind: "thread", id } }, `!!document.querySelector('.th .msgs')`);
  const rowsOf = `[...document.querySelectorAll('.col li.trw > .row')].filter((b) => b.getClientRects().length)`;
  assert.ok((await app.run(`${rowsOf}.length`)) > 5, "threads enough to go far");
  // The middle of a row: its actions stand at its end, the left one right to left.
  const mid = (expr) => app.run(`(() => { const r = (${expr}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  for (const [far, dir] of [[1, "ltr"], [4, "ltr"], [2, "rtl"]]) {
    await app.run(`(document.documentElement.dir = ${J(dir)}, ${rowsOf}[0].scrollIntoView({ block: 'center' }), true)`);
    await app.run(`(window.__from = ${rowsOf}[0], window.__from.click(), true)`);
    await app.until(`window.__from.hasAttribute('aria-current')`, 10_000);
    await clean(app);
    await app.run(LIST_STILL);
    const at = `${dir}, ${far} away`;
    await app.run(`(window.__to = ${rowsOf}[${rowsOf}.findIndex((b) => b.hasAttribute('aria-current')) + ${far}], true)`);
    const to = `window.__to`, plate = `${to}.parentElement.querySelector(':scope > .ra')`;
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await mid(to)) });
    await sleep(250);
    assert.equal(await app.run(`getComputedStyle(${plate}).display`), "flex", "its actions are on it");
    const lit = await app.run(`${RGB}(getComputedStyle(${to}).backgroundColor)`);
    // A name of one letter leaves the row bare but for its ends: its ground is seen beside the actions and between them.
    const was = await app.run(`(() => { const o = ${to}.querySelector('.one'); const w = o.textContent; o.textContent = 'i'; return w; })()`);
    const clip = await app.run(boxOf(to));
    // Beside the plate, in its fade, in it before the first icon, and past the last one.
    const look = await app.run(`(() => { const r = ${to}.getBoundingClientRect(), p = ${plate}.getBoundingClientRect(), x = (v) => ${J(dir)} === 'rtl' ? p.right - v - r.left : p.left + v - r.left; return [x(-14), x(6), x(14)]; })()`);
    await app.run(FORGET);
    await app.run(`__hold(() => ${to}.click())`);
    for (const share of [0, 0.04, 0.08, 0.15, 0.3, 0.6, 0.9999]) {
      await app.run(`__seek(${share})`);
      const under = await app.run(`(() => { const c = getComputedStyle(document.querySelector('[data-u-mark="under"]')); return [c.opacity, ${RGB}(c.backgroundColor)]; })()`);
      assert.deepEqual(under, ["1", lit], `${at}, ${share}: the row stays lit`);
      await sleep(40);
      const seam = await columns(app, await picture(app, clip), look);
      assert.ok(seam <= 1, `${at}, ${share}: the ground is one from end to end, not ${seam} of 255 apart where its actions stand`);
    }
    // (A message of the demo's own, sent this moment in the thread opened, grows by its own rule.)
    lawful((await app.run(SEEN)).filter((x) => !/\bme-b\b/.test(x.on)));
    // A long name, cut where the plate comes back: nothing of it changes as the mark lands. (Kept to one line: put in once
    // the mark is on its way, a second would make the row grow under it. A name on two lines has the next test.)
    await app.run(`(() => { const o = ${to}.querySelector('.one'); o.textContent = 'A name long enough to run under the actions at the end of its row'; o.style.cssText = 'display:block;overflow:hidden;white-space:nowrap'; return true; })()`);
    await sleep(60);
    const last = await picture(app, clip);
    await app.run(`__let()`);
    await clean(app);
    await sleep(300);
    const changed = await apart(app, last, await picture(app, clip));
    assert.ok(changed <= 40, `${at}: ${changed} pixels change as it lands`);
    assert.equal(await app.run(`${plate}.querySelectorAll('[data-u-mark]').length`), 0, "nothing kept");
    await app.run(`(() => { const o = ${to}.querySelector('.one'); o.textContent = ${J(was)}; o.removeAttribute('style'); return true; })()`);
  }
  await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
  // From where no row is open there is no mark, and the row wears its tone at once: so does what its actions stand on.
  await press(app, `document.querySelector('.sh .ib[aria-label="New discussion"]')`);
  await app.until(`!!document.querySelector('.th.fresh') && !document.querySelector('.col .row[aria-current]')`, 10_000);
  await app.run(LIST_STILL);
  await app.run(`(window.__to = ${rowsOf}[1], true)`);
  const first = `window.__to`;
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await mid(first)) });
  await sleep(250);
  const once = await app.run(`(${first}.click(), new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r({ open: ${first}.hasAttribute('aria-current'), on: ${first}.parentElement.querySelector(':scope > .ra').getAnimations().length })))))`);
  assert.deepEqual(once, { open: true, on: 0 });
  await clean(app);
});

// A test each, here and below: every screen is a demo and a Chrome of its own (its scale and pointers are said as Chrome
// starts: neither touch emulation nor emulated media can say an iPad's two), and together they outlast one test's time.
for (const [device, size, foot] of [["a desktop", {}, 32], ["a desktop, a pixel to a pixel", { scale: 1 }, 32], ["a desktop, a pixel and a quarter to a pixel", { scale: 1.25 }, 32], ["an iPad with a trackpad", { width: 834, height: 1194, hover: false, chrome: TRACKPAD_FLAGS }, 44]])
  test(`a thread's name on two lines, pressed under the mouse (${device}): its second line stays whole all the way and its words in colour, its first is cut only where the actions stand, and they stand within its round end`, { skip }, async (t) => {
    const { cmd } = await import("./deliverables-seed.mjs");
    const { demoAtRest } = await import("./browser.mjs");
    // A demo that comes to rest, and two threads of the test's own that never take a turn: no row moves under the mouse.
    const app = await moving({ ...size, quiet: true, signal: t.signal });
    try {
      await demoAtRest(app);
      assert.deepEqual(await app.run(`[matchMedia('(pointer: coarse)').matches, matchMedia('(any-hover: hover)').matches]`), [foot === 44, true], `${device}: its first pointer, and one that hovers`);
      const project = app.world.projects[0];
      const [from, to] = ["Vendor shortlist", TWO_LINES].map((title) => `document.querySelector('.col li.trw[data-row-id="${cmd(app.hub, "thread.create", { project, title, harness: "claude-code" }).result.output.row.id}"] > .row')`);
      await go(app, { project, screen: { kind: "overview" } }, `!!${from}?.getClientRects().length && !!${to}?.getClientRects().length`);
      // Opened until it is read (its words lose their weight a moment after), so that they keep it when it is pressed.
      const unread = `/new/.test(${to}.parentElement.dataset.reading ?? '')`;
      for (let tries = 0; tries === 0 || (tries < 5 && (await app.run(unread))); tries++) {
        await app.run(`(${to}.click(), true)`);
        await app.until(`${to}.hasAttribute('aria-current')`, 10_000);
        await sleep(800);
        await app.run(`(${from}.click(), true)`);
        await app.until(`${from}.hasAttribute('aria-current') && !${to}.hasAttribute('aria-current')`, 10_000);
        await sleep(300);
      }
      assert.equal(await app.run(unread), false, `${device}: read`);
      for (const dir of ["ltr", "rtl"]) {
        const at = `${device}, ${dir}`;
        await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await app.run(`(${from}.click(), true)`);
        await app.until(`${from}.hasAttribute('aria-current') && !${to}.hasAttribute('aria-current')`, 10_000);
        await clean(app);
        await app.run(LIST_STILL);
        await app.run(`(${to}.scrollIntoView({ block: 'center' }), true)`);
        await sleep(200);
        // Its actions are on it before it is pressed: a row that moved from under the mouse has none, and is gone to again.
        const hovered = `getComputedStyle(${to}.parentElement.querySelector(':scope > .ra')).display === 'flex' && ${to}.parentElement.matches(':hover')`;
        for (let tries = 0; tries === 0 || (tries < 5 && !(await app.run(hovered))); tries++) {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 700, y: 450 });
          const mid = await app.run(`(() => { const r = ${to}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 16 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...mid });
          await sleep(300);
        }
        assert.equal(await app.run(hovered), true, `${at}: its actions are on it`);
        assert.equal(await overhang(app, to), 0, `${at}: its actions' ground is within the row's round end`);
        // The row's own words, and those of the rows over and under it: under one and a half device pixels to one, in colour,
        // with a thread at work above them too, as there mostly is: its mark spins on a layer of its own.
        const RUNNING = `document.querySelector('.col .mk[data-test-running]')`;
        const running = (on) => app.run(on ? `(() => { const all = [...document.querySelectorAll('.col li.trw > .row')].filter((b) => b.getClientRects().length), over = all[all.indexOf(${to}) - 1]; over.insertAdjacentHTML('beforeend', '<span class="mk" data-test-running><span class="run mv"><i></i></span></span>'); return [over.getBoundingClientRect().bottom <= ${to}.getBoundingClientRect().top, ${RUNNING}.firstChild.getAnimations().some((a) => a.playState === 'running'), !!${RUNNING}.getClientRects().length]; })()` : `(${RUNNING}.remove(), true)`);
        const colours = async () => {
          const boxes = await app.run(`(() => { const r = ${to}.getBoundingClientRect(), c = document.querySelector('.col').getBoundingClientRect(), top = Math.max(c.top, r.top - 260), foot = Math.min(c.bottom, r.bottom + 260); return [{ top: r.top, left: r.left, width: r.width, height: r.height }, { top, left: c.left, width: c.width, height: r.top - 4 - top }, { top: r.bottom + 4, left: c.left, width: c.width, height: foot - r.bottom - 4 }]; })()`);
          const n = [];
          for (const b of boxes) n.push(await coloured(app, await picture(app, b)));
          return n;
        };
        const still = await colours();
        const lowRes = (size.scale ?? 2) < 1.5;
        if (lowRes) {
          assert.deepEqual(await running(true), [true, true, true], `${at}: a thread at work in the row above`);
          await sleep(100);
          const beside = await colours();
          assert.ok(beside.every((n, i) => n >= 0.95 * still[i]), `${at}: at rest, every word keeps its colour beside a thread at work: ${J({ still, beside })}`);
        }
        const gliding = [];
        await app.run(`__hold(() => ${to}.click())`);
        const look = await app.run(LINES(to));
        // All of the second line: from the first's own foot.
        look.second = { ...look.second, top: look.first.top + look.first.height, height: look.second.top + look.second.height - look.first.top - look.first.height };
        assert.ok(look.lines === 2 && Math.abs(look.plate - foot) < 1 && look.row > look.plate + 4, `${at}: two lines, the actions over the first: ${J(look)}`);
        const words = await app.run(`${RGB}(getComputedStyle(${to}.querySelector('.one')).color)`);
        const open = await app.run(`${RGB}(getComputedStyle(${MARK}).backgroundColor)`);
        const ink = async (box) => app.run(inked(await picture(app, box), words, open));
        const icons = (on) => app.run(`(${to}.parentElement.querySelectorAll(':scope > .ra > .ib').forEach((b) => (b.style.visibility = ${J(on ? "" : "hidden")})), true)`);
        const ground = (on) => app.run(`(${to}.parentElement.querySelector('[data-u-mark="plate"]').style.display = ${J(on ? "" : "none")}, true)`);
        // Each frame beside the same one with no ground under the actions: that under the letters' edges is another as the mark comes.
        const [seconds, bares] = [[], []];
        // Where the actions' ground could be under the first line: their own box's width, from a pixel under that line's foot,
        // which a part of a device pixel may share (the second's letters are 4 further down).
        const under = await app.run(`(() => { const r = ${to}.getBoundingClientRect(), a = ${to}.parentElement.querySelector(':scope > .ra').getBoundingClientRect(), foot = ${to}.querySelector('.one').getBoundingClientRect().top + 21; return { left: a.left, top: foot, width: a.width, height: r.bottom - foot }; })()`);
        for (const share of [0, 0.1, 0.3, 0.6]) {
          await app.run(`__seek(${share})`);
          await sleep(40);
          gliding.push(await colours());
          seconds.push(await ink(look.second));
          assert.equal(await app.run(`getComputedStyle(${to}).maskImage`), "none", `${at}: no mask on the row`);
          await icons(false);
          const covered = [await picture(app, under)];
          await ground(false);
          bares.push(await ink(look.second));
          const uncovered = await picture(app, under);
          await ground(true);
          covered.push(await picture(app, under));
          // (Drawn twice: at a fraction of a device pixel Chrome may draw one frame again a pixel or two another way. What the
          // ground itself changed would be in both.)
          const over = [];
          for (const c of covered) over.push(await apart(app, c, uncovered, 1));
          assert.equal(Math.min(...over), 0, `${at}, ${share}: under the first line, the row is as with nothing over it: ${J(over)}`);
          assert.equal(await ink(look.first), 0, `${at}, ${share}: nothing of the first line where the actions stand`);
          await icons(true);
        }
        // With none at all: what there is to lose, on either line.
        await ground(false);
        await icons(false);
        const [first, second] = [await ink(look.first), await ink(look.second)];
        await icons(true);
        await ground(true);
        assert.ok(first > 0 && second > 40, `${at}: words under the actions, and below them: ${J({ first, second })}`);
        await app.run(`__seek(0.9999)`);
        await sleep(40);
        // All of the row, its round end too.
        const clip = await app.run(boxOf(to));
        const last = await picture(app, clip);
        await app.run(`__let()`);
        await clean(app);
        await sleep(300);
        const landed = await ink(look.second);
        // (Their edges are drawn on another tone before the mark is under them, a few pixels in a hundred either way: each
        // frame is held above to the same one with nothing over it, to the pixel.)
        const same = (n) => Math.abs(n - landed) <= Math.max(2, landed * 0.06);
        assert.ok(seconds.every(same), `${at}: the second line whole on every frame: ${J({ seconds, landed, second })}`);
        assert.ok(same(second) && seconds.every((n, i) => Math.abs(n - bares[i]) <= 2), `${at}: as it is with nothing over it: ${J({ seconds, bares, second, landed })}`);
        const changed = await apart(app, last, await picture(app, clip));
        assert.ok(changed <= 40, `${at}: ${changed} pixels change as it lands`);
        // Chrome smooths words in colour under one and a half device pixels to one, on an opaque layer alone: on every
        // frame as at rest, the row pressed and the rows beside it.
        const done = await colours();
        t.diagnostic(`${at}: words in colour, the row's, those over it and those under it: still ${J(still)}, gliding ${J(gliding)}, landed ${J(done)}; ${changed} pixels change as it lands`);
        if (lowRes) {
          assert.ok([...still, ...done].every((n) => n > 400), `${at}: words in colour at rest: ${J({ still, done })}`);
          // (Under it is the row left, whose words go from the open row's tone to the others', in the first frame.)
          for (const [i, [own, over, below]] of gliding.entries()) assert.ok(own >= 0.85 * Math.min(still[0], done[0]) && over >= 0.95 * still[1] && below >= 0.95 * Math.min(still[2], done[2]), `${at}, frame ${i}: they keep it: ${J({ still, gliding, done })}`);
          await running(false);
        }
        assert.equal(await app.run(`${to}.parentElement.querySelectorAll(':scope > .ra [data-u-mark]').length`), 0, "nothing kept");
        assert.equal(await overhang(app, to), 0, `${at}: its actions' ground is within the open row's round end`);
        // In High Contrast the open row's ground is the system's, some of it seen through: no line where the actions' ends.
        const media = (forced) => app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "no-preference" }, { name: "forced-colors", value: forced ? "active" : "none" }] });
        await media(true);
        await sleep(200);
        const ends = await app.run(`(() => { const r = ${to}.getBoundingClientRect(), a = ${to}.parentElement.querySelector(':scope > .ra').getBoundingClientRect(), f = ${to}.querySelector('.one').getBoundingClientRect().top + 20; return { left: a.left, top: r.top + 16, width: a.width, height: f + 6 - r.top - 16 }; })()`);
        const plain = (more) => app.run(`((document.getElementById('plain') ?? document.head.appendChild(Object.assign(document.createElement('style'), { id: 'plain' }))).textContent = ${J("li.trw>.ra>.ib{visibility:hidden!important}li.trw>.row>*{opacity:0!important}")} + ${J(more)}, ${drawnTwice})`);
        await plain("");
        const withIt = await picture(app, ends);
        await plain("li.trw>.ra{opacity:0!important}");
        assert.equal(await apart(app, withIt, await picture(app, ends)), 0, `${at}: in High Contrast, no line at their ground's foot`);
        await app.run(`(document.getElementById('plain').remove(), true)`);
        await media(false);
        await sleep(200);
      }
    } finally {
      await app.close();
    }
  });

for (const [device, size, tall] of [["an iPad with a trackpad", { width: 834, height: 1194, hover: false, chrome: TRACKPAD_FLAGS }, 44], ["a phone-wide window under a mouse", { width: 390, height: 844 }, 44], ["a desktop", {}, 32]])
  test(`a row's actions, where they show (${device}): 28px faces on its first line, pressed over a finger's whole 44, their ground within its round end and off its second line`, { skip }, async (t) => {
    const { cmd } = await import("./deliverables-seed.mjs");
    const { demoAtRest } = await import("./browser.mjs");
    const app = await moving({ ...size, quiet: true, signal: t.signal });
    try {
      await demoAtRest(app);
      const project = app.world.projects[0];
      const to = `document.querySelector('.col li.trw[data-row-id="${cmd(app.hub, "thread.create", { project, title: TWO_LINES, harness: "claude-code" }).result.output.row.id}"] > .row')`;
      await go(app, { project, screen: { kind: "none" } }, `!!${to}?.getClientRects().length`);
      for (const dir of ["ltr", "rtl"]) {
        const at = `${device}, ${dir}`;
        await app.run(`(document.documentElement.dir = ${J(dir)}, ${to}.scrollIntoView({ block: 'center' }), true)`);
        await app.run(LIST_STILL);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 5 });
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await app.run(`(() => { const r = ${to}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 16 }; })()`)) });
        await sleep(300);
        const got = await app.run(`(() => {
          const li = ${to}.parentElement, r = ${to}.getBoundingClientRect(), a = li.querySelector(':scope > .ra'), p = a.getBoundingClientRect(), name = ${to}.querySelector('.one').getBoundingClientRect();
          const icons = [...a.querySelectorAll(':scope > :is(.row-more, .stl)')].map((b) => { const q = b.getBoundingClientRect(), x = q.left + q.width / 2; let hit = 0; for (let y = 0.5; y < ${tall}; y++) if (b.contains(document.elementFromPoint(x, r.top + y))) hit++; return { w: q.width, h: q.height, mid: q.top + q.height / 2 - r.top, foot: q.bottom - r.top, hit }; });
          return { shown: getComputedStyle(a).display, inside: p.left >= r.left && p.right <= r.right, ground: parseFloat(getComputedStyle(a).backgroundSize.split(' ')[1]), line: name.top - r.top + 20, two: Math.round(name.height / 20), icons };
        })()`);
        assert.ok(got.shown === "flex" && got.two === 2 && got.inside && got.icons.length === 2, `${at}: ${J(got)}`);
        assert.equal(got.ground, got.line, `${at}: their ground ends where the first line does`);
        for (const i of got.icons) {
          assert.deepEqual([i.w, i.h, i.mid], [28, 28, tall / 2], `${at}: on the first line: ${J(got)}`);
          assert.ok(i.hit >= (tall === 44 ? 44 : 28), `${at}: pressed over all of it: ${J(got)}`);
          // The circle under the one pointed at ends over the second line's letters (its box has 4px and more over them).
          assert.ok(i.foot <= got.line + 4, `${at}: ${J(got)}`);
        }
        assert.equal(await overhang(app, to), 0, `${at}: within the row's round end`);
        // No pixel of the second line is another with them there.
        const second = await app.run(`(() => { const r = ${to}.getBoundingClientRect(); return { top: r.top + ${got.line}, left: r.left, width: r.width, height: r.height - ${got.line} }; })()`);
        const shown = (v) => app.run(`(${to}.parentElement.querySelector(':scope > .ra').style.opacity = ${J(v)}, ${drawnTwice})`);
        const on = await picture(app, second);
        await shown("0");
        const off = await picture(app, second);
        await shown("");
        assert.equal(await apart(app, on, off), 0, `${at}: its second line is whole`);
      }
    } finally {
      await app.close();
    }
  });

/** From now on: whether a motion of N9e's (an ask handed on, a file carried) was under way on any frame. */
const OTHER = `(() => { window.__other = 0; const look = () => { if (document.documentElement.hasAttribute('data-morph') || document.querySelector('[data-pull]') || document.getAnimations().some((a) => a.id === 'n9e' && a.playState === 'running')) window.__other++; requestAnimationFrame(look); }; look(); return true; })()`;

test("an ask handed on, a file carried (N9e): that is the motion, and the screen does not come up under it as well", { skip }, async (t) => {
  const seeded = (app) => JSON.parse(execFileSync(process.execPath, [resolve(here, "../demo/polish-review.mjs"), "--dir", dirname(app.hub)]).toString().trim().split("\n").at(-1));
  const POSTER = `[...document.querySelectorAll('.app.r27:not(.pull-cover) [data-deliverable]')].find((c) => c.querySelector('img'))`;
  const poster = async (app, { project, poster: id }) => {
    await go(app, { project, screen: { kind: "thread", id } }, `${POSTER}?.querySelector('img')?.naturalWidth > 0`);
    await app.until(`/holds up from across a street/.test(document.querySelector('.th .msgs')?.innerText ?? '') && !document.querySelector('.th .live :is(.tk, .arun)')`, 120_000);
    await app.run(`(${POSTER}.scrollIntoView({ block: 'center' }), true)`);
    await sleep(900);
  };
  /** `act`, until `there`: N9e's own motion was seen, and no screen came up or settled beside it. */
  const alone = async (app, what, act, there) => {
    await sleep(1700);
    await app.run(FORGET);
    await app.run(`(window.__other = 0, true)`);
    await act();
    // (Over when it is over: a machine with no graphics chip draws a file's move slowly.) Not there, it says what is.
    const now = `({ at: location.hash.slice(0, 90), asks: document.querySelector('.main.akv[data-ask]')?.dataset.ask ?? null, files: [...document.querySelectorAll('section.dlv')].map((d) => [d.dataset.placement, !!d.querySelector('.dla-stage'), !!d.querySelector('.dla-stage[data-wait]')]), morph: document.documentElement.dataset.morph ?? null, other: window.__other })`;
    await app.until(there, 30_000).catch(async (e) => assert.fail(`${what}: ${J(await app.run(now))}: ${e.message}`));
    await sleep(900);
    const seen = await app.run(SEEN);
    assert.ok((await app.run(`window.__other`)) > 0, `${what}: its own motion plays`);
    assert.deepEqual(seen.filter((a) => comesUp(a) || settles(a)).map((a) => a.on), [], `${what}: and nothing comes up as well`);
    lawful(seen);
    await clean(app);
  };
  await t.test("a desktop", async (t) => {
    const app = await moving({ quiet: true, signal: t.signal });
    try {
      const seed = seeded(app);
      const SHOWN = `(document.querySelector('.main.akv[data-ask]')?.dataset.ask ?? null)`;
      const row = `document.querySelector('.main.akn li[data-ask-id] > .ar')`;
      await go(app, { project: seed.project, screen: { kind: "needs" } }, `document.querySelectorAll('.main.akn li[data-ask-id]').length >= 3`);
      await app.run(OTHER);
      // Opened from the list there is no other motion: it comes up. (What the rest of this test must not see is seen here.)
      await press(app, row);
      await app.until(`${SHOWN} !== null`, 10_000);
      await sleep(600);
      assert.ok((await app.run(SEEN)).some(comesUp), "an ask opened from the list comes up");
      const other = async (what, act) => {
        const was = await app.run(SHOWN);
        await alone(app, what, act, `${SHOWN} !== null && ${SHOWN} !== ${J(was)}`);
      };
      await other("the next ask", () => press(app, `document.querySelector('.main.akv [aria-label="Next ask"]')`));
      await other("the one before", () => press(app, `document.querySelector('.main.akv [aria-label="Previous ask"]')`));
      await other("an ask answered", () => press(app, `document.querySelector('.main.akv .akb .btn.pri')`));
      // Its Undo stands 7s in the window's corner, over the bar's buttons: a press there meanwhile is the toast's.
      await app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 20_000);

      await poster(app, seed);
      const at = (p) => `!!document.querySelector('section.dlv[data-placement=${p}] .dla-stage:not([data-wait])')`;
      const button = (re) => `[...document.querySelectorAll('section.dlv .dlv-bar button')].find((b) => ${re}.test(b.getAttribute('aria-label') ?? b.title ?? ''))`;
      await press(app, `${POSTER}.querySelector('img')`);
      await app.until(at("panel"), 20_000);
      for (const [what, re, to] of [["a file to Full screen", /^Expand/, "fullpage"], ["to Compare", /^Compare/, "compare"], ["back to Full screen", /^Compare/, "fullpage"], ["back beside its thread", /^Show beside/, "panel"]])
        await alone(app, what, () => press(app, button(re)), `${at(to)} && !document.documentElement.hasAttribute('data-morph')`);
    } finally {
      await app.close();
    }
  });
  await t.test("an iPad, a file put back in its card by a finger", async (t) => {
    const app = await moving({ quiet: true, width: 834, height: 1194, signal: t.signal }, { touch: true });
    try {
      await poster(app, seeded(app));
      await app.run(OTHER);
      await press(app, `${POSTER}.querySelector('img')`, { touch: true });
      await app.until(`!!document.querySelector('.dlv[data-placement=fullpage] .dla-stage:not([data-wait]) .dla-img')`, 20_000);
      const touch = (type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p[0], y: p[1], id: 1 }] : [] });
      await alone(app, "a file carried back", async () => {
        await touch("touchStart", [400, 420]);
        for (let i = 1; i <= 16; i++) await touch("touchMove", [400 - i, 420 + i * 24]), await sleep(16);
        await touch("touchEnd");
      }, `!!document.querySelector('.app.r27 > .th') && !document.querySelector('.dlv[data-placement=fullpage]')`);
    } finally {
      await app.close();
    }
  });
});

test("the first message sent from Home, and from a project's overview: its bubble grows, and nothing under it dims or moves", { skip }, async (t) => {
  const app = await moving({ signal: t.signal });
  try {
    const RTE = `[...document.querySelectorAll('.app.r27 > :is(.main, .th) .comp .rte')].find((e) => e.getClientRects().length)`;
    for (const [name, where] of [["Home", { project: null, screen: { kind: "none" } }], ["an overview", { project: app.world.projects[0], screen: { kind: "overview" } }]]) {
      await go(app, where, `!!${RTE}`);
      await press(app, RTE);
      await app.send("Input.insertText", { text: "Ship it when it is green." });
      await app.until(`!${RTE}.hasAttribute('data-empty')`, 5000);
      await app.run(FORGET);
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, ...(type === "keyDown" ? { text: "\r" } : {}) });
      await app.until(`window.__n9d.some((a) => /\\bme-b\\b/.test(a.on))`, 20_000).catch(async () => assert.fail(`${name}: no bubble grew: ${J((await app.run(SEEN)).map((a) => [a.on, a.ms]))}`));
      await sleep(600);
      const seen = await app.run(SEEN);
      lawful(seen.filter((a) => !/\bme\b/.test(a.on)));
      assert.equal(seen.filter((a) => /\bme-b\b/.test(a.on)).length, 1, `${name}: once`);
      // On the bubble, never the message's own box: the thread reads where it stands to hold it (prompt-to-top).
      assert.deepEqual(seen.filter((a) => /\bme-snt\b/.test(a.on)).map((a) => a.on), [], `${name}: the message's own box stands`);
      assert.deepEqual(seen.filter((a) => comesUp(a) || settles(a)).map((a) => a.on), [], `${name}: the screen under it stands`);
      await clean(app);
    }
  } finally {
    await app.close();
  }
});

test("a finger's swiped row, a phone's and an iPad's: its tray slides as it is let go, opening and closing", { skip }, async (t) => {
  for (const [width, height] of [[390, 844], [834, 1194]]) {
    const app = await moving({ width, height, signal: t.signal }, { touch: true });
    try {
      const LI = `[...document.querySelectorAll('.col li.trw')].find((l) => l.querySelector(':scope > .row')?.getClientRects().length)`;
      await go(app, { project: null, screen: { kind: "none" } }, `!!${LI}`);
      await app.run(`(window.__li = ${LI}, true)`);
      const let_go = (sw, from, to) => `(() => { const li = __li, ra = li.querySelector(':scope > .ra'); li.dataset.swDir = 'left'; li.dataset.sw = 'move'; li.style.setProperty('--sx', '${from}px'); ra.getBoundingClientRect(); li.dataset.sw = ${J(sw)}; li.style.setProperty('--sx', '${to}px'); const s = getComputedStyle(ra); return { by: s.transitionProperty.split(', '), for: s.transitionDuration.split(', '), ran: ra.getAnimations().map((a) => a.transitionProperty).sort() }; })()`;
      for (const [sw, from, to] of [["open", -30, -160], ["close", -160, 0]]) {
        const got = await app.run(let_go(sw, from, to));
        assert.deepEqual([got.by, got.for], [["transform", "clip-path"], ["0.22s", "0.22s"]], `${width}, ${sw}: ${J(got)}`);
        assert.deepEqual(got.ran, ["clip-path", "transform"], `${width}, ${sw}: it slides, and is uncovered as it does`);
        await sleep(350);
      }
      await app.run(`(delete __li.dataset.sw, delete __li.dataset.swDir, __li.style.removeProperty('--sx'), true)`);
    } finally {
      await app.close();
    }
  }
});

test("Settings and a wiki: the areas and the list stand, the page alone comes up; a sub-wiki opened by its name unfolds", { skip }, async () => {
  const app = await desktop();
  await go(app, { project: null, screen: { kind: "settings-page", area: "general" } }, `document.querySelectorAll('.us-side-row').length > 4`);
  await press(app, `document.querySelectorAll('.us-side-row')[4]`);
  await app.until(`window.__n9d.length > 2`, 20_000);
  let seen = await app.run(SEEN);
  lawful(seen);
  assert.equal(seen.filter(isMark).length, 1);
  assert.deepEqual(seen.filter(comesUp).map((a) => /us-page/.test(a.on)), [true], J(seen.map((a) => a.on)));
  await clean(app);
  const project = app.world.projects[0];
  await go(app, { project, screen: { kind: "wiki", slug: "rules" } }, `!!document.querySelector('.wk-doc') && document.querySelectorAll('.wk-nav .wk-row').length > 2`);
  await press(app, `[...document.querySelectorAll('.wk-nav .wk-row:not([aria-current])')].at(-1)`);
  await app.until(`window.__n9d.length > 2`, 20_000);
  seen = await app.run(SEEN);
  assert.equal(seen.filter(isMark).length, 1, J(seen));
  assert.deepEqual(seen.filter(comesUp).map((a) => a.on), ["wk-doc"]);
  await clean(app);
  const SEC = `document.querySelector('.wk-nav .wk-sec:not([data-open]) .wk-shl')`;
  if (await app.run(`!!${SEC}`)) {
    await sleep(300);
    await app.run(FORGET);
    await press(app, SEC);
    await app.until(`!!document.querySelector('.wk-nav .wk-sec[data-open]')`, 3000);
    await sleep(60);
    seen = await app.run(SEEN);
    assert.ok(seen.some((a) => a.ms === 220 && a.kf.some((f) => "clipPath" in f || "opacity" in f)), `its docs unfold: ${J(seen.map((a) => [a.on, a.ms]))}`);
    await clean(app);
  }
});

// A long page has its sections listed under its row (settings/onPage.ts). They go as it is left, so the rows under them
// stand higher from that moment: the mark goes to where the row pressed stands then.
test("Settings, a long page left for one under it, and for one over it: its sections are gone, and the mark lands on the row where that stands now", { skip }, async () => {
  const app = await desktop();
  const ROWS = `[...document.querySelectorAll('.us-side .us-side-row')].filter((b) => b.getClientRects().length)`;
  const SUBS = `document.querySelectorAll('.us-side-sub').length`;
  const long = { project: null, screen: { kind: "settings-page", area: "projects", path: [app.world.projects[0]] } };
  for (const way of [1, -1]) {
    const at = way > 0 ? "the row under it" : "a row over it";
    await go(app, long, `${SUBS} >= 4 && ${ROWS}.some((b) => b.hasAttribute('aria-current'))`);
    await app.run(`(window.__from = ${ROWS}.find((b) => b.hasAttribute('aria-current')), window.__to = ${ROWS}[${ROWS}.indexOf(__from) + ${way}], __to.scrollIntoView({ block: 'nearest' }), true)`);
    await sleep(300);
    const before = await app.run(boxOf("__to"));
    const list = await app.run(`document.querySelector('.us-side .us-side-row').getBoundingClientRect().top`);
    assert.ok((await app.run(`__hold(() => __to.click())`)) > 0, `${at}: it moves`);
    assert.equal(await app.run(`__to.hasAttribute('aria-current')`), true, `${at}: open at once`);
    await app.run(`__seek(0)`);
    const [left, start] = [await app.run(boxOf("__from")), await app.run(boxOf(MARK))];
    assert.ok(near(left, start), `${at}: the mark goes from the row left: ${J({ left, start })}`);
    await app.run(`__seek(0.9999)`);
    const [now, end] = [await app.run(boxOf("__to")), await app.run(boxOf(MARK))];
    assert.ok(near(now, end), `${at}: and lands on the row pressed: ${J({ now, end, before })}`);
    // (Whatever the list scrolled by as it grew shorter is not the row's own way.)
    const scrolled = (await app.run(`document.querySelector('.us-side .us-side-row').getBoundingClientRect().top`)) - list;
    const went = before.top - (now.top - scrolled);
    assert.ok(way > 0 ? went > 80 : Math.abs(went) < 1, `${at}: it stands ${went}px higher than it was pressed at`);
    await app.run(`__let()`);
    await clean(app);
    assert.ok(near(now, await app.run(boxOf("__to"))), `${at}: and stays there`);
  }
});

test("the Inbox and an outcome, what is open beside them: the open row's ground glides, the list stands, only what is open comes up", { skip }, async () => {
  const app = await desktop();
  const { rows } = await import("./deliverables-seed.mjs");
  const LIST = ".main.akn", OPEN = `document.querySelector('.main.akn .akr-op')`;
  const other = `[...document.querySelectorAll('.main.akn li.akr:not(.akr-op) > .ar')].filter((b) => b.getClientRects().length)`;
  await go(app, { project: null, screen: { kind: "needs" } }, `${other}.length > 3`);
  await app.run(`(${other}[0].click(), true)`);
  await app.until(`!!${OPEN} && !!document.querySelector('.main.akv, .main.akn ~ .main')`, 10_000);
  await sleep(1700);
  await app.run(FORGET);
  await app.run(`(window.__list = document.querySelector('${LIST}'), true)`);
  await press(app, `${other}[1]`);
  await app.until(`window.__n9d.length > 2`, 20_000);
  let seen = await app.run(SEEN);
  lawful(seen);
  assert.equal(seen.filter(isMark).length, 1, J(seen.map((a) => [a.on, a.ms])));
  assert.ok(seen.filter(comesUp).every((a) => !a.on.split(" ").includes("akn")) && seen.some(comesUp), J(seen.filter(comesUp).map((a) => a.on)));
  assert.equal(await app.run(`window.__list === document.querySelector('${LIST}')`), true, "the list is the one that stood there");
  await clean(app);
  // An outcome with two tasks or more in sight.
  const project = app.world.projects[0];
  const by = {};
  for (const i of rows(app.hub, "item")) if (i.project === project && i.outcome && !["dropped", "closed"].includes(i.state)) (by[i.outcome] ??= []).push(i.id);
  const [outcome, items] = Object.entries(by).sort((a, b) => b[1].length - a[1].length)[0];
  assert.ok(items.length > 1, "an outcome with two tasks");
  await go(app, { project, screen: { kind: "outcome", id: outcome, item: items[0] } }, `!!document.querySelector('.tko .pn.ls .ar.ot[aria-current]')`);
  const TASK = `[...document.querySelectorAll('.tko .pn.ls .ar.ot:not([aria-current])')].find((b) => b.getClientRects().length)`;
  await press(app, TASK);
  await app.until(`window.__n9d.length > 1`, 20_000);
  seen = await app.run(SEEN);
  lawful(seen);
  assert.equal(seen.filter(isMark).length, 1, J(seen.map((a) => [a.on, a.ms])));
  assert.ok(seen.filter(comesUp).every((a) => !/\b(tko|ls)\b/.test(a.on)), J(seen.filter(comesUp).map((a) => a.on)));
  await clean(app);
});

test("a phone: the dock's pill glides under New, the screens come from the side it went to; a push is the slide's alone, and a sheet going away its own", { skip }, async (t) => {
  const app = await moving({ width: 390, height: 844, signal: t.signal }, { touch: true });
  try {
    const tab = (t) => `document.querySelector('.u-dock [data-tab="${t}"]')`;
    await go(app, { project: null, screen: { kind: "none" } }, `!!${tab("needs")}`);
    const pill = await app.run(`(() => { const b = ${tab("home")}, c = getComputedStyle(b), d = document.querySelector('.u-dock').getBoundingClientRect(), r = b.getBoundingClientRect(); return { bg: c.backgroundColor, clip: c.backgroundClip, inset: r.left - d.left, tall: r.height - parseFloat(c.paddingTop) - parseFloat(c.paddingBottom) }; })()`);
    assert.notEqual(pill.bg, "rgba(0, 0, 0, 0)");
    assert.deepEqual([pill.clip, pill.inset, pill.tall], ["content-box", 6, 44]);
    await app.run(watch(tab("needs")));
    await press(app, tab("needs"), { touch: true });
    await watched(app);
    let seen = await app.run(SEEN);
    lawful(seen);
    assert.equal(seen.filter(isMark).length, 1, J(seen));
    assert.deepEqual(seen.filter(settles).map((a) => a.kf[0].translate), ["8px 0px"], "from the right, as the pill went");
    for (const f of (await app.run(`window.__frames`)).filter((x) => x.cur)) assert.ok(f.mark || f.bg === pill.bg, `a bare tab: ${J(f)}`);
    await clean(app);
    // As it lands, the pill on its way and the tab's own are the same shape: neither end changes by a pixel.
    for (const [to, from] of [["home", "needs"], ["needs", "home"]]) {
      await sleep(400);
      const ends = await app.run(`(() => { const r = ${tab(to)}.getBoundingClientRect(); return [r.left - 2, r.right - 20].map((left) => ({ left, top: r.top, width: 22, height: 24 })).concat([r.left - 2, r.right - 20].map((left) => ({ left, top: r.bottom - 24, width: 22, height: 24 }))); })()`);
      assert.ok(await app.run(`${tab(from)}.hasAttribute('aria-current')`));
      await app.run(`__hold(() => ${tab(to)}.click())`);
      await app.run(`__seek(0.9999)`);
      assert.equal(await app.run(`!!${MARK}`), true);
      await sleep(60);
      const last = [];
      for (const e of ends) last.push(await picture(app, e));
      await app.run(`__let()`);
      await clean(app);
      await sleep(400);
      for (const [i, e] of ends.entries()) assert.ok((await apart(app, last[i], await picture(app, e))) <= 6, `${to}, corner ${i}: ${await apart(app, last[i], await picture(app, e))} pixels change as it lands`);
    }
    await app.run(`(${tab("home")}.click(), true)`);
    await clean(app);
    // A tile the finger has only just let go of is still small as the mark sets out: the mark goes to its whole size.
    await sleep(300);
    await app.run(`(document.head.insertAdjacentHTML('beforeend', '<style id="small">.rail > button[data-project] { scale: 0.9 !important }</style>'), true)`);
    await app.run(`__hold(() => ${tile(1)}.click())`);
    await app.run(`__seek(0.9999)`);
    const landed = await app.run(`(() => { const m = ${MARK}.getBoundingClientRect(), t = ${tile(1)}.getBoundingClientRect(); return { m: [m.width, m.height], t: [t.width, t.height], off: [m.left + m.width / 2 - t.left - t.width / 2, m.top + m.height / 2 - t.top - t.height / 2] }; })()`);
    await app.run(`(document.getElementById('small').remove(), __let())`);
    assert.ok(landed.t[0] < 40 && landed.m.every((n) => Math.abs(n - 44) < 0.5) && landed.off.every((n) => Math.abs(n) < 0.5), J(landed));
    await clean(app);
    await go(app, { project: null, screen: { kind: "needs" } }, `${tab("needs")}.hasAttribute('aria-current')`);

    // A notice, a thread, an ask: pushed, N9b's slide and nothing beside it.
    await sleep(300);
    await app.run(FORGET);
    const { rows } = await import("./deliverables-seed.mjs");
    const t = rows(app.hub, "thread").find((x) => x.project === app.world.projects[0] && x.state !== "archived");
    await app.run(`(${tab("needs")}.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' })), __pill.go(${J({ project: t.project, screen: { kind: "thread", id: t.id } })}), true)`);
    await app.until(`!!document.querySelector('.th .msgs')`, 5000);
    await sleep(120);
    assert.deepEqual((await app.run(SEEN)).filter((a) => comesUp(a) || settles(a)), [], "a push is the slide's");
    await sleep(600);

    // More, then Files: the sheet goes down off the page, which stands there already.
    await go(app, { project: null, screen: { kind: "none" } }, `!!${tab("more")}`);
    await app.run(`(${tab("more")}.click(), true)`);
    const FILES = `[...document.querySelectorAll('.u-more-b')].find((b) => /Files/.test(b.textContent))`;
    await app.until(`!!${FILES}`, 5000);
    await sleep(500);
    await app.run(FORGET);
    await press(app, FILES, { touch: true });
    await app.until(`${tab("more")}?.getAttribute('aria-current') === 'page'`, 5000);
    await sleep(200);
    seen = await app.run(SEEN);
    assert.ok(seen.some((a) => /u-more/.test(a.on)), "the sheet leaves");
    assert.equal(seen.filter(isMark).length, 1, "the pill goes to More");
    assert.deepEqual(seen.filter(comesUp).map((a) => a.on), [], "the page under it does not come up as well");
    await clean(app);
  } finally {
    await app.close();
  }
});

/**
 * Presses each of `rows` in turn (an expression for the list, read anew each time) and holds every move to the rules: one
 * screen or part coming up, once, whole and in nothing else that moves; no property but the compositor's; nothing left.
 */
async function everyPlace(app, rows, { least, touch = false, check = () => {} }) {
  const n = await app.run(`(${rows}).length`);
  assert.ok(n >= least, `${n} rows`);
  for (let i = 0; i < n; i++) {
    const it = `(${rows})[${i}]`;
    if (await app.run(`!!(${it}).matches('[aria-current], [aria-selected=true]')`)) continue;
    const name = await app.run(`(${it}).textContent.trim().slice(0, 40)`);
    await app.run(FORGET);
    const from = await app.run(`location.hash`);
    await press(app, it, { touch });
    await app.until(`location.hash !== ${J(from)}`, 10_000);
    await app.until(`window.__n9d.some((a) => a.ms === 110)`, 10_000).catch(() => assert.fail(`${name}: nothing came up`));
    await sleep(350);
    await clean(app);
    const seen = await app.run(SEEN);
    const up = seen.filter(comesUp);
    lawful(seen);
    assert.equal(new Set(up.map((a) => a.el)).size, up.length, `${name}: once each: ${J(up.map((a) => a.on))}`);
    assert.deepEqual(up.filter((a) => a.inside).map((a) => a.on), [], `${name}: never inside what comes up`);
    // What the mark wears hides all under it: the tone a pressed row keeps until it is covered would show through else.
    assert.deepEqual((await app.run(INKS)).filter((c) => !/^rgb\(|^color\([^/]*\)$/.test(c)), [], `${name}: a place open is marked in a solid colour`);
    check(name, seen, up);
  }
}
/** The colours the places open wear, each on the row or on the layer it draws it on. */
const INKS = `[...document.querySelectorAll('.col .row[aria-current], .rail > button[aria-current], .us-side-row[aria-current], .wk-nav .wk-row[aria-current], .u-dock-b[aria-current]')].filter((e) => e.getClientRects().length).map((e) => [getComputedStyle(e).backgroundColor, getComputedStyle(e, '::before').backgroundColor].find((c) => c !== 'rgba(0, 0, 0, 0)')).filter(Boolean)`;
const SIGHT = `(b) => b.getClientRects().length > 0`;
/** The sidebar's places, and the first thread of each of its lists. */
const PLACES = `[...document.querySelectorAll('.col .row:not(.mo)')].filter(${SIGHT}).filter((b) => !b.closest('li.trw') || b.closest('li.trw') === b.closest('ul').querySelector('li.trw'))`;

test("everywhere: each place of Home's sidebar, a project's and Settings' comes up once, whole, and leaves nothing", { skip }, async () => {
  const app = await desktop();
  const project = app.world.projects[0];
  await go(app, { project: null, screen: { kind: "none" } }, `(${PLACES}).length > 4`);
  await everyPlace(app, PLACES, { least: 5 });
  await go(app, { project, screen: { kind: "overview" } }, `(${PLACES}).length > 6`);
  await everyPlace(app, PLACES, { least: 7 });
  await go(app, { project: null, screen: { kind: "settings-page", area: "general" } }, `document.querySelectorAll('.us-side-row').length >= 12`);
  await everyPlace(app, `[...document.querySelectorAll('.us-side-row')].filter(${SIGHT}).slice(0, 14)`, { least: 12, check: (name, seen, up) => (assert.equal(seen.filter(isMark).length, 1, name), assert.deepEqual(up.map((a) => /\bus?-page\b/.test(a.on) || a.on), [true], name)) });
});

test("the Board: a channel picked beside its messages brings up its name, then its messages as they are drawn; the list stands", { skip }, async () => {
  const app = await desktop();
  const CHANNELS = `[...document.querySelectorAll('.ab-tree .ab-li')].filter(${SIGHT})`;
  await go(app, { project: app.world.projects[0], screen: { kind: "board" } }, `(${CHANNELS}).length > 3 && document.querySelectorAll('.ab-log .ab-row').length > 3`);
  await app.run(`(window.__tree = document.querySelector('#ab-tree'), true)`);
  await everyPlace(app, `(${CHANNELS}).slice(0, 5)`, { least: 4, check: (name, _seen, up) => assert.deepEqual(up.map((a) => a.on), ["ab-tt", "ab-logw"], name) });
  assert.equal(await app.run(`window.__tree === document.querySelector('#ab-tree')`), true, "the list is the one that stood there");
});

test("the Board on an iPad held upright: its channels are a sheet over the messages, and the sheet going off is the move", { skip }, async (t) => {
  const app = await moving({ width: 834, height: 1194, signal: t.signal }, { touch: true });
  try {
    const OPEN = `document.querySelector('.ab-bar [aria-controls="ab-tree"]')`;
    const CHANNEL = `document.querySelectorAll('.ab-tree.open .ab-li')[3]`;
    await go(app, { project: app.world.projects[0], screen: { kind: "board" } }, `!!${OPEN} && document.querySelectorAll('.ab-log .ab-row').length > 3`);
    await press(app, OPEN, { touch: true });
    await app.until(`!!${CHANNEL}`, 5000);
    await sleep(500);
    await app.run(FORGET);
    // Its messages come long after the sheet has gone, as from a slow hub: still nothing more moves.
    await app.run(`(() => { const p = __pill.the(), read = p.boardReadAt.bind(p); p.boardReadAt = async (...a) => { const got = await read(...a); await new Promise((r) => setTimeout(r, 700)); return got; }; return true; })()`);
    const [from, title] = [await app.run(`location.hash`), await app.run(`document.querySelector('#ab-title').textContent`)];
    await press(app, CHANNEL, { touch: true });
    await app.until(`location.hash !== ${J(from)} && document.querySelector('#ab-title').textContent !== ${J(title)} && document.querySelectorAll('.ab-log .ab-row').length > 0`, 10_000);
    await sleep(500);
    assert.equal(await app.run(`!!document.querySelector('.ab-tree.open')`), false, "the sheet went off");
    assert.deepEqual((await app.run(SEEN)).filter((a) => comesUp(a) || settles(a)).map((a) => a.on), [], "nothing under it comes up as well");
    await clean(app);
  } finally {
    await app.close();
  }
});

test("right to left, a phone: the dock's and the rail's marks and their screens go the mirrored way", { skip }, async (t) => {
  const app = await moving({ width: 390, height: 844, signal: t.signal }, { touch: true });
  try {
    await app.run(`(document.documentElement.dir = 'rtl', true)`);
    const tab = (t) => `document.querySelector('.u-dock [data-tab="${t}"]')`;
    await go(app, { project: null, screen: { kind: "none" } }, `!!${tab("needs")}`);
    assert.ok(await app.run(`${tab("needs")}.getBoundingClientRect().left < ${tab("home")}.getBoundingClientRect().left`), "Inbox stands to the left of Home");
    const settled = (seen) => [...new Set(seen.filter(settles).map((a) => a.kf[0].translate))];
    for (const [to, from] of [["needs", "-8px 0px"], ["home", "8px 0px"]]) {
      await everyPlace(app, `[${tab(to)}]`, { least: 1, touch: true, check: (name, seen) => (assert.equal(seen.filter(isMark).length, 1, name), assert.deepEqual(settled(seen), [from], name)) });
      await sleep(300);
    }
    await everyPlace(app, `[...document.querySelectorAll('.rail > button[data-project]')].filter(${SIGHT}).slice(0, 2)`, { least: 2, touch: true, check: (name, seen) => (assert.equal(seen.filter(isMark).length, 1, name), assert.deepEqual(settled(seen), ["-8px 0px"], name)) });
  } finally {
    await app.close();
  }
});

test("a tab strip's fill glides as a segmented control's does", { skip }, async () => {
  const app = await desktop();
  await go(app, { project: null, screen: { kind: "assistant" } }, `document.querySelectorAll('.atabs [role=tab]').length > 1`);
  await press(app, `[...document.querySelectorAll('.atabs [role=tab]')].find((b) => b.getAttribute('aria-selected') !== 'true')`);
  await app.until(`window.__n9d.some((a) => a.pseudo === '::before')`, 20_000);
  const seen = await app.run(SEEN);
  lawful(seen);
  assert.ok(seen.some((a) => /atabs/.test(a.on) && a.pseudo === "::before"), J(seen.map((a) => a.on)));
  await clean(app);
});

test("no hand, less motion, High Contrast: nothing plays, and the move is as quick", { skip }, async () => {
  const app = await desktop();
  const project = app.world.projects[0];
  await go(app, { project, screen: { kind: "runs" } }, `!!${row("Wiki")}`);
  await app.run(`(__pill.go(${J({ project, screen: { kind: "wiki" } })}), true)`);
  await app.until(`${row("Wiki")}.hasAttribute('aria-current')`, 5000);
  await sleep(200);
  assert.deepEqual(await app.run(SEEN), [], "a move no hand made");
  const media = (features) => app.send("Emulation.setEmulatedMedia", { features });
  await media([{ name: "forced-colors", value: "active" }, { name: "prefers-reduced-motion", value: "no-preference" }]);
  await press(app, row("Routines"));
  await app.until(`${row("Routines")}.hasAttribute('aria-current')`, 5000);
  await sleep(120);
  assert.equal((await app.run(SEEN)).filter(isMark).length, 0, "High Contrast paints the place open itself");
  await app.run(FORGET);
  await media([{ name: "forced-colors", value: "none" }, { name: "prefers-reduced-motion", value: "reduce" }]);
  await press(app, row("Wiki"));
  await app.until(`${row("Wiki")}.hasAttribute('aria-current')`, 5000);
  await sleep(120);
  assert.deepEqual(await app.run(SEEN), []);
  await clean(app);
});
