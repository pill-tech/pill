// A thread opens at its very end and stays there while it settles: short and long (only the turns near the screen
// drawn), markdown, code, tables, changed files and the Desk perched on an ask, cold or switched to, at desktop and
// phone widths, on a slowed CPU. A turn redrawn as it opens (shorter for a moment, then as tall again) never lets go of
// the end, nor does a margin that moves the end with no box resized; the reader's own wheel up still does, at once,
// and is never pulled back. Real input over the browser's own protocol, against a real hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp, rows } from "./browser.mjs";

/**
 * How long the long history may take to be told, counted from the test's start: `npm test` gives the whole test 180 s,
 * and saying why it was not told takes some of it.
 */
const TOLD_MS = 120_000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const MSGS = `document.querySelector('.th .msgs')`;
const STATE = `(() => { const s = ${MSGS}; return s && { gap: Math.round(s.scrollHeight - s.clientHeight - s.scrollTop), top: Math.round(s.scrollTop), h: s.scrollHeight, c: s.clientHeight, jump: !!document.querySelector('.th .desk-dn'), turns: s.querySelectorAll(':scope > [data-k]').length, vsp: !!s.querySelector(':scope > .vsp'), hash: location.hash }; })()`;

/** At its end within `ms` (a slowed page can hold a frame back a while), Jump to latest never shown on the way. */
async function settles(app, ms = 5_000) {
  const end = Date.now() + ms;
  let s;
  for (;;) {
    s = await app.run(STATE);
    if (s && s.gap <= 1 && !s.jump) break;
    if (Date.now() > end) break;
    await sleep(100);
  }
  const out = { ...s, waited: ms - (end - Date.now()), jumped: await app.run(`window.__jumped`) };
  return out;
}

/** The rich demo's threads with the most going on at their end: markdown, code, a table, changed files, asks the Desk perches on, helpers. */
const RICH = ["Weekend plans", "Hive check-in", "Payout batching", "Acceptance plan", "Dev rebuild runbook", "Dependency audit", "Stripe fee reconciliation", "Replica rollout", "Terraform drift", "Crash spike on iOS 18.2", "Manager update", "Profile the 500/s burst"];

/**
 * In the page: once the thread on screen is drawn at its end and taller than its pane, `kind` is done to its last turn
 * in the frame it is first seen there, as the app's own drawing can. `shrink` takes the turn's insides out and puts
 * them back in one go with the page laid out between (a renderer replacing plain words, a list redrawn), so the end is
 * clamped for that moment; `margin` moves the turn down with no box resized (a first child's margin, a gap). `late`
 * (a margin) and `late-shrink` come well after it opened. `late-shrink` lays the page out by the thread's own read:
 * in one frame the turn is emptied, the thread's own look at its end (due from a change it saw) reads its height while
 * it is short and the end is clamped, then the turn is filled again before the frame is drawn, so no resize is ever
 * seen. Only the thread knowing the height it read itself (`tall`) tells that clamp from the reader scrolling up.
 */
const INJECT = `window.__jumped = false;
new MutationObserver(() => { if (document.querySelector('.th .desk-dn')) window.__jumped = true; }).observe(document.body, { childList: true, subtree: true });
window.__inject = (kind, id) => new Promise((done) => {
  const t0 = performance.now();
  (function look() {
    const s = document.querySelector('.th .msgs');
    const a = s && [...s.querySelectorAll(':scope > [data-k]')].pop();
    if (s && a && location.hash.includes(id) && (!kind.startsWith('late') || performance.now() - t0 > 2500) && s.scrollHeight > s.clientHeight + a.offsetHeight + 40 && s.scrollHeight - s.clientHeight - s.scrollTop <= 1 && a.offsetHeight > 60) {
      const before = { top: s.scrollTop, h: s.scrollHeight, turn: a.offsetHeight };
      if (kind === 'shrink') {
        const kids = [...a.childNodes];
        a.replaceChildren();
        void s.scrollHeight;
        before.clamped = Math.round(before.top - s.scrollTop);
        a.replaceChildren(...kids);
      } else if (kind === 'late-shrink') {
        let kids = [];
        requestAnimationFrame(() => { kids = [...a.childNodes]; a.replaceChildren(); });
        // A change the thread sees: its look at its end is due in the next frame, after the turn is emptied.
        a.style.outlineOffset = '0px';
        // After the thread's watch has asked for that look: the turn filled again in the same frame, after it.
        queueMicrotask(() => requestAnimationFrame(() => { before.clamped = Math.round(before.top - s.scrollTop); a.replaceChildren(...kids); }));
        return requestAnimationFrame(() => requestAnimationFrame(() => done({ at: Math.round(performance.now() - t0), ...before })));
      } else {
        a.style.marginTop = (parseFloat(getComputedStyle(a).marginTop) || 0) + 80 + 'px';
      }
      return done({ at: Math.round(performance.now() - t0), ...before });
    }
    if (performance.now() - t0 > 20000) return done(null);
    requestAnimationFrame(look);
  })();
});
true`;

async function openThread(app, id) {
  await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
}

/**
 * What the hub and the page say of a thread not drawn as it should be. Never throws: one that cannot be asked has its
 * error in its place, so the failure being explained is the one reported.
 */
async function where(app, id) {
  const why = (e) => String(e?.message ?? e);
  let hub;
  try {
    const t = rows(app.hub, "thread").find((x) => x.id === id) ?? {};
    const node = t.node && rows(app.hub, "node").find((n) => n.id === t.node);
    hub = { title: t.title, state: t.state, last_seq: t.last_seq, turn: t.turn, queued: (t.queued ?? []).length, last: t.last_turn, node: node?.name ?? t.node };
  } catch (e) {
    hub = why(e);
  }
  const asked = app.run(`(() => { const s = ${MSGS}; return { ...(${STATE} ?? { hash: location.hash }), text: (s?.textContent ?? document.body.textContent).trim().slice(0, 160) }; })()`).catch(why);
  // Cleared once either answers: a timer left running keeps the file's process up after a failed test.
  let timer;
  const late = new Promise((r) => (timer = setTimeout(r, 5_000, "no answer in 5 s")));
  const page = await Promise.race([asked, late]);
  clearTimeout(timer);
  return J({ hub, page });
}

/** The app on a slowed CPU (a phone, a busy laptop), with the long thread's history told and every rich thread's first turn begun. */
async function workspace(t, width, height) {
  const end = Date.now() + TOLD_MS;
  const app = await openApp({ rich: true, long: 1, entries: 400, width, height, signal: t.signal });
  // Not ready in time, the app is closed here: nothing else holds it yet, and a hub and a Chrome left up keep the file's
  // process alive for good.
  try {
    const id = app.world.long[0];
    for (;;) {
      const row = rows(app.hub, "thread").find((x) => x.id === id);
      if (row && Number(row.last_seq ?? 0) > 300 && !row.turn && row.state !== "running") break;
      if (Date.now() > end) throw new Error(`the long history was not told in time: ${await where(app, id)}`);
      await sleep(500);
    }
    // Each thread the tests open has something recorded: one whose turn was lost fails here, by name, not as a page
    // that never draws.
    let all;
    for (;;) {
      all = rows(app.hub, "thread");
      const empty = all.filter((x) => RICH.includes(x.title) && !(Number(x.last_seq ?? 0) > 0));
      if (!empty.length) break;
      if (Date.now() > end) throw new Error(`threads with nothing recorded: ${(await Promise.all(empty.map((x) => where(app, x.id)))).join(" ")}`);
      await sleep(500);
    }
    await app.run(INJECT);
    return { app, long: id, all };
  } catch (e) {
    await app.close();
    throw e;
  }
}

for (const [width, height] of [
  [1440, 900],
  [390, 844],
]) {
  test(`threads open at their very end and stay there (${width}x${height}): long, rich, switched between, cold`, async (t) => {
    const { app, long, all } = await workspace(t, width, height);
    try {
      await app.send("Emulation.setCPUThrottlingRate", { rate: 4 });
      const picked = [long, ...RICH.map((title) => all.find((t) => t.title === title && t.state !== "archived")?.id).filter(Boolean), long];
      assert.ok(picked.length >= 8, `rich threads seeded: ${picked.length}`);
      const off = [];
      for (const id of picked) {
        await app.run(`(window.__jumped = false, true)`);
        await openThread(app, id);
        await app.until(`${MSGS} && location.hash.includes(${J(id)}) && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 0`, 30_000).catch(async (e) => {
          throw new Error(`${e.message}: ${await where(app, id)}`, { cause: e });
        });
        // Settled: its words, code, pictures and changed files drawn, the Desk perched.
        await sleep(1_200);
        const s = await settles(app);
        if (!(s.gap <= 1 && !s.jump && !s.jumped)) off.push({ id, title: all.find((t) => t.id === id)?.title, ...s });
      }
      assert.deepEqual(off, [], `every thread at its end, Jump to latest never shown: ${J(off)}`);
      const was = await app.run(STATE);
      assert.ok(was.vsp, "the long thread draws only the turns near the screen");

      // Cold: the app loaded afresh on a thread's own address (no renderer, highlighter or thread read yet).
      await app.send("Emulation.setCPUThrottlingRate", { rate: 1 });
      for (const title of ["Acceptance plan", "Weekend plans"]) {
        const id = all.find((t) => t.title === title)?.id;
        if (!id) continue;
        await openThread(app, id);
        await app.until(`location.hash.includes(${J(id)})`, 10_000);
        await app.run(`(location.reload(), true)`).catch(() => {});
        await sleep(300);
        await app.until(`typeof __pill !== 'undefined' && !!${MSGS} && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 0`, 30_000);
        await sleep(1_500);
        await app.run(INJECT);
        const s = await settles(app);
        assert.ok(s.gap <= 1 && !s.jump, `${title}, opened cold: at its end (${J(s)})`);
      }
    } finally {
      await app.close();
    }
  });

  test(`a turn redrawn or moved as the thread opens never leaves it short of its end; the reader's wheel still lets go (${width}x${height})`, async (t) => {
    const { app, long, all } = await workspace(t, width, height);
    try {
      const tall = all.find((t) => t.title === "Acceptance plan")?.id;
      for (const [kind, id] of [
        ["shrink", long],
        ["shrink", tall],
        ["margin", long],
        ["margin", tall],
        ["late", long],
        ["late", tall],
        ["late-shrink", long],
        ["late-shrink", tall],
      ]) {
        if (!id) continue;
        // Away first, so it is opened afresh.
        await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
        await app.until(`!location.hash.includes('/t/')`, 10_000);
        await sleep(300);
        await app.run(INJECT);
        const done = await app.run(`(__pill.go({ project: __pill.the().row('thread', ${J(id)})?.project ?? null, screen: { kind: "thread", id: ${J(id)} } }), window.__inject(${J(kind)}, ${J(id)}))`);
        assert.ok(done, `${kind}: the thread drawn at its end, taller than its pane${done ? "" : `: ${await where(app, id)}`}`);
        if (kind.endsWith("shrink")) assert.ok(done.clamped > 20, `${kind}: the end was clamped for that moment (${J(done)})`);
        await sleep(800);
        // Long after it opened, nothing is loading: a margin that moved is followed in the next frame, never left
        // until something else happens to resize.
        const s = await settles(app, kind.startsWith("late") ? 300 : 5_000);
        assert.ok(s.gap <= 1 && !s.jump && !s.jumped, `${kind} as ${id === long ? "the long thread" : "a rich thread"} opens: still at its end, Jump to latest not shown (${J({ done, s })})`);
      }

      // The reader's own wheel up as it opens lets go at once, and more drawn at the end never pulls them back.
      await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
      await app.until(`!location.hash.includes('/t/')`, 10_000);
      await sleep(300);
      await openThread(app, long);
      await app.until(`${MSGS} && location.hash.includes(${J(long)}) && ${MSGS}.querySelectorAll(':scope > [data-k]').length > 0 && ${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop <= 1`, 30_000);
      const at = await app.run(`(() => { const r = ${MSGS}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      for (let i = 0; i < 3; i++) await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: -400 });
      await app.until(`(${MSGS}.scrollHeight - ${MSGS}.clientHeight - ${MSGS}.scrollTop) > 600`, 5_000);
      for (let i = 0; i < 4; i++) {
        await app.run(`(() => { const s = ${MSGS}; const d = document.createElement('div'); d.className = 't-grow'; d.style.height = '120px'; s.append(d); return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); })()`);
      }
      await sleep(800);
      const s = await app.run(STATE);
      assert.ok(s.gap > 600, `the reader's wheel up kept (${J(s)})`);
      assert.equal(s.jump, true, "Jump to latest offered");
    } finally {
      await app.close();
    }
  });
}
