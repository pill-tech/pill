// A phone's thread with little left above the keys (waves/active #91050, items 1a and 1b), in the running app.
//
// - What lies over the messages lies over them alone (Thread.tsx `msgsRoom`): with a queued message or a note over the box
//   the keys leave 24px of them, and the docked question's fade (`.rdk`) washed out the composer's top, Jump to latest's
//   the header's line. Under 44px of them only the Desk's own fade is there, never from above them; from 44 the button too;
//   from 72 the Desk's band and its fade; from 120 the question. Never on what is beside them, at rest or while the composer slides with the keys.
// - The composer's tool row is whole above the keys, every button of it under a finger, whatever stands over it: the
//   Queued and background lines, folded or open, a queued message, a note, a long draft. An open list gives up its height
//   first (thread-unified.css `--foot-one`), under a title of one line or two; where even the folded line has no room
//   (`data-ph`) it steps aside, and is back with the room.
// - An open list is whole rows, then a peek at the next one that fades out while there is more; its last row is whole at the
//   end of the scroll. Where not one row has room (a phone on its side) the line opens them in a sheet instead
//   (thread/footRoom.ts), and room for one list of two draws the one opened last.
//   Folded there, neither is open; a file or a long paste a sheet's row opens closes the sheet first.
// - A text file a queued row carries opens beside the thread, over it on a phone: the focus goes into the file, the thread
//   behind is inert, and closed by its × or by Escape the focus is back on the chip, or on the line once the chip is gone.
// - A short open list takes no more of a long draft than it stands on (`--th-lists`): 240px of it on a desktop and a tablet.
//
//   PILL_SHOTS=<dir>: a picture of each state too.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { TOUR } from "../demo/discussionTour.mjs";
import { keysDown, keysUp, openOn } from "./cite-popover-lib.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const SHOTS = process.env.PILL_SHOTS;
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const PHONE = { name: "phone", width: 390, height: 844, touch: true, mobile: true };
const side = (width, height) => ({ name: `side-${width}x${height}`, width, height, touch: true, mobile: true });
const TH = `document.querySelector('.app.r27>.th:not([data-parked])')`;
const LONG = "One line\nTwo lines\nThree lines\nFour lines\nFive lines\nSix lines\nSeven lines";
const LONGER = `${LONG}\n${LONG}\n${LONG}`;
const ROW = 56;

const stop = new AbortController();
let app, A, B, C, PEER;
const shot = async (name) => {
  if (SHOTS) await app.shot(join(SHOTS, `${name}.png`));
};
const cmd = (name, args, as) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub, ...(as ? ["--as-thread-id", as] : [])], { stdio: ["ignore", "pipe", "pipe"] }).toString());
const send = (thread, text) => app.run(`__pill.the().send("thread.send", ${J({ thread, text })}).answer`);
const words = (text) => app.run(`(() => { const t = ${TH}.querySelector('#msg'); t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
async function go(id) {
  await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } })`);
  await app.until(`__pill.the() && !!${TH}?.querySelector('#msg')`, 20_000);
  await sleep(500);
}
async function created(title) {
  const r = await app.run(`__pill.the().send("thread.create", { project: null, title: ${J(title)}, harness: "claude-code" }).answer`);
  assert.ok(r.ok, J(r));
  return r.output.row.id;
}
const settled = () => app.until(`!document.getAnimations().some((a) => a.id === 'pill-kb' && a.playState === 'running')`, 5_000);
async function keys(h) {
  await app.run(h ? keysUp(h) : keysDown);
  await sleep(120);
  await settled();
  await sleep(350);
}

/** What stands where: the tool row and whether each of its buttons is under a finger, the foot, the dock over the composer. */
const LOOK = `(() => {
  const th = ${TH}, q = (s) => th.querySelector(s), box = (e) => { const r = e?.getBoundingClientRect(); return r && r.height ? [Math.round(r.top), Math.round(r.bottom)] : null; };
  const buttons = [...q('.cmp .comp-bar').querySelectorAll('button')].filter((b) => b.getClientRects().length).map((b) => {
    const r = b.getBoundingClientRect(), x = r.left + r.width / 2;
    return { name: (b.getAttribute('aria-label') || b.textContent.trim()).slice(0, 24), top: Math.round(r.top), bottom: Math.round(r.bottom), hit: [r.top + 3, r.bottom - 3].every((y) => b.contains(document.elementFromPoint(x, y))) };
  });
  const dock = q(':scope>.rdk[data-on]'), msgs = q(':scope>.msgs'), desk = q(':scope>.desk'), band = q(':scope>.desk>.desk-band.over'), rect = (e) => e.getBoundingClientRect();
  // How high what the Desk lays over the messages reaches: its fade, the band laid over them and that one's own, the button.
  const fade = (e) => { const s = getComputedStyle(e, '::before'); return s.display === 'none' || s.content === 'none' ? 0 : parseFloat(s.height) || 0; };
  const over = [];
  if (desk && fade(desk)) over.push(rect(desk).top - fade(desk));
  if (band) over.push(rect(band).top, band.hasAttribute('data-says') ? rect(band).top - fade(band) : rect(band).bottom - fade(band));
  const lists = [...th.querySelectorAll('.th-foot .th-qnext-l,.th-foot .tray-l')].map((l) => {
    const at = l.scrollTop, more = l.scrollHeight - l.clientHeight > 1, fades = l.hasAttribute('data-fade'), masked = getComputedStyle(l).maskImage !== 'none';
    l.scrollTop = l.scrollHeight;
    const end = Math.abs(rect(l.lastElementChild).bottom - rect(l).bottom) <= 1;
    l.scrollTop = at;
    return { of: l.className, h: Math.round(rect(l).height), all: l.scrollHeight, rows: l.children.length, more, fades, masked, end };
  });
  const line = (s) => { const h = q(s); return h ? { open: h.getAttribute('aria-expanded'), popup: h.getAttribute('aria-haspopup') } : null; };
  return { head: box(q(':scope>.thh')), top: rect(msgs).top, over: over.length ? Math.min(...over) : null, jump: !!q('.desk-dn')?.getClientRects().length, fades: !!desk && fade(desk) > 0, tall: q('.cmp .rte')?.offsetHeight ?? 0, queued: line('.th-qnext-h'), tray: line('.tray-h'), seen: visualViewport.height, ph: th.dataset.ph ?? '', msgs: msgs.offsetHeight, cmp: box(q(':scope>.cmp')), strip: q('.cmp>.qs')?.offsetHeight ?? null, foot: box(q(':scope>.th-foot')), lists,
    comp: box(q('.cmp>.comp')), buttons, dock: dock ? Math.round(dock.getBoundingClientRect().top + 72) : null };
})()`;
const cut = (l) => (l.comp[1] > l.seen || l.buttons.some((b) => b.bottom > l.seen || !b.hit) ? `box to ${l.comp[1]} of ${l.seen}, ${J(l.buttons.filter((b) => b.bottom > l.seen || !b.hit))}` : null);
/** What reaches past the messages: the dock's fade onto what stands under them, the Desk's onto the header over them. */
const washed = (l) =>
  l.dock !== null && l.dock > Math.min(l.cmp[0], l.foot?.[0] ?? Infinity) + 0.5
    ? `the dock's fade reaches ${l.dock}, over ${J(l.foot ?? l.cmp)}`
    : l.over !== null && l.over < l.top - 0.5
      ? `the Desk's fade or band reaches ${l.over}, over the header, which ends at ${l.top}`
      : null;
/** What is over them, by the height they have (`msgsRoom`), the reader scrolled up. */
const laid = (l) => {
  const got = [l.jump, l.fades, l.dock !== null], want = [l.msgs >= 44, true, l.msgs >= 120];
  return J(got) === J(want) ? null : `over ${l.msgs}px of messages: ${J(got)}, not ${J(want)} (the button, the Desk's fade, the question)`;
};
/** A phone's open list: whole rows, a peek only at one that fades, the last one whole at the end of the scroll. */
const rows = (l) =>
  l.lists
    .filter((x) => !(x.h >= ROW && (x.h === x.all || (x.h % ROW === 0 || x.h % ROW === 32)) && x.more === x.fades && x.fades === x.masked && x.end))
    .map((x) => `a list cut through a row: ${J(x)}`)[0] ?? null;

const stateOf = (id) => app.run(`__pill.the().row("thread", ${J(id)})?.state ?? null`);
/** A thread held at work for as long as the tests take: a sub-agent in the background, and four messages of another thread's
 *  waiting for its next turn. */
async function busy(ids) {
  for (const id of ids) {
    await go(id);
    assert.ok((await send(id, "Show me a background wait")).ok);
    await app.until(`!!${TH}.querySelector(':scope>.th-foot>.tray')`, 40_000);
  }
  for (const id of ids) {
    await go(id);
    // That turn ends with its second sub-agent still alive; the next one is held an hour.
    for (let i = 0; (await stateOf(id)) === "running"; i++) {
      assert.ok(i < 160, "the turn that waits on its background group ends");
      await sleep(500);
    }
    assert.ok((await send(id, TOUR.at(-1))).ok);
    await app.until(`__pill.the().row("thread", ${J(id)})?.state === "running"`, 20_000);
    for (const text of ["The docs sweep found two stale pages under ops/.", "Both are flagged.", "The runbook one needs your eyes.", "Nothing else changed."]) cmd("thread.send", { thread: id, text }, PEER);
    await app.until(`${TH}.querySelector(':scope>.th-foot>.th-qnext .th-qnext-n')?.textContent === '4' && !!${TH}.querySelector(':scope>.th-foot>.tray')`, 20_000);
  }
}
before(async () => {
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  app = await openApp({ width: PHONE.width, height: PHONE.height, threads: 1, signal: stop.signal });
  await openOn(app, PHONE);
  A = app.world.threads[0];
  B = await created("Supplier quotes");
  C = await created("Compare the two supplier quotes line by line before Friday's call with finance");
  PEER = await created("Docs sweep");
});
after(async () => {
  await app?.close();
  stop.abort();
});

test("what lies over the messages never lies on the composer or the header, at rest or on its way with the keys", async () => {
  await go(A);
  await send(A, "Then check the second supplier's quote");
  await send(A, "And say which is cheaper");
  await app.until(`!!${TH}.querySelector(':scope>.cmp>.qs')`, 20_000);
  await app.run(`__pill.drafts.note(${J(A)}, "Check this line", { path: "src/plan.ts", line: 12 }).then(() => true)`);
  await app.until(`!!${TH}.querySelector('.acs .chn')`, 5_000);
  // Read up from the end: the question answered there is docked.
  await app.run(`(() => { const m = ${TH}.querySelector(':scope>.msgs'); m.dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true })); m.scrollTop = m.scrollHeight * 0.6; return true; })()`);
  await app.until(`!!${TH}.querySelector(':scope>.rdk[data-on]')`, 5_000);
  const bad = [];
  let short = 0;
  await words("");
  // The keys move the messages with their end: read where that question is the one being answered, then put back.
  const scroll = async (top) => {
    const was = await app.run(`(() => { const m = ${TH}.querySelector(':scope>.msgs'), at = m.scrollTop; m.dispatchEvent(new WheelEvent('wheel', { deltaY: -1, bubbles: true })); if (${top} !== null) m.scrollTop = ${top}; return at; })()`);
    await sleep(200);
    return was;
  };
  const asked = await scroll(null);
  for (const h of [508, 440, 420, 380, 340]) {
    await keys(h);
    const was = await scroll(asked);
    const l = await app.run(LOOK);
    if (l.msgs < 72) short++;
    for (const f of [washed(l), laid(l), cut(l)]) if (f) bad.push(`${h}px: ${f}`);
    console.log(`@@ over ${h} ${J({ msgs: l.msgs, over: l.over, top: l.top, jump: l.jump, dock: l.dock })}`);
    await shot(`queued-${h}`);
    await scroll(was);
  }
  assert.ok(short > 0, "some of these leave the messages less than the fade is tall");
  // Down again: every frame of the slide, the dock against the composer where it is drawn. As long as the keys say it takes
  // (the native app's own length), never a time of its own.
  await app.run(`(() => { const th = ${TH}; window.__over = []; const t0 = performance.now(); const tick = () => { const d = th.querySelector(':scope>.rdk[data-on]'), c = th.querySelector(':scope>.cmp').getBoundingClientRect(); if (d && d.getBoundingClientRect().top + 72 > c.top + 0.5) window.__over.push([Math.round(performance.now() - t0), Math.round(c.top)]); if (performance.now() - t0 < 700) requestAnimationFrame(tick); else window.__overDone = true; }; requestAnimationFrame(tick); return true; })()`);
  await keys(0);
  await app.until(`window.__overDone === true`, 5_000);
  const over = await app.run(`window.__over`);
  if (over.length) bad.push(`keys going: the dock over the composer in ${over.length} frames: ${J(over.slice(0, 6))}`);
  await app.until(`!!${TH}.querySelector(':scope>.rdk[data-on]')`, 5_000).catch(() => bad.push("the question is not docked again with the room back"));
  const back = await app.run(LOOK);
  if (laid(back)) bad.push(`keys down: ${laid(back)}`);
  // A slide held on its way holds them off with it.
  await keys(340);
  await app.run(`(() => { window.__held = []; const go = Element.prototype.animate; Element.prototype.animate = function (...a) { const x = go.apply(this, a); queueMicrotask(() => x.id === 'pill-kb' && (x.pause(), window.__held.push(x))); return x; }; window.__unhold = () => { Element.prototype.animate = go; for (const x of window.__held) x.finish(); return window.__held.length; }; return true; })()`);
  await app.run(keysDown);
  await sleep(700);
  if ((await app.run(LOOK)).dock !== null) bad.push("the question came back before the slide was over");
  assert.ok((await app.run(`window.__unhold()`)) > 0, "something slid");
  await app.until(`!!${TH}.querySelector(':scope>.rdk[data-on]')`, 5_000).catch(() => bad.push("the question is not back once the slide is over"));
  await shot("queued-844");
  assert.deepEqual(bad, []);
});

/** The line's own press: the list drawn, or folded, as asked; where it cannot be, the test says so. */
async function open(sel, on) {
  const list = sel === ".tray-h" ? ".tray-l" : ".th-qnext-l";
  await app.run(`(() => { const h = ${TH}.querySelector(${J(sel)}); if (h.getAttribute('aria-expanded') !== '${on}') h.click(); return true; })()`);
  await app.until(`!!${TH}.querySelector('.th-foot ${list}') === ${on} && ${TH}.querySelector(${J(sel)}).getAttribute('aria-expanded') === '${on}'`, 3_000);
  await sleep(150);
}
const HEIGHTS = [508, 457, 420, 380, 360, 340];
/** The foot's states over the keys at every height, an empty box and a long draft: `at(state, h)` is what was seen. */
async function sweeps(name, bad) {
  const seen = new Map();
  const sweep = async (state, expects) => {
    for (const [what, text] of [["", ""], [", a long draft", LONG]]) {
      await words(text);
      for (const h of HEIGHTS) {
        await keys(h);
        const l = await app.run(LOOK), at = `${name}${state}${what}, ${h}px`;
        seen.set(`${state}${what} ${h}`, l);
        for (const f of [cut(l), washed(l), rows(l)]) if (f) bad.push(`${at}: ${f}`);
        // Beside a line of the foot, the queued strip over the box keeps its text whole: the line gives way first.
        if (l.foot && l.strip !== null && l.strip < 40) bad.push(`${at}: the queued strip is cut to ${l.strip}px`);
        console.log(`@@ ${at} ${J({ ph: l.ph, head: l.head, msgs: l.msgs, foot: l.foot, lists: l.lists.map((x) => [x.of, x.h]), queued: l.queued, tray: l.tray, strip: l.strip, comp: l.comp, tall: l.tall })}`);
        await shot(`${at.replace(/[^a-z0-9]+/gi, "-")}`);
      }
    }
    await keys(0);
    // Drawn, or the sweep said nothing of an open list (M1).
    const l = await app.run(LOOK);
    assert.deepEqual(l.lists.map((x) => x.of), expects, `${name}${state}: the lists open with the keys gone`);
  };
  await sweep("both folded", []);
  await open(".tray-h", true);
  await sweep("background open", ["tray-l"]);
  await open(".tray-h", false);
  await open(".th-qnext-h", true);
  await sweep("queued open", ["th-qnext-l"]);
  await open(".tray-h", true);
  await sweep("both open", ["th-qnext-l", "tray-l"]);
  await open(".tray-h", false);
  await open(".th-qnext-h", false);
  return (state, h) => seen.get(`${state} ${h}`);
}
const listsAt = (l) => l.lists.map((x) => x.h);

test("the tool row stays whole above the keys under the Queued and background lines, folded or open, a list whole rows", async () => {
  await busy([B, C]);
  await go(B);
  const bad = [];
  const at = await sweeps("", bad);
  assert.deepEqual(bad, []);
  assert.deepEqual([508, 457, 420].map((h) => listsAt(at("queued open", h))), [[144], [88], [56]], "whole rows and a peek, by the room");
  // Not one row: the line, folded, its press a sheet's; with both left open, the one opened last where one has room.
  for (const h of [380, 360]) assert.deepEqual([listsAt(at("queued open", h)), at("queued open", h).queued], [[], { open: "false", popup: "dialog" }], `${h}px`);
  assert.deepEqual(at("both open", 457).lists.map((x) => x.of), ["tray-l"], "room for one of the two");
  assert.deepEqual(at("both open", 508).lists.length, 2, "room for both");
  // Pressed there, the other one is drawn and this one folds.
  await open(".th-qnext-h", true);
  await open(".tray-h", true);
  await words("");
  await keys(457);
  await app.run(`(${TH}.querySelector('.th-qnext-h').click(), true)`);
  await app.until(`!!${TH}.querySelector('.th-foot .th-qnext-l') && !${TH}.querySelector('.th-foot .tray-l')`, 3_000);
  // And the one folded there leaves none: the other never springs open in its place, now or as the room comes back.
  const drawn = async () => (await app.run(LOOK)).lists.map((x) => x.of);
  await open(".tray-h", true);
  assert.deepEqual(await drawn(), ["tray-l"], "one of the two");
  await open(".tray-h", false);
  await sleep(300);
  assert.deepEqual(await drawn(), [], "the one folded, neither open");
  await keys(0);
  assert.deepEqual(await drawn(), [], "nor once the keys are gone");
  // Both left open with the room for them, the keys up, and the one still drawn folded: the same.
  await open(".th-qnext-h", true);
  await open(".tray-h", true);
  await keys(457);
  assert.deepEqual(await drawn(), ["tray-l"], "the one opened last");
  await open(".tray-h", false);
  await sleep(300);
  assert.deepEqual(await drawn(), [], "that one folded, neither open");
  await keys(0);
  assert.deepEqual(await drawn(), [], "nor once the keys are gone");
  // Room for both: folding one leaves the other.
  await open(".th-qnext-h", true);
  await open(".tray-h", true);
  await open(".tray-h", false);
  assert.deepEqual(await drawn(), ["th-qnext-l"], "each its own where both fit");
  // Strips over the box: the member's own queued message, and a note.
  await send(B, "And say which is cheaper");
  await app.until(`!!${TH}.querySelector(':scope>.cmp>.qs')`, 20_000);
  await app.run(`__pill.drafts.note(${J(B)}, "Check this line", { path: "src/plan.ts", line: 12 }).then(() => true)`);
  await app.until(`!!${TH}.querySelector('.acs .chn')`, 5_000);
  await open(".th-qnext-h", false);
  const strips = await sweeps("strips, ", bad);
  assert.deepEqual(bad, []);
  // The folded line steps aside only where it has no room, and is back once the keys are gone.
  assert.ok(at("both folded", 360).foot && at("both folded, a long draft", 360).foot, "two lines have room at 360px");
  assert.ok(strips("both folded", 508).foot, "both lines at 508px, strips and all");
  assert.equal(strips("both folded", 340).foot, null, "no room for them at 340px");
  assert.ok((await app.run(LOOK)).foot, "back with the keys gone");
});

test("a title of two lines takes its line from the lists, never from the tool row", async () => {
  await go(C);
  const one = 105, head = await app.run(LOOK).then((l) => l.head);
  assert.ok(head[1] - head[0] > one + 15, `the title takes two lines: ${J(head)}`);
  const bad = [];
  const at = await sweeps("two lines, ", bad);
  assert.deepEqual(bad, []);
  assert.deepEqual([508, 457].map((h) => listsAt(at("queued open", h))), [[112], [56]], "a row less of them");
  assert.deepEqual(listsAt(at("queued open", 420)), [], "none at 420px");
  assert.equal(at("both folded", 360).foot, null, "the folded lines step aside at 360px");
});

const SHEET = `(() => { const s = [...document.querySelectorAll('.u-sheet')].filter((e) => e.getClientRects().length); const o = s[0]; return { n: s.length, foot: !!o?.matches('.foot-sheet'), title: o?.querySelector('.u-sheet-h h2')?.textContent.trim() ?? null, rows: o?.querySelectorAll('.foot-sheet-l :is(.sys,.tray-r)').length ?? 0, buttons: [...(o?.querySelectorAll('.u-sheet-f button') ?? [])].length, focus: document.activeElement?.className ?? '' }; })()`;
const tapLine = (sel) => app.run(`(() => { const h = ${TH}.querySelector(${J(sel)}); h.focus(); h.click(); return true; })()`);
const closed = () => app.until(`![...document.querySelectorAll('.u-sheet')].some((e) => e.getClientRects().length)`, 5_000);
const focusOn = (sel) => app.until(`!!document.activeElement?.matches(${J(sel)})`, 5_000);
/** From here on, the most sheets seen up at once (`window.__most`). */
const countSheets = () =>
  app.run(`(() => { window.__most = 0; window.__sheets?.disconnect(); (window.__sheets = new MutationObserver(() => { window.__most = Math.max(window.__most, [...document.querySelectorAll('.u-sheet')].filter((e) => e.getClientRects().length).length); })).observe(document.body, { childList: true, subtree: true, attributes: true }); return true; })()`);
const turnTo = async (d) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: true });
  await sleep(700);
};

test("a phone on its side has no room for a row: the line opens its rows in a sheet, and the focus comes back", async () => {
  await go(C);
  await words("");
  for (const d of [side(844, 390), side(667, 375), side(844, 340)]) {
    await turnTo(d);
    const l = await app.run(LOOK), at = d.name;
    assert.deepEqual([l.lists, l.queued, l.tray], [[], { open: "false", popup: "dialog" }, { open: "false", popup: "dialog" }], `${at}: ${J(l)}`);
    assert.equal(cut(l) ?? washed(l), null, at);
    await shot(`${at}-folded`);
    await tapLine(".th-qnext-h");
    await app.until(`!!document.querySelector('.foot-sheet .foot-sheet-l .sys')`, 5_000);
    await sleep(400);
    const s = await app.run(SHEET);
    assert.deepEqual([s.n, s.foot, s.title, s.rows, s.buttons], [1, true, "Queued 4", 4, 0], `${at}: ${J(s)}`);
    assert.equal((await app.run(LOOK)).queued.open, "false", "the line stays folded");
    await shot(`${at}-queued-sheet`);
    await app.run(`(document.querySelector('.foot-sheet .u-sheet-x').click(), true)`);
    await closed();
    await focusOn(".th-qnext-h");
  }
  // Turned upright under it, it stays; closed there, the line opens in the foot again.
  await tapLine(".th-qnext-h");
  await app.until(`!!document.querySelector('.foot-sheet .foot-sheet-l .sys')`, 5_000);
  await turnTo(PHONE);
  assert.equal((await app.run(SHEET)).n, 1, "it stays open as the phone is turned");
  await app.run(`(document.querySelector('.foot-sheet .u-sheet-x').click(), true)`);
  await closed();
  assert.deepEqual((await app.run(LOOK)).queued, { open: "false", popup: null });
  // A list left open folds as its room goes, with no sheet, and is back with the room.
  await open(".th-qnext-h", true);
  await turnTo(side(844, 390));
  assert.deepEqual([(await app.run(LOOK)).queued.open, (await app.run(SHEET)).n], ["false", 0]);
  await turnTo(PHONE);
  assert.equal((await app.run(LOOK)).lists.length, 1, "back with the room");
  await open(".th-qnext-h", false);
});

test("the sheet's rows: one that opens a card closes it first; Remove keeps it until the last, then the focus is on the composer", async () => {
  await go(C);
  await turnTo(side(844, 390));
  await tapLine(".tray-h");
  await app.until(`!!document.querySelector('.foot-sheet .tray-r')`, 5_000);
  await sleep(400);
  const s = await app.run(SHEET), said = await app.run(`${TH}.querySelector('.tray-n').textContent.trim()`);
  assert.deepEqual([s.n, s.title], [1, said], J(s));
  // Its rows' marks stand under the title's first letter, their fill reaching out past them, with nothing to scroll sideways.
  const lined = await app.run(`(() => { const o = document.querySelector('.foot-sheet'), x = (e) => e.getBoundingClientRect().left, b = o.querySelector('.u-sheet-b'); return { off: x(o.querySelector('.tray-r').firstElementChild) - x(o.querySelector('.u-sheet-h h2')), wide: b.scrollWidth - b.clientWidth }; })()`);
  assert.ok(Math.abs(lined.off) <= 2 && lined.wide <= 0, J(lined));
  await shot("side-background-sheet");
  await countSheets();
  await app.run(`(document.querySelector('.foot-sheet .tray-r').click(), true)`);
  await app.until(`!!document.activeElement?.closest('.msgs [data-mc-key]')`, 8_000);
  await sleep(1_200);
  const after = await app.run(`({ card: !!document.activeElement?.closest('.msgs [data-mc-key]'), two: window.__most > 1, foot: !!document.querySelector('.foot-sheet') })`);
  assert.deepEqual(after, { card: true, two: false, foot: false }, "the card has the focus and keeps it, and no two sheets were up");
  await tapLine(".th-qnext-h");
  await app.until(`!!document.querySelector('.foot-sheet .foot-sheet-l .sys')`, 5_000);
  for (const left of [3, 2, 1]) {
    await app.run(`(() => { const b = document.querySelector('.foot-sheet .sys-go[aria-label="Remove from queue"]'); b.focus(); b.click(); return true; })()`);
    await app.until(`document.querySelectorAll('.foot-sheet .foot-sheet-l .sys').length === ${left}`, 8_000);
    await sleep(150);
    const now = await app.run(`({ title: document.querySelector('.foot-sheet h2').textContent.trim(), within: !!document.activeElement?.closest('.foot-sheet') })`);
    assert.deepEqual(now, { title: `Queued ${left}`, within: true });
  }
  await app.run(`(document.querySelector('.foot-sheet .sys-go[aria-label="Remove from queue"]').click(), true)`);
  await closed();
  await app.until(`!!document.activeElement?.closest('.cmp')`, 5_000);
  assert.equal(await app.run(`!!${TH}.querySelector('.th-qnext')`), false, "the line is gone too");
  await turnTo(PHONE);
});

test("a file or a long paste opened from a queued row in the sheet: the sheet closes first, and the focus comes back to the line", async () => {
  await go(C);
  const log = Array.from({ length: 40 }, (_, i) => `2026-12-30T10:00:${String(i).padStart(2, "0")}Z INFO sweep: page ${i}`).join("\n");
  cmd("thread.send", { thread: C, text: `The chart is in [chart.png](pill-file:///%2Fwork%2Fchart.png), and the log follows.\n\n<!-- pill:paste:sp_a -->\n${log}\n<!-- /pill:paste:sp_a -->` }, PEER);
  await app.until(`!!${TH}.querySelector('.th-foot .th-qnext-h')`, 20_000);
  await turnTo(side(844, 390));
  await countSheets();
  const middle = (sel) => app.run(`!!document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.closest(${J(sel)})`);
  for (const [what, chip, opened, close] of [
    ["a file", ".ech:not([data-paste])", ".dlo", `document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))`],
    ["a long paste", ".ech[data-paste]", ".u-sheet:not(.foot-sheet)", `document.querySelector('.u-sheet:not(.foot-sheet) .u-sheet-x').click()`],
  ]) {
    await tapLine(".th-qnext-h");
    await app.until(`!!document.querySelector('.foot-sheet .foot-sheet-l .sys')`, 5_000);
    await app.run(`(() => { const b = document.querySelector('.foot-sheet .sys-btn'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
    await app.until(`!!document.querySelector('.foot-sheet .sys-body ${chip}')`, 5_000);
    await sleep(400);
    await shot(`side-row-${what.split(" ").at(-1)}-before`);
    await app.run(`(() => { const c = document.querySelector('.foot-sheet .sys-body ${chip}'); c.focus(); c.click(); return true; })()`);
    await app.until(`!!document.querySelector('${opened}')`, 8_000);
    await sleep(600);
    assert.deepEqual([await app.run(`!!document.querySelector('.foot-sheet')`), await middle(opened)], [false, true], `${what}: on top, the sheet gone`);
    assert.equal(await app.run(`window.__most`), 1, `${what}: never two sheets`);
    await shot(`side-row-${what.split(" ").at(-1)}`);
    await app.run(`(${close}, true)`);
    await app.until(`!document.querySelector('${opened}')`, 5_000);
    await focusOn(".th-qnext-h");
  }
  await turnTo(PHONE);
});

/** The file over the thread: whether it has the focus, and every part of the pane behind it that is not inert. */
const OVER = `(() => { const th = ${TH}, box = th.querySelector(':scope>.dlp'), on = document.activeElement; return { mode: box?.dataset.mode ?? null, within: !!box && box.contains(on), live: [...th.children].filter((e) => e !== box && !e.matches('.lnp-scrim') && !e.hasAttribute('inert')).map((e) => e.className) }; })()`;
const COVERED = { mode: "over", within: true, live: [] };
const uncovered = async (at) => assert.equal(await app.run(`${TH}.querySelectorAll(':scope>[inert]').length`), 0, `${at}: nothing behind is left inert`);
/** Pressed by a finger: the pointer said first, so what opens is not taken for a key's. */
const tap = (el) => app.run(`(() => { const e = ${el}; e.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' })); e.focus(); e.click(); return true; })()`);
async function shut(how) {
  if (how === "×") await tap(`${TH}.querySelector(':scope>.dlp .dlv-close')`);
  else for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.until(`!${TH}.querySelector(':scope>.dlp')`, 8_000);
  await sleep(250);
}
/** The chip of the attached file, its row opened first, in the foot's list or in the sheet. */
async function fileChip(within) {
  const chip = `[...document.querySelectorAll('${within} .sys-body .acb')].find((c) => c.textContent.includes('sweep-notes.txt'))`;
  await app.run(`(() => { for (const b of document.querySelectorAll('${within} .sys-btn')) if (b.getAttribute('aria-expanded') === 'false') b.click(); return true; })()`);
  await app.until(`!!${chip}`, 5_000);
  await sleep(300);
  return chip;
}
const fileOver = async () => {
  await app.until(`!!${TH}.querySelector(':scope>.dlp .dlv-close')`, 15_000);
  await sleep(500);
};

test("a text file a queued row carries: the focus goes into it and the thread behind is inert; × and Escape give the focus back", async () => {
  await go(C);
  const kept = cmd("attachment.upload", { name: "sweep-notes.txt", mime: "text/plain", data: Buffer.from("Two stale pages under ops/.\nBoth are flagged.\n").toString("base64") });
  const id = JSON.stringify(kept).match(/att_[0-9A-HJKMNP-TV-Z]{26}/)?.[0];
  assert.ok(id, J(kept));
  cmd("thread.send_attached", { thread: C, text: "The sweep's notes are attached.", attachments: [id] }, PEER);
  await app.until(`${TH}.querySelector('.th-foot .th-qnext-n')?.textContent === '2'`, 20_000);
  for (const how of ["×", "Escape"]) {
    // Upright, from the list in the foot.
    await turnTo(PHONE);
    await open(".th-qnext-h", true);
    let chip = await fileChip(".th-foot .th-qnext-l");
    await tap(chip);
    await fileOver();
    assert.deepEqual(await app.run(OVER), COVERED, `upright, ${how}`);
    await shot(`file-upright-${how === "×" ? "x" : "escape"}`);
    await shut(how);
    assert.equal(await app.run(`document.activeElement === ${chip}`), true, `upright, ${how}: back on the chip`);
    await uncovered(`upright, ${how}`);
    // On its side, from the sheet: gone first, so its line is what the file goes back to.
    await turnTo(side(844, 390));
    await tapLine(".th-qnext-h");
    await app.until(`!!document.querySelector('.foot-sheet .foot-sheet-l .sys')`, 5_000);
    chip = await fileChip(".foot-sheet");
    await tap(chip);
    await fileOver();
    assert.equal(await app.run(`!!document.querySelector('.foot-sheet')`), false, "the sheet closed first");
    assert.deepEqual(await app.run(OVER), COVERED, `on its side, ${how}`);
    await shut(how);
    assert.equal(await app.run(`!!document.activeElement?.matches('.th-qnext-h')`), true, `on its side, ${how}: back on the line`);
    await uncovered(`on its side, ${how}`);
  }
  // The chip gone meanwhile (the phone turned, its list folded for want of room): the line has the focus.
  await turnTo(PHONE);
  await open(".th-qnext-h", true);
  await tap(await fileChip(".th-foot .th-qnext-l"));
  await fileOver();
  await turnTo(side(844, 390));
  assert.deepEqual(await app.run(OVER), COVERED, "turned under it");
  assert.equal(await app.run(`!!${TH}.querySelector('.th-foot .th-qnext-l')`), false, "the list folded");
  await shut("×");
  assert.equal(await app.run(`!!document.activeElement?.matches('.th-qnext-h')`), true, "the line, its row gone");
  // The line gone too: nothing is focused that would bring the keys up.
  await turnTo(PHONE);
  await tap(await fileChip(".th-foot .th-qnext-l"));
  await fileOver();
  for (let i = 0; i < 8 && (await app.run(`!!${TH}.querySelector('.th-qnext')`)); i++) {
    await app.run(`(${TH}.querySelector('.th-qnext .sys-go[aria-label="Remove from queue"]')?.click(), true)`);
    await sleep(400);
  }
  assert.equal(await app.run(`!!${TH}.querySelector('.th-qnext')`), false, "the queue is empty");
  assert.deepEqual(await app.run(OVER), COVERED, "the file keeps the focus as the queue goes");
  await shut("×");
  assert.equal(await app.run(`document.activeElement === document.body`), true, "no field is focused under a finger");
  await uncovered("the line gone");
});

test("a short open list leaves a long draft its 240px on a desktop and a tablet, and nothing is cut", async () => {
  const bad = [];
  for (const d of [
    { width: 1280, height: 720 },
    { width: 1440, height: 789 },
    { width: 1440, height: 900 },
    { width: 1194, height: 834, touch: true },
  ]) {
    await openOn(app, { name: "", touch: false, mobile: false, ...d });
    await go(C);
    await words(LONGER);
    await open(".tray-h", true);
    await sleep(400);
    const l = await app.run(LOOK), at = `${d.width}x${d.height}`;
    console.log(`@@ draft ${at} ${J({ tall: l.tall, msgs: l.msgs, lists: l.lists, comp: l.comp })}`);
    assert.equal(l.lists.length, 1, `${at}: the background list is drawn`);
    if (l.tall !== 240) bad.push(`${at}: the draft is ${l.tall}px`);
    if (cut(l)) bad.push(`${at}: ${cut(l)}`);
    await shot(`draft-${at}`);
    await open(".tray-h", false);
    await words("");
  }
  assert.deepEqual(bad, []);
});
