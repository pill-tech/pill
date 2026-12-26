// Board waves/active #55421: a swipe back that is smooth and lands where it peeked, and lists that keep their place.
// - What the list under a swipe draws is what it draws once landed: every row, its head, its rail and the dock at the
//   same height, however long the swipe was held;
// - a drag writes `transform` and `opacity` on what moves alone, once a frame, never on the app, and leaves nothing;
// - the dock marks the list from the first frame, and nothing waiting for the dock speaks up under the finger;
// - right to left it is mirrored; with less motion asked nothing moves;
// - on its side, a cutout at each end, the sheet goes the whole width of the window, never the narrower pane's;
// - the Inbox, an outcome and Routines come back where they were scrolled, on a phone, a tablet and a desktop, open at
//   their top otherwise, and show the ask Back came from whatever changed meanwhile.
//
//   CHROME=… node --test test/swipe-back-fidelity-browser.test.mjs      (needs target/release/pill-hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, fidelityApp, fillLists, openList, rows, scrolledList, sleep } from "./swipe-fidelity.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const skip = !(existsSync(HUB) && process.env.CHROME) && "no release pill-hub or CHROME";
const J = JSON.stringify;
const LANDED = `!__f.app().dataset.swbActive && __f.app().classList.contains('side')`;

/** The project's list scrolled, and a thread of its opened over it. */
async function threadOver(app, frac) {
  const project = app.world.projects[0];
  const was = await scrolledList(app, project, frac);
  assert.ok(was.top > 200, `the list is scrolled: ${was.top}`);
  const id = Object.keys(was.rows).find((k) => k.startsWith("thr_"));
  assert.ok(id, `a thread in view: ${J(was.rows)}`);
  // A thread drawn just above the view, for a row that grows out of sight.
  await app.run(`(() => { const c = __f.part('col'), top = c.getBoundingClientRect().top; window.__grown = [...c.querySelectorAll('li[data-thread-id]')].filter((e) => { const r = e.getBoundingClientRect(); return r.height > 0 && r.bottom < top - 1; }).at(-1)?.dataset.threadId ?? null; return true; })()`);
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
  await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
  await sleep(600);
  return was;
}

/** A frame as painted while a swipe is under way, and as it lands: the list, and how much of the sheet's lift and room is left. */
const PAINTED = `(() => {
  const a = __f.app();
  if (!a.dataset.swbActive && !a.classList.contains('side')) return null;
  const l = __f.list(), of = (c) => { const e = a.querySelector(':scope > .' + c); return e ? Number(getComputedStyle(e).opacity) : null; };
  return { top: l.top, rows: l.rows, dock: l.dock, tools: l.tools, display: l.display, tab: l.tab, lift: of('u-swb-lift'), room: of('u-swb-scrim') };
})()`;

// 40 threads are drawn whole; 130 a window at a time (`window.tsx`, from sixty), its spacers standing for the rest.
for (const threads of [40, 130]) {
  test(`phone, ${threads} discussions: the list under a swipe stands exactly as it lands, from the first frame, halfway, held past a second, and let go`, { skip, timeout: 420_000 }, async (t) => {
    const { app, touch, drag } = await fidelityApp("phone", { threads, signal: t.signal });
    try {
      // The last round: a row above the view grows while the thread is open, so what is kept of the list's heights is stale.
      for (const [frac, grows] of [[0.45, false], [1, false], [0.45, true]]) {
        const was = await threadOver(app, frac);
        const what = `${threads} discussions, ${frac}${grows ? ", a row above grown" : ""}`;
        if (grows) {
          const id = await app.run(`window.__grown`);
          assert.ok(id, `a row drawn above the view: ${what}`);
          cmd(app.hub, "thread.rename", { thread: id, title: "A much longer name than it had, so that on a phone it wraps on to a second line and its row grows" });
          await sleep(900);
        }
        await app.run(`__f.sample(() => ${PAINTED})`);
        await drag(195);
        const half = await app.run(`__f.list()`);
        const box = await app.run(`(() => { const p = document.querySelector('[data-swb-pane]').getBoundingClientRect(), d = document.querySelector('.u-dock'); const at = d.getBoundingClientRect(); const hit = document.elementFromPoint(p.left + 60, at.top + at.height / 2); return { left: p.left, foot: p.bottom, over: !!hit?.closest('[data-swb-pane]'), taps: getComputedStyle(d).pointerEvents, dock: Math.round(at.left) }; })()`);
        // The dock is 24% of the half still to go short of its place, 12px in: it comes in with the list.
        assert.deepEqual(box, { left: 189, foot: 844, over: true, taps: "none", dock: Math.round(12 - 0.24 * (390 - 189)) }, "the pane keeps its full height, over the dock, which drifts in with the list and takes no touch yet");
        // Past the second a put-back is held for: what was peeked at is not taken for where the list was left.
        await sleep(1400);
        const held = await app.run(`__f.list()`);
        const spacers = await app.run(`__f.spacers()`);
        await drag(380, { from: 195, begin: false });
        const near = await app.run(`__f.list()`);
        await touch("touchEnd");
        await app.until(LANDED, 4000);
        const landed = await app.run(`__f.list()`);
        const seen = await app.run(`__f.sampled()`);
        await sleep(1300);
        const later = await app.run(`__f.list()`);
        console.log(`fidelity: phone ${what}: ${J({ top: landed.top, length: landed.length, spacers, frames: seen.length, rows: Object.keys(landed.rows).length })}`);
        if (threads >= 60) assert.ok(spacers > 200, `${what}: drawn a window at a time, spacers standing for the rest: ${spacers}`);
        else assert.equal(spacers, 0, `${what}: drawn whole`);
        assert.equal(landed.display, "grid");
        assert.equal(landed.gap, "20px");
        assert.ok(landed.dockClass && landed.dock && landed.tools === 0, `the landed list has its dock: ${J(landed)}`);
        assert.equal(landed.tab, "home");
        assert.deepEqual(half, landed, `${what}: halfway, as landed`);
        assert.deepEqual(held, landed, `${what}: held for more than a second, as landed`);
        assert.deepEqual(near, landed, `${what}: near the edge, as landed`);
        assert.deepEqual(later, landed, `${what}: and it stays`);
        assert.equal(landed.top, was.top, `${what}: where it was left`);
        if (!grows) assert.deepEqual(landed.rows, was.rows, "its rows where they were before the thread was opened");
        else assert.ok(landed.length > was.length, `the row grew: ${was.length} to ${landed.length}`);
        const { lift: _l, room: _r, ...want } = { top: landed.top, rows: landed.rows, dock: landed.dock, tools: 0, display: "grid", tab: "home" };
        const off = seen.filter(({ lift, room, ...s }) => J(s) !== J(want));
        assert.ok(seen.length > 20, `sampled ${seen.length} frames`);
        assert.deepEqual(off.slice(0, 2), [], `${off.length} of ${seen.length} painted frames stood elsewhere than ${J(want)}`);
        // The lift and the room are gone by the time the track comes off: nothing is seen to vanish.
        const last = seen.filter((s) => s.lift !== null).at(-1);
        assert.ok(last.lift <= 0.05 && last.room <= 0.05, `the last frame of the swipe still showed its lift or its room: ${J(last)}`);
        assert.deepEqual(await app.run(`[__f.layers(), __f.styles()]`), [0, []], "nothing of the swipe is left on the list, the dock or the app");
      }
    } finally {
      await app.close();
    }
  });
}

test("phone: a drag writes only transform and opacity, on what moves, once a frame, and leaves nothing behind", { skip, timeout: 240_000 }, async (t) => {
  const { app } = await fidelityApp("phone", { threads: 40, signal: t.signal });
  try {
    await threadOver(app, 0.45);
    // The finger's own events, made in the page so that several come within one frame, as a 120Hz finger's do.
    const got = await app.run(`(async () => {
      const app = __f.app(), pane = app.querySelector(':scope > .th'), under = ['sh', 'rail', 'col'].map(__f.part);
      const layer = (c) => app.querySelector(':scope > .' + c);
      const before = [app, pane, ...under].map((e) => e.getAttribute('style') ?? '');
      const fire = (type, x) => { const t = new Touch({ identifier: 7, target: pane, clientX: x, clientY: 420 }); pane.dispatchEvent(new TouchEvent(type, { bubbles: true, cancelable: true, composed: true, touches: type === 'touchend' ? [] : [t], changedTouches: [t] })); };
      const frame = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
      fire('touchstart', 6);
      fire('touchmove', 26);
      await frame();
      const root = [], drawn = [];
      const mo = new MutationObserver((l) => l.forEach((m) => (m.target === app ? root : drawn).push(m.target === app ? app.getAttribute('style') : m.target.className || 'pane')));
      mo.observe(app, { attributes: true, attributeFilter: ['style'] });
      mo.observe(pane, { attributes: true, attributeFilter: ['style'] });
      const steps = [];
      let x = 26;
      for (let f = 0; f < 5; f++) {
        const was = pane.style.transform;
        for (let i = 0; i < 4; i++) fire('touchmove', (x += 8));
        const mid = pane.style.transform;
        await frame();
        steps.push({ x: x - 6, waited: mid === was, pane: pane.style.transform, col: __f.part('col').style.transform, dock: __f.part('u-dock').style.transform, plate: layer('u-swb-plate').style.transform, lift: [layer('u-swb-lift').style.transform, layer('u-swb-lift').style.opacity], scrim: layer('u-swb-scrim').style.opacity, own: [app.style.getPropertyValue('--swb-x'), app.style.getPropertyValue('--swb-t')] });
      }
      const props = [pane, ...under, __f.part('u-dock'), layer('u-swb-plate')].map((e) => [...e.style].filter((p) => !p.startsWith('--')));
      const width = app.getBoundingClientRect().width;
      await new Promise((r) => setTimeout(r, 200));
      mo.disconnect();
      const panes = drawn.length;
      // Held still, then let go short of the mark: home, and nothing left.
      fire('touchmove', 40);
      await new Promise((r) => setTimeout(r, 200));
      fire('touchend', 40);
      for (let i = 0; i < 100 && app.dataset.swbActive; i++) await frame();
      return { root, panes, steps, props, width, active: app.dataset.swbActive ?? null, hash: location.hash, left: __f.layers(), before, after: [app, pane, ...under].map((e) => e.getAttribute('style') ?? ''), hidden: getComputedStyle(__f.part('col')).display, dock: !!document.querySelector('.u-dock') };
    })()`);
    assert.deepEqual(got.root, [], "nothing written on the app while the finger moves");
    assert.equal(got.panes, 5, `twenty moves in five frames draw the pane five times: ${got.panes}`);
    for (const s of got.steps) {
      assert.ok(s.waited, `drawn on the frame, not on the event: ${J(s)}`);
      assert.deepEqual(s.own, ["", ""]);
      const x = (t) => Number(/translate3d\((-?[\d.]+)px/.exec(t)?.[1]);
      assert.equal(x(s.pane), s.x, `1:1 with the finger: ${J(s)}`);
      assert.ok(Math.abs(x(s.col) + 0.24 * (got.width - s.x)) < 0.02, `the list comes in as it goes: ${J(s)}`);
      assert.equal(s.dock, s.col, `the list's dock in step with it: ${J(s)}`);
      assert.deepEqual([s.plate, s.lift[0]], [s.pane, s.pane], `the sheet and its lift with the pane: ${J(s)}`);
      assert.ok(Math.abs(Number(s.lift[1]) - (1 - (s.x / got.width) ** 3)) < 0.002, `the lift crisp, then fading: ${J(s)}`);
      assert.ok(Math.abs(Number(s.scrim) - (1 - s.x / got.width)) < 0.002, `the room clears: ${J(s)}`);
    }
    // The list being put back where it was scrolled has the browser's scroll anchoring off, set once and taken off again.
    assert.deepEqual(got.props.map((l) => l.filter((p) => p !== "overflow-anchor")), [["transform"], ["transform"], ["transform"], ["transform"], ["transform"], ["transform"]]);
    assert.equal(got.active, null, "home again");
    assert.ok(got.hash.includes("/t/"), "still the thread");
    assert.deepEqual([got.left, got.hidden, got.dock], [0, "none", false], "the list, its dock, the room, the sheet and its lift put away");
    assert.deepEqual(got.after, got.before, "no style of the swipe's left on anything");
  } finally {
    await app.close();
  }
});

for (const size of ["phone", "tablet", "desktop"]) {
  test(`${size}: the Inbox, an outcome and Routines come back where they were scrolled, and open at their top`, { skip, timeout: 600_000 }, async (t) => {
    const { app, touch, drag, press } = await fidelityApp(size, { signal: t.signal });
    try {
      const bad = [];
      const { project, lists } = fillLists(app);
      for (const list of lists) {
        const { READ, ROWS, S, at } = await openList(app, list, 0.6);
        assert.ok(at.room > 300 && at.top > 150, `${list.what} scrolls: ${J(at)}`);
        const hash = await app.run(`location.hash`);
        const leave = async () => {
          await press(`(() => { const s = ${S}.getBoundingClientRect(); return (${ROWS}).filter((e) => { const r = e.getBoundingClientRect(); return r.top > s.top + 150 && r.bottom < Math.min(s.bottom, innerHeight) - 150; })[1]; })()`);
          await app.until(`location.hash !== ${J(hash)}`, 10_000);
          await sleep(900);
        };
        await leave();
        // A list held unseen for a moment as its parts come in is no frame of it (`NeedsYou.tsx`): counted apart.
        await app.run(`(window.__unseen = 0, window.__first = [], __f.sample(() => { if (location.hash !== ${J(hash)}) return null; const v = ${READ}, un = !!v && __f.unseen((${ROWS})[0]); if (v && window.__first.length < 6) window.__first.push([Math.round(performance.now()), un ? 'unseen' : 'seen', v.length]); if (un) return (window.__unseen++, null); return v; }))`);
        // Back as its surface goes: a finger from the edge, or the browser's own.
        if (size === "phone") await drag(220).then(() => touch("touchEnd"));
        else await app.run(`(history.back(), true)`);
        await app.until(`location.hash === ${J(hash)} && (${ROWS}).length > 0`, 10_000);
        await sleep(2200);
        const seen = await app.run(`__f.sampled()`);
        const unseen = await app.run(`window.__unseen`);
        const back = await app.run(READ);
        // While the list is as long as it was, it is where it was on every painted frame. Before then (a part of it still
        // to come) the rows above are missing: at most one frame, counted here.
        const off = seen.filter((s) => s.length === at.length && Math.abs(s.top - at.top) > 1);
        const coming = seen.filter((s) => s.length !== at.length).length;
        const kept = seen.length > 20 && off.length === 0 && Math.abs(back.top - at.top) <= 1 && back.row === at.row && Math.abs(back.y - at.y) <= 1 && coming <= 1 && unseen <= 8;
        console.log(`fidelity: ${size} ${list.what}: ${kept ? "OK" : "FAIL"} ${J({ at, back, frames: seen.length, off: off.slice(0, 3), coming, unseen, first: await app.run(`window.__first.map(([t, ...x]) => [t - window.__first[0][0], ...x])`), tops: [...new Set(seen.map((s) => `${s.top}/${s.length}`))].slice(0, 12) })}`);
        if (!kept) bad.push(`${list.what}, by Back`);
        // Opened afresh after what was opened from it, then after another screen: at its top, whatever was read of it before.
        const fresh = [];
        const top = async (how, want = 0) => {
          await app.until(`location.hash === ${J(hash)} && (${ROWS}).length > 0`, 10_000);
          await app.run(`__f.sample(() => ${S}?.scrollTop ?? null)`);
          await sleep(1500);
          const tops = [...new Set(await app.run(`__f.sampled()`))];
          fresh.push([how, tops, want]);
        };
        await leave();
        // Where the very list stays, what it opened standing beside it (the Inbox on a wide window), it was never left:
        // closed, it is where it was. Else it is opened afresh (an outcome beside its task is another list, drawn anew).
        const stays = size === "desktop" && list.place.screen.kind === "needs";
        await app.run(`(window.__was = ${S} ?? null, true)`);
        await app.run(`__pill.go(${J(list.place)})`);
        await top(stays ? "closing what stood beside it" : "from what it opened", stays ? at.top : 0);
        assert.equal(await app.run(`window.__was === ${S}`), stays, `${size} ${list.what}: the same list on the page`);
        await app.run(`(() => { const s = ${S}; s.dispatchEvent(new WheelEvent('wheel', { bubbles: true })); s.scrollTop = 400; })()`);
        await sleep(300);
        assert.equal(await app.run(`${S}.scrollTop`), 400);
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
        await app.until(`location.hash !== ${J(hash)} && (${ROWS}).length === 0`, 10_000);
        await sleep(400);
        // On a phone by the dock's own tab, where the list has one.
        if (size === "phone" && list.place.screen.kind === "needs") await press(`document.querySelector('.u-dock [data-tab=needs]')`);
        else await app.run(`__pill.go(${J(list.place)})`);
        await top("from another screen");
        console.log(`fidelity: ${size} ${list.what} afresh: ${J(fresh)}`);
        for (const [how, tops, want] of fresh) if (J(tops) !== J([want])) bad.push(`${list.what}, opened afresh ${how}: ${J(tops)}`);
      }
      assert.deepEqual(bad, [], "each came back where it was, and opened at its top (its line above says how it did not)");
    } finally {
      await app.close();
    }
  });
}

for (const size of ["phone", "desktop"]) {
  test(`${size}: an outcome's list is where it was scrolled after Back from its task's thread, then Back from the task; pressed over that task, at its top`, { skip, timeout: 420_000 }, async (t) => {
    const { app, load, touch, drag, press } = await fidelityApp(size, { signal: t.signal });
    try {
      const { project, lists } = fillLists(app);
      const list = lists.find((l) => l.place.screen.kind === "outcome");
      const thread = rows(app.hub, "thread").find((t) => t.project === project && t.state !== "archived")?.id;
      assert.ok(thread, "a thread of the project's");
      const bad = [];
      for (const named of [true, false]) {
        const how = named ? "entries named" : "by the clock";
        // A browser without the Navigation API (WebKit's before 26.2) goes by when it last stepped.
        if (!named) {
          await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `Object.defineProperty(window, "navigation", { configurable: true, value: undefined });` });
          await load("?clock");
        }
        assert.equal(await app.run(`!!window.navigation`), named, how);
        const { READ, ROWS, S, at } = await openList(app, list, 0.6);
        assert.ok(at.room > 300 && at.top > 150, `the outcome scrolls: ${J(at)}`);
        const hash = await app.run(`location.hash`);
        const back = async (to) => {
          if (size === "phone") await drag(220).then(() => touch("touchEnd"));
          else await app.run(`(history.back(), true)`);
          await app.until(`location.hash === ${J(to)} && !__f.app().dataset.swbActive`, 10_000);
        };
        /** A task of the list's pressed, a thread opened over it, and Back to the task: past the clock's own time. */
        const toTask = async () => {
          await press(`(() => { const s = ${S}.getBoundingClientRect(); return (${ROWS}).filter((e) => { const r = e.getBoundingClientRect(); return r.top > s.top + 150 && r.bottom < Math.min(s.bottom, innerHeight) - 150; })[1]; })()`);
          await app.until(`location.hash !== ${J(hash)}`, 10_000);
          await sleep(900);
          const task = await app.run(`location.hash`);
          await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
          await app.until(`location.hash !== ${J(task)} && !!document.querySelector('.app.r27 > .th') && !document.querySelector('.main.s10e')`, 15_000);
          await sleep(900);
          await back(task);
          await app.until(`!!document.querySelector('.main.s10e')`, 10_000);
          await sleep(2000);
        };
        await toTask();
        await app.run(`__f.sample(() => location.hash === ${J(hash)} ? ${READ} : null)`);
        await back(hash);
        await app.until(`(${ROWS}).length > 0`, 10_000);
        await sleep(2200);
        const seen = await app.run(`__f.sampled()`);
        const got = await app.run(READ);
        const off = seen.filter((s) => s.length === at.length && Math.abs(s.top - at.top) > 1);
        const coming = seen.filter((s) => s.length !== at.length).length;
        const kept = seen.length > 20 && off.length === 0 && coming <= 1 && Math.abs(got.top - at.top) <= 1 && got.row === at.row && Math.abs(got.y - at.y) <= 1;
        // The same again, the outcome pressed from its task instead: opened afresh.
        await toTask();
        await app.run(`__pill.go(${J(list.place)})`);
        await app.until(`location.hash === ${J(hash)} && (${ROWS}).length > 0`, 10_000);
        await app.run(`__f.sample(() => ${S}?.scrollTop ?? null)`);
        await sleep(1500);
        const tops = [...new Set(await app.run(`__f.sampled()`))];
        const fresh = J(tops) === "[0]";
        console.log(`fidelity: ${size} two steps back, ${how}: ${kept && fresh ? "OK" : "FAIL"} ${J({ at, got, frames: seen.length, off: off.slice(0, 3), coming, fresh: tops })}`);
        if (!kept) bad.push(`two steps back, ${how}`);
        if (!fresh) bad.push(`pressed over its task, ${how}`);
      }
      assert.deepEqual(bad, [], "its line above says how it was not");
    } finally {
      await app.close();
    }
  });
}

/** Where the row `id` stands in the Inbox's scroller now, on the wide list or the phone's: how far inside its top and its foot. */
const ROW_AT = (id) => `(() => { const li = [...document.querySelectorAll('.main li[data-ask-id=${id}]')].find((e) => e.checkVisibility()); const s = li && __f.scrollerOf(li); if (!s) return null; const r = li.getBoundingClientRect(), b = s.getBoundingClientRect(); return { top: Math.round(r.top - b.top), foot: Math.round(b.bottom - r.bottom), at: s.scrollTop, unseen: __f.unseen(li), focused: li.contains(document.activeElement) }; })()`;

for (const size of ["desktop", "phone"]) {
  test(`${size}: an ask stepped to and closed is in view at once, though the list is shorter or longer by then, and never jumps after`, { skip, timeout: 420_000 }, async (t) => {
    const { app, touch, drag, press } = await fidelityApp(size, { signal: t.signal });
    try {
      const { project, lists } = fillLists(app);
      const list = lists[0];
      const { ROWS, S } = await openList(app, list, size === "phone" ? 0.1 : 0.4);
      const hash = await app.run(`location.hash`);
      const bad = [];
      for (const [n, change] of ["one answered", "a notice added", "nothing"].entries()) {
        await press(`(() => { const s = ${S}.getBoundingClientRect(); return (${ROWS}).filter((e) => { const r = e.getBoundingClientRect(); return e.closest('[data-ask-id]') && r.top > s.top + 60 && r.bottom < Math.min(s.bottom, innerHeight) - 150; })[1]; })()`);
        await app.until(`location.hash !== ${J(hash)} && !!document.querySelector('.akv-sp button[aria-label="Next ask"]')`, 10_000);
        await sleep(700);
        const from = await app.run(`location.hash`);
        for (let i = 0; i < 14; i++) {
          await app.run(`(document.querySelector('.akv-sp button[aria-label="Next ask"]').click(), true)`);
          await sleep(60);
        }
        await app.until(`location.hash !== ${J(from)}`, 5000);
        const id = await app.run(`/(ask_[A-Z0-9]+)/.exec(location.hash)?.[1]`);
        assert.ok(id, `the ask stepped to: ${await app.run(`location.hash`)}`);
        const length = size === "desktop" ? await app.run(`${S}.scrollHeight`) : null;
        if (change === "one answered") {
          // Any other that waits: its row leaves the list while this one is open.
          const other = rows(app.hub, "ask").find((a) => a.state === "open" && /^Kept question/.test(a.title) && a.id !== id);
          cmd(app.hub, "ask.answer", { ask: other.id, part: other.parts[0].id, value: { kind: "text", text: "Done" } });
        } else if (change === "a notice added") cmd(app.hub, "notice.post", { project, text: `Come meanwhile ${n}`, key: `meanwhile-${n}` });
        await sleep(1200);
        if (length !== null && change !== "nothing") assert.notEqual(await app.run(`${S}.scrollHeight`), length, `${change}: the list beside it changed length`);
        await app.run(`__f.sample(() => location.hash === ${J(hash)} && !document.querySelector('.main.akn .akr-op') ? ${ROW_AT(id)} : null)`);
        if (size === "phone") await drag(220).then(() => touch("touchEnd"));
        else await app.run(`(__pill.nav.back(), true)`);
        await app.until(`location.hash === ${J(hash)} && (${ROWS}).length > 0`, 10_000);
        await sleep(1600);
        const seen = (await app.run(`__f.sampled()`)).filter((s) => !s.unseen);
        const inView = (s) => s.top >= -1 && s.foot >= -1;
        const first = seen.findIndex(inView);
        const later = seen.slice(Math.max(first, 0));
        const tops = [...new Set(later.map((s) => s.at))];
        const ok = seen.length > 20 && first >= 0 && first <= 2 && later.every(inView) && tops.length === 1 && seen.at(-1).focused;
        console.log(`fidelity: ${size} stepped, ${change}: ${ok ? "OK" : "FAIL"} ${J({ id, frames: seen.length, first, tops: tops.slice(0, 6), start: seen.slice(0, 3), end: seen.at(-1) })}`);
        if (!ok) bad.push(change);
      }
      assert.deepEqual(bad, [], "in view within two frames, and still there (its line above says how it was not)");
    } finally {
      await app.close();
    }
  });
}

test("phone: a swipe from an outcome, whose dock is up already: one dock, Home marked, standing still on every frame to the list it lands on; let go short, the outcome again; the Inbox, a root, is not swiped away", { skip, timeout: 240_000 }, async (t) => {
  const { app, touch, drag } = await fidelityApp("phone", { signal: t.signal });
  try {
    const { project, lists } = fillLists(app);
    const DOCK = `(() => { const d = document.querySelector('.u-dock'), r = d.getBoundingClientRect(); return { tab: d.querySelector('[aria-current=page]')?.dataset.tab ?? null, left: Math.round(r.left), top: Math.round(r.top), style: d.getAttribute('style') ?? '' }; })()`;
    const open = async (place, ready) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`__f.app().classList.contains('side')`, 10_000);
      await sleep(500);
      await app.run(`__pill.go(${J(place)})`);
      await app.until(ready, 15_000);
      await sleep(900);
    };
    // The Inbox has nothing behind it on a phone (#62368): the finger moves nothing.
    await open(lists[0].place, `!!document.querySelector('.main.mbi .mbi-l')`);
    const inbox = [await app.run(DOCK), await app.run(`location.hash`)];
    assert.equal(inbox[0].tab, "needs");
    await drag(230);
    assert.equal(await app.run(`__f.app().dataset.swbActive ?? null`), null);
    await touch("touchEnd");
    await sleep(500);
    assert.deepEqual([await app.run(DOCK), await app.run(`location.hash`)], inbox, "still the Inbox");
    await open(lists[1].place, `!!document.querySelector('.main.s10e')`);
    const outcome = await app.run(`location.hash`);
    const at = await app.run(DOCK);
    assert.equal(at.tab, "home");
    await drag(60);
    assert.equal(await app.run(`__f.app().dataset.swbPeek ?? null`), "side", "the list is peeked at");
    assert.deepEqual(await app.run(DOCK), at, "the dock as it was");
    await sleep(200);
    await touch("touchEnd");
    await app.until(`!__f.app().dataset.swbActive`, 4000);
    assert.deepEqual([await app.run(DOCK), await app.run(`location.hash`)], [at, outcome], "let go short: the outcome, as it was");
    await app.run(`__f.sample(() => __f.app().dataset.swbActive || __f.app().classList.contains('side') ? ${DOCK} : null)`);
    await drag(230);
    await touch("touchEnd");
    await app.until(LANDED, 4000);
    await sleep(500);
    const seen = await app.run(`__f.sampled()`);
    assert.deepEqual([...new Set(seen.map(J))], [J(at)], "one dock, one mark, on every frame");
  } finally {
    await app.close();
  }
});

for (const dir of ["ltr", "rtl"]) {
  test(`phone on its side, a 59px cutout at each end, ${dir}: the sheet follows the finger past the pane's own width and leaves the window whole, no strip of it at either end (#58817 Minor 2)`, { skip, timeout: 240_000 }, async (t) => {
    const { app, touch, drag } = await fidelityApp("landscape", { signal: t.signal });
    const way = dir === "rtl" ? -1 : 1;
    try {
      await app.run(`(() => { const r = document.documentElement; r.style.setProperty('--u-safe-l', '59px'); r.style.setProperty('--u-safe-r', '59px'); r.dir = ${J(dir)}; return true; })()`);
      const project = app.world.projects[0];
      const id = rows(app.hub, "thread").find((t) => t.project === project && t.title && t.state !== "archived").id;
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`__f.app().classList.contains('phn') && __f.app().classList.contains('side')`, 15_000);
      await sleep(400);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
      await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
      await sleep(600);
      const READ = `(() => { const at = (s) => { const e = document.querySelector(s); if (!e) return null; const r = e.getBoundingClientRect(); return { left: Math.round(r.left), right: Math.round(r.right) }; }; return { pane: at('.app.r27 > .th'), plate: at('.u-swb-plate'), window: innerWidth }; })()`;
      // A pane narrower than the window is what the sheet once took its way from.
      assert.deepEqual(await app.run(READ), { pane: { left: 59, right: 785 }, plate: null, window: 844 });
      // Every place the sheet is put, to its last.
      await app.run(`(() => {
        window.__put = [];
        const note = (e) => __put.push(Number(/translate3d\\((-?[\\d.]+)px/.exec(e.style.transform)?.[1] ?? 0));
        new MutationObserver((l) => { for (const m of l) if (m.target.className === 'u-swb-plate') note(m.target); }).observe(__f.app(), { subtree: true, attributes: true, attributeFilter: ['style'] });
        return true;
      })()`);
      const from = dir === "rtl" ? 838 : 6;
      const seen = [];
      let x = from;
      // Half way, past the pane's width (726), then all but off.
      for (const gone of [422, 760, 802]) {
        await drag(from + way * gone, { from: x, y: 195, begin: x === from });
        x = from + way * gone;
        const now = await app.run(READ);
        seen.push(now);
        assert.deepEqual(now.plate, { left: way * gone, right: way * gone + 844 }, `${gone}px in: the sheet under the finger: ${J(now)}`);
        assert.deepEqual(now.pane, { left: 59 + way * gone, right: 785 + way * gone }, "the pane on it");
      }
      await touch("touchEnd");
      await app.until(LANDED, 4000);
      await sleep(300);
      const put = await app.run(`window.__put`);
      const last = put.at(-1);
      console.log(`fidelity: landscape ${dir}: ${J({ seen, last })}`);
      assert.equal(last, way * 844, "it leaves by the whole of the window");
      assert.ok(put.every((n) => Math.abs(n) <= 844));
      assert.deepEqual([await app.run(`__f.layers()`), await app.run(`__f.styles()`)], [0, []], "nothing of it left");
    } finally {
      await app.close();
    }
  });
}

test("phone: an update waiting is never put up or said under a swipe that is let go of; once, after one that lands", { skip, timeout: 240_000 }, async (t) => {
  const { app, touch, drag } = await fidelityApp("phone", { threads: 40, signal: t.signal });
  try {
    await threadOver(app, 0.45);
    // Every toast of it drawn and every word said of it, however briefly.
    await app.run(`(() => {
      const got = (window.__upd = { cards: 0, said: 0, under: 0 }), seen = new Set();
      const card = '.u-toast-card[data-update=available]';
      // Under the finger, or on its way: once Back is taken (hold), the list is the screen, and the track is off by the next frame.
      const under = () => /^(drag|settle)$/.test(__f.app().dataset.swbActive ?? '');
      const count = (what, el) => { if (seen.has(el)) return; seen.add(el); got[what]++; if (under()) got.under++; };
      new MutationObserver((l) => { for (const m of l) for (const n of m.addedNodes) { if (n.nodeType !== 1) continue; for (const c of [n, ...n.querySelectorAll(card)]) if (c.matches(card)) count('cards', c); if (n.closest('[data-announcer]') && /is available/.test(n.textContent)) count('said', n); } }).observe(document.body, { childList: true, subtree: true });
      return true;
    })()`);
    await app.run(`__pill.fleet.fixture({ state: "available", nodes: 3 })`);
    await sleep(800);
    assert.deepEqual(await app.run(`window.__upd`), { cards: 0, said: 0, under: 0 }, "quiet in a thread, the dock away");
    await drag(195);
    await sleep(900);
    await drag(50, { from: 195, begin: false });
    await sleep(200);
    await touch("touchEnd");
    await app.until(`!__f.app().dataset.swbActive`, 4000);
    await sleep(900);
    assert.deepEqual(await app.run(`window.__upd`), { cards: 0, said: 0, under: 0 }, "nor for a list only peeked at");
    await drag(230);
    await touch("touchEnd");
    await app.until(LANDED, 4000);
    await sleep(1200);
    assert.deepEqual(await app.run(`window.__upd`), { cards: 1, said: 1, under: 0 }, "landed: put up once and said once");
    assert.equal(await app.run(`document.querySelectorAll('.u-toast-item:not([data-leaving]) .u-toast-card[data-update=available]').length`), 1);
  } finally {
    await app.close();
  }
});

test("phone, right to left: the swipe comes in from the right, every part mirrored; let go short nothing of it is left; let go past the mark it lands as it peeked", { skip, timeout: 300_000 }, async (t) => {
  const { app, touch, drag } = await fidelityApp("phone", { threads: 40, signal: t.signal });
  try {
    await app.run(`(document.documentElement.dir = "rtl", true)`);
    const was = await threadOver(app, 0.45);
    const PARTS = `(() => {
      const a = __f.app(), at = (s) => { const e = a.querySelector(':scope > ' + s); if (!e) return null; const r = e.getBoundingClientRect(); return [__f.y(r.left), __f.y(r.right)]; };
      const x = (s) => new DOMMatrix(getComputedStyle(a.querySelector(':scope > ' + s)).transform).m41;
      const lift = a.querySelector(':scope > .u-swb-lift');
      return { rtl: 'swbRtl' in a.dataset, pane: at('[data-swb-pane]'), plate: at('.u-swb-plate'), lift: at('.u-swb-lift'), cast: lift && getComputedStyle(lift, '::after').right, side: getComputedStyle(a).getPropertyValue('--_tx-side').trim(), under: ['.sh', '.rail', '.col', '.u-dock'].map(x).map(__f.y) };
    })()`;
    // Halfway over the window: 195 of its 390.
    await drag(189, { from: 384 });
    const half = await app.run(PARTS);
    const drift = 0.24 * 195;
    assert.deepEqual(half, { rtl: true, pane: [-195, 195], plate: [-195, 195], lift: [195, 243], cast: "48px", side: "1px", under: [drift, drift, drift, drift] }, "the sheet goes left, its lift on its right edge, the list and its dock coming in from the right");
    const peek = await app.run(`__f.list()`);
    await drag(350, { from: 189, begin: false });
    await sleep(200);
    await touch("touchEnd");
    await app.until(`!__f.app().dataset.swbActive`, 4000);
    assert.deepEqual(await app.run(`[__f.layers(), __f.styles(), !!document.querySelector('.u-dock'), location.hash.includes('/t/')]`), [0, [], false, true], "let go short: the thread, and nothing of the swipe");
    await drag(189, { from: 384 });
    await touch("touchEnd");
    await app.until(LANDED, 4000);
    const landed = await app.run(`__f.list()`);
    assert.deepEqual(peek, landed, "as it peeked");
    assert.deepEqual(landed.rows, was.rows, "where it was left");
    assert.deepEqual(await app.run(`[__f.layers(), __f.styles()]`), [0, []]);
  } finally {
    await app.close();
  }
});

test("phone, less motion asked: a swipe back moves nothing, only its mark, and goes back at once", { skip, timeout: 240_000 }, async (t) => {
  const { app, touch, drag } = await fidelityApp("phone", { threads: 40, reduced: true, signal: t.signal });
  try {
    const was = await threadOver(app, 0.45);
    await drag(195);
    const mid = await app.run(`(() => { const p = __f.part('th'); return { active: __f.app().dataset.swbActive ?? null, layers: __f.layers(), styles: __f.styles(), left: p.getBoundingClientRect().left, mark: !!document.querySelector('.u-swb'), list: getComputedStyle(__f.part('col')).display, dock: !!document.querySelector('.u-dock') }; })()`);
    assert.deepEqual(mid, { active: null, layers: 0, styles: [], left: 0, mark: true, list: "none", dock: false }, "no track: the mark alone");
    await touch("touchEnd");
    await app.until(LANDED, 2000);
    assert.equal(await app.run(`__f.part('col').scrollTop`), was.top, "the list where it was left");
  } finally {
    await app.close();
  }
});

for (const rate of [1, 6]) test(`desktop${rate > 1 ? `, ${rate} times slower` : ""}: the Inbox with an ask beside it: closed after stepping to another, or after scrolling by hand, the ask it was on is in view`, { skip, timeout: 420_000 }, async (t) => {
  const { app, slow, press } = await fidelityApp("desktop", { signal: t.signal });
  try {
    const list = fillLists(app).lists[0];
    const { READ, ROWS, S, at } = await openList(app, list, 0.6);
    const hash = await app.run(`location.hash`);
    if (rate > 1) await slow(rate);
    const inView = `(() => { const s = ${S}.getBoundingClientRect(); return (${ROWS}).filter((e) => { const r = e.getBoundingClientRect(); return e.closest('[data-ask-id]') && r.top > s.top + 150 && r.bottom < innerHeight - 150; })[1]; })()`;
    const open = async () => {
      await press(inView);
      await app.until(`location.hash !== ${J(hash)} && !!document.querySelector('.main.akn .akr-op')`, 10_000);
      await sleep(800);
    };
    const back = async () => {
      await app.run(`__pill.go(${J(list.place)})`);
      await app.until(`location.hash === ${J(hash)} && !document.querySelector('.main.akn .akr-op')`, 10_000);
      await sleep(1400);
      return app.run(READ);
    };
    // Twelve asks further down than any in view: its row is shown, not the old place.
    await open();
    const far = await app.run(`(() => { const all = [...document.querySelectorAll('.main.akn .akrl > li[data-ask-id]')]; return all[all.indexOf(document.querySelector('.main.akn .akr-op').closest('li')) + 12].dataset.askId; })()`);
    await app.run(`__pill.go(${J({ ...list.place, screen: { kind: "needs", ask: "ASK" } })}`.replace("ASK", far) + ")");
    await app.until(`location.hash.includes(${J(far)})`, 10_000);
    await sleep(800);
    const stepped = await back();
    const shown = (id) => app.run(`(() => { const s = ${S}.getBoundingClientRect(), li = document.querySelector('.main.akn li[data-ask-id=${id}]'), r = li.getBoundingClientRect(); return { top: Math.round(r.top - s.top), foot: Math.round(s.bottom - r.bottom), focused: li.contains(document.activeElement) }; })()`);
    const one = await shown(far);
    assert.ok(one.top >= -1 && one.foot >= -1, `the ask read last is in view: ${J({ at, stepped, one })}`);
    // Scrolled by hand while the ask stands beside it, its row out of view: closed, the row has the keyboard, so it is
    // in view, by where it stands now that the list is wide again.
    await open();
    const was = await app.run(`document.querySelector('.main.akn .akr-op').dataset.askId`);
    await app.run(`(() => { const s = ${S}; s.dispatchEvent(new WheelEvent('wheel', { bubbles: true })); s.scrollTop = 200; })()`);
    await sleep(300);
    const before = await app.run(`${S}.scrollTop`);
    // How long after its row has the keyboard the list is wide again: the row is kept in view across it, however long.
    await app.run(`(() => { const s = ${S}, w = s.clientWidth, t = (window.__late = { row: 0, wide: [] }); s.addEventListener('focusin', () => (t.row = performance.now())); let last = w; new ResizeObserver(() => { if (s.clientWidth !== last) t.wide.push([last, last = s.clientWidth, Math.round(performance.now() - t.row)]); }).observe(s); return true; })()`);
    const hand = await back();
    if (rate > 1) await sleep(3000);
    const two = await shown(was);
    console.log(`fidelity: desktop beside, ${rate}x: ${J({ at, stepped, one, before, hand, two, late: await app.run(`window.__late.wide`) })}`);
    assert.equal(before, 200, "left where the hand put it while the ask is beside it");
    assert.ok(two.focused && two.top >= -1 && two.foot >= -1, `the ask closed is in view, with the keyboard: ${J({ before, hand, two })}`);
  } finally {
    await app.close();
  }
});

test("desktop: a hand on a list just come back to takes it at once", { skip, timeout: 240_000 }, async (t) => {
  const { app, press } = await fidelityApp("desktop", { signal: t.signal });
  try {
    const list = fillLists(app).lists[2];
    const { ROWS, S, at } = await openList(app, list, 0.6);
    const hash = await app.run(`location.hash`);
    await press(`(${ROWS}).find((e) => e.getBoundingClientRect().top > 300)`);
    await app.until(`location.hash !== ${J(hash)}`, 10_000);
    await app.run(`(history.back(), true)`);
    await app.until(`location.hash === ${J(hash)} && (${ROWS}).length > 0 && Math.abs(${S}.scrollTop - ${at.top}) <= 1`, 5_000);
    await app.run(`(() => { const s = ${S}; s.dispatchEvent(new WheelEvent('wheel', { bubbles: true })); s.scrollTop = 40; })()`);
    await sleep(1400);
    assert.equal(await app.run(`${S}.scrollTop`), 40, "left where the hand put it");
    assert.ok(rows(app.hub, "routine").length >= 40);
  } finally {
    await app.close();
  }
});
