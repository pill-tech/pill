// Wave N9b (waves/active #41670), spatial transitions in the real app (a demo hub, Chrome): a phone's push and pop,
// never a second pop after a swipe back the finger carried (N5), nothing between the dock's peers, off a phone or with
// less motion, mirrored right to left; a file growing from its card into the Side Panel and from its link into the
// Overlay with every control's height exact at every frame, and a silhouette as it closes; rows closing the gap a
// cleared ask left in the Inbox while the 400ms guard still holds the rows that moved. After each, nothing is left on
// the page: no layer, no `transform`, `will-change` or `clip-path` on what stays.
//
//   CHROME=… node --test test/n9b-spatial-transitions-browser.test.mjs   (needs ../../../target/release/pill-hub)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;
const skip = !ready && "no release pill-hub or CHROME";
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/**
 * Notes every Web Animation the page plays (on what, `el` the element's own number, its keyframes, its fill and time)
 * and every transition layer put on the page (its class, `aria-hidden`, `pointer-events`), from now on.
 */
const RECORD = `(() => {
  if (!window.__n9b) {
    window.__n9b = { anims: [], layers: [] };
    const orig = Element.prototype.animate;
    const nums = new WeakMap(); let last = 0;
    Element.prototype.animate = function (k, o) {
      const a = orig.call(this, k, o);
      if (!nums.has(this)) nums.set(this, ++last);
      if (o && o.id === 'n9b') window.__n9b.anims.push({ el: nums.get(this), on: (this.className && String(this.className)) || this.tagName, tag: this.tagName, kf: JSON.stringify(k), fill: o && o.fill, ms: o && o.duration, t: performance.now() });
      return a;
    };
    new MutationObserver((recs) => {
      for (const r of recs) for (const n of r.addedNodes) {
        if (n.nodeType !== 1 || !/\\bu-tx-/.test(n.className)) continue;
        window.__n9b.layers.push({ cls: n.className, hidden: n.getAttribute('aria-hidden'), pe: getComputedStyle(n).pointerEvents });
      }
    }).observe(document.documentElement, { childList: true, subtree: true });
  }
  window.__n9b.anims.length = 0; window.__n9b.layers.length = 0;
  globalThis.__PILL_MOTION__ = true;
  return true;
})()`;
const SEEN = `JSON.parse(JSON.stringify(window.__n9b))`;
/** Nothing of a transition left: no layer, no mark, nothing moving, nothing set on what stays. */
const CLEAN = `(() => {
  const left = [...document.querySelectorAll('.u-tx-scrim, .u-tx-ghost, .u-tx-dock, .u-tx-plate, .u-tx-still, .u-swb-plate, [data-tx-in], [data-tx-grow], [data-tx-peek], [data-tx-left], [data-tx-dock]')].map((e) => e.className || e.tagName);
  const moving = document.getAnimations().filter((a) => a.id === 'n9b' && a.playState === 'running').length;
  // What stays: nothing set on it by a move (inline), and the panes and rows a move played on stand where laid out.
  const set = [...document.querySelectorAll('.app.r27 > :is(.main, .th, .sh, .rail, .col, .u-dock), .dlv, .dlo, [data-reflow] > li')].filter((e) => e.style.transform || e.style.clipPath || e.style.willChange || e.dataset.txIn != null || e.dataset.txGrow != null).map((e) => e.className);
  return { left, moving, set, ok: !left.length && !moving && !set.length };
})()`;

async function phoneApp(t, openApp, { width = 390, height = 844 } = {}) {
  const app = await openApp({ width, height, signal: t.signal });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await media(app, false);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.nav && matchMedia('(pointer: coarse)').matches && !!document.querySelector('.app.r27')`, 30_000);
  return app;
}
const media = (app, reduced) => {
  const m = (name, value) => ({ name, value });
  return app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse"), m("prefers-reduced-motion", reduced ? "reduce" : "no-preference")] });
};

test("phone: a list to its thread pushes in, Back pops out over a silhouette; nothing is left; the move is never delayed", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    assert.ok(tid, "a thread");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.app.r27.phn.side')`, 15_000);
    await sleep(400);
    await app.run(RECORD);

    // Push: said at once, the address already moved, before any frame.
    const said = await app.run(`(() => { __pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } }); return { dir: __pill.nav.transition(), hash: location.hash }; })()`);
    assert.equal(said.dir, "push", J(said));
    assert.ok(said.hash.includes(`/t/${tid}`), `zero delay: ${J(said)}`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    let seen = await app.run(SEEN);
    const push = seen.anims.find((a) => /\bth\b/.test(a.on) && /translate3d\(390px/.test(a.kf));
    assert.ok(push, `the pane slides in from the trailing edge: ${J(seen.anims)}`);
    assert.equal(push.fill, "none");
    assert.equal(push.ms, 360, "the page's own --u-push");
    assert.ok(seen.layers.some((l) => /u-tx-scrim/.test(l.cls)), "a dimmed room under it");
    assert.ok(seen.layers.every((l) => l.hidden === "true" && l.pe === "none"), `layers take no touch, read by no one: ${J(seen.layers)}`);

    // Pop: the list comes in from a little way off as a silhouette of the thread leaves.
    await app.run(RECORD);
    // Back steps through the history: its way is said as the step lands (the screen changes then), never later.
    await app.run(`(__pill.nav.back(), true)`);
    await app.until(`!location.hash.includes(${J(`/t/${tid}`)}) && !!document.querySelector('.app.r27.phn.side')`, 5000);
    assert.equal(await app.run(`__pill.nav.transition()`), "pop");
    await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    seen = await app.run(SEEN);
    assert.ok(seen.anims.some((a) => /translate3d\(-93\.6px/.test(a.kf)), `the list's parallax: ${J(seen.anims)}`);
    assert.ok(seen.layers.some((l) => /u-tx-ghost/.test(l.cls)), "the silhouette of the screen left");
    const ghost = seen.anims.find((a) => /u-tx-ghost/.test(a.on));
    assert.ok(ghost && /translate3d\(390px/.test(ghost.kf) && ghost.ms === 320, J(ghost));

    // The dock's peers: Home to the Inbox and back, never a slide.
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await sleep(500);
    await app.run(RECORD);
    const peer = await app.run(`(() => { __pill.go({ project: null, screen: { kind: "needs" } }); return __pill.nav.transition(); })()`);
    assert.equal(peer, "none", "a dock peer switch");
    await sleep(500);
    seen = await app.run(SEEN);
    assert.ok(!seen.anims.some((a) => /translate3d\((390|-93\.6)px/.test(a.kf)), J(seen.anims));
    assert.equal(seen.layers.length, 0);
  } finally {
    await app.close();
  }
});

test("phone: a swipe back the finger carried is never popped again (N5); a swipe begun ends a slide under way", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  try {
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.app.r27.phn.side')`, 15_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th') && ${CLEAN}.ok`, 15_000);
    await sleep(400);
    await app.run(RECORD);
    await touch("touchStart", 6, 420);
    for (let i = 1; i <= 12; i++) {
      await touch("touchMove", 6 + 25 * i, 420);
      await sleep(16);
    }
    await touch("touchEnd");
    await app.until(`!location.hash.includes(${J(`/t/${tid}`)})`, 4000);
    await app.until(`!document.querySelector('.app.r27[data-swb-active]') && ${CLEAN}.ok`, 4000);
    assert.equal(await app.run(`__pill.nav.transition()`), "none", "the pop the finger carried is drawn as it lands");
    const seen = await app.run(SEEN);
    assert.ok(!seen.layers.some((l) => /u-tx-ghost/.test(l.cls)), `no second pop: ${J(seen.layers)}`);
    assert.ok(!seen.anims.some((a) => /translate3d\(-93\.6px/.test(a.kf)), `no snap back: ${J(seen.anims)}`);

    // A push under way, then a finger at the edge: the slide is put where it lands at once.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await sleep(40);
    await touch("touchStart", 6, 420);
    await app.until(`!document.querySelector('.u-tx-scrim, [data-tx-in]')`, 1000);
    await touch("touchEnd");
  } finally {
    await app.close();
  }
});

test("phone: right to left the slides mirror; with less motion nothing moves; a desktop never slides", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    const list = `__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`;
    const open = `__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`;
    await app.run(`(document.documentElement.dir = 'rtl', ${list}, true)`);
    await app.until(`!!document.querySelector('.app.r27.phn.side')`, 15_000);
    await sleep(400);
    await app.run(RECORD);
    const said = await app.run(`(() => { ${open}; return { dir: __pill.nav.transition(), rtl: getComputedStyle(document.querySelector('.app.r27')).direction, phn: document.querySelector('.app.r27').classList.contains('phn') }; })()`);
    assert.equal(said.dir, "push", J(said));
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th') && ${CLEAN}.ok`, 5000);
    let seen = await app.run(SEEN);
    assert.ok(seen.anims.some((a) => /\bth\b/.test(a.on) && /translate3d\(-390px/.test(a.kf)), `in from the left: ${J({ said, seen })}`);
    await app.run(RECORD);
    await app.run(`__pill.nav.back()`);
    await app.until(`!!document.querySelector('.app.r27.phn.side') && ${CLEAN}.ok`, 5000);
    seen = await app.run(SEEN);
    assert.ok(seen.anims.some((a) => /translate3d\(93\.6px/.test(a.kf)), `the list from the right: ${J(seen.anims)}`);
    assert.ok(seen.anims.some((a) => /u-tx-ghost/.test(a.on) && /translate3d\(-390px/.test(a.kf)), "the silhouette leaves by the left");
    await app.run(`(document.documentElement.dir = '', true)`);

    await media(app, true);
    await sleep(200);
    await app.run(RECORD);
    assert.equal(await app.run(`(() => { ${open}; return __pill.nav.transition(); })()`), "none", "less motion");
    await sleep(500);
    seen = await app.run(SEEN);
    assert.equal(seen.anims.filter((a) => /translate3d|inset\(/.test(a.kf)).length, 0, J(seen.anims));
    assert.equal(seen.layers.length, 0);
  } finally {
    await app.close();
  }
  const desk = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const project = desk.world.projects[0];
    const tid = rows(desk.hub, "thread").find((t) => t.project === project)?.id;
    await desk.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    await desk.run(RECORD);
    assert.equal(await desk.run(`(() => { __pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } }); return __pill.nav.transition(); })()`), "none", "a desktop never slides");
    await sleep(400);
    assert.equal((await desk.run(SEEN)).layers.length, 0);
  } finally {
    await desk.close();
  }
});

test("deliverables: a card grows into the Side Panel, an attachment grows into the Overlay; every control's height exact at every frame; a silhouette as it closes; nothing left", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, seedDeliverables, uploadKept } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    const s = seedDeliverables(app.hub);
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
    const CARD = `document.querySelector('.ue-card.dlc[data-deliverable=${J(s.deliverable)}]')`;
    await app.until(`!!${CARD}?.querySelector('.dlc-act')`, 30_000);
    await sleep(500);
    await app.run(RECORD);
    // Every frame for 600ms: each button's height in the file's surface (a scale would shrink them).
    const frames = app.run(`new Promise((done) => { const out = []; const t0 = performance.now(); const look = () => { const bs = [...document.querySelectorAll('.dlv button')].filter((b) => b.getClientRects().length).slice(0, 12).map((b) => Math.round(b.getBoundingClientRect().height * 10) / 10); if (bs.length) out.push(bs.join(',')); if (performance.now() - t0 < 600) requestAnimationFrame(look); else done(out); }; requestAnimationFrame(look); })`);
    await app.run(`${CARD}.querySelector('.dlc-act').click()`);
    const heights = await frames;
    await app.until(`!!document.querySelector('.dlv') && ${CLEAN}.ok`, 5000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    let seen = await app.run(SEEN);
    const grow = seen.anims.find((a) => /inset\(/.test(a.kf));
    assert.ok(grow, `grows from the card: ${J(seen.anims)}`);
    assert.equal(grow.fill, "none");
    assert.doesNotMatch(grow.kf, /scale/);
    const settled = heights.at(-1);
    assert.ok(heights.length > 3 && heights.filter((h) => h.split(",").length === settled.split(",").length).every((h) => h === settled), `heights exact at every frame: ${J([...new Set(heights)])}`);

    // The Overlay, from an ask's attachment: grows from the link; closed, a silhouette shrinks back and goes.
    const att = uploadKept(app.hub, "Hero.png", "image/png", Buffer.from(PNG, "base64"));
    // By the member, on the thread: the file is his upload, never carried to it.
    cmd(app.hub, "ask.raise", { thread: s.thread, title: "Check the hero picture", blocking: false, context: "The picture goes on the page.", parts: [{ id: "ok", kind: "approve", action: "Use it", does: "Once.", where: "site", undo: "Swap it." }], attachments: [{ kind: "file", at: `pill-att://${att}`, title: "Hero.png", media_type: "image/png" }] });
    const ask = rows(app.hub, "ask").find((a) => a.title === "Check the hero picture")?.id;
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
    const FILE = `[...document.querySelectorAll('.lge li button.ln')].find((b) => b.textContent.trim() === 'Hero.png')`;
    await app.until(`!!${FILE}`, 20_000);
    await sleep(300);
    await app.run(RECORD);
    await app.run(`(${FILE}.focus({ preventScroll: true }), ${FILE}.click(), true)`);
    await app.until(`!!document.querySelector('.dlo') && ${CLEAN}.ok`, 10_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    seen = await app.run(SEEN);
    assert.ok(seen.anims.some((a) => /\bdlo\b/.test(a.on) && /inset\(/.test(a.kf) && a.fill === "none"), `the Overlay grows from the link: ${J(seen.anims)}`);
    const foot = await app.run(`[...document.querySelectorAll('.dlo-foot button')].map((b) => Math.round(b.getBoundingClientRect().height))`);
    await app.run(RECORD);
    // Where the link that opened it stands (under the overlay's own inert frame now): the silhouette lands there.
    const link = await app.run(`(() => { const r = ${FILE}.getBoundingClientRect(); const o = document.querySelector('.dlo').getBoundingClientRect(); return { top: r.top - o.top, left: r.left - o.left, right: o.right - r.right, bottom: o.bottom - r.bottom }; })()`);
    await app.run(`document.querySelector('.dlo .dlo-done').click()`);
    // Closed at once: no frame waits for the silhouette.
    await app.until(`!document.querySelector('.dlo')`, 2000);
    await app.until(`${CLEAN}.ok`, 2000);
    seen = await app.run(SEEN);
    assert.ok(seen.layers.some((l) => /u-tx-ghost/.test(l.cls) && l.hidden === "true" && l.pe === "none"), `a silhouette, out of reach: ${J(seen.layers)}`);
    const shrink = seen.anims.find((a) => /u-tx-file/.test(a.on));
    const end = shrink && /inset\(([\d.]+)px ([\d.]+)px ([\d.]+)px ([\d.]+)px/.exec(JSON.parse(shrink.kf).at(-1).clipPath);
    assert.ok(end, `the silhouette's last frame: ${J(shrink)}`);
    const [t, r, b, l] = end.slice(1).map(Number);
    const near = (x, y) => Math.abs(x - y) <= 3;
    assert.ok(near(t, link.top) && near(r, link.right) && near(b, link.bottom) && near(l, link.left), `it lands on the link that opened it, never toward its own middle: ${J({ end: [t, r, b, l], link })}`);
    assert.ok(foot.every((h) => h >= 32), J(foot));
    assert.ok(await app.run(`document.activeElement?.textContent?.trim() === 'Hero.png'`), "focus back on the link it was opened from");
  } finally {
    await app.close();
  }
});

test("Inbox: an ask cleared, the rows under it close the gap (FLIP, fill none); the 400ms guard still holds them; a phone's Inbox too", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  for (const [width, height] of [[1440, 900], [390, 844]]) {
    const app = width < 600 ? await phoneApp(t, openApp, { width, height }) : await openApp({ width, height, hover: true, signal: t.signal });
    try {
      await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
      const project = made(cmd(app.hub, "project.create", { name: `Reflow ${width}` }));
      const thread = made(cmd(app.hub, "thread.create", { project, title: "Reflow thread", harness: "claude-code" }));
      const ids = [];
      for (const n of ["one", "two", "three", "four", "five"]) {
        const title = `Restart worker ${n}`;
        cmd(app.hub, "ask.raise", { title, blocking: false, context: "The worker needs a restart before the demo.", parts: [{ kind: "approve", action: title, does: "One service, briefly.", where: "staging", undo: "Start it again." }] }, thread);
        ids.push(rows(app.hub, "ask").find((a) => a.title === title).id);
      }
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      const LI = (id) => `document.querySelector('[data-reflow] > li[data-ask-id=${J(id)}]')`;
      await app.until(ids.map((id) => `!!${LI(id)}`).join(" && "), 20_000);
      await sleep(800);
      const order = await app.run(`[...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].map((l) => l.dataset.askId)`);
      const gone = order[1];
      const below = order.slice(2);
      const above = order[0];
      await app.run(RECORD);
      cmd(app.hub, "ask.withdraw", { ask: gone, note: "Done by hand." });
      await app.until(`!${LI(gone)}`, 10_000);
      // At once, a press on a row that moved is not taken.
      await app.run(`${LI(below[0])}.querySelector(':scope > :is(.apr, .mbi-tick)')?.click()`);
      await sleep(250);
      assert.equal(rows(app.hub, "ask").find((a) => a.id === below[0])?.state, "open", "a row that just moved takes no press");
      await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
      const seen = await app.run(SEEN);
      const moves = seen.anims.filter((a) => a.tag === "LI" && /translate3d\(0, \d+(\.\d+)?px, 0\)/.test(a.kf));
      assert.ok(moves.length >= below.length - 0 && moves.length <= 24, `${width}: rows under it close the gap: ${J(seen.anims)}`);
      assert.ok(moves.every((a) => a.fill === "none" && a.ms === 220), J(moves));
      // The row above never moved: once its own guard has passed, a press on it is taken.
      await app.until(`!window.__pillFocus || __pillFocus.pressCounts(${J(`row:${above}`)}, performance.now())`, 5000);
      await app.run(`${LI(above)}.querySelector(':scope > :is(.apr, .mbi-tick)').click()`);
      const by = Date.now() + 8000;
      while (rows(app.hub, "ask").find((a) => a.id === above)?.state === "open") {
        if (Date.now() > by) assert.fail(`${width}: the row above takes a press once its guard has passed`);
        await sleep(150);
      }
    } finally {
      await app.close();
    }
  }
});

test("phone: the way of a move is by ancestry: a deep screen's thread comes forward, a dock tab is a switch, up to the project's list goes back; a Back the browser drew is never drawn again", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    await app.run(RECORD);
    const way = async (from, to) => {
      await app.run(`__pill.go(${J({ project, screen: from })})`);
      await sleep(350);
      return app.run(`(() => { __pill.go(${J({ project, screen: to })}); return __pill.nav.transition(); })()`);
    };
    // A post on a board (three screens deep) to a thread (one deep): never an ancestor, so forward.
    assert.equal(await way({ kind: "board", channel: "general", post: "1" }, { kind: "thread", id: tid }), "push", "board post -> its thread");
    // A wiki page to the dock's Inbox (a root, not above it): a switch of tab, unmoved.
    assert.equal(await way({ kind: "wiki", slug: "guides/setup" }, { kind: "needs" }), "none", "wiki page -> dock Inbox");
    // A wiki page up to the project's list (above it): back.
    assert.equal(await way({ kind: "wiki", slug: "guides/setup" }, { kind: "none" }), "pop", "wiki page -> the project's list");
    assert.equal(await app.run(`__pillRoute.isAncestor(${J({ project, screen: { kind: "none" } })}, ${J({ project, screen: { kind: "wiki", slug: "guides/setup" } })})`), true);

    // A Back the browser drew itself (Safari's edge swipe in a tab, `hasUAVisualTransition`): the pop is not slid again.
    await app.run(`__pill.go(${J({ project, screen: { kind: "none" } })})`);
    await app.until(`!!document.querySelector('.app.r27.phn.side')`, 10_000);
    await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id: tid } })})`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th') && ${CLEAN}.ok`, 10_000);
    await app.run(RECORD);
    await app.run(`(Object.defineProperty(PopStateEvent.prototype, 'hasUAVisualTransition', { configurable: true, get: () => true }), history.back(), true)`);
    await app.until(`!location.hash.includes(${J(`/t/${tid}`)})`, 5000);
    await app.until(`${CLEAN}.ok`, 3000);
    assert.equal(await app.run(`__pill.nav.transition()`), "none", "the browser's own Back transition stands alone");
    const seen = await app.run(SEEN);
    assert.ok(!seen.layers.some((l) => /u-tx-ghost/.test(l.cls)) && !seen.anims.some((a) => /translate3d\(-24%/.test(a.kf)), J(seen));
    // Without it, the same Back is drawn.
    await app.run(`(delete PopStateEvent.prototype.hasUAVisualTransition, true)`);
    await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id: tid } })})`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th') && ${CLEAN}.ok`, 10_000);
    await app.run(`(history.back(), true)`);
    await app.until(`!location.hash.includes(${J(`/t/${tid}`)})`, 5000);
    assert.equal(await app.run(`__pill.nav.transition()`), "pop");
  } finally {
    await app.close();
  }
});

test("Inbox scrolled: an ask gone above the fold leaves the rows in view where they stand (scroll anchoring held them), never a bounce", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 600, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    const project = made(cmd(app.hub, "project.create", { name: "Scrolled inbox" }));
    const thread = made(cmd(app.hub, "thread.create", { project, title: "Scrolled thread", harness: "claude-code" }));
    const ids = [];
    for (let i = 1; i <= 24; i++) {
      const title = `Rotate key ${String(i).padStart(2, "0")}`;
      cmd(app.hub, "ask.raise", { title, blocking: false, context: "The key is due for rotation.", parts: [{ kind: "approve", action: title, does: "Once.", where: "prod", undo: "Restore the old key." }] }, thread);
      ids.push(rows(app.hub, "ask").find((a) => a.title === title).id);
    }
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    const LI = (id) => `document.querySelector('[data-reflow] > li[data-ask-id=${J(id)}]')`;
    await app.until(`!!${LI(ids[0])} || [...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].length >= 5`, 20_000);
    // A group shows its first five: shown whole, every row drawn.
    await app.run(`([...document.querySelectorAll('.main button')].filter((b) => /^Show \\d+ more/.test(b.textContent.trim())).forEach((b) => b.click()), true)`);
    await app.until(ids.map((id) => `!!${LI(id)}`).join(" && "), 20_000);
    await sleep(800);
    // Scrolled so the first rows are above the fold.
    const order = await app.run(`[...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].map((l) => l.dataset.askId)`);
    // The Inbox scrolls in its pane (`.app.r27 > .main`, overflow-y auto, app.css).
    const scrolled = await app.run(`(() => { const li = ${LI(order[0])}; const s = document.querySelector('.app.r27 > .main'); const drawn = [...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].filter((l) => l.getBoundingClientRect().height > 0).length; if (!s) return { none: true, drawn }; s.scrollTop = li.getBoundingClientRect().height * 4; return { top: s.scrollTop, h: s.scrollHeight, c: s.clientHeight, drawn, rowH: li.getBoundingClientRect().height }; })()`);
    assert.ok(scrolled?.top > 0, `the Inbox scrolls: ${J(scrolled)}`);
    await sleep(500);
    const inView = await app.run(`[...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].filter((l) => { const r = l.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; }).map((l) => l.dataset.askId)`);
    const gone = order.find((id) => !inView.includes(id) && order.indexOf(id) < order.indexOf(inView[0]));
    assert.ok(gone && inView.length >= 3, J({ inView, order }));
    const before = await app.run(`(() => { const L = (id) => document.querySelector('[data-reflow] > li[data-ask-id="' + id + '"]'); return Object.fromEntries(${J(inView)}.map((id) => [id, Math.round(L(id).getBoundingClientRect().top)])); })()`);
    await app.run(RECORD);
    // Watched each frame from now on: the rows in view never leave their place on screen, not for one frame.
    await app.run(`(() => { window.__n9bTops = []; const L = (id) => document.querySelector('[data-reflow] > li[data-ask-id="' + id + '"]'); const t0 = performance.now(); const look = () => { window.__n9bTops.push(Object.fromEntries(${J(inView)}.map((id) => [id, L(id) ? Math.round(L(id).getBoundingClientRect().top) : null]))); if (performance.now() - t0 < 1500) requestAnimationFrame(look); }; requestAnimationFrame(look); return true; })()`);
    cmd(app.hub, "ask.withdraw", { ask: gone, note: "Rotated by hand." });
    await app.until(`!${LI(gone)}`, 10_000);
    await sleep(1600);
    const frames = await app.run(`window.__n9bTops`);
    const moved = frames.flatMap((f) => Object.entries(f).filter(([id, y]) => y !== null && Math.abs(y - before[id]) > 1).map(([id, y]) => ({ id, y, was: before[id] })));
    assert.deepEqual(moved, [], `rows in view held still: ${J(moved.slice(0, 6))}`);
    const seen = await app.run(SEEN);
    assert.ok(!seen.anims.some((a) => a.tag === "LI" && /translate3d\(0, -?\d/.test(a.kf) && !/translate3d\(0, 0px/.test(a.kf)), `no bounce played: ${J(seen.anims)}`);
  } finally {
    await app.close();
  }
});

test("<Windowed> with motion on: a thread settled out of a long Discussions list moves the rows under it up (FLIP), heights kept, the row in view held, nothing left; scrolled too", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, threads: 120, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const LIST = ".col section[aria-label=Discussions]";
    const ROWS = `[...document.querySelectorAll(${J(`${LIST} li.trw`)})]`;
    // The column shows a few discussions until "All N" is pressed: the whole list is the windowed one.
    // The column folds its list to a few rows: its expand toggle ("Show N more", `data-more-toggle=expand`) draws it whole.
    const EXPAND = `document.querySelector(${J(`${LIST} button.sb-more[data-more-toggle=expand]`)})`;
    await app.until(`${ROWS}.length >= 3 && !!${EXPAND}`, 20_000);
    await app.run(`(${EXPAND}.click(), true)`);
    await app.until(`${ROWS}.length >= 12`, 20_000);
    // The column reads its list a page at a time: "Load more" until the list is long enough to be drawn a window at a time
    // (WINDOW_FROM, 60).
    const SET = `Number(${ROWS}[0]?.getAttribute('aria-setsize') ?? 0)`;
    // Its next page: the "Load more" row (a `.sb-more` with no toggle of its own).
    const MORE = `document.querySelector(${J(`${LIST} button.sb-more:not([data-more-toggle])`)})`;
    for (let i = 0; i < 40 && (await app.run(SET)) < 60; i++) {
      await app.run(`(() => { const b = ${MORE}; if (b) b.click(); return !!b; })()`);
      await sleep(500);
    }
    await app.run(`(() => { const c = document.querySelector('.app.r27 > .col'); if (c) c.scrollTop = 0; return true; })()`);
    const size = await app.run(`Number(${ROWS}[0].getAttribute('aria-setsize') ?? 0)`);
    assert.ok(size >= 60, `a windowed list (${size} rows)`);
    const settleOne = async (pick, label) => {
      await sleep(600);
      const view = await app.run(`${ROWS}.filter((l) => { const r = l.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; }).map((l) => ({ title: l.querySelector('.row .one')?.textContent ?? '', top: Math.round(l.getBoundingClientRect().top), h: Math.round(l.getBoundingClientRect().height) }))`);
      assert.ok(view.length >= pick + 4, `${label}: rows in view: ${view.length}`);
      const target = view[pick];
      const above = view[pick - 1];
      const tid = rows(app.hub, "thread").find((t) => t.project === project && t.title === target.title)?.id;
      assert.ok(tid, `${label}: the row's thread (${target.title})`);
      await app.run(RECORD);
      cmd(app.hub, "thread.archive", { thread: tid });
      const rowOf = (title) => `${ROWS}.find((l) => l.querySelector('.row .one')?.textContent === ${J(title)})`;
      await app.until(`!${rowOf(target.title)}`, 10_000);
      await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${label}: ${e.message}: ${J(await app.run(CLEAN))}`));
      const seen = await app.run(SEEN);
      const moves = seen.anims.filter((a) => a.tag === "LI" && /translate3d\(0, [1-9]\d*(\.\d+)?px, 0\)/.test(a.kf));
      assert.ok(moves.length >= 2 && moves.length <= 24 && moves.every((a) => a.fill === "none"), `${label}: rows under it move up: ${J(seen.anims)}`);
      // Counted by row, not in all: a few rows each played twice (6 + 6) would pass under 24.
      const lis = seen.anims.filter((a) => a.tag === "LI");
      const twice = lis.filter((a, i) => lis.findIndex((b) => b.el === a.el) !== i);
      assert.equal(twice.length, 0, `${label}: each row slides once, never started over: ${J({ rows: new Set(lis.map((a) => a.el)).size, played: lis.length, twice })}`);
      const after = await app.run(`(() => { const l = ${rowOf(above.title)}; const r = l.getBoundingClientRect(); return { top: Math.round(r.top), h: Math.round(r.height) }; })()`);
      assert.ok(Math.abs(after.top - above.top) <= 1, `${label}: the row above it held in place (hold): ${J({ above, after })}`);
      assert.equal(after.h, above.h, `${label}: its height kept (record)`);
      const hs = await app.run(`${ROWS}.filter((l) => l.getClientRects().length).slice(0, 12).map((l) => Math.round(l.getBoundingClientRect().height))`);
      assert.ok(hs.every((h) => h === hs[0] || h > 0), J(hs));
    };
    await settleOne(2, "unscrolled");
    // Scrolled down the column, the same.
    const sc = await app.run(`(() => { let s = document.querySelector(${J(LIST)}); while (s && s !== document.body && !(s.scrollHeight > s.clientHeight + 4 && /(auto|scroll|overlay)/.test(getComputedStyle(s).overflowY))) s = s.parentElement; if (!s || s === document.body) s = document.scrollingElement; s.scrollTop = 900; return s.scrollTop; })()`);
    assert.ok(sc > 0, `the column scrolls: ${sc}`);
    await settleOne(3, "scrolled");
  } finally {
    await app.close();
  }
});

/** A long Discussions list drawn a window at a time (WINDOW_FROM, 60): 120 seeded threads, "All N", then "Load more". */
async function longDiscussions(app, project) {
  const LIST = ".col section[aria-label=Discussions]";
  const ROWS = `[...document.querySelectorAll(${J(`${LIST} li.trw`)})]`;
  const EXPAND = `document.querySelector(${J(`${LIST} button.sb-more[data-more-toggle=expand]`)})`;
  const MORE = `document.querySelector(${J(`${LIST} button.sb-more:not([data-more-toggle])`)})`;
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
  await app.until(`${ROWS}.length >= 3 && !!${EXPAND}`, 20_000);
  await app.run(`(${EXPAND}.click(), true)`);
  await app.until(`${ROWS}.length >= 12`, 20_000);
  const SET = `Number(${ROWS}[0]?.getAttribute('aria-setsize') ?? 0)`;
  for (let i = 0; i < 40 && (await app.run(SET)) < 60; i++) {
    await app.run(`(() => { const b = ${MORE}; if (b) b.click(); return true; })()`);
    await sleep(500);
  }
  await app.run(`(() => { const c = document.querySelector('.app.r27 > .col'); if (c) c.scrollTop = 0; return true; })()`);
  assert.ok((await app.run(SET)) >= 60, `a windowed list: ${await app.run(SET)}`);
  return { LIST, ROWS };
}

test("<Windowed> scrolled during a FLIP (P2-A): the moving rows stay with their list, never pinned to the screen as it scrolls", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, threads: 120, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    const project = app.world.projects[0];
    const { ROWS } = await longDiscussions(app, project);
    await sleep(600);
    const view = await app.run(`${ROWS}.filter((l) => { const r = l.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; }).map((l) => l.querySelector('.row .one')?.textContent ?? '')`);
    assert.ok(view.length >= 8, J(view));
    const target = view[3];
    const watch = view[6];
    const tid = rows(app.hub, "thread").find((t) => t.project === project && t.title === target)?.id;
    assert.ok(tid, target);
    await app.run(RECORD);
    // From the frame the watched row starts its move: the column scrolls 12px a frame for 14 frames, and each frame the
    // row's place in its list (its top less the list's) is noted, for 40 frames.
    await app.run(`(() => {
      const row = () => ${ROWS}.find((l) => l.querySelector('.row .one')?.textContent === ${J(watch)});
      const col = document.querySelector('.app.r27 > .col');
      const list = () => row()?.parentElement;
      window.__n9bRel = []; let started = 0;
      const look = () => {
        const r = row();
        if (!started && r && r.getAnimations().some((a) => a.id === 'n9b' && a.playState === 'running')) started = 1;
        if (started) {
          window.__n9bRel.push(Math.round((r.getBoundingClientRect().top - list().getBoundingClientRect().top) * 10) / 10);
          if (started <= 14) col.scrollTop += 12;
          started++;
        }
        if (started < 40) requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
      return true;
    })()`);
    cmd(app.hub, "thread.archive", { thread: tid });
    await app.until(`window.__n9bRel.length >= 39`, 10_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(`window.__n9bRel`))}`));
    await app.until(`${CLEAN}.ok`, 3000);
    const rel = await app.run(`window.__n9bRel`);
    const settled = rel.at(-1);
    const h = await app.run(`${ROWS}.find((l) => l.querySelector('.row .one')?.textContent === ${J(watch)}).getBoundingClientRect().height`);
    // From where it stood (one row lower in its list) to where it stands: never further off than that, however far the
    // column scrolled (168px) under it.
    assert.ok(rel.every((y) => y >= settled - 1 && y <= settled + h + 8), `stays with its list while it scrolls: ${J({ rel, settled, h })}`);
    assert.ok(Math.abs(rel[0] - settled) > 4, `it moved: ${J(rel.slice(0, 6))}`);
  } finally {
    await app.close();
  }
});

test("<Windowed> measured again on every frame of a FLIP: each row slides once, its clock never started over; a second thread settled mid-slide takes on only the rows under it, from where they are seen", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, threads: 120, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    const project = app.world.projects[0];
    const { ROWS } = await longDiscussions(app, project);
    await sleep(600);
    const view = await app.run(`${ROWS}.filter((l) => { const r = l.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; }).map((l) => l.querySelector('.row .one')?.textContent ?? '')`);
    assert.ok(view.length >= 10, J(view));
    const [first, between, second, under] = [view[2], view[4], view[5], view[8]];
    const idOf = (title) => rows(app.hub, "thread").find((t) => t.project === project && t.title === title)?.id;
    const ids = [idOf(first), idOf(second)];
    assert.ok(ids[0] && ids[1], J([first, second]));
    await app.run(RECORD);
    // Slowed, so the second thread is settled well inside the first's slide. Each frame a resize is said (a measure on
    // the next one), and both rows are read as the frame is painted: a ResizeObserver runs after the frame's callbacks.
    await app.run(`(() => {
      const orig = Element.prototype.animate;
      Element.prototype.animate = function (k, o) { return orig.call(this, k, o && o.id === 'n9b' ? { ...o, duration: 4000 } : o); };
      const find = (title) => ${ROWS}.find((l) => l.querySelector('.row .one')?.textContent === title);
      const w = (window.__n9bAgain = { between: [], under: [], anims: { between: [], under: [] }, stop: false });
      const look = (who, title) => {
        const el = find(title);
        if (!el) return;
        const a = el.getAnimations().filter((x) => x.id === 'n9b');
        for (const x of a) if (!w.anims[who].includes(x)) w.anims[who].push(x);
        if (w.anims[who].length) w[who].push({ y: Math.round((el.getBoundingClientRect().top - el.parentElement.getBoundingClientRect().top) * 10) / 10, on: a.length, start: a[0]?.startTime ?? null });
      };
      const probe = document.createElement('div');
      probe.style.cssText = 'position:fixed;left:0;top:0;width:1px;height:1px;visibility:hidden';
      document.body.append(probe);
      new ResizeObserver(() => { look('between', ${J(between)}); look('under', ${J(under)}); }).observe(probe);
      const tick = () => {
        if (w.stop) return probe.remove();
        probe.style.height = probe.style.height === '1px' ? '2px' : '1px';
        window.dispatchEvent(new Event('resize'));
        requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
      return true;
    })()`);
    const has = (title) => `${ROWS}.some((l) => l.querySelector('.row .one')?.textContent === ${J(title)})`;
    cmd(app.hub, "thread.archive", { thread: ids[0] });
    await app.until(`!${has(first)} && window.__n9bAgain.between.length >= 12`, 10_000);
    const one = await app.run(`({ between: window.__n9bAgain.anims.between.length, under: window.__n9bAgain.anims.under.length })`);
    assert.deepEqual(one, { between: 1, under: 1 }, "measured on every frame, each row plays its one move");
    cmd(app.hub, "thread.archive", { thread: ids[1] });
    await app.until(`!${has(second)} && window.__n9bAgain.anims.under.length >= 2`, 10_000);
    await app.until(`${CLEAN}.ok`, 12_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    const seen = await app.run(`(() => { const w = window.__n9bAgain; w.stop = true; return { between: w.between, under: w.under, states: { between: w.anims.between.map((a) => a.playState), under: w.anims.under.map((a) => a.playState) } }; })()`);
    assert.deepEqual(seen.states.between, ["finished"], "above the second gap: its one move ran to its end");
    assert.deepEqual(seen.states.under, ["idle", "finished"], "under it: the first move cut short as the second gap opened, then one more");
    const starts = new Set(seen.between.map((f) => f.start).filter((x) => x !== null));
    assert.equal(starts.size, 1, `its clock never started over: ${J([...starts])}`);
    for (const who of ["between", "under"]) {
      const ys = seen[who].map((f) => f.y);
      assert.ok(ys[0] - ys.at(-1) > 20, `${who}: it moved up: ${J(ys)}`);
      assert.ok(ys.every((y, i) => !i || y <= ys[i - 1] + 1), `${who}: only ever closer to its place, never sent back: ${J(ys)}`);
    }
  } finally {
    await app.close();
  }
});

test("Inbox: a layout shift above the list (a banner put away, no scroll), then an ask cleared (P2-A): the row above stays, the rows below close only the gap", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    const project = made(cmd(app.hub, "project.create", { name: "Shifted inbox" }));
    const thread = made(cmd(app.hub, "thread.create", { project, title: "Shifted thread", harness: "claude-code" }));
    const ids = [];
    for (const n of ["one", "two", "three", "four", "five"]) {
      const title = `Renew certificate ${n}`;
      cmd(app.hub, "ask.raise", { title, blocking: false, context: "The certificate expires this week.", parts: [{ kind: "approve", action: title, does: "Once.", where: "prod", undo: "Restore the old one." }] }, thread);
      ids.push(rows(app.hub, "ask").find((a) => a.title === title).id);
    }
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    const LI = (id) => `document.querySelector('[data-reflow] > li[data-ask-id=${J(id)}]')`;
    await app.until(ids.map((id) => `!!${LI(id)}`).join(" && "), 20_000);
    await sleep(800);
    // A 48px banner shown above the list, then put away: the list moves on screen with no scroll and no change of its own.
    await app.run(`(() => { const l = document.querySelector('.main.akn .akn-l'); const b = document.createElement('div'); b.id = 'n9b-banner'; b.style.height = '48px'; l.parentElement.insertBefore(b, l); return true; })()`);
    await sleep(400);
    await app.run(`(document.getElementById('n9b-banner').remove(), true)`);
    await sleep(400);
    const order = await app.run(`[...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].map((l) => l.dataset.askId).filter((id) => ${J(ids)}.includes(id))`);
    const above = order[0];
    const gone = order[1];
    const rowH = await app.run(`Math.round(${LI(gone)}.getBoundingClientRect().height)`);
    const before = await app.run(`Math.round(${LI(above)}.getBoundingClientRect().top)`);
    await app.run(RECORD);
    await app.run(`(() => { window.__n9bAbove = []; const t0 = performance.now(); const look = () => { const l = ${LI(above)}; if (l) window.__n9bAbove.push(Math.round(l.getBoundingClientRect().top)); if (performance.now() - t0 < 1200) requestAnimationFrame(look); }; requestAnimationFrame(look); return true; })()`);
    cmd(app.hub, "ask.withdraw", { ask: gone, note: "Renewed by hand." });
    await app.until(`!${LI(gone)}`, 10_000);
    await sleep(1300);
    const tops = await app.run(`window.__n9bAbove`);
    assert.ok(tops.every((y) => Math.abs(y - before) <= 1), `the row above stays (no bounce by the banner's 48px): ${J({ before, tops: [...new Set(tops)] })}`);
    const seen = await app.run(SEEN);
    const moves = seen.anims.filter((a) => a.tag === "LI" && /translate3d\(0, /.test(a.kf));
    const dys = moves.map((a) => Number(/translate3d\(0, (-?[\d.]+)px/.exec(a.kf)?.[1] ?? 0));
    assert.ok(moves.length >= 1 && dys.every((dy) => dy > 0 && dy <= rowH + 12), `the rows below close only the gap (${rowH}px): ${J(dys)}`);
  } finally {
    await app.close();
  }
});

test("Inbox come back to, nothing in it changed since: the first ask cleared, the rows under it come from where they were seen, never from the taller rows laid out before the list knew its width", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    const project = made(cmd(app.hub, "project.create", { name: "Warm inbox" }));
    const thread = made(cmd(app.hub, "thread.create", { project, title: "Warm thread", harness: "claude-code" }));
    for (const n of ["one", "two", "three", "four", "five", "six"]) cmd(app.hub, "ask.raise", { title: `Renew certificate ${n}`, blocking: false, context: "The certificate expires this week.", parts: [{ kind: "approve", action: `Renew ${n}`, does: "Once.", where: "prod", undo: "Restore the old one." }] }, thread);
    const ROWS = `[...document.querySelectorAll('.main.akn [data-reflow] > li[data-ask-id]')]`;
    const visits = [];
    for (let visit = 1; visit <= 3; visit++) {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`!document.querySelector('.main.akn')`, 10_000);
      await sleep(400);
      await app.run(RECORD);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.until(`${ROWS}.length === ${7 - visit}`, 20_000);
      await sleep(900);
      const { id, h } = await app.run(`(() => { const li = ${ROWS}[1]; return { id: li.dataset.askId, h: Math.round(li.getBoundingClientRect().height) }; })()`);
      await app.run(RECORD);
      cmd(app.hub, "ask.withdraw", { ask: id, note: "Renewed by hand." });
      await app.until(`!document.querySelector('.main.akn li[data-ask-id=${id}]')`, 10_000);
      await sleep(700);
      const dys = (await app.run(SEEN)).anims.filter((a) => a.tag === "LI").map((a) => Number(/translate3d\(0, (-?[\d.]+)px/.exec(a.kf)?.[1] ?? NaN)).filter((y) => !Number.isNaN(y));
      visits.push({ visit, h, dys });
    }
    console.log(`warm inbox: ${J(visits)}`);
    for (const { visit, h, dys } of visits) assert.ok(dys.length >= 1 && dys.every((dy) => dy > 0 && dy <= h + 12), `visit ${visit}: each closes only the gap (${h}px): ${J(dys)}`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------------ follow-up (#46222)

test("follow-up 2: the Side Panel moved without being resized (the window narrowed), then Expanded in place and back: it grows from, and shrinks onto, where it stands now; nothing left", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`!!globalThis.__pill?.split && !!__pill.nav`, 30_000);
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    assert.ok(tid, "a thread");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.app.r27 > .th .thh')`, 20_000);
    // A file of this device beside the thread: it has no address of its own, so Expanded is in place (`FileFrame`).
    assert.equal(await app.run(`__pill.split.beside(${J(tid)}, 'n9b-notes.txt', 'Notes kept beside the thread.')`), true);
    const DLP = `document.querySelector('.th > .dlp')`;
    const boxOf = `(() => { const r = ${DLP}.getBoundingClientRect(); return { top: r.top, left: r.left, right: r.right, bottom: r.bottom, width: r.width, height: r.height }; })()`;
    await app.until(`!!${DLP}?.querySelector('.dlv .dlv-expand') && ${DLP}.dataset.mode !== 'expanded'`, 20_000);
    await app.until(`${CLEAN}.ok`, 5000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    await sleep(400);
    const before = await app.run(boxOf);
    // The window narrowed, its height kept: the panel (held to the thread's end edge) moves, its own size the same.
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1240, height: 900, deviceScaleFactor: 0, mobile: false });
    await app.until(`innerWidth === 1240`, 5000);
    await sleep(500);
    const moved = await app.run(boxOf);
    assert.ok(Math.abs(moved.left - before.left) >= 40, `the panel moved: ${J({ before, moved })}`);
    assert.ok(Math.abs(moved.width - before.width) <= 1 && Math.abs(moved.height - before.height) <= 1, `and was not resized: ${J({ before, moved })}`);

    // Expanded in place: grows from the box it stands in now, never the one it stood in before the move. In a browser with
    // no view transitions: where there are, they carry it (Wave N9e, the test below).
    await app.run(`delete Document.prototype.startViewTransition`);
    await app.run(RECORD);
    await app.run(`${DLP}.querySelector('.dlv .dlv-expand').click()`);
    await app.until(`${DLP}?.dataset.mode === 'expanded'`, 10_000);
    await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    const full = await app.run(boxOf);
    let seen = await app.run(SEEN);
    const grow = seen.anims.find((a) => /\bdlp\b/.test(a.on) && /inset\(/.test(a.kf));
    assert.ok(grow, `grows from the Side Panel: ${J(seen.anims)}`);
    assert.equal(grow.fill, "none");
    assert.doesNotMatch(grow.kf, /scale/);
    const first = JSON.parse(grow.kf)[0];
    const ins = /inset\(([\d.]+)px ([\d.]+)px ([\d.]+)px ([\d.]+)px/.exec(first.clipPath);
    const nudge = /translate3d\((-?[\d.]+)px, (-?[\d.]+)px/.exec(first.transform ?? "") ?? [0, "0", "0"];
    assert.ok(ins, J(first));
    const [t, r, b, l] = ins.slice(1).map(Number);
    const [dx, dy] = [Number(nudge[1]), Number(nudge[2])];
    const start = { top: full.top + dy + t, left: full.left + dx + l, right: full.right + dx - r, bottom: full.bottom + dy - b };
    const near = (x, y) => Math.abs(x - y) <= 3;
    assert.ok(near(start.left, moved.left) && near(start.right, moved.right) && near(start.top, moved.top) && near(start.bottom, moved.bottom), `from where the panel stands now: ${J({ start, moved, before })}`);
    assert.ok(!near(start.left, before.left), `never from where it stood before the move: ${J({ start, before })}`);

    // Back to the Side Panel: a silhouette of Expanded shrinks onto the panel's box.
    await sleep(300);
    await app.run(RECORD);
    await app.run(`(${DLP}.querySelector('.dlv .dlv-beside') ?? ${DLP}.querySelector('.dlv .dlv-back')).click()`);
    await app.until(`${DLP}?.dataset.mode !== 'expanded' && !!${DLP}.querySelector('.dlv .dlv-expand')`, 10_000);
    await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    const back = await app.run(boxOf);
    seen = await app.run(SEEN);
    assert.ok(seen.layers.some((x) => /u-tx-ghost/.test(x.cls) && /u-tx-file/.test(x.cls) && x.hidden === "true" && x.pe === "none"), `a silhouette, out of reach: ${J(seen.layers)}`);
    const shrink = seen.anims.find((a) => /u-tx-ghost/.test(a.on) && /u-tx-file/.test(a.on));
    assert.ok(shrink, J(seen.anims));
    const end = /inset\(([\d.]+)px ([\d.]+)px ([\d.]+)px ([\d.]+)px/.exec(JSON.parse(shrink.kf).at(-1).clipPath);
    assert.ok(end, J(shrink));
    const [et, er, eb, el] = end.slice(1).map(Number);
    const land = { top: full.top + et, left: full.left + el, right: full.right - er, bottom: full.bottom - eb };
    assert.ok(near(land.left, back.left) && near(land.right, back.right) && near(land.top, back.top) && near(land.bottom, back.bottom), `it lands on the Side Panel: ${J({ land, back })}`);
    await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
  } finally {
    await app.close();
  }
});

test("Wave N9e: with view transitions, the Side Panel Expanded in place and back is carried once: no growth and no silhouette of its own beside it", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`!!globalThis.__pill?.split && !!__pill.nav`, 30_000);
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.app.r27 > .th .thh')`, 20_000);
    assert.equal(await app.run(`__pill.split.beside(${J(tid)}, 'n9e-notes.txt', 'Notes kept beside the thread.')`), true);
    const DLP = `document.querySelector('.th > .dlp')`;
    await app.until(`!!${DLP}?.querySelector('.dlv .dlv-expand') && ${DLP}.dataset.mode !== 'expanded'`, 20_000);
    await app.until(`${CLEAN}.ok`, 5000);
    await sleep(400);
    // The transition's own moves, seen as they run: the file's box among them.
    await app.run(`(() => { window.__carried = 0; const look = () => { if (document.getAnimations().some((a) => a.effect?.pseudoElement === '::view-transition-group(dlv-file)')) window.__carried++; requestAnimationFrame(look); }; look(); return true; })()`);
    for (const [button, there] of [[`${DLP}.querySelector('.dlv .dlv-expand')`, `${DLP}?.dataset.mode === 'expanded'`], [`(${DLP}.querySelector('.dlv .dlv-beside') ?? ${DLP}.querySelector('.dlv .dlv-back'))`, `${DLP}?.dataset.mode !== 'expanded'`]]) {
      await app.run(`(window.__carried = 0, true)`);
      await app.run(RECORD);
      await app.run(`${button}.click()`);
      await app.until(there, 10_000);
      await app.until(`window.__carried > 0 && !document.documentElement.hasAttribute('data-morph')`, 10_000);
      const seen = await app.run(SEEN);
      assert.deepEqual(seen.anims.filter((a) => /\bdlp\b|u-tx-ghost/.test(a.on)), [], "shown once");
      assert.ok(!seen.layers.some((x) => /u-tx-ghost/.test(x.cls)), J(seen.layers));
      await sleep(400);
    }
  } finally {
    await app.close();
  }
});

test("follow-up 3: a phone's Inbox (390, coarse) scrolled: an ask gone above the fold leaves the rows in view where they stand on every frame, never a bounce", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp, { width: 390, height: 844 });
  try {
    const project = made(cmd(app.hub, "project.create", { name: "Scrolled phone inbox" }));
    const thread = made(cmd(app.hub, "thread.create", { project, title: "Scrolled phone thread", harness: "claude-code" }));
    const ids = [];
    for (let i = 1; i <= 24; i++) {
      const title = `Rotate key ${String(i).padStart(2, "0")}`;
      cmd(app.hub, "ask.raise", { title, blocking: false, context: "The key is due for rotation.", parts: [{ kind: "approve", action: title, does: "Once.", where: "prod", undo: "Restore the old key." }] }, thread);
      ids.push(rows(app.hub, "ask").find((a) => a.title === title).id);
    }
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
    const LI = (id) => `document.querySelector('[data-reflow] > li[data-ask-id=${J(id)}]')`;
    const SC = `document.querySelector('.mbi-scroll')`;
    await app.until(`!!${SC} && [...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].length >= 5`, 20_000);
    // Every group shown whole.
    await app.run(`([...document.querySelectorAll('button')].filter((b) => /^Show \\d+ more/.test(b.textContent.trim())).forEach((b) => b.click()), true)`);
    await app.until(ids.map((id) => `!!${LI(id)}`).join(" && "), 20_000);
    await sleep(800);
    const order = await app.run(`[...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].map((l) => l.dataset.askId)`);
    // The phone's Inbox scrolls in its own scroller (`.mbi-scroll`), scrolled by the member so its first rows are above the fold.
    const scrolled = await app.run(`(() => { const s = ${SC}; const li = ${LI(order[0])}; s.scrollTop = li.getBoundingClientRect().height * 4; return { top: s.scrollTop, h: s.scrollHeight, c: s.clientHeight }; })()`);
    assert.ok(scrolled.top > 0, `the phone's Inbox scrolls: ${J(scrolled)}`);
    await sleep(500);
    const inView = await app.run(`(() => { const v = ${SC}.getBoundingClientRect(); return [...document.querySelectorAll('[data-reflow] > li[data-ask-id]')].filter((l) => { const r = l.getBoundingClientRect(); return r.height > 0 && r.top >= v.top && r.bottom <= v.bottom; }).map((l) => l.dataset.askId); })()`);
    const gone = order.find((id) => !inView.includes(id) && order.indexOf(id) < order.indexOf(inView[0]));
    assert.ok(gone && inView.length >= 3, J({ inView, order }));
    const before = await app.run(`(() => { const L = (id) => document.querySelector('[data-reflow] > li[data-ask-id="' + id + '"]'); return Object.fromEntries(${J(inView)}.map((id) => [id, Math.round(L(id).getBoundingClientRect().top)])); })()`);
    await app.run(RECORD);
    await app.run(`(() => { window.__n9bTops = []; const L = (id) => document.querySelector('[data-reflow] > li[data-ask-id="' + id + '"]'); const t0 = performance.now(); const look = () => { window.__n9bTops.push(Object.fromEntries(${J(inView)}.map((id) => [id, L(id) ? Math.round(L(id).getBoundingClientRect().top) : null]))); if (performance.now() - t0 < 1500) requestAnimationFrame(look); }; requestAnimationFrame(look); return true; })()`);
    cmd(app.hub, "ask.withdraw", { ask: gone, note: "Rotated by hand." });
    await app.until(`!${LI(gone)}`, 10_000);
    await sleep(1600);
    const frames = await app.run(`window.__n9bTops`);
    assert.ok(frames.length > 10, `watched each frame: ${frames.length}`);
    const moved = frames.flatMap((f) => Object.entries(f).filter(([id, y]) => y !== null && Math.abs(y - before[id]) > 1).map(([id, y]) => ({ id, y, was: before[id] })));
    assert.deepEqual(moved, [], `rows in view held still on every frame: ${J(moved.slice(0, 6))}`);
    const seen = await app.run(SEEN);
    assert.ok(!seen.anims.some((a) => a.tag === "LI" && /translate3d\(0, -?\d/.test(a.kf) && !/translate3d\(0, 0px/.test(a.kf)), `no bounce played: ${J(seen.anims)}`);
    await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
  } finally {
    await app.close();
  }
});

test("follow-up Step 4 (P2-1): file B opened from its card while file A is beside the thread grows from card B (never the Side Panel's own box) and closes onto card B, never card A; nothing left", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, seedDeliverables, uploadKept } = await import("./deliverables-seed.mjs");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
    // The seeded workbook's head waits as a proposal (its card opens Compare, Expanded): two plain files, each opened beside.
    const s = seedDeliverables(app.hub);
    const made = [s.deliverable];
    const md = (name, words) => {
      const att = uploadKept(app.hub, name, "text/markdown", Buffer.from(words));
      const reg = cmd(app.hub, "deliverable.register", { ...(s.project ? { project: s.project } : {}), thread: s.thread, name, media_type: "text/markdown", source: { kind: "artifact", attachment: att } }, s.thread);
      const id = J(reg).match(/del_[0-9A-HJKMNP-TV-Z]{26}/g)?.find((x) => !made.includes(x));
      assert.ok(id, `${name}: ${J(reg).slice(0, 400)}`);
      made.push(id);
      return id;
    };
    const a = md("Brief.md", "# Brief\n\nWhat the launch is for.\n");
    const b = md("Launch notes.md", "# Launch notes\n\nThe order of the day.\n");
    await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
    const CARD = (id) => `document.querySelector('.ue-card.dlc[data-deliverable=${J(id)}]')`;
    await app.until(`!!${CARD(a)}?.querySelector('.dlc-act') && !!${CARD(b)}?.querySelector('.dlc-act')`, 30_000);
    // File A beside the thread, from its card.
    await app.run(`(${CARD(a)}.scrollIntoView({ block: 'center' }), ${CARD(a)}.querySelector('.dlc-act').click(), true)`);
    await app.until(`!!document.querySelector('.th > .dlp .dlv')?.textContent.includes('Brief')`, 10_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(`({ hash: location.hash, dlp: !!document.querySelector('.th > .dlp'), dlv: [...document.querySelectorAll('.dlv')].map((d) => d.parentElement?.className) })`))}`));
    await app.until(`${CLEAN}.ok`, 5000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    await sleep(500);
    // Card B in view, read where it stands (and card A, to tell them apart) just before it is pressed.
    const rectOf = (id) => `(() => { const r = ${CARD(id)}.getBoundingClientRect(); return { top: r.top, left: r.left, right: r.right, bottom: r.bottom }; })()`;
    await app.run(`(${CARD(b)}.scrollIntoView({ block: 'center' }), true)`);
    await sleep(400);
    const cardB = await app.run(rectOf(b));
    const cardA = await app.run(rectOf(a));
    assert.ok(Math.abs(cardA.top - cardB.top) > 20, `two cards apart: ${J({ cardA, cardB })}`);
    // The box the file grows in: the slot's nearest ancestor that draws one (`hostOf`).
    const HOST = `(() => { for (let el = document.querySelector('.th > .dlp .dlv-host-slot'); el && el !== document.body; el = el.parentElement) if (getComputedStyle(el).display !== 'contents' && el.getClientRects().length) { const r = el.getBoundingClientRect(); return { top: r.top, left: r.left, right: r.right, bottom: r.bottom, height: r.height }; } return null; })()`;
    await app.run(RECORD);
    await app.run(`${CARD(b)}.querySelector('.dlc-act').click()`);
    await app.until(`!!document.querySelector('.th > .dlp .dlv')?.textContent.includes('Launch notes')`, 10_000);
    await app.until(`${CLEAN}.ok`, 5000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    await sleep(300);
    let seen = await app.run(SEEN);
    const grow = seen.anims.filter((a) => !/u-tx-ghost/.test(a.on) && /inset\(/.test(a.kf)).at(-1);
    assert.ok(grow, `B grows out of something (a file grown from the Side Panel's own box plays nothing): ${J(seen.anims)}`);
    assert.equal(grow.fill, "none");
    assert.doesNotMatch(grow.kf, /scale/);
    const host = await app.run(HOST);
    assert.ok(host, "the Side Panel's box");
    const first = JSON.parse(grow.kf)[0];
    const ins = /inset\(([\d.]+)px ([\d.]+)px ([\d.]+)px ([\d.]+)px/.exec(first.clipPath);
    const nudge = /translate3d\((-?[\d.]+)px, (-?[\d.]+)px/.exec(first.transform ?? "");
    assert.ok(ins && nudge, J(first));
    const [t, , bt] = ins.slice(1).map(Number);
    const [dx, dy] = [Number(nudge[1]), Number(nudge[2])];
    const near = (x, y) => Math.abs(x - y) <= 3;
    // Card B stands beside the panel (on its start side): the clip's sides there are held within the box, and the nudge
    // leans toward it; its top and bottom are card B's own.
    assert.ok(dx < 0, `leans toward card B: ${J({ dx, cardB, host })}`);
    assert.ok(near(host.top + dy + t, cardB.top) && near(host.bottom + dy - bt, cardB.bottom), `grows from card B's top and bottom: ${J({ start: [host.top + dy + t, host.bottom + dy - bt], cardB, cardA, host })}`);

    // B closed: its silhouette shrinks onto card B (its top and bottom), never card A.
    await app.run(RECORD);
    const from = await app.run(HOST);
    await app.run(`document.querySelector('.th > .dlp .dlv :is(.dlv-back, [aria-label="Close"])').click()`);
    await app.until(`!document.querySelector('.th > .dlp .dlv')`, 10_000);
    await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
    seen = await app.run(SEEN);
    const shrink = seen.anims.find((a) => /u-tx-ghost/.test(a.on) && /u-tx-file/.test(a.on));
    assert.ok(shrink, `a silhouette as it closes: ${J(seen.anims)}`);
    const end = /inset\(([\d.]+)px ([\d.]+)px ([\d.]+)px ([\d.]+)px/.exec(JSON.parse(shrink.kf).at(-1).clipPath);
    assert.ok(end, J(shrink));
    const [et, , eb] = end.slice(1).map(Number);
    const land = { top: from.top + et, bottom: from.bottom - eb };
    assert.ok(near(land.top, cardB.top) && near(land.bottom, cardB.bottom), `it lands on card B: ${J({ land, cardB, cardA })}`);
    assert.ok(!near(land.top, cardA.top), `never card A: ${J({ land, cardA })}`);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------------ zero-delay moves

/**
 * What stands on a phone's screen on every frame for `ms` from `act` on, each read before that frame is painted: the pane
 * in front (its class, how far aside, whether it is the one that was there), the list under it (its column's box, its
 * scroll, its head's Back and Search), the room's dimming, and the address. Watched on past `ms` until the move is over: a
 * loaded machine may draw two frames in 700ms. `rate`: how fast the move plays, slower for frames enough part way.
 */
const FRAMES = (act, ms, rate = 1) => `(async () => {
  const app = document.querySelector('.app.r27.phn');
  const seen = (e) => !!e && e.getClientRects().length > 0;
  const front = () => [...app.querySelectorAll(':scope > :is(.main, .th)')].find(seen) ?? null;
  const was = front();
  const col = app.querySelector(':scope > .col');
  const from = location.hash;
  const out = [];
  const t0 = performance.now();
  const look = () => {
    const p = front();
    const dim = document.querySelector('.u-tx-scrim');
    out.push({
      t: Math.round(performance.now() - t0),
      pane: p ? p.className.split(' ')[0] : null,
      old: !!p && p === was,
      left: p ? Math.round(p.getBoundingClientRect().left) : null,
      col: seen(col) ? Math.round(col.getBoundingClientRect().left) : null,
      colBox: seen(col) ? [col.offsetTop, col.offsetWidth, col.offsetHeight].join() : null,
      rows: seen(col) ? [...col.querySelectorAll('.row')].filter(seen).slice(0, 12).map((e) => Math.round(e.getBoundingClientRect().top)).join() : null,
      dock: [...document.querySelectorAll('.u-dock')].filter(seen).map((e) => Math.round(e.getBoundingClientRect().top)).join(),
      scroll: seen(col) ? Math.round(col.scrollTop) : null,
      back: seen(app.querySelector(':scope > .sh > .sh-back')),
      search: [...app.querySelectorAll(':scope > .sh > .tn:not(.sh-back)')].some(seen),
      dim: dim ? Number(getComputedStyle(dim).opacity) : null,
      ghost: !!document.querySelector('.u-tx-ghost'),
      moved: location.hash !== from,
    });
  };
  look();
  ${act};
  await new Promise((done) => {
    const step = () => {
      const moves = document.getAnimations().filter((a) => a.id === 'n9b' && a.playState === 'running');
      for (const a of moves) if (a.playbackRate !== ${rate}) a.playbackRate = ${rate};
      look();
      const t = performance.now() - t0;
      t < ${ms} || (moves.length && t < 15000) ? requestAnimationFrame(step) : done();
    };
    requestAnimationFrame(step);
  });
  return out;
})()`;

test("phone: a push stands on its first frame at the edge, the list it was picked from under it to the end, its head and its scroll as they were (RC4)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp, { height: 640 });
  try {
    const project = made(cmd(app.hub, "project.create", { name: "Long list" }));
    const ids = [];
    for (let i = 0; i < 24; i++) ids.push(made(cmd(app.hub, "thread.create", { project, title: `Row ${i}`, harness: "claude-code" })));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const MORE = `[...document.querySelectorAll('.app.r27.phn > .col button')].find((b) => /^Show \\d+ more/.test(b.textContent.trim()))`;
    await app.until(`!!document.querySelector('.app.r27.phn.side') && !!${MORE}`, 20_000);
    await app.run(`(${MORE}.click(), true)`);
    await app.until(`document.querySelector('.app.r27.phn > .col').scrollHeight > 900`, 20_000);
    await sleep(500);
    await app.run(RECORD);
    for (const dir of ["ltr", "rtl"]) {
      const sign = dir === "rtl" ? -1 : 1;
      await app.run(`(document.documentElement.dir = ${J(dir === "rtl" ? "rtl" : "")}, true)`);
      await sleep(200);
      await app.run(`(document.querySelector('.app.r27.phn > .col').scrollTop = 120, true)`);
      await sleep(200);
      const [was, ...frames] = await app.run(FRAMES(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[3])} } })`, 700, 0.2));
      assert.equal(was.scroll, 120, J(was));
      const first = frames[0];
      assert.ok(first.pane === "th" && Math.abs(first.left) >= 380 && Math.sign(first.left) === sign, `${dir}: at the edge before its first paint, never full size: ${J(first)}`);
      const moving = frames.filter((f) => Math.abs(f.left) > 1);
      assert.ok(moving.length > 2, J(frames));
      for (const f of moving) {
        assert.ok(f.col !== null, `${dir}: the list under it on every frame: ${J(f)}`);
        assert.equal(f.colBox, was.colBox, `${dir}: laid out as it was, though the dock is gone: ${J({ f, was })}`);
        assert.equal(f.rows, was.rows, `${dir}: every row on its line: ${J({ f, was })}`);
        assert.equal(f.dock, was.dock, `${dir}: the dock under the pane too`);
        assert.equal(f.scroll, 120, `${dir}: where it was scrolled`);
        assert.deepEqual([was.back, f.back], [false, false], `${dir}: no Back in its head, before or under the pane (#53300)`);
        assert.equal(f.search, was.search, `${dir}: its head as it was`);
      }
      // It drifts the other way, no further than 24% of its width, under a dimmed room.
      const drift = moving.map((f) => (f.col - was.col) * -sign);
      assert.ok(drift.every((d) => d >= 0 && d <= 0.25 * 390) && Math.max(...drift) > 20, `${dir}: ${J(drift)}`);
      // One sheet, one number: on every frame the room is as dim, and the list as far aside, as the pane is over the window.
      for (const f of moving) {
        const p = 1 - Math.abs(f.left) / 390;
        assert.ok(Math.abs(f.dim - p) < 0.02 && Math.abs((f.col - was.col) * -sign - 93.6 * p) <= 2, `${dir}: together: ${J({ f, p })}`);
      }
      await app.until(`${CLEAN}.ok`, 3000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
      assert.equal(await app.run(`getComputedStyle(document.querySelector('.app.r27.phn > .col')).display`), "none", "put away once covered");
      // Back: the list where it was left.
      await app.run(`__pill.nav.back()`);
      await app.until(`!!document.querySelector('.app.r27.phn.side') && ${CLEAN}.ok`, 5000);
      assert.equal(await app.run(`Math.round(document.querySelector('.app.r27.phn > .col').scrollTop)`), 120);
      // Back pressed mid-push: the list again, where it was, and nothing left.
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[4])} } })`);
      await sleep(60);
      await app.run(`__pill.nav.back()`);
      await app.until(`!!document.querySelector('.app.r27.phn.side') && ${CLEAN}.ok && __pillRoute.canGoForwardHistory()`, 5000);
      assert.equal(await app.run(`Math.round(document.querySelector('.app.r27.phn > .col').scrollTop)`), 120, "an interrupted push keeps the list's place");
    }
  } finally {
    await app.close();
  }
});

test("phone: Back moves on its first frame though the history lands a second later; pressed twice it is one step (RC3)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.app.r27.phn.side')`, 15_000);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await sleep(400);
    await app.run(RECORD);
    // As slow as WebKit, and slower: the history steps a second after it is asked (under the 1.5s a step waits).
    await app.run(`(() => { const go = history.go.bind(history); window.__asked = 0; history.go = (n) => { __asked++; setTimeout(() => go(n), 1000); }; return true; })()`);
    const [, ...frames] = await app.run(FRAMES(`(__pill.nav.back(), __pill.nav.back())`, 1300));
    const first = frames[0];
    assert.ok(first.ghost && first.col !== null && first.col < 0 && !first.moved, `the list comes in on the first frame, the address not moved yet: ${J(first)}`);
    assert.ok(frames.some((f) => f.t > 300 && !f.ghost && !f.moved), `the slide is over before the history lands: ${J(frames.map((f) => [f.t, f.ghost, f.moved]))}`);
    assert.equal(await app.run(`__asked`), 1, "one step");
    await app.until(`location.hash === ${J(`#/p/${project}/`)}`, 3000);
    await sleep(300);
    const seen = await app.run(SEEN);
    assert.equal(seen.anims.filter((a) => /u-tx-ghost/.test(a.on)).length, 1, `its landing slides nothing again: ${J(seen.anims)}`);
    assert.ok(await app.run(`__pillRoute.canGoForwardHistory() && __pillRoute.previousPlace() === null && !!document.querySelector('.app.r27.phn.side')`));
  } finally {
    await app.close();
  }
});

test("phone: from a screen to a thread not held yet, the thread slides and never the screen left (RC2); taps have no double-tap zoom to wait for (RC5)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    for (const [i, from] of [{ kind: "board" }, { kind: "wiki" }, { kind: "needs" }, { kind: "outcome", id: "other" }].entries()) {
      const id = made(cmd(app.hub, "thread.create", { project, title: `Cold ${i}`, harness: "claude-code" }));
      await app.run(`__pill.go(${J({ project, screen: from })})`);
      await app.until(`document.querySelector('.app.r27.phn')?.dataset.screen === __pillRoute.hashOf(${J({ project, screen: from })}) && !!__pill.the().row("thread", ${J(id)})`, 15_000);
      await sleep(400);
      await app.run(RECORD);
      const [, first, ...rest] = await app.run(FRAMES(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`, 500));
      assert.ok(first.pane === "th" && !first.old && first.left >= 380, `${from.kind}: ${J(first)}`);
      assert.ok(!rest.some((f) => f.old), `${from.kind}: the screen left is gone`);
      const pushed = (await app.run(SEEN)).anims.filter((a) => !/u-tx-/.test(a.on) && /translate3d\(390px/.test(a.kf));
      assert.equal(pushed.length, 1, `${from.kind}: one slide: ${J(pushed)}`);
      assert.match(pushed[0].on, /\bth\b/);
    }
    assert.deepEqual(await app.run(`[document.documentElement, document.body].map((e) => getComputedStyle(e).touchAction)`), ["manipulation", "manipulation"]);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------------ the polish round

/** Slows every move from now on to `rate` of its speed, so a frame part way can be read on a loaded machine; 1 ends it. */
const SLOW = (rate) => `(() => {
  if (!window.__n9bRate) {
    const orig = Element.prototype.animate;
    Element.prototype.animate = function (k, o) {
      const a = orig.call(this, k, o);
      if (o && o.id === 'n9b') a.playbackRate = window.__n9bRate;
      return a;
    };
  }
  window.__n9bRate = ${rate};
  for (const a of document.getAnimations()) if (a.id === 'n9b') a.playbackRate = ${rate};
  return true;
})()`;
const BOX = (sel) => `(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const r = e.getBoundingClientRect(); return [r.top, r.left, r.width, r.height].map(Math.round); })()`;
const settled = (app) => app.until(`${CLEAN}.ok`, 8000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(CLEAN))}`));
const sided = (app) => app.until(`!!document.querySelector('.app.r27.phn.side')`, 15_000);

test("phone: the sheet is the size of the window, the status bar's strip and the foot with it, pushed or popped (M3)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    await app.run(`(document.documentElement.style.setProperty('--u-safe-t', '59px'), document.documentElement.style.setProperty('--u-safe-b', '34px'), __pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
    await sided(app);
    await sleep(400);
    await app.run(RECORD);
    await app.run(SLOW(0.05));
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn > .th[data-tx-in]')`, 15_000);
    for (const sel of [".u-tx-plate", ".u-tx-scrim"]) {
      const [top, , w, h] = await app.run(BOX(sel));
      assert.deepEqual([top, w, h], [0, 390, 844], `${sel}: no strip left at the top or the foot`);
    }
    const same = await app.run(`Math.abs(document.querySelector('.u-tx-plate').getBoundingClientRect().left - document.querySelector('[data-tx-in]').getBoundingClientRect().left)`);
    assert.ok(same <= 1, `the pane rides on it: ${same}`);
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.app.r27.phn')).borderTopLeftRadius`), "0px", "no nick at the window's corners");
    await app.run(SLOW(1));
    await settled(app);
    const pane = await app.run(BOX(".app.r27.phn > .th"));
    await app.run(SLOW(0.05));
    await app.run(`__pill.nav.back()`);
    await app.until(`!!document.querySelector('.u-tx-ghost.u-tx-pane .th')`, 5000);
    const [top, , w, h] = await app.run(BOX(".u-tx-ghost.u-tx-pane"));
    assert.deepEqual([top, w, h], [0, 390, 844]);
    // The thread pictured on it stands where the thread stood: under the status bar, as high as it was.
    const still = await app.run(BOX(".u-tx-ghost.u-tx-pane .th"));
    assert.deepEqual([still[0], still[2], still[3]], [pane[0], pane[2], pane[3]], J({ still, pane }));
    assert.ok((await app.run(`document.querySelector('.u-tx-ghost.u-tx-pane .th').textContent.trim().length`)) > 0, "the real screen, never a blank sheet");
    await app.run(SLOW(1));
    await settled(app);
  } finally {
    await app.close();
  }
});

test("phone: the project list to Project settings slides over a still of the list, never an empty room; no id of a drawing twice, no secret in it (P2-1, M4)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await sided(app);
    await sleep(400);
    // On the list as it is left: a drawing painted by an id of its own, and fields that hold a secret or a choice.
    await app.run(`(() => {
      const box = document.createElement('div');
      box.id = 'tx-probe';
      box.innerHTML = '<svg width="20" height="20"><defs><linearGradient id="tx-paint"><stop stop-color="red"/></linearGradient></defs><rect width="20" height="20" fill="url(#tx-paint)"/></svg><input type="password" value="kept-secret-1"><input class="us-secret" value="kept-secret-2"><textarea class="um-secret-in">kept-secret-3</textarea><input type="radio" name="tx-r" checked>';
      document.querySelector('.app.r27.phn > .col').prepend(box);
      return true;
    })()`);
    const was = await app.run(`[...document.querySelectorAll('.app.r27.phn > .col .row')].filter((e) => e.getClientRects().length).slice(0, 8).map((e) => [e.textContent, Math.round(e.getBoundingClientRect().top)])`);
    await app.run(RECORD);
    await app.run(SLOW(0.05));
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
    await app.until(`!!document.querySelector('.app.r27.phn > [data-tx-in]')`, 15_000);
    const mid = await app.run(`(() => {
      const still = document.querySelector('.app.r27.phn > .u-tx-still');
      const ids = [...document.querySelectorAll('svg [id]')].map((e) => e.id);
      const fields = [...(still?.querySelectorAll('input, textarea') ?? [])];
      return {
        hash: location.hash,
        rows: [...(still?.querySelectorAll('.col .row') ?? [])].filter((e) => e.getClientRects().length).slice(0, 8).map((e) => [e.textContent, Math.round(e.getBoundingClientRect().top)]),
        twice: [...new Set(ids.filter((id, i) => ids.indexOf(id) !== i && /^tx-paint/.test(id)))],
        paint: still?.querySelector('#tx-probe rect')?.getAttribute('fill') ?? null,
        secret: /kept-secret/.test(still?.innerHTML ?? '') || fields.some((f) => /kept-secret/.test(f.value)),
        masked: fields.filter((f) => /^\\u2022+$/.test(f.value)).length,
        radio: document.querySelector('.app.r27.phn > .col #tx-probe [type=radio]')?.checked,
        inert: still?.inert, hidden: still?.getAttribute('aria-hidden'), live: document.querySelector('.col') === document.querySelector('.app.r27.phn > .col'),
      };
    })()`);
    assert.match(mid.hash, /#\/settings\/projects\//);
    assert.ok(was.length >= 3, J(was));
    assert.deepEqual(mid.rows, was, "every row of the list left, on its line");
    assert.deepEqual(mid.twice, [], "each drawing's ids its own");
    assert.equal(mid.paint, "url(#tx-paint-tx)", "and painted by its own");
    assert.equal(mid.secret, false, "no secret in the picture");
    assert.equal(mid.masked, 3);
    assert.equal(mid.radio, true, "the live choice untouched");
    assert.deepEqual([mid.inert, mid.hidden, mid.live], [true, "true", true], "out of reach, and never found before the live screen");
    await app.run(SLOW(1));
    await settled(app);
    // Every frame of it: something drawn under the pane.
    await app.run(`__pill.nav.back()`);
    await app.until(`!!document.querySelector('.app.r27.phn.side') && ${CLEAN}.ok`, 8000);
    await app.run(`window.__still = []; (() => { const look = () => { const p = document.querySelector('.app.r27.phn > [data-tx-in]'); if (p) __still.push(!!document.querySelector('.u-tx-still .col .row')); __still.length < 200 && requestAnimationFrame(look); }; requestAnimationFrame(look); })()`);
    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "projects", path: [${J(project)}] } })`);
    await app.until(`__still.length > 0 && ${CLEAN}.ok`, 8000);
    assert.ok(await app.run(`__still.every(Boolean)`), "the list under it on every frame");
  } finally {
    await app.close();
  }
});

test("phone: under an edge swipe the list and its dock stand where the swipe lands them; a dock both screens have never moves (M6, S1)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  const drag = async (to) => {
    await touch("touchStart", 6, 420);
    for (let i = 1; i <= 10; i++) {
      await touch("touchMove", 6 + (to * i) / 10, 420);
      await sleep(16);
    }
    await sleep(60);
  };
  const READ = `(() => {
    const app = document.querySelector('.app.r27.phn');
    const seen = (e) => e.getClientRects().length > 0;
    const z = (sel) => { const e = app.querySelector(sel) ?? document.querySelector(sel); return e ? Number(getComputedStyle(e).zIndex) : null; };
    const dock = [...document.querySelectorAll('.u-dock')].filter(seen);
    const [x, top] = dock[0] ? [Math.round(dock[0].getBoundingClientRect().left), Math.round(dock[0].getBoundingClientRect().top)] : [null, null];
    return {
      rows: [...app.querySelectorAll(':scope > .col .row')].filter(seen).slice(0, 8).map((e) => Math.round(e.getBoundingClientRect().top)),
      head: Math.round(app.querySelector(':scope > .sh').getBoundingClientRect().top),
      foot: Math.round(app.querySelector(':scope > .col').getBoundingClientRect().bottom),
      icons: [...app.querySelectorAll(':scope > .sh > .tn:not(.sh-back)')].filter(seen).length,
      docks: dock.length, x, top, home: document.querySelector('.u-dock [data-tab=home]')?.getAttribute('aria-current') ?? null,
      z: { dock: z('.u-dock'), pane: z(':scope > [data-swb-pane]'), plate: z(':scope > .u-swb-plate'), scrim: z(':scope > .u-swb-scrim') },
      plate: (() => { const e = app.querySelector(':scope > .u-swb-plate'); if (!e) return null; const r = e.getBoundingClientRect(); return [r.top, r.width, r.height].map(Math.round); })(),
      active: app.dataset.swbActive ?? null,
    };
  })()`;
  try {
    const project = made(cmd(app.hub, "project.create", { name: "Swiped" }));
    const ids = [0, 1, 2, 3].map((i) => made(cmd(app.hub, "thread.create", { project, title: `Row ${i}`, harness: "claude-code" })));
    for (const [what, screen, own] of [["a thread, which has no dock", { kind: "thread", id: ids[1] }, false], ["the Board, which has it", { kind: "board" }, true]]) {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await sided(app);
      await app.until(`document.querySelectorAll('.app.r27.phn > .col li.trw').length >= 4`, 15_000);
      await app.run(`__pill.go(${J({ project, screen })})`);
      await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > :is(.th, .main)') && ${CLEAN}.ok`, 15_000);
      await sleep(400);
      const before = await app.run(READ);
      assert.equal(before.docks, own ? 1 : 0, `${what}: ${J(before)}`);
      await drag(170);
      const under = await app.run(READ);
      assert.equal(under.active, "drag", `${what}: ${J(under)}`);
      assert.deepEqual(under.plate, [0, 390, 844], "the sheet the size of the window");
      assert.equal(under.docks, 1, `${what}: the dock under the swipe`);
      if (own) {
        assert.deepEqual([under.x, under.top], [before.x, before.top], "it stands still");
        assert.ok(under.z.dock > under.z.pane && under.z.pane >= under.z.plate && under.z.plate > under.z.scrim, `over the sheet: ${J(under.z)}`);
      } else {
        assert.ok(under.z.pane > under.z.dock && under.z.plate > under.z.dock && under.z.scrim >= under.z.dock, `under the sheet and its dimmed room: ${J(under.z)}`);
        assert.equal(under.home, "page", "it says Home, as the list's does");
      }
      await touch("touchMove", 300, 420);
      await touch("touchEnd");
      await app.until(`!!document.querySelector('.app.r27.phn.side') && !document.querySelector('.app.r27[data-swb-active]') && ${CLEAN}.ok`, 6000);
      await sleep(300);
      const landed = await app.run(READ);
      const stands = ({ rows, head, foot, icons, top }) => ({ rows, head, foot, icons, top });
      assert.deepEqual(stands(under), stands(landed), `${what}: nothing jumps, comes or goes as it lands`);
      assert.ok(landed.rows.length >= 4, J(landed));
      if (!own) assert.ok(under.x < landed.x - 20, `it was on its way in with the list: ${J({ under: under.x, landed: landed.x })}`);
    }
    // Let go short: the thread stays, and no dock with it.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[2])} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th') && ${CLEAN}.ok`, 15_000);
    await sleep(400);
    await drag(60);
    await sleep(200);
    await touch("touchEnd");
    await app.until(`!document.querySelector('.app.r27[data-swb-active]')`, 4000);
    await app.until(`!document.querySelector('.u-dock')`, 2000);
    assert.ok(await app.run(`location.hash.includes(${J(ids[2])})`));
  } finally {
    await app.close();
  }
});

test("phone: Back then a push 60ms later, and two pushes in Settings, leave the pane clean; the second keeps its ground while it slides (Minor 3)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const [a, b] = rows(app.hub, "thread").filter((t) => t.project === project).map((t) => t.id);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await sided(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(a)} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await sleep(500);
    await app.run(RECORD);
    await app.run(`(__pill.nav.back(), setTimeout(() => __pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(b ?? a)} } }), 60), true)`);
    await sleep(150);
    await app.until(`location.hash.includes(${J(b ?? a)}) && !!document.querySelector('.app.r27.phn:not(.side) > .th')`, 5000);
    await settled(app);
    const at = await app.run(`(() => { const p = [...document.querySelectorAll('.app.r27.phn > .th')].find((e) => e.getClientRects().length); const s = p && getComputedStyle(p); return p && { left: Math.round(p.getBoundingClientRect().left), visible: s.visibility, opacity: s.opacity, transform: s.transform }; })()`);
    assert.deepEqual(at, { left: 0, visible: "visible", opacity: "1", transform: "none" });

    await app.run(`__pill.go({ project: null, screen: { kind: "settings-page" } })`);
    await app.until(`!!document.querySelector('.main.us-main, .us-root')`, 15_000);
    await sleep(500);
    // A browser tells a cancel a frame late: by then the next page slides in the same pane.
    const marks = await app.run(`(async () => {
      const page = (area) => __pill.go({ project: null, screen: { kind: "settings-page", area } });
      const frame = () => new Promise((r) => requestAnimationFrame(r));
      page("notifications");
      await frame(); await frame();
      page("models");
      const out = [];
      for (let i = 0; i < 4; i++) { await frame(); await new Promise((r) => setTimeout(r)); out.push({ marked: !!document.querySelector('.app.r27.phn > [data-tx-in]'), moving: document.getAnimations().some((a) => a.id === 'n9b' && a.playState === 'running') }); }
      return out;
    })()`);
    assert.ok(marks.some((m) => m.moving), `the second slides: ${J(marks)}`);
    assert.ok(marks.every((m) => m.marked === m.moving), `on its own ground for as long: ${J(marks)}`);
    await settled(app);
  } finally {
    await app.close();
  }
});

test("phone: a sheet opened right after Back stays open as the history lands; a move still closes it (Minor 1)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const tid = rows(app.hub, "thread").find((t) => t.project === project)?.id;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await sided(app);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(tid)} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th')`, 15_000);
    await sleep(500);
    await app.run(`(() => { const go = history.go.bind(history); history.go = (n) => void setTimeout(() => go(n), 900); window.__pops = 0; addEventListener('popstate', () => __pops++); return true; })()`);
    await app.run(`__pill.nav.back()`);
    const SHEET = `!!document.querySelector('.u-more-l')?.checkVisibility()`;
    await app.until(`!!document.querySelector('.app.r27.phn.side > .u-dock [data-tab=more], .app.r27.phn.side ~ .u-dock [data-tab=more], .u-dock [data-tab=more]')`, 3000);
    await app.run(`document.querySelector('.u-dock [data-tab=more]').click()`);
    await app.until(SHEET, 2000);
    assert.equal(await app.run(`__pops`), 0, "opened before the history landed");
    await app.until(`__pops > 0 && !location.hash.includes(${J(tid)})`, 4000);
    await sleep(500);
    assert.equal(await app.run(SHEET), true, "the landing closes nothing");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!(${SHEET})`, 3000);
  } finally {
    await app.close();
  }
});

test("phone: under the browser's own Forward the list, a root, shows no Back (Minor 2, #62368); the row under a finger and the one come back from are lit (M5)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  try {
    const project = made(cmd(app.hub, "project.create", { name: "Forward" }));
    const ids = [0, 1, 2].map((i) => made(cmd(app.hub, "thread.create", { project, title: `Lit ${i}`, harness: "claude-code" })));
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await sided(app);
    const ROW = `document.querySelector('.app.r27.phn > .col li[data-row-id="${ids[1]}"] > .row')`;
    await app.until(`!!${ROW}`, 15_000);
    await sleep(500);
    await app.run(RECORD);
    const bg = `getComputedStyle(${ROW}).backgroundColor`;
    const rest = await app.run(bg);
    const [x, y] = await app.run(`(() => { const r = ${ROW}.getBoundingClientRect(); return [r.left + 80, r.top + r.height / 2]; })()`);
    // A finger rests on it: lit before it is let go. Moved on: a scroll, and out.
    await touch("touchStart", x, y);
    await app.until(`'press' in ${ROW}.dataset`, 1000);
    const lit = await app.run(bg);
    assert.notEqual(lit, rest);
    await touch("touchMove", x, y + 40);
    await app.until(`!('press' in ${ROW}.dataset)`, 1000);
    await touch("touchEnd");
    await sleep(300);

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(ids[1])} } })`);
    await app.until(`!!document.querySelector('.app.r27.phn:not(.side) > .th') && ${CLEAN}.ok`, 15_000);
    await app.run(SLOW(0.05));
    await app.run(`__pill.nav.back()`);
    await app.until(`!!document.querySelector('.u-tx-ghost')`, 3000);
    assert.deepEqual([await app.run(`'txLeft' in ${ROW}.dataset`), await app.run(bg)], [true, lit], "the row come back from, in the same tint");
    await app.run(SLOW(1));
    await settled(app);
    assert.equal(await app.run(`'txLeft' in ${ROW}.dataset`), false);
    await app.until(`${bg} === ${J(rest)}`, 2000);

    // Whichever way it is pushed over: the list under the pane has no Back, as it had none before (#53300).
    for (const [how, act] of [["the browser's Forward", "history.forward()"], ["a press", `__pill.go(${J({ project, screen: { kind: "thread", id: ids[1] } })})`]]) {
      await app.until(`!location.hash.includes(${J(ids[1])}) && __pillRoute.canGoForwardHistory()`, 3000);
      assert.equal(await app.run(`__pillRoute.canGoBackHistory()`), false, "a root: nothing behind it (#62368)");
      const [was, ...frames] = await app.run(FRAMES(act, 900));
      const moving = frames.filter((f) => f.pane === "th" && Math.abs(f.left) > 1);
      assert.ok(moving.length > 0, `${how}: ${J(frames.slice(0, 5))}`);
      assert.ok(!was.back && moving.every((f) => !f.back), `${how}: ${J([was.back, ...new Set(moving.map((f) => f.back))])}`);
      await settled(app);
      await app.run(`__pill.nav.back()`);
      await sided(app);
      await settled(app);
    }
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------------ the dock, and a bare sheet (#58817)

/**
 * The phone's docks as seen now: the pane in front (how far aside, whether it is sliding in), the sheet going, and every
 * dock drawn, the live one (`live`) and any copy on a layer (`copies`), each by how far aside it stands.
 */
const DOCKS = `(() => {
  const app = document.querySelector('.app.r27.phn');
  const at = (e) => Math.round(e.getBoundingClientRect().left * 10) / 10;
  const drawn = (e) => e.checkVisibility({ visibilityProperty: true });
  const pane = [...app.querySelectorAll(':scope > :is(.main, .th)')].find(drawn);
  const sheet = document.querySelector('.u-tx-ghost.u-tx-pane');
  const live = [...app.querySelectorAll(':scope > .u-dock')].filter(drawn);
  return {
    pane: pane ? at(pane) : null, kind: pane?.className.split(' ')[0] ?? null, sliding: pane?.dataset.txIn != null, sheet: sheet ? at(sheet) : null,
    live: live.map(at), taps: live.map((e) => getComputedStyle(e).pointerEvents).join(),
    copies: [...document.querySelectorAll(':is(.u-tx-ghost, .u-tx-still, .u-tx-dock) .u-dock')].filter(drawn).map(at),
  };
})()`;
/** `act`, then the docks on every frame until its move is over. */
const RIDE = (act) => `(async () => {
  const out = [];
  ${act};
  const t0 = performance.now();
  for (;;) {
    await new Promise((done) => requestAnimationFrame(done));
    out.push(${DOCKS});
    const t = performance.now() - t0;
    if (t > 15000 || (t > 700 && !document.getAnimations().some((a) => a.id === 'n9b' && a.playState === 'running'))) return out;
  }
})()`;

test("phone: a dock only the screen in front has rides with it on every frame, pushed in or going Back, right to left too; one both have never moves (#58817 Minor 1)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const thread = { project, screen: { kind: "thread", id: rows(app.hub, "thread").find((t) => t.project === project).id } };
    const outcome = { project, screen: { kind: "outcome", id: rows(app.hub, "outcome").find((o) => o.project === project && !o.parent).id } };
    const wiki = { project, screen: { kind: "wiki", slug: "architecture" } };
    const go = (to) => `__pill.go(${J(to)})`;
    const at = (to) => app.until(`document.querySelector('.app.r27.phn')?.dataset.screen === __pillRoute.hashOf(${J(to)})`, 15_000);
    /** The dock's own place on a screen at rest. */
    const HOME = 12;
    for (const dir of ["ltr", "rtl"]) {
      const way = dir === "rtl" ? -1 : 1;
      await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
      for (const to of [wiki, outcome]) {
        const what = `${dir}, ${to.screen.kind}`;
        await app.run(`(${go({ project, screen: { kind: "none" } })}, true)`);
        await sided(app);
        await settled(app);
        await app.run(`(${go(thread)}, true)`);
        await at(thread);
        await settled(app);
        await sleep(400);
        assert.deepEqual((await app.run(DOCKS)).live, [], `${what}: a thread has no dock`);

        await app.run(RECORD);
        await app.run(SLOW(0.4));
        const pushed = await app.run(RIDE(go(to)));
        assert.ok(pushed.filter((f) => f.sliding && way * f.pane > 1).length > 3, `${what}: seen part way: ${J(pushed)}`);
        for (const f of pushed) {
          if (f.kind === "th") assert.deepEqual(f.live, [], `${what}: never up over the thread: ${J(f)}`);
          if (!f.sliding || !f.live.length) continue;
          assert.ok(Math.abs(f.live[0] - HOME - f.pane) <= 1, `${what}: in on its pane: ${J(f)}`);
          assert.equal(f.taps, "none", `${what}: out of reach on its way`);
        }
        assert.ok(pushed.filter((f) => f.sliding).every((f) => f.live.length === 1), `${what}: with it all the way: ${J(pushed)}`);
        await settled(app);
        assert.deepEqual([(await app.run(DOCKS)).live, (await app.run(DOCKS)).taps], [[HOME], "auto"], `${what}: home, and in reach`);
        const times = (await app.run(SEEN)).anims.filter((a) => /u-dock|u-tx-plate|\bmain\b/.test(a.on));
        assert.equal(times.length, 3, J(times));
        assert.equal(new Set(times.map((a) => `${a.kf} ${a.ms} ${a.fill}`)).size, 1, `${what}: one move, one time: ${J(times)}`);

        const back = await app.run(RIDE("__pill.nav.back()"));
        const going = back.filter((f) => f.sheet !== null);
        assert.ok(going.filter((f) => way * f.sheet > 1 && way * f.sheet < 389).length > 3, `${what}: seen part way: ${J(back)}`);
        for (const f of going) {
          assert.deepEqual([f.live.length, f.copies.length], [0, 1], `${what}: one dock, the sheet's: ${J(f)}`);
          assert.ok(Math.abs(f.copies[0] - HOME - f.sheet) <= 1, `${what}: out on it: ${J(f)}`);
        }
        await at(thread);
        await settled(app);
        assert.deepEqual([(await app.run(DOCKS)).live, (await app.run(DOCKS)).copies], [[], []]);

        // Back pressed part way in: the dock goes out from where it was, never first home.
        await sleep(300);
        await app.run(SLOW(0.1));
        await app.run(`(${go(to)}, true)`);
        await app.until(`(() => { const d = ${DOCKS}; return d.sliding && Math.abs(d.pane) < 260; })()`, 8000);
        const cut = await app.run(`(() => { const was = ${DOCKS}; __pill.nav.back(); return { was, now: ${DOCKS} }; })()`);
        assert.ok(cut.was.live.length === 1 && Math.abs(cut.was.pane) > 2, J(cut));
        await app.until(`document.querySelector('.u-tx-ghost.u-tx-pane') !== null`, 2000);
        const out = await app.run(DOCKS);
        assert.ok(out.sheet !== null && way * out.sheet >= way * cut.was.pane - 1, `${what}: from where it was: ${J({ cut, out })}`);
        assert.equal(out.live.length, 0, `${what}: the live one gone with its screen: ${J(out)}`);
        assert.ok(out.copies.length === 1 && Math.abs(out.copies[0] - HOME - out.sheet) <= 1, `${what}: the dock with it: ${J(out)}`);
        await app.run(SLOW(1));
        await at(thread);
        await settled(app);
      }

      // The list has the dock as an outcome has: one dock, in its place, on every frame of both moves.
      await app.run(`(${go({ project, screen: { kind: "none" } })}, true)`);
      await sided(app);
      await settled(app);
      await sleep(400);
      await app.run(SLOW(0.4));
      for (const act of [go(outcome), "__pill.nav.back()"]) {
        const seen = await app.run(RIDE(act));
        assert.ok(seen.some((f) => f.sliding || f.sheet !== null), J(seen));
        for (const f of seen) assert.deepEqual([f.live, f.copies], [[HOME], []], `${dir}, ${act}: ${J(f)}`);
        await settled(app);
      }
      await app.run(SLOW(1));
    }

    // Less motion: the dock is there with its screen, at once.
    await app.run(`(document.documentElement.dir = '', ${go(thread)}, true)`);
    await at(thread);
    await settled(app);
    await media(app, true);
    await sleep(200);
    const still = await app.run(RIDE(go(wiki)));
    for (const f of still) assert.ok(f.kind === "th" ? !f.live.length : f.pane === 0 && J(f.live) === J([HOME]) && !f.copies.length, J(f));
    assert.ok(await app.run(`${CLEAN}.ok`));
  } finally {
    await app.close();
  }
});

test("phone: a dock back late, the keyboard closing as its screen slides in, is on its page on every frame it is drawn, and rests in its place (#58817 polish)", { skip }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const thread = { project, screen: { kind: "thread", id: rows(app.hub, "thread").find((t) => t.project === project).id } };
    const wiki = { project, screen: { kind: "wiki", slug: "architecture" } };
    const at = (to) => app.until(`document.querySelector('.app.r27.phn')?.dataset.screen === __pillRoute.hashOf(${J(to)})`, 15_000);
    const HOME = 12;
    await app.run(RECORD);
    for (const dir of ["ltr", "rtl"]) {
      await app.run(`(document.documentElement.dir = ${J(dir)}, __pill.go(${J({ project, screen: { kind: "none" } })}), true)`);
      await sided(app);
      await settled(app);
      // At its own speed, then slowed: frames enough part way on a machine that draws few.
      for (const rate of [1, 0.2]) {
        for (const off of [0, 33, 120]) {
          const what = `${dir}, keyboard gone after ${off}ms, speed ${rate}`;
          await app.run(`(__pill.go(${J(thread)}), true)`);
          await at(thread);
          await settled(app);
          await sleep(300);
          await app.run(SLOW(rate));
          // The keyboard up as the native app says it, its closing said part way through the push (`viewport.ts`).
          await app.run(`(document.documentElement.dataset.uKb = 'native', true)`);
          await sleep(120);
          const seen = await app.run(RIDE(`setTimeout(() => delete document.documentElement.dataset.uKb, ${off}); __pill.go(${J(wiki)})`));
          for (const f of seen) {
            if (f.kind === "th") assert.deepEqual(f.live, [], `${what}: never up over the thread: ${J(f)}`);
            else if (f.live.length) assert.ok(Math.abs(f.live[0] - HOME - f.pane) <= 1, `${what}: on its page: ${J(f)}`);
          }
          if (rate < 1) assert.ok(seen.filter((f) => f.sliding && f.live.length && Math.abs(f.pane) > 1).length > 3, `${what}: on it part way, never only once it is home: ${J(seen)}`);
          await settled(app);
          const rest = await app.run(DOCKS);
          assert.deepEqual([rest.pane, rest.live, rest.taps], [0, [HOME], "auto"], `${what}: at rest in its place, and in reach`);
          await app.run(SLOW(1));
          await app.run(`(__pill.nav.back(), true)`);
          await at(thread);
          await settled(app);
        }
      }
    }
  } finally {
    await app.close();
  }
});

test("phone: Back with no picture of the screen left slides away a whole sheet: its ground, its lift and its dock, in Dark and Light, right to left too (#58817 Minor 3)", { skip }, async (t) => {
  const { readFileSync } = await import("node:fs");
  const ts = (await import("typescript")).default;
  const { openApp } = await import("./browser.mjs");
  const { rows } = await import("./deliverables-seed.mjs");
  // The app always gives a picture (`frameStill`): the engine itself (it imports nothing) is played on the live frame without one.
  const engine = ts.transpileModule(readFileSync(resolve(here, "../src/shell/spatialTransition.ts"), "utf8"), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
  const app = await phoneApp(t, openApp);
  try {
    const project = app.world.projects[0];
    const outcome = { project, screen: { kind: "outcome", id: rows(app.hub, "outcome").find((o) => o.project === project && !o.parent).id } };
    const lifts = {};
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`document.querySelector('.app.r27.phn')?.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!__pill.nav`, 30_000);
      for (const dir of ["ltr", "rtl"]) {
        await app.run(`(document.documentElement.dir = ${J(dir)}, __pill.go(${J(outcome)}), true)`);
        await app.until(`!!document.querySelector('.app.r27.phn > .main.s10e') && !!document.querySelector('.app.r27.phn > .u-dock')`, 15_000);
        await sleep(400);
        const got = await app.run(`(() => {
          const exports = {};
          ${engine}
          globalThis.__PILL_MOTION__ = true;
          const app = document.querySelector('.app.r27.phn');
          const box = (e) => { const r = e.getBoundingClientRect(); return [r.top, r.left, r.width, r.height].map(Math.round); };
          const dock = box(app.querySelector(':scope > .u-dock'));
          exports.playPhoneTransition('pop', app, {});
          const frame = document.querySelector('.u-tx-ghost.u-tx-pane > .u-tx-frame');
          const s = getComputedStyle(frame);
          const out = { box: box(frame), ground: s.backgroundColor, app: getComputedStyle(app).backgroundColor, lift: s.boxShadow, mode: frame.dataset.mode, named: ['id', 'data-screen', 'inert'].filter((a) => frame.hasAttribute(a)), dock, copy: box(frame.querySelector(':scope > .u-dock')), ink: [...document.querySelectorAll('.u-tx-frame > .u-dock, .app > .u-dock')].map((e) => getComputedStyle(e).backgroundColor) };
          exports.cancelPhoneTransition();
          out.left = document.querySelectorAll('.u-tx-ghost, .u-tx-scrim').length;
          return out;
        })()`);
        const what = `${mode}, ${dir}`;
        assert.deepEqual(got.box, [0, 0, 390, 844], `${what}: the size of the window`);
        assert.ok(/^rgb\(/.test(got.ground) && got.ground === got.app, `${what}: opaque, the app's own ground: ${J(got)}`);
        assert.notEqual(got.lift, "none", what);
        assert.equal(got.mode, mode);
        assert.deepEqual(got.named, []);
        assert.deepEqual(got.copy, got.dock, `${what}: the dock where it stood`);
        assert.equal(new Set(got.ink).size, 1, `${what}: in its own tone: ${J(got.ink)}`);
        assert.equal(got.left, 0);
        lifts[what] = got.lift;
      }
    }
    assert.notEqual(lifts["ink, ltr"], lifts["paper, ltr"], "each mode's own lift");
    assert.notEqual(lifts["ink, ltr"], lifts["ink, rtl"], "its light on the leading edge");
  } finally {
    await app.close();
  }
});
