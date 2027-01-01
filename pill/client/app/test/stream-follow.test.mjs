// A reply streamed into a thread held at its end lays the page out once a frame, not once a piece. Where the pieces
// come in from the sync worker (its message, and the page brought up to date for it), the thread never reads how tall
// it is nor where a turn is on screen: it is put at its end in the next frame, before it is drawn, and stays there to
// the end of the reply. A new discussion (or a thread with nothing in it yet) opened with a mouse takes the focus in its
// composer at once, so typing needs no click first; on a touch screen it does not (the keyboard would slide up). Real
// input over the browser's own protocol, against a real hub. Last, with no page: a fling coasting down to the end of a
// streaming reply is held there only when its first input reached the thread (thread/follow.ts).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { load } from "./ts.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
/** What asks the stand-in node for a long reply streamed a few characters at a time (demo/seed.mjs `STREAM_ASK`). */
const STREAM_ASK = "show me a long stream";
/**
 * The same, asked for 600 parts: about eleven minutes told at the stand-in's pace, longer than this test runs, so the
 * reply is still coming when it looks however slow the machine (the 48 parts asked by default are about a minute, and
 * a slow box drawing a wide pane can spend most of it before the pane is overfilled). Never let run out: it ends with
 * the app (`app.close()`).
 */
const STREAM_LONG = `${STREAM_ASK} 600`;
const MSGS = `document.querySelector('.th .msgs')`;

/**
 * Put in the page before the app: each message from the sync worker (and the microtasks after it, where the page is
 * brought up to date) is marked, until a frame, a resize watch, a scroll or the next task. Every read of the thread's
 * height or of its place on screen is counted, and those inside a message's mark apart, with where they came from; the
 * most reads of its height from one frame to the next (`most`), and in how many frames it was read at all (`readFrames`);
 * and how many messages came (`msgs`), the most between two frames (`mostMsgs`) and in how many frames more than one
 * (`manyMsgs`).
 */
const PROBE = `(() => {
  const P = (globalThis.__perf = { inMsg: false, reads: 0, syncReads: 0, rects: 0, syncRects: 0, frames: 0, stacks: [], inFrame: 0, most: 0, readFrames: 0, msgs: 0, inMsgs: 0, mostMsgs: 0, manyMsgs: 0 });
  const clear = () => { P.inMsg = false; };
  const add = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function (type, fn, opts) {
    if (type === 'message' && typeof fn === 'function' && (this instanceof Worker || this instanceof MessagePort)) {
      const inner = fn;
      fn = function (...a) { P.inMsg = true; P.msgs++; P.inMsgs++; setTimeout(clear, 0); return inner.apply(this, a); };
    }
    return add.call(this, type, fn, opts);
  };
  const raf = globalThis.requestAnimationFrame.bind(globalThis);
  globalThis.requestAnimationFrame = (cb) => raf((t) => { clear(); return cb(t); });
  const tick = () => {
    P.frames++;
    P.most = Math.max(P.most, P.inFrame);
    if (P.inFrame > 0) P.readFrames++;
    P.mostMsgs = Math.max(P.mostMsgs, P.inMsgs);
    if (P.inMsgs > 1) P.manyMsgs++;
    P.inFrame = P.inMsgs = 0;
    raf(tick);
  };
  raf(tick);
  const RO = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class extends RO { constructor(cb) { super((...a) => { clear(); return cb(...a); }); } };
  add.call(globalThis, 'scroll', clear, { capture: true, passive: true });
  const isThread = (el) => !!el.matches && el.matches('.th .msgs');
  const note = (sync) => { if (sync && P.stacks.length < 6) P.stacks.push((new Error().stack || '').split('\\n').slice(2, 8).join(' < ')); };
  const tall = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollHeight');
  Object.defineProperty(Element.prototype, 'scrollHeight', { configurable: true, get() {
    if (isThread(this) && !P.mute) { P.reads++; P.inFrame++; if (P.inMsg) { P.syncReads++; note(true); } }
    return tall.get.call(this);
  } });
  const rect = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function () {
    if (!P.mute && this.closest && this.closest('.th .msgs')) { P.rects++; if (P.inMsg) { P.syncRects++; note(true); } }
    return rect.call(this);
  };
})()`;

async function makeThread(app, project, title) {
  cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
  for (let i = 0; i < 100; i++) {
    const id = rows(app.hub, "thread").find((t) => t.project === project && t.title === title)?.id;
    if (id) return id;
    await sleep(200);
  }
  throw new Error(`the thread "${title}" was not made`);
}

/** The counts of `PROBE` started again. */
const COUNT = `(Object.assign(__perf, { reads: 0, syncReads: 0, rects: 0, syncRects: 0, frames: 0, stacks: [], inFrame: 0, most: 0, readFrames: 0, msgs: 0, inMsgs: 0, mostMsgs: 0, manyMsgs: 0 }), true)`;
/**
 * The most reads of the thread's height in one frame: the end put right where a scroll, a resize and the long list's look
 * each ask, and the look's own passes (4 to 10 seen, however many pieces came in since the frame before).
 */
const FRAME_READS = 14;
/**
 * And over the frames that read it at all, the most they read it on average (4.1 seen at full speed, 7 to 8 with every
 * frame several pieces behind). Counted over those frames only: a frame with no piece to draw reads nothing, and how many
 * of those there are says how fast the machine draws, not what a piece costs.
 */
const MEAN_READS = 9;
/** What was read in the frames counted, held to both at any speed. */
const fewReads = (p, what) => {
  assert.ok(p.readFrames > 0 && p.reads > 0, `${what}: the end kept, so its height was read: ${J({ reads: p.reads, frames: p.readFrames })}`);
  assert.ok(p.most <= FRAME_READS, `${what}: the most reads in one frame: ${p.most}`);
  assert.ok(p.reads <= p.readFrames * MEAN_READS, `${what}: reads in the frames that read: ${p.reads} in ${p.readFrames}`);
};

const go = (app, id) => app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
/** Where the focus is: in the composer of the pane shown, or elsewhere. */
const inComposer = `(() => { const a = document.activeElement; return !!a && !!a.closest('.th form.comp'); })()`;

test("a reply streamed into a thread held at its end: never laid out where the pieces come in, put at its end once a frame", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: PROBE });
    await app.send("Page.reload", {});
    await sleep(300);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && !!globalThis.__perf", 30_000);
    const project = app.world.projects[0];
    const id = await makeThread(app, project, "A long stream");

    step("a long reply asked for, the thread opened at its end");
    cmd(app.hub, "thread.send", { thread: id, text: STREAM_LONG });
    await go(app, id);
    const replying = `(() => { const s = ${MSGS}, me = s && [...s.querySelectorAll(':scope > article.me')].pop(); return !!me && me.textContent.includes(${J(STREAM_ASK)}) && !!me.nextElementSibling?.matches('[data-k]'); })()`;
    await app.until(replying, 60_000);
    // Under way: grown well past the pane, and held at its end.
    const start = await app.run(`${MSGS}.scrollHeight`);
    await app.until(`(() => { const s = ${MSGS}; return s.scrollHeight > Math.max(${start} + 400, s.clientHeight + 500) && s.scrollHeight - s.clientHeight - s.scrollTop <= 2; })()`, 60_000);
    const streaming = () => rows(app.hub, "thread").find((t) => t.id === id)?.state === "running";
    assert.ok(streaming(), "still streaming");

    step("counted while it streams on: reads where the pieces come in, reads a frame, and where the thread stands");
    const h0 = await app.run(`(__perf.mute = true, ${COUNT}, ((h) => (__perf.mute = false, h))(${MSGS}.scrollHeight))`);
    // Where the thread stands in every frame as it is drawn: a resize watch made after the thread's own (so it is told
    // last, after layout and the thread's own corrections, just before paint), fed a resize each frame. The test's
    // own reads are not counted (mute).
    await app.run(`(() => {
      const box = document.createElement('div');
      box.style.cssText = 'position:fixed;left:0;top:0;height:1px;width:1px;opacity:0;pointer-events:none';
      document.body.append(box);
      const g = (window.__gaps = []);
      let n = 0;
      new ResizeObserver(() => { __perf.mute = true; const s = ${MSGS}; g.push(Math.round(s.scrollHeight - s.clientHeight - s.scrollTop)); __perf.mute = false; }).observe(box);
      window.__gapsOn = true;
      const tick = () => { box.style.width = ((++n % 2) + 1) + 'px'; if (window.__gapsOn) requestAnimationFrame(tick); };
      requestAnimationFrame(tick);
      return true;
    })()`);
    await sleep(4000);
    const gaps = await app.run(`(window.__gapsOn = false, window.__gaps.slice())`);
    const perf = await app.run(`({ ...__perf })`);
    const h1 = await app.run(`(__perf.mute = true, ${MSGS}.scrollHeight)`);
    console.log(`perf: ${J({ ...perf, stacks: undefined, grew: h1 - h0 })}`);
    if (perf.stacks.length) console.log(`read where the pieces come in:\n${perf.stacks.join("\n")}`);
    assert.ok(h1 - h0 > 100, `the reply went on streaming: ${h0} → ${h1}`);
    assert.equal(perf.syncReads, 0, "the thread's height never read where a piece comes in");
    assert.equal(perf.syncRects, 0, "no turn's place on screen read where a piece comes in");
    assert.ok(perf.frames > 20, `frames drawn: ${perf.frames}`);
    // A frame's own reads: the end put right, the long list's look, the resize watch. A few, never one a piece over.
    fewReads(perf, "at full speed");
    assert.ok(gaps.length > 20, `frames looked at as drawn: ${gaps.length}`);
    const off = gaps.filter((g) => g > 2);
    assert.deepEqual(off, [], `at the end in every frame drawn as it streams (${gaps.length} frames)`);
    const end = await app.until(`(() => { const s = ${MSGS}; return s.scrollHeight - s.clientHeight - s.scrollTop <= 2; })()`, 3_000).catch(() => false);
    assert.ok(end, "at the end");

    step("the same on a machine many times slower: several pieces to a frame, and no more reads in one");
    // Slowed until most frames take several pieces (a fast machine eight times slower still draws about one a frame).
    let slow;
    for (const rate of [8, 16, 32]) {
      await app.send("Emulation.setCPUThrottlingRate", { rate });
      await sleep(500);
      await app.run(`(__perf.mute = false, ${COUNT})`);
      await sleep(4000);
      slow = await app.run(`({ ...__perf })`);
      console.log(`perf, slowed: ${J({ rate, ...slow, stacks: undefined })}`);
      if (slow.manyMsgs * 2 > slow.frames) break;
    }
    await app.send("Emulation.setCPUThrottlingRate", { rate: 1 });
    assert.ok(slow.frames > 3 && slow.frames < perf.frames / 2, `slowed: far fewer frames drawn: ${slow.frames} of ${perf.frames}`);
    assert.ok(slow.manyMsgs * 2 > slow.frames && slow.msgs > slow.readFrames, `slowed: several pieces to most frames: ${J({ msgs: slow.msgs, frames: slow.frames, many: slow.manyMsgs, most: slow.mostMsgs })}`);
    assert.equal(slow.syncReads, 0, "slowed: the thread's height never read where a piece comes in");
    assert.equal(slow.syncRects, 0, "slowed: no turn's place on screen read where a piece comes in");
    fewReads(slow, "slowed");
    const at = `(() => { __perf.mute = true; const s = ${MSGS}; const gap = Math.round(s.scrollHeight - s.clientHeight - s.scrollTop); __perf.mute = false; return { gap, away: !!document.querySelector('.th .desk-dn'), top: Math.round(s.scrollTop), h: s.scrollHeight }; })()`;
    // The pieces that came in while it was slowed are drawn first, for as long as that takes the machine; a thread that had
    // let go of its end would only fall further behind (and offer Jump to latest).
    const slowEnd = await app.until(`(${at}).gap <= 2`, 15_000).catch(() => false);
    const last = await app.run(at);
    assert.ok(slowEnd && !last.away, `slowed: at the end: ${J(last)}`);
  } finally {
    await app.close();
  }
});

test("a new discussion, and a thread with nothing in it yet, take the focus in the composer with a mouse; not on a touch screen", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    assert.equal(await app.run(`matchMedia('(pointer: fine)').matches`), true, "a mouse");

    step("New discussion: typing starts at once");
    await app.run(`(document.activeElement?.blur?.(), __pill.go({ project: ${J(project)}, screen: { kind: "new" } }), true)`);
    await app.until(`document.querySelector('#nt-t')?.textContent === 'New discussion' && !!document.querySelector('.fresh #msg')`, 15_000);
    await app.until(`(() => { const a = document.activeElement; return !!a && !!a.closest('.th.fresh form.comp'); })()`, 3_000).catch(async (e) => {
      console.log(`focus: ${J(await app.run(`(() => { const a = document.activeElement; return { tag: a?.tagName, cls: a?.className, id: a?.id, fresh: !!document.querySelector('.th.fresh form.comp'), fine: matchMedia('(pointer: fine)').matches, editable: document.querySelector('.fresh #msg')?.outerHTML.slice(0, 200) }; })()`))}`);
      throw e;
    });
    await app.send("Input.insertText", { text: "hello" });
    assert.match(await app.run(`document.querySelector('.fresh #msg').textContent`), /hello/, "typed into the composer with no click");

    step("the focus let go of: nothing the page draws on its own takes it back");
    await app.run(`(document.activeElement?.blur?.(), true)`);
    await sleep(1500);
    assert.equal(await app.run(`(() => { const a = document.activeElement; return !!a && !!a.closest('.th.fresh form.comp'); })()`), false, "left where the reader put it");

    step("a thread with nothing in it yet");
    const empty = await makeThread(app, project, "Nothing yet");
    await go(app, empty);
    await app.until(`!!document.querySelector('#th-title') && location.hash.includes(${J(empty)}) && !!document.querySelector('.th form.comp')`, 15_000);
    await app.until(inComposer, 3_000).catch(async (e) => {
      console.log(`focus: ${J(await app.run(`(() => { const a = document.activeElement; return { tag: a?.tagName, cls: a?.className, id: a?.id, turns: document.querySelectorAll('.th .msgs > [data-k]').length }; })()`))}`);
      throw e;
    });

    step("on a touch screen the keyboard is not brought up on its own");
    // A finger, as the other suites make one: touch emulation, and the media a touch screen answers with.
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    assert.equal(await app.run(`matchMedia('(pointer: fine)').matches`), false, "a finger, not a mouse");
    await app.run(`(document.activeElement?.blur?.(), __pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
    await sleep(300);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "new" } }), true)`);
    await app.until(`!!document.querySelector('.fresh #msg')`, 15_000);
    await sleep(800);
    assert.equal(await app.run(inComposer), false, `no focus taken on a touch screen: ${J(await app.run(`({ tag: document.activeElement?.tagName, cls: document.activeElement?.className })`))}`);
    await app.send("Emulation.setEmulatedMedia", { features: [] });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  } finally {
    await app.close();
  }
});

test("held at its end, a turn drawn again that pulls the scroll up unseen never lets go of it; a scroll up with nothing drawn again does, a reply streaming or not", { timeout: 600_000 }, async (t) => {
  // WebKit lays a turn with a card or a table in it out twice in one layout, short and then whole, and leaves the scroll
  // where the short one clamped it: a phone opening a long thread was left short of its end, Jump to latest offered. The
  // clamp is made here by hand, in the same task as the turn is drawn again, so any browser meets it every time.
  const app = await openApp({ width: 390, height: 844, long: 1, entries: 200, signal: t.signal });
  try {
    const id = app.world.long[0];
    const at = async (what) => {
      await sleep(400);
      return { what, ...(await app.run(`(() => { const s = ${MSGS}; return { gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), away: !!document.querySelector('.th .desk-dn') }; })()`)) };
    };
    const rest = async () => {
      for (let i = 0; ; i++) {
        const r = rows(app.hub, "thread").find((x) => x.id === id);
        if (r && Number(r.last_seq ?? 0) >= 200 && !r.turn && r.state !== "running") break;
        if (i > 600) throw new Error("the long history was not told in time");
        await sleep(500);
      }
    };
    await rest();
    await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    await app.until(`${MSGS} && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 3 && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 1`, 60_000);
    // Opened, and well past it: while a thread opens nothing but the reader's input lets go of its end.
    await sleep(4_000);
    // Up by `px` as the browser scrolls, with (`again`) the third turn from the end drawn again in the same task.
    const pull = (px, again) => app.run(`(() => { const s = ${MSGS}; const all = [...s.querySelectorAll(':scope > [data-k]')]; const c = all[all.length - 3].firstElementChild; if (${again}) c.replaceWith(c.cloneNode(true)); s.scrollTop -= ${px}; return true; })()`);
    for (const px of [136, 272]) {
      await pull(px, true);
      const r = await at(`drawn again, pulled up ${px}`);
      assert.deepEqual([r.gap <= 1, r.away], [true, false], J(r));
    }
    await pull(272, false);
    const left = await at("scrolled up, nothing drawn again");
    assert.deepEqual([left.gap > 200, left.away], [true, true], J(left));
    await app.run(`(document.querySelector('.th .desk-dn').click(), true)`);
    await app.until(`!document.querySelector('.th .desk-dn') && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 1`, 15_000);
    // The reply's own pieces are no turn drawn again: scrolled up just after one, the end is let go of.
    await sleep(1_500);
    cmd(app.hub, "thread.send", { thread: id, text: STREAM_LONG });
    await app.until(`(() => { const a = [...${MSGS}.querySelectorAll(':scope > .ag')].at(-1); return /Part 3/.test(a?.textContent ?? ''); })()`, 60_000);
    await app.run(`new Promise((done) => { const s = ${MSGS}; const a = [...s.querySelectorAll(':scope > .ag')].at(-1); const m = new MutationObserver((l) => { if (!l.some((r) => r.type === 'childList')) return; m.disconnect(); s.scrollTop -= 300; done(true); }); m.observe(a, { childList: true, subtree: true }); })`);
    const live = await at("scrolled up as a piece streamed in");
    assert.deepEqual([live.gap > 200, live.away], [true, true], J(live));
  } finally {
    await app.close();
  }
});

test("held at its end, a row at the foot gone in the very frame the reader first scrolls up: let go of there, never put back at the end; gone alone, or drawn again there, it is held", { timeout: 600_000 }, async (t) => {
  // A wheel's scroll runs on the compositor and is told to the page before the wheel is: with the thread shorter by a
  // status row in the same frame, it was taken for the end clamping, and the reader written back to the end for a frame
  // (thread-scroll.test.mjs' fling on 844x390, now and then). Both made here in one task, with no input told at all.
  const app = await openApp({ width: 844, height: 390, long: 1, entries: 200, signal: t.signal });
  try {
    const id = app.world.long[0];
    for (let i = 0; ; i++) {
      const r = rows(app.hub, "thread").find((x) => x.id === id);
      if (r && Number(r.last_seq ?? 0) >= 200 && !r.turn && r.state !== "running") break;
      if (i > 600) throw new Error("the long history was not told in time");
      await sleep(500);
    }
    await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    await app.until(`${MSGS} && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 2 && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 1`, 60_000);
    await sleep(4_000);
    // The row in and settled at the end; then out, the scroll up by `px` in the same task: where each frame leaves it.
    const go = async (px) => {
      await app.run(`(() => { const s = ${MSGS}; const d = document.createElement('div'); d.id = 'foot-row'; d.style.cssText = 'height:60px;flex:none'; s.append(d); return true; })()`);
      await app.until(`${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 1`, 5_000);
      await sleep(400);
      return app.run(`new Promise((done) => {
        const s = ${MSGS}, h0 = s.scrollHeight;
        document.getElementById('foot-row').remove();
        if (${px}) s.scrollTop -= ${px};
        const want = s.scrollTop, tops = [];
        (function look() {
          tops.push(Math.round(s.scrollTop - want));
          if (tops.length < 20) return void requestAnimationFrame(look);
          setTimeout(() => done({ shorter: h0 - s.scrollHeight, off: tops.filter((x) => Math.abs(x) > 2), gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), away: !!document.querySelector('.th .desk-dn') }), 200);
        })();
      })`);
    };
    const alone = await go(0);
    assert.ok(alone.shorter > 40, `the thread shorter by the row: ${J(alone)}`);
    assert.deepEqual([alone.gap <= 1, alone.away], [true, false], `the row gone alone: ${J(alone)}`);
    const up = await go(236);
    assert.deepEqual([up.off, up.gap > 100, up.away], [[], true, true], `the row gone as the reader scrolls up: ${J(up)}`);

    // The row drawn again: taken out and its copy put in, as a message just sent gives way to the hub's copy of it, the
    // page laid out between the two by a read the thread is not told of (`read`), which clamps the scroll there. By the
    // time that scroll is heard the thread is as tall as it was, or taller by the reply's own row (`more`): never the
    // reader going up. A scroll up in that same task, further than the row can have clamped it, still is.
    const back = async () => {
      await app.run(`(document.querySelector('.th .desk-dn')?.click(), true)`);
      await app.until(`!document.querySelector('.th .desk-dn') && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 1`, 15_000);
      await sleep(1_500);
    };
    const swap = async ({ read = true, more = false, px = 0 }) => {
      await back();
      await app.run(`(() => { const s = ${MSGS}; for (const n of s.querySelectorAll('.foot-row')) n.remove(); const d = document.createElement('div'); d.className = 'foot-row'; d.style.cssText = 'height:88px;flex:none'; s.append(d); return true; })()`);
      await app.until(`${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 1`, 5_000);
      await sleep(400);
      const r = await app.run(`(() => {
        const s = ${MSGS}, was = s.querySelector('.foot-row'), t0 = s.scrollTop;
        was.remove();
        if (${read}) void s.scrollHeight;
        s.append(was.cloneNode(true));
        if (${more}) { const d = was.cloneNode(true); d.style.height = '32px'; s.append(d); }
        if (${px}) s.scrollTop -= ${px};
        return { rose: Math.round(t0 - s.scrollTop) };
      })()`);
      await sleep(600);
      return { ...r, ...(await app.run(`(() => { const s = ${MSGS}; return { gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), away: !!document.querySelector('.th .desk-dn') }; })()`)) };
    };
    for (const more of [false, true]) {
      const r = await swap({ more });
      assert.ok(r.rose >= 80, `the end clamped the scroll between the two: ${J(r)}`);
      assert.deepEqual([r.gap <= 1, r.away], [true, false], `the row drawn again${more ? ", another under it" : ""}: ${J(r)}`);
    }
    const far = await swap({ read: false, px: 236 });
    assert.deepEqual([far.gap > 100, far.away], [true, true], `the row drawn again as the reader scrolls up: ${J(far)}`);
  } finally {
    await app.close();
  }
});

test("a finger rested on a streaming reply, then dragged slowly up on Android (a pan from 8px): never pulled back down as the drag starts, nor during it", { timeout: 300_000 }, async (t) => {
  // Chrome on a computer starts a touch's pan at 15px, past any wobble: Android's 8 is asked for. The press is let go of as
  // the pan starts, which once caught up with all that streamed in under the resting finger.
  const app = await openApp({ width: 390, height: 844, long: 1, entries: 200, signal: t.signal, chrome: ["--touch-slop-distance=8"] });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const id = app.world.long[0];
    for (let i = 0; ; i++) {
      const r = rows(app.hub, "thread").find((x) => x.id === id);
      if (r && Number(r.last_seq ?? 0) >= 200 && !r.turn && r.state !== "running") break;
      if (i > 600) throw new Error("the long history was not told in time");
      await sleep(500);
    }
    await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
    const gap = `(${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop)`;
    await app.until(`${MSGS} && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 3 && ${gap} <= 1`, 60_000);
    cmd(app.hub, "thread.send", { thread: id, text: STREAM_LONG });
    await app.until(`(() => { const a = [...${MSGS}.querySelectorAll(':scope > .ag')].at(-1); return /Part 6/.test(a?.textContent ?? ''); })()`, 120_000);
    // Every write that takes the thread down, how far the finger was as its pan began, and the reply sped up below (3px a
    // frame) so a resting finger always leaves something to catch up with.
    await app.run(`(() => {
      const s = ${MSGS}, d = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop'), w = (window.__pan = { down: 0, on: false, at: null, last: null });
      Object.defineProperty(s, 'scrollTop', { configurable: true, get: () => d.get.call(s), set: (v) => { const a = d.get.call(s); d.set.call(s, v); if (w.on) w.down += Math.max(0, d.get.call(s) - a); } });
      s.addEventListener('touchmove', (e) => (w.last = e.touches[0].clientY), { capture: true, passive: true });
      window.addEventListener('pointercancel', (e) => e.isTrusted && (w.at ??= w.last), { capture: true, passive: true });
      const g = document.createElement('div');
      g.style.cssText = 'height:0;flex:none';
      s.append(g);
      let h = 0;
      (function grow() { g.style.height = (h += 3) + 'px'; requestAnimationFrame(grow); })();
      return true;
    })()`);
    for (const [what, dx, dy, rest] of [["1px a move", 0, 1, 500], ["2px a move", 0, 2, 200], ["40 degrees across", 0.84, 1, 500]]) {
      step(what);
      if (await app.run(`!!document.querySelector('.th .desk-dn')`)) await app.run(`(document.querySelector('.th .desk-dn').click(), true)`);
      await app.until(`${gap} <= 6 && !document.querySelector('.th .desk-dn')`, 8_000);
      await sleep(1_500);
      const at = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height * 0.35) }; })()`);
      const touch = (type, k = 0) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: at.x + dx * k, y: at.y + dy * k, id: 1 }] });
      await touch("touchStart");
      await sleep(rest);
      const before = await app.run(`(Object.assign(window.__pan, { down: 0, on: true, at: null, last: null }), Math.round(${gap}))`);
      for (let k = 1; k <= 36; k++) {
        await touch("touchMove", k);
        await sleep(16);
      }
      const r = await app.run(`(window.__pan.on = false, { down: Math.round(window.__pan.down), at: window.__pan.at, gap: Math.round(${gap}), jump: !!document.querySelector('.th .desk-dn') })`);
      await touch("touchEnd");
      const said = `${what}: ${J({ before, from: at.y, ...r })}`;
      console.log(said);
      assert.ok(before > 20, `streamed in under the resting finger: ${said}`);
      assert.ok(r.at !== null && r.at - at.y <= 10, `the pan began inside the wobble (else this is not the case under test): ${said}`);
      assert.equal(r.down, 0, `never written down during the drag: ${said}`);
      assert.ok(r.jump && r.gap > before, `let go of: ${said}`);
    }
  } finally {
    await app.close();
  }
});

// --- A fling coasting down to the end, on a clock and frames told by hand ---------------------------------------------
// thread-scroll.test.mjs flings with one wheel, then only scrolls for about 2 s. Where a message's menu stood open over the
// thread its scrim took that wheel, the thread never heard the reader, and rightly never held the end the scroll came to.

const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const FRAME = 16;

/**
 * `run` over a thread let go of 2000 above its end, its reply streaming; the clock and the frames only as told. `mounted`:
 * its listeners on too, `t.on(type, event)` telling them, and `t.change(records)` what watches the thread's own rows.
 */
async function flinging(run, { mounted = false } = {}) {
  const { createRoot } = await import(SOLID);
  const { createThreadFollow } = await load("thread/follow", {
    "solid-js": `import { onCleanup } from ${J(SOLID)};`,
    "../shell/scrollPassThrough": "const isPassedThroughWheel = () => false;",
  });
  const page = ["Node", "ResizeObserver", "MutationObserver", "document", "addEventListener", "removeEventListener", "getComputedStyle"];
  const names = ["performance", "requestAnimationFrame", "cancelAnimationFrame", "Element", ...(mounted ? page : [])];
  const was = names.map((n) => Object.getOwnPropertyDescriptor(globalThis, n));
  let now = 10_000;
  let frames = [];
  const put = (n, value) => Object.defineProperty(globalThis, n, { configurable: true, writable: true, value });
  put("performance", { now: () => now });
  put("requestAnimationFrame", (f) => frames.push(f));
  put("cancelAnimationFrame", () => {});
  put("Element", class {});
  const heard = new Map();
  const watches = new Set();
  const listen = {
    addEventListener: (type, f) => heard.set(type, (heard.get(type) ?? new Set()).add(f)),
    removeEventListener: (type, f) => heard.get(type)?.delete(f),
  };
  if (mounted) {
    put("Node", class {});
    put("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
    put("MutationObserver", class {
      constructor(tell) { this.tell = tell; }
      observe() { watches.add(this); }
      disconnect() { watches.delete(this); }
    });
    put("document", listen);
    for (const n of ["addEventListener", "removeEventListener"]) put(n, listen[n]);
    put("getComputedStyle", () => ({ overflowY: "auto", overscrollBehaviorY: "auto" }));
  }
  let dispose;
  try {
    let top = 1000;
    const el = { clientHeight: 800, scrollHeight: 3800, isConnected: true, children: [], ...listen };
    Object.defineProperty(el, "scrollTop", { get: () => top, set: (v) => (top = Math.max(0, Math.min(v, el.scrollHeight - el.clientHeight))) });
    let f;
    dispose = createRoot((d) => ((f = createThreadFollow({ scroller: () => el, list: () => ({ capture() {}, scrolled() {}, resized() {} }) })), d));
    f.opened(0);
    f.noteTop(1000, 3800, 800);
    f.stuck = false;
    const unmount = mounted ? f.mount({ end: false }) : undefined;
    const t = {
      f,
      el,
      on: (type, e = {}) => [...(heard.get(type) ?? [])].forEach((h) => h({ type, target: null, ...e })),
      change: (records) => [...watches].forEach((w) => w.tell(records)),
      gap: () => el.scrollHeight - el.clientHeight - top,
      wheel: (deltaY) => f.reader({ type: "wheel", deltaY, ctrlKey: false, target: null }),
      /** One frame drawn, `ms` long: its scroll heard first (`dy`, none for 0), then what waits on the frame. */
      frame: (dy = 0, ms = FRAME) => {
        now += ms;
        if (dy) (el.scrollTop += dy), f.onScroll();
        const due = frames;
        frames = [];
        for (const g of due) g(now);
      },
      /** The reply streams in below: seen as laid out by the list's own measuring. */
      grow: (px) => ((el.scrollHeight += px), f.noteMeasure(el.scrollHeight)),
      /** The fling's scroll in `n` frames, down to `short` above the end, the reply growing below it on the way. */
      coast: (n, { short = 0, ms = FRAME } = {}) => {
        for (let i = 0; i < n; i++) {
          if (i % 10 === 5) t.grow(30);
          t.frame((t.gap() - short) / (n - i), ms);
        }
      },
    };
    run(t);
    unmount?.();
  } finally {
    dispose?.();
    names.forEach((n, i) => (was[i] ? Object.defineProperty(globalThis, n, was[i]) : delete globalThis[n]));
  }
}

test("a fling down coasting 2 s past its one wheel is held at the end it reaches; the same scrolls, that wheel taken by a menu's scrim, never are", async () => {
  for (const heard of [true, false])
    await flinging((t) => {
      if (heard) t.wheel(120);
      t.coast(125);
      assert.ok(t.gap() <= 1, `the scroll came to the end: ${t.gap()} short`);
      assert.equal(t.f.stuck, heard, heard ? "the reader's own fling: held there" : "nothing of the reader's heard: left let go of");
      // The menu closed: the reader's next wheel reaches the thread, and it follows again.
      if (!heard) t.wheel(120);
      assert.equal(t.f.stuck, true);
    });
});

test("a fling's frames longer than the reader's input is remembered (1.3 s each): still theirs, held at the end", async () => {
  await flinging((t) => {
    t.wheel(120);
    t.frame(120);
    t.coast(4, { ms: 1300 });
    assert.equal(t.f.stuck, true);
  });
});

test("a fling whose first scroll comes later than the reader's input is remembered (one long frame after its one wheel): still theirs, held at the end", async () => {
  for (const ms of [1190, 1210, 1300, 1600, 5000])
    await flinging((t) => {
      t.wheel(120);
      t.frame(120, ms);
      t.coast(125);
      assert.ok(t.gap() <= 1, `${ms} ms: the scroll came to the end: ${t.gap()} short`);
      assert.equal(t.f.stuck, true, `${ms} ms`);
    });
});

test("a wheel down that scrolled nothing, or turned back up before its first scroll, holds nothing at an end reached once it is forgotten", async () => {
  for (const [what, after] of [
    // One frame more than a fling's next scroll is waited for (`COAST_FRAMES`), each as long as the input is remembered.
    ["scrolled nothing", (t) => [1, 2, 3, 4].forEach(() => t.frame(0, 1300))],
    // A short frame first: the wheel down is looked at again in the next one (`reader`), whatever scrolls in it.
    ["turned back up", (t) => (t.wheel(-120), t.frame())],
  ])
    await flinging((t) => {
      t.wheel(120);
      after(t);
      t.frame(t.gap(), 1300);
      assert.ok(t.gap() <= 1, `${what}: the scroll came to the end: ${t.gap()} short`);
      assert.equal(t.f.stuck, false, what);
    });
});

test("a fling just turned back up (100 ms ago, the reader's input still counted): a scroll down to the end holds nothing", async () => {
  await flinging((t) => {
    t.wheel(120);
    t.coast(60, { short: 200 });
    t.wheel(-120);
    t.frame(-120);
    for (let i = 0; i < 5; i++) t.frame();
    assert.equal(t.f.own() && t.f.goingUp(), true, "their own input, and up");
    t.frame(t.gap());
    assert.ok(t.gap() <= 1, `the scroll came to the end: ${t.gap()} short`);
    assert.equal(t.f.stuck, false, "still going up: not held there");
  });
});

test("a held finger drifting as far as its menu allows (10px, straight or across) never lets go of a streaming reply's end, and is no scroll; a hair further does", async () => {
  for (const [dx, dy, held] of [[0, 9, true], [0, 10, true], [6, 8, true], [0, 10.5, false], [7, 7.5, false]])
    await flinging((t) => {
      const finger = (type, x, y) => t.f.reader({ type, target: null, touches: [{ clientX: x, clientY: y, identifier: 1 }] });
      t.f.endNow();
      t.f.stuck = true;
      finger("touchstart", 200, 400);
      t.grow(30);
      finger("touchmove", 200 + dx, 400 + dy);
      t.frame();
      assert.deepEqual([t.f.stuck, t.f.goingUp()], [held, !held], `${dx}, ${dy}`);
    });
});

/** How far the finger drifted (across, down the screen) as its pointer was cancelled, by whom, and whether the end holds. */
const CANCELS = [
  ["the browser's pan, straight", 0, 9, true, false],
  ["the browser's pan, 40 degrees across", 6, 7.2, true, false],
  ["the menu's own cancel as it opens", 0, 9, false, true],
  ["the system's, the finger still", 0, 0, true, true],
  ["the system's, a tap's wobble", 1, 3, true, true],
  ["a pan down to the end", 0, -9, true, true],
  ["a pan across", 9, 2, true, true],
  ["a pan as much across as up", 6.5, 6.5, true, true],
];

/** A finger rested on the thread held at its end, 90 streamed in below it meanwhile, then drifted by `dx`, `dy`. */
function rested(t, dx, dy, target = null) {
  t.f.stuck = true;
  t.f.endNow();
  const at = (x, y) => ({ target, touches: [{ target, clientX: x, clientY: y, identifier: 1 }] });
  t.on("pointerdown", { button: 0, target });
  t.on("touchstart", at(200, 400));
  t.grow(90);
  for (let i = 0; i < 30; i++) t.frame();
  assert.equal(t.gap(), 90, "a finger resting: not followed under it");
  t.on("touchmove", at(200 + dx / 2, 400 + dy / 2));
  t.on("touchmove", at(200 + dx, 400 + dy));
}

test("a finger the browser takes to scroll up with, inside a tap's wobble (Android, from 8px), lets go of the end before its press does: never pulled down; any other cancel holds it", async () => {
  for (const [what, dx, dy, isTrusted, held] of CANCELS)
    await flinging((t) => {
      rested(t, dx, dy);
      assert.equal(t.f.stuck, true, `${what}: nothing said yet`);
      const top = t.el.scrollTop;
      t.on("pointercancel", { isTrusted });
      for (let i = 0; i < 3; i++) t.frame();
      assert.equal(t.f.stuck, held, what);
      if (held) assert.equal(t.gap(), 0, `${what}: caught up with`);
      else assert.deepEqual([t.el.scrollTop, t.f.goingUp()], [top, true], `${what}: left where it was`);
    }, { mounted: true });
});

test("a finger the browser takes to scroll with never lets go of the end of a thread with nowhere to go up to, nor over a box that takes the scroll itself", async () => {
  await flinging((t) => {
    rested(t, 0, 9);
    t.el.scrollHeight = t.el.clientHeight;
    t.on("pointercancel", { isTrusted: true });
    assert.equal(t.f.stuck, true, "shorter than its pane");
  }, { mounted: true });
  await flinging((t) => {
    const box = Object.assign(new globalThis.Element(), { scrollHeight: 900, clientHeight: 300, scrollTop: 200, parentElement: t.el });
    rested(t, 0, 9, box);
    t.on("pointercancel", { isTrusted: true, target: box });
    assert.equal(t.f.stuck, true, "a long output scrolled up inside it");
  }, { mounted: true });
});

test("a fling turned back up, stopped short of the end, or long over is never held at an end reached with no input of the reader's", async () => {
  for (const [what, after] of [
    ["turned back up", (t) => (t.wheel(-120), t.frame(-120))],
    ["stopped short", () => {}],
    ["stopped short, the reply streaming on below", (t) => t.grow(400)],
  ])
    await flinging((t) => {
      t.wheel(120);
      t.coast(60, { short: 200 });
      assert.equal(t.f.stuck, false, `${what}: short of the end`);
      after(t);
      // Past the frames a fling is counted for, and past the time the reader's input is remembered: nobody's scroll now.
      for (let i = 0; i < 90; i++) t.frame();
      assert.equal(t.f.stuck, false, `${what}: at rest`);
      t.frame(t.gap());
      assert.ok(t.gap() <= 1);
      assert.equal(t.f.stuck, false, `${what}: the page's own move to the end holds nothing`);
    });
});

test("held at its end in a tab that draws no frame: a row put in and taken out again is let go of at once, the one still in is not", async () => {
  await flinging((t) => {
    // A row of the thread's own, 88 tall at its foot, counting how often it is looked at: one let go of never is again.
    const row = () => {
      const n = Object.assign(new Element(), { looks: 0, parent: null, classList: { contains: () => false }, previousElementSibling: null, offsetTop: 3712, offsetHeight: 88 });
      return Object.defineProperty(n, "parentElement", { get: () => (n.looks++, n.parent) });
    };
    /** One row out and the next in, in one record as `replaceWith` makes, or in two as `remove` then `append` do. */
    const swap = (out, into, records) => {
      if (out) out.parent = null;
      into.parent = t.el;
      const [removedNodes, addedNodes] = [out ? [out] : [], [into]];
      const all = records === 1 ? [{ removedNodes, addedNodes }] : [{ removedNodes, addedNodes: [] }, { removedNodes: [], addedNodes }];
      t.change(all.map((r) => ({ type: "childList", target: t.el, nextSibling: null, ...r })));
    };
    t.f.stuck = true;
    t.f.watchEnd();
    t.f.noteTop(3000, 3800, 800);
    t.el.scrollTop = 3000;
    const rows = Array.from({ length: 41 }, row);
    // Drawn again and again, no frame told: each copy gives way to the next.
    rows.forEach((n, i) => swap(rows[i - 1] ?? row(), n, 1 + (i % 2)));
    // The last one only moved: out and in again, still the thread's.
    swap(rows.at(-1), rows.at(-1), 1);
    for (const n of rows) n.looks = 0;
    // The tab is back: the scroll the end clamped between two of them is heard, before any frame.
    t.el.scrollTop -= 88;
    t.f.onScroll();
    assert.equal(rows.slice(0, -1).filter((n) => n.looks).length, 0, "the rows gone are kept no longer");
    assert.ok(rows.at(-1).looks > 0, "the row still in is measured");
    assert.equal(t.f.stuck, true, "the clamp is the page's own: never let go of");
  }, { mounted: true });
});
