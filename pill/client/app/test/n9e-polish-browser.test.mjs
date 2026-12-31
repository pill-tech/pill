// Wave N9e in a real Chrome on a real hub: whatever is seen moving, the page under it is right and live at once, and
// nothing of a motion is left behind.
//
//   1. An ask answered: the next is open, whole and under the keys while the last one's picture still leaves; then no
//      picture, no animation. Undo opens it again.
//   2. The last one: All clear, alone in the Inbox. With less motion the same, and nothing moved.
//   3. A full-screen picture under a finger: a short pull springs back with nothing left on it; a long one closes it.
//      A picture zoomed in, and a pull that starts sideways, are not taken.
//      Drawn over an ask in the Deliverable Overlay the same, and the app behind it never moves.
//   4. A finger's drag that is a file's own (a model turned, a sheet filled down) pulls nothing.
//   5. A file with unsaved edits comes home, whole and in sight, before anything is asked of it; it goes once they are saved.
//   6. Caught as it springs back, it goes on from where it stands. Left another way part way through, nothing plays on.
//      A video's seek bar is its own drag too, though it is drawn in a shadow root; its picture still pulls, but never
//      while the video has the browser's full screen.
//      A picture pulled over an ask leaves its small one there empty until it is back, or has landed.
//   7. An Inbox its askers emptied never says All clear, however lately a key was pressed; nor does a Quick review.
//   8. A file from the Side Panel to Expanded, to Compare and back: the same mount all the way, nothing named or marked
//      after; so too where the browser has no view transitions.
//   9. A real press, a mouse's or a finger's, that comes while the file is still being carried there is not lost: it ends
//      the move, and is what was pressed. In the composer too: a mouse's puts the caret there, opens a chip, takes one off.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { showcaseFiles } from "../demo/deliverables-showcase.mjs";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const MOTION = `globalThis.__PILL_MOTION__ = true;`;

async function opened(t, { width = 1440, height = 900, finger = false, less = false, also = "", webgl = false } = {}) {
  const app = await openApp({ width, height, hover: !finger, quiet: true, webgl, signal: t.signal });
  try {
    return await ready(app, { finger, less, also });
  } catch (e) {
    await app.close();
    throw e;
  }
}
async function ready(app, { finger, less, also }) {
  if (finger) {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const m = (name, value) => ({ name, value });
    await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] });
  } else if (less) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  const seeded = JSON.parse(execFileSync(process.execPath, [join(here, "../demo/polish-review.mjs"), "--dir", dirname(app.hub)]).toString().trim().split("\n").at(-1));
  await app.send("Page.addScriptToEvaluateOnNewDocument", { source: MOTION + also });
  await app.send("Page.reload");
  await sleep(500);
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app.r27')`, 30_000);
  return Object.assign(app, { seeded });
}
const LEFT = `(() => ({ pictures: document.querySelectorAll('[data-u-leave]').length, running: document.getAnimations().filter((a) => a.id === 'n9e' && a.playState === 'running').length }))()`;
const SHOWN = `(document.querySelector('.main.akv[data-ask]')?.dataset.ask ?? null)`;
const PRIMARY = `document.querySelector('.main.akv .akb .btn.pri')`;
const press = async (app, sel) => {
  const b = await app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...b, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
};
const review = async (app) => {
  await app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "needs" } })`);
  await app.until(`!!document.querySelector('.main.akn .rq-go')`, 20_000);
  await app.run(`document.querySelector('.rq-go').click()`);
  await app.until(`!!${PRIMARY}`, 20_000);
  await sleep(700);
};

test("an ask answered hands over to the next, the last to All clear, and nothing is left behind", { timeout: 240_000 }, async (t) => {
  for (const less of [false, true]) {
    await t.test(less ? "with less motion" : "as it is", async (t) => {
      const app = await opened(t, { less });
      try {
        await review(app);
        const first = await app.run(SHOWN);
        await press(app, PRIMARY);
        await app.until(`${SHOWN} !== ${J(first)} && !!${PRIMARY}`, 10_000);
        // Its title has the keys, and it is where it will rest, though its picture may still be coming up.
        await app.until(`document.activeElement?.closest('.main.akv')?.dataset.ask === ${SHOWN}`, 3000);
        await app.until(`(() => { const l = ${LEFT}; return !l.pictures && !l.running; })()`, 4000);
        assert.ok(await app.run(`(() => { const a = document.querySelector('.akv-a > .akv-b'); const s = getComputedStyle(a); return s.translate === 'none' && s.opacity === '1' && !a.getAttribute('style'); })()`), "at rest, untouched");
        assert.equal(await app.run(`document.querySelectorAll('.main.akv').length`), 1);

        await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving]) button')].find((b) => /^Undo/.test(b.textContent.trim())).click()`);
        await app.until(`${SHOWN} === ${J(first)} && !!${PRIMARY}`, 15_000);

        await app.run(`(() => { window.__rows = 0; const look = () => { if (document.querySelector('.aclr, .main.akn') && document.querySelectorAll('.main.akn li[data-ask-id]').length) window.__rows++; requestAnimationFrame(look); }; look(); })()`);
        for (let i = 0; i < 4; i++) {
          const at = await app.run(SHOWN);
          await app.until(`!!${PRIMARY} && !${PRIMARY}.disabled`, 10_000);
          await sleep(600);
          await press(app, PRIMARY);
          await app.until(`${SHOWN} !== ${J(at)}`, 10_000);
        }
        await app.until(`document.querySelector('.main.akn .aclr .rq-done-h')?.textContent.trim() === 'All clear'`, 10_000);
        assert.deepEqual(await app.run(`[...document.querySelectorAll('.aclr .rq-done-t > li')].map((l) => l.textContent.trim())`), ["4 answered"]);
        await sleep(1700);
        assert.equal(await app.run(`window.__rows`), 0, "the ask just answered is never seen listed under All clear");
        assert.deepEqual(await app.run(LEFT), { pictures: 0, running: 0 });
        assert.equal(await app.run(`getComputedStyle(document.querySelector('.aclr-ln')).opacity`), "0", "the line is only on its way");
        assert.equal(await app.run(`[...document.querySelectorAll('.main.akn p.nil')].length`), 0);
      } finally {
        await app.close();
      }
    });
  }
});

const POSTER = `[...document.querySelectorAll('[data-deliverable]')].find((c) => c.querySelector('img'))`;
const thread = async (app) => {
  await app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "thread", id: ${J(app.seeded.poster)} } })`);
  await app.until(`${POSTER}?.querySelector('img')?.naturalWidth > 0`, 30_000);
  // At rest, all its agent says said: nothing moves in over the card meanwhile.
  await app.until(`/holds up from across a street/.test(document.querySelector('.th .msgs')?.innerText ?? '') && !document.querySelector('.th .live :is(.tk, .arun)')`, 120_000);
  await sleep(900);
};
const drag = async (app, points, ms = 260) => {
  const touch = (type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p[0], y: p[1], id: 1 }] : [] });
  await touch("touchStart", points[0]);
  for (const p of points.slice(1)) await sleep(ms / points.length), await touch("touchMove", p);
  await sleep(90);
  await touch("touchEnd");
};
const line = (x, y, dx, dy, n = 14) => Array.from({ length: n + 1 }, (_, i) => [x + (dx * i) / n, y + (dy * i) / n]);

test("a full-screen picture follows a finger, springs back from a short pull and goes with a long one", { timeout: 300_000 }, async (t) => {
  for (const [device, width, height, placed] of [["a phone", 390, 844, "mobile"], ["an iPad upright", 834, 1194, "fullpage"]]) await t.test(device, async (t) => {
  const app = await opened(t, { width, height, finger: true });
  try {
    await thread(app);
    // The icons of the screen as it is: what is seen behind the file has them no larger.
    const icons = (root) => `[...(${root}?.querySelectorAll('svg') ?? [])].filter((s) => s.getClientRects().length && !s.closest('.wmk, [data-deliverable]')).map((s) => [Math.round(s.getBoundingClientRect().width), s.closest('[class]:not(svg)')?.className ?? '']).sort((a, b) => b[0] - a[0])`;
    const own = await app.run(icons("document.querySelector('.app.r27')"));
    // Scrolled up from the end, to the very top where the thread is short: it is found there again.
    await app.run(`${POSTER}.scrollIntoView({ block: 'center' })`);
    await sleep(700);
    const cardTop = () => app.run(`Math.round([...document.querySelectorAll('.app.r27:not(.pull-cover) > .th [data-deliverable]')].find((c) => c.querySelector('img')).getBoundingClientRect().top)`);
    const top = await cardTop();
    await app.run(`${POSTER}.querySelector('img').click()`);
    const OPEN = `!!document.querySelector('.dlv[data-placement=${placed}] .dla-stage:not([data-wait]) .dla-img')`;
    await app.until(OPEN, 20_000);
    await sleep(700);
    const styled = `(() => { const d = document.querySelector('.dlv[data-placement=${placed}]'); return { translate: d.style.translate, scale: d.style.scale, clip: d.style.clipPath, pull: !!document.querySelector('[data-pull]'), room: !!document.querySelector('.pull-room') }; })()`;
    const bare = { translate: "", scale: "", clip: "", pull: false, room: false };

    await drag(app, line(200, 360, 0, 70));
    await sleep(900);
    assert.ok(await app.run(OPEN), "still open");
    assert.deepEqual(await app.run(styled), bare);
    // The finger moved the file, never the picture inside it as well: it is fitted still, and can be pulled again.
    assert.equal(await app.run(`!!document.querySelector('.dla-viewport[data-fitted]')`), true);

    await drag(app, line(120, 360, 120, 40));
    await sleep(500);
    assert.ok(await app.run(OPEN), "sideways is not a pull");
    assert.deepEqual(await app.run(styled), bare);

    // Part way: what is seen behind it is the thread as it is drawn, its styles with it, and the picture comes alone.
    const touch = (type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p[0], y: p[1], id: 1 }] : [] });
    await touch("touchStart", [200, 320]);
    for (const p of line(200, 320, 0, 160).slice(1)) await touch("touchMove", p);
    await sleep(120);
    const under = await app.run(`(() => { const u = document.querySelector('.pull-under'); const big = ${icons("u")}; const card = u?.querySelector('[data-deliverable] img')?.getBoundingClientRect(); return { there: !!u, inPane: !!u?.closest('.main'), icons: big.length, biggest: big[0] ?? [0], card: !!card && card.width > 20, bars: getComputedStyle(document.querySelector('.dla-tools')).opacity }; })()`);
    assert.ok(under.there && !under.inPane && under.card, J(under));
    assert.ok(under.icons > 3 && under.biggest[0] <= own[0][0] + 1 && own[0][0] < 60, `its icons at their own size: ${J({ under, own: own.slice(0, 3) })}`);
    assert.equal(under.bars, "0", "the picture's tools stay behind");
    await touch("touchMove", [200, 322]);
    await sleep(120);
    await touch("touchEnd");
    await sleep(700);
    assert.ok(await app.run(OPEN), "pushed back: still open");

    await drag(app, line(200, 320, -20, 300));
    await app.until(`!!document.querySelector('.app.r27 > .th') && !document.querySelector('.dlv[data-placement=${placed}]')`, 5000);
    await sleep(900);
    assert.equal(await app.run(`document.querySelectorAll('.pull-under, .pull-cover, .pull-room, [data-pull]').length`), 0);
    assert.equal(await app.run(`location.hash.includes('/t/')`), true, "back on its thread");

    assert.ok(Math.abs((await cardTop()) - top) <= 2, `the card where it was: ${J({ top, now: await cardTop() })}`);

    // Close on an iPad takes it into the same card; a phone's slides, as ever.
    if (placed === "fullpage") {
      await app.run(`${POSTER}.querySelector('img').click()`);
      await app.until(OPEN, 20_000);
      await sleep(700);
      await app.run(`(() => { window.__landed = 0; new MutationObserver(() => { if (document.querySelector('.dlv-page[data-pull]')) window.__landed++; }).observe(document.documentElement, { subtree: true, attributes: true, attributeFilter: ['data-pull'] }); document.querySelector('section.dlv .dlv-bar .dlv-close').click(); })()`);
      await app.until(`!!document.querySelector('.app.r27 > .th') && !document.querySelector('.dlv[data-placement=${placed}]')`, 5000);
      await sleep(900);
      assert.ok(await app.run(`window.__landed > 0`), "Close lands it in its card");
      assert.equal(await app.run(`document.querySelectorAll('.pull-under, .pull-cover, .pull-room, [data-pull]').length`), 0);
      assert.ok(Math.abs((await cardTop()) - top) <= 2, `the card where it was, after Back: ${J({ top, now: await cardTop() })}`);

      // Back again while it is still on its way, by Close and then by the browser's: one screen back, never two.
      for (const again of [`document.querySelector('section.dlv .dlv-bar .dlv-close')?.click()`, `history.back()`]) {
        await app.run(`${POSTER}.querySelector('img').click()`);
        await app.until(OPEN, 20_000);
        await sleep(700);
        // Both in the page, the second on the very frame the first is seen going: a slow machine never comes too late.
        const midway = await app.run(`(async () => { document.querySelector('section.dlv .dlv-bar .dlv-close').click(); for (let i = 0; i < 120; i++) { if (document.querySelector('.dlv-page[data-pull]')) { ${again}; return true; } await new Promise((r) => requestAnimationFrame(r)); } return false; })()`);
        assert.equal(midway, true, "pressed again on its way");
        await sleep(1800);
        assert.equal(await app.run(`location.hash.includes(${J(app.seeded.poster)}) && !!document.querySelector('.app.r27 > .th')`), true, `one screen back, not two: ${await app.run(`location.hash`)}`);
        assert.equal(await app.run(`document.querySelectorAll('.pull-under, .pull-cover, .pull-room, [data-pull]').length`), 0);
      }
    }
  } finally {
    await app.close();
  }
  });
});

test("a file goes between the Side Panel, Expanded and Compare as one mount, with nothing left named", { timeout: 300_000 }, async (t) => {
  for (const [how, also] of [["with view transitions", ""], ["without them", "delete Document.prototype.startViewTransition;"]]) {
    await t.test(how, async (t) => {
      const app = await opened(t, { also });
      try {
        assert.equal(await app.run(`typeof document.startViewTransition`), also ? "undefined" : "function");
        await thread(app);
        await app.run(`${POSTER}.querySelector('img').click()`);
        const at = (p) => `!!document.querySelector('section.dlv[data-placement=${p}] .dla-stage:not([data-wait])')`;
        await app.until(at("panel"), 20_000);
        await sleep(500);
        await app.run(`(document.querySelector('section.dlv[data-placement=panel]').__same = true)`);
        const button = (re) => `[...document.querySelectorAll('section.dlv .dlv-bar button')].find((b) => ${re}.test(b.getAttribute('aria-label') ?? b.title ?? ''))`;
        const step = async (re, to) => {
          await app.run(`${button(re)}.click()`);
          await app.until(at(to), 10_000);
          // Over: its length is a moment's, but a machine with no graphics chip draws it slowly.
          await app.until(`!document.documentElement.hasAttribute('data-morph')`, 10_000);
          await sleep(500);
          assert.equal(await app.run(`document.querySelector('section.dlv[data-placement=${to}]').__same`), true, `${to}: the same mount`);
          assert.deepEqual(await app.run(`({ marked: document.documentElement.hasAttribute('data-morph'), named: [...document.querySelectorAll('*')].filter((e) => e.style?.viewTransitionName).length })`), { marked: false, named: 0 }, to);
        };
        await step(/^Expand/, "fullpage");
        await step(/^Compare/, "compare");
        await step(/^Compare/, "fullpage");
        await step(/^Show beside/, "panel");
      } finally {
        await app.close();
      }
    });
  }
});

/** What each press the browser itself made came down on, heard before the app hears it: `<html>` while a move holds the page. */
const HEARD = `window.__came = []; window.addEventListener('pointerdown', (e) => e.isTrusted && window.__came.push({ held: e.target === document.documentElement, during: document.documentElement.dataset.morph ?? null }), true);`;
/** Long enough that a slow machine's press is still during it: only how long it is differs from a person's. */
const SLOW = `(() => { const s = document.createElement('style'); s.textContent = 'html[data-morph]::view-transition-group(*),html[data-morph]::view-transition-old(*),html[data-morph]::view-transition-new(*){animation-duration:6s !important}'; document.head.append(s); return true; })()`;

test("a real press while a file is carried ends the move and is what was pressed", { timeout: 480_000 }, async (t) => {
  // Beside the thread where it has 900px, which of the iPads the largest on its side has; on the others a file opens Expanded.
  for (const [how, width, height, finger, beside] of [["a mouse", 1440, 900, false, true], ["a finger on a large iPad on its side", 1366, 1024, true, true], ["a finger on an iPad on its side", 1194, 834, true, false], ["a finger on an iPad upright", 834, 1194, true, false]]) {
    await t.test(how, async (t) => {
      const app = await opened(t, { width, height, finger, also: HEARD });
      try {
        await thread(app);
        await app.run(SLOW);
        const CLOSE = `document.querySelector('section.dlv .dlv-bar .dlv-close')`;
        // Never the small one in the thread's own card.
        const VIEW = `document.querySelector('section.dlv:not([data-placement=inline]) .dlv-canvas[data-side=main] .dla-viewport')`;
        const button = (re) => `[...document.querySelectorAll('section.dlv .dlv-bar button')].find((b) => ${re}.test(b.getAttribute('aria-label') ?? b.title ?? ''))`;
        const placed = (p) => `!!document.querySelector('section.dlv[data-placement=${p}] .dla-stage:not([data-wait])')`;
        const middle = (sel) => app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        const mouse = (type, p) => app.send("Input.dispatchMouseEvent", { type, ...p, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
        const pressed = async (sel) => {
          const p = await middle(sel);
          if (finger) return void (await touchTo(app, "touchStart", [p.x, p.y]), await sleep(40), await touchTo(app, "touchEnd"));
          for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await mouse(type, p);
        };
        /** Part way there: the pictures of the page are moving over it. */
        const during = async (move) => {
          await app.until(`${placed(move.split("-")[1])} && document.documentElement.dataset.morph === ${J(move)} && document.getAnimations().some((a) => a.effect?.pseudoElement?.startsWith('::view-transition') && a.playState === 'running')`, 10_000);
          await sleep(120);
        };
        const came = () => app.run(`window.__came.at(-1)`);
        const over = async () => {
          await app.until(`!document.documentElement.hasAttribute('data-morph')`, 20_000);
          assert.equal(await app.run(`[...document.querySelectorAll('*')].filter((e) => e.style?.viewTransitionName).length`), 0, "nothing left named");
        };
        const panel = async () => {
          // Back from Expanded draws the thread again: the file beside it, or the card to open it from, is there in a moment.
          await app.until(`${placed("panel")} || ${POSTER}?.querySelector('img')?.naturalWidth > 0`, 20_000);
          if (!(await app.run(placed("panel")))) await app.run(`${POSTER}.querySelector('img').click()`);
          await app.until(placed("panel"), 20_000);
          await over();
          await sleep(500);
        };
        const gone = `!document.querySelector('section.dlv[data-placement=fullpage]')`;

        if (!beside) {
          // To Compare and back, and away, each pressed before the last has landed.
          await app.run(`${POSTER}.querySelector('img').click()`);
          await app.until(placed("fullpage"), 20_000);
          await over();
          await sleep(500);
          await pressed(button(/^Compare/));
          await during("fullpage-compare");
          await pressed(button(/^Compare/));
          await app.until(placed("fullpage"), 3000);
          assert.deepEqual(await came(), { held: true, during: "fullpage-compare" });
          await during("compare-fullpage");
          await pressed(CLOSE);
          await app.until(gone, 3000);
          assert.deepEqual(await came(), { held: true, during: "compare-fullpage" });
          return await over();
        }

        // Expanded, and Back at once: three times over, as it was lost three times of three.
        for (let i = 0; i < 3; i++) {
          await panel();
          await pressed(button(/^Expand/));
          await during("panel-fullpage");
          await pressed(CLOSE);
          await app.until(gone, 3000);
          assert.deepEqual(await came(), { held: true, during: "panel-fullpage" }, "it came while the page was held");
        }

        // To Compare and back, and beside again, each pressed before the last has landed; then the picture itself.
        await panel();
        await pressed(button(/^Expand/));
        await during("panel-fullpage");
        await pressed(button(/^Compare/));
        await app.until(placed("compare"), 3000);
        assert.deepEqual(await came(), { held: true, during: "panel-fullpage" });
        await during("fullpage-compare");
        await pressed(button(/^Compare/));
        await app.until(placed("fullpage"), 3000);
        assert.deepEqual(await came(), { held: true, during: "fullpage-compare" });
        await during("compare-fullpage");
        await pressed(button(/^Show beside/));
        await app.until(placed("panel"), 3000);
        assert.deepEqual(await came(), { held: true, during: "compare-fullpage" });
        await during("fullpage-panel");
        await pressed(VIEW);
        await app.until(placed("fullpage"), 3000);
        assert.deepEqual(await came(), { held: true, during: "fullpage-panel" }, "the picture beside, pressed, is Expanded");

        if (!finger) {
          // Each of its events once, on what is there; the keys go with it, as with any press.
          await during("panel-fullpage");
          await app.run(`(() => { window.__got = []; for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) document.addEventListener(type, (e) => window.__got.push(type + (${VIEW}.contains(e.target) ? '' : ' elsewhere')), true); return true; })()`);
          await pressed(VIEW);
          await sleep(300);
          assert.deepEqual(await app.run(`window.__got`), ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]);
          assert.equal(await app.run(`document.activeElement === ${VIEW}`), true, "it has the keys");
          await over();

          // Slid off Back before it is let go: nothing was pressed.
          await pressed(button(/^Show beside/));
          await panel();
          await pressed(button(/^Expand/));
          await during("panel-fullpage");
          const p = await middle(CLOSE);
          await mouse("mouseMoved", p);
          await mouse("mousePressed", p);
          const off = { x: p.x + 300, y: p.y + 300 };
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...off, button: "left", buttons: 1 });
          await mouse("mouseReleased", off);
          await sleep(500);
          assert.deepEqual(await came(), { held: true, during: "panel-fullpage" });
          assert.equal(await app.run(placed("fullpage")), true, "still Expanded");
          await over();

          // The composer, there again beside the file: the caret goes where it is pressed, and what is typed goes there.
          const FIELD = `document.querySelector('.th #msg')`;
          const CHIP = `${FIELD}.querySelector('.ich[data-type=quote]')`;
          /** Beside the thread again from Expanded, and part way there, with the composer drawn. */
          const landing = async () => {
            if (!(await app.run(placed("fullpage")))) {
              await pressed(button(/^Expand/));
              await app.until(placed("fullpage"), 10_000);
              await over();
            }
            await sleep(500);
            await pressed(button(/^Show beside/));
            await during("fullpage-panel");
            await app.until(`!!${CHIP}?.getClientRects().length && ${FIELD}.value.includes('one')`, 4000);
          };
          await pressed(button(/^Show beside/));
          await panel();
          await app.run(`(${FIELD}.__api.insertQuote('Carried by the wind'), ${FIELD}.__api.insertText('one two'), true)`);
          await landing();
          const gap = await app.run(`(() => { const n = [...${FIELD}.childNodes].find((n) => n.nodeType === 3 && n.data.includes('one two')); const at = n.data.indexOf(' two'); const r = document.createRange(); r.setStart(n, at); r.setEnd(n, at + 1); const b = r.getBoundingClientRect(); return { x: b.left + 1, y: b.top + b.height / 2 }; })()`);
          for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await mouse(type, gap);
          assert.deepEqual(await came(), { held: true, during: "fullpage-panel" });
          assert.equal(await app.run(`document.activeElement === ${FIELD}`), true, "the composer has the keys");
          const key = { key: "s", code: "KeyS", windowsVirtualKeyCode: 83 };
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "s", ...key });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...key });
          await app.until(`${FIELD}.value.includes('ones two')`, 3000);
          await over();

          // A chip in it, which cancels `pointerdown` to leave the caret be: a press opens it, and one on its × takes it off.
          await landing();
          await pressed(`${CHIP}.querySelector('.icht')`);
          await app.until(`document.querySelector('.icq-pop .nec .ctq')?.textContent === 'Carried by the wind'`, 3000);
          assert.deepEqual(await came(), { held: true, during: "fullpage-panel" });
          await app.run(`([...document.querySelectorAll('.icq-pop .nec button')].find((b) => b.textContent.trim() === 'Cancel').click(), true)`);
          await app.until(`!document.querySelector('.icq-pop')`, 3000);
          await over();
          await landing();
          await pressed(`${CHIP}.querySelector('.icx')`);
          await app.until(`!${CHIP}`, 3000);
          assert.deepEqual(await came(), { held: true, during: "fullpage-panel" });
          assert.equal(await app.run(`${FIELD}.value.trim()`), "ones two", "the words stay");
        }
        await over();
      } finally {
        await app.close();
      }
    });
  }

  // A phone's file slides in with no picture of the page over it: a press is the page's own all the way.
  await t.test("a finger on a phone", async (t) => {
    const app = await opened(t, { width: 390, height: 844, finger: true, also: HEARD });
    try {
      await thread(app);
      await app.run(`${POSTER}.scrollIntoView({ block: 'center' })`);
      await sleep(700);
      await app.run(`${POSTER}.querySelector('img').click()`);
      await app.until(`!!document.querySelector('section.dlv[data-placement=mobile]')`, 10_000);
      await touchTo(app, "touchStart", [195, 420]);
      await touchTo(app, "touchEnd");
      assert.deepEqual(await app.run(`window.__came.at(-1)`), { held: false, during: null });
      await app.until(`!!document.querySelector('section.dlv[data-placement=mobile] .dla-stage:not([data-wait]) .dla-img')`, 20_000);
      await sleep(700);
      const p = await app.run(`(() => { const r = document.querySelector('section.dlv .dlv-bar .dlv-close').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      await touchTo(app, "touchStart", p);
      await touchTo(app, "touchEnd");
      await app.until(`!document.querySelector('section.dlv[data-placement=mobile]')`, 5000);
    } finally {
      await app.close();
    }
  });
});

// ------------------------------------------------------------------------------------------------ whose hand it was

const REVIEW = join(here, "../demo/polish-review.mjs");
const openAsks = (app) => rows(app.hub, "ask").filter((a) => a.state === "open" && a.project === app.seeded.project);
/** Taken back by whoever asked: nothing the member did. */
const takenBack = (app, a) => cmd(app.hub, "ask.withdraw", { ask: a.id, note: "" }, a.thread);
const listed = (app, n) => app.until(`document.querySelectorAll('.main.akn .akrl > li[data-ask-id]').length === ${n}`, 15_000);
const inbox = (app) => app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "needs" } })`);
/** Whether All clear, or an ask's picture leaving, was drawn at any moment from here on. */
const WATCH = `(() => { window.__cleared = 0; window.__leaving = 0; const look = () => { if (document.querySelector('.aclr')) window.__cleared++; if (document.querySelector('[data-u-leave=handoff]')) window.__leaving++; requestAnimationFrame(look); }; look(); return true; })()`;

test("an Inbox emptied by its askers never says All clear; the last ask answered on its row does", { timeout: 240_000 }, async (t) => {
  const app = await opened(t);
  try {
    await inbox(app);
    await listed(app, 4);
    const asks = openAsks(app);
    for (const a of asks.slice(1)) takenBack(app, a);
    await listed(app, 1);
    await app.run(WATCH);
    // A press of the member's, on nothing, just before the last one goes.
    await press(app, `document.querySelector('.main.akn h1')`);
    takenBack(app, asks[0]);
    await app.until(`document.querySelector('.main.akn p.nil')?.textContent.trim() === 'Nothing here'`, 10_000);
    await sleep(1200);
    assert.equal(await app.run(`window.__cleared`), 0, "nothing was cleared here");
    assert.equal(await app.run(`!!document.querySelector('.rq-go')`), false);

    execFileSync(process.execPath, [REVIEW, "--dir", dirname(app.hub), "--asks"], { stdio: "ignore" });
    await listed(app, 4);
    for (const a of openAsks(app).slice(1)) takenBack(app, a);
    await listed(app, 1);
    const TICK = `document.querySelector('.main.akn .akrl > li[data-ask-id] > .apr')`;
    await app.until(`!!${TICK}`, 10_000);
    await sleep(700);
    await press(app, TICK);
    await app.until(`document.querySelector('.main.akn .aclr .rq-done-h')?.textContent.trim() === 'All clear'`, 10_000);
    assert.equal(await app.run(`!!document.querySelector('.rq-go')`), false, "no Quick review beside All clear");
    await app.until(`/All clear/.test(document.querySelector('[data-announcer=polite]')?.textContent ?? '')`, 3000);
  } finally {
    await app.close();
  }
});

test("a Quick review whose last ask is taken back is complete, and says no All clear", { timeout: 240_000 }, async (t) => {
  const app = await opened(t);
  try {
    await inbox(app);
    await listed(app, 4);
    for (const a of openAsks(app).slice(1)) takenBack(app, a);
    await listed(app, 1);
    await app.run(`document.querySelector('.rq-go').click()`);
    await app.until(`!!${PRIMARY}`, 20_000);
    await sleep(700);
    await app.run(WATCH);
    await press(app, `document.querySelector('.main.akv .akv-b')`);
    takenBack(app, openAsks(app)[0]);
    await app.until(`document.querySelector('.main.akn .rq-done .rq-done-h')?.textContent.trim() === 'Quick review complete'`, 15_000);
    await sleep(900);
    assert.deepEqual(await app.run(`({ cleared: window.__cleared, leaving: window.__leaving })`), { cleared: 0, leaving: 0 });
  } finally {
    await app.close();
  }
});

const DONE = `document.querySelector('.main.akn .rq-done-h')?.textContent.trim()`;
const TOKENS = `[...document.querySelectorAll('.main.akn .rq-done-t > li')].map((l) => l.textContent.trim())`;
/** The ask's own Snooze, in its header beside the list; and a Quick review's, on its bar. The first time either offers. */
const HEADER = `document.querySelector('.main.akv .akv-acts .akv-sz')`;
const BAR = `document.querySelector('.main.akv .rq-snz')`;
/** Everything the page animates by this wave's own hand has ended (All clear breathes out for over a second). */
const atRest = (app) => app.until(`(() => { const l = ${LEFT}; return !l.pictures && !l.running; })()`, 5000);
/** `under`: the last snooze's toast stands over it, in the corner where the title's actions end their row: opened from the
 *  keyboard then, as it is reached while the toast is up (as test/inbox-split.test.mjs does). Pressed anywhere else. */
const snoozeBy = async (app, B, { under = false } = {}) => {
  await app.until(`!!${B}`, 15_000);
  await sleep(700);
  const at = await app.run(`(() => { const b = ${B}, r = b.getBoundingClientRect(), e = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { clear: b.contains(e), toast: !!e?.closest('.u-toast-item') }; })()`);
  assert.deepEqual(at, { clear: !under, toast: under }, "what stands over Snooze");
  if (under) {
    await app.run(`(${B}.focus(), true)`);
    const enter = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", text: "\r", ...enter });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...enter });
  } else await press(app, B);
  await app.until(`!!document.querySelector('.snz .mi')`, 5000);
  await sleep(250);
  await app.run(`[...document.querySelectorAll('.snz .mi')].find((x) => !/Unsnooze/.test(x.textContent)).click()`);
};

test("in a Quick review at 1440 the ask stands alone, its one Snooze the bar's: counted, handed over, and All clear after the last", { timeout: 240_000 }, async (t) => {
  const app = await opened(t);
  try {
    // Two threads: the poster's one ask, and one of the plan's three.
    await inbox(app);
    await listed(app, 4);
    const asks = openAsks(app);
    const plan = asks.filter((a) => a.thread === app.seeded.plan);
    for (const a of plan.slice(1)) takenBack(app, a);
    await listed(app, 2);
    await app.run(`document.querySelector('.rq-go').click()`);
    await app.until(`!!${PRIMARY} && !!document.querySelector('.main.akv[data-review-queue]')`, 20_000);
    // The list steps aside for a review (`App.tsx`), and the header's Snooze is only for an ask beside it.
    assert.deepEqual(await app.run(`({ list: !!document.querySelector('.main.akn'), header: !!${HEADER}, bar: !!${BAR} })`), { list: false, header: false, bar: true });
    await app.run(WATCH);
    const first = await app.run(SHOWN);
    await snoozeBy(app, BAR);
    await app.until(`${SHOWN} !== null && ${SHOWN} !== ${J(first)} && !!document.querySelector('.main.akv[data-review-queue]')`, 10_000);
    assert.ok(await app.run(`window.__leaving`) > 0, "the ask snoozed is seen leaving");
    await app.until(`!document.querySelector('[data-u-leave]')`, 4000);
    await snoozeBy(app, BAR);
    await app.until(`!!${DONE}`, 10_000);
    assert.equal(await app.run(DONE), "All clear", "the member's own doing, never Quick review complete");
    assert.deepEqual(await app.run(TOKENS), ["2 snoozed"]);
    await atRest(app);
    assert.equal(await app.run(DONE), "All clear", "and it stays");
    assert.equal(await app.run(`!!document.querySelector('.main.akv')`), false);
  } finally {
    await app.close();
  }
});

test("outside a review the header's Snooze hands over to the next ask, and the last to All clear", { timeout: 240_000 }, async (t) => {
  const app = await opened(t);
  try {
    await inbox(app);
    await listed(app, 4);
    for (const a of openAsks(app).filter((x) => x.thread === app.seeded.plan).slice(1)) takenBack(app, a);
    await listed(app, 2);
    await app.run(`document.querySelector('.main.akn li[data-ask-id] > .ar').click()`);
    await app.until(`!!${PRIMARY}`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.main.akv[data-review-queue]')`), false);
    await app.run(WATCH);
    const first = await app.run(SHOWN);
    await snoozeBy(app, HEADER);
    await app.until(`${SHOWN} !== null && ${SHOWN} !== ${J(first)}`, 10_000);
    assert.ok(await app.run(`window.__leaving`) > 0, "handed over, not cut");
    await app.until(`!document.querySelector('[data-u-leave]')`, 4000);
    await snoozeBy(app, HEADER, { under: true });
    await app.until(`document.querySelector('.main.akn .aclr .rq-done-h')?.textContent.trim() === 'All clear'`, 10_000);
    await atRest(app);
    assert.equal(await app.run(`document.querySelector('.main.akn .aclr .rq-done-h')?.textContent.trim()`), "All clear", "and it stays");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------------------------------------ whose drag it is

const touchTo = (app, type, p) => app.send("Input.dispatchTouchEvent", { type, touchPoints: p ? [{ x: p[0], y: p[1], id: 1 }] : [] });
/** Counts the times a pull began, from here on. */
const COUNT = `(() => { window.__pulls = 0; new MutationObserver((l) => { for (const m of l) if (m.target.hasAttribute('data-pull')) window.__pulls++; }).observe(document.documentElement, { subtree: true, attributes: true, attributeFilter: ['data-pull'] }); return true; })()`;
/** A finger down the middle of the video by touches the page makes itself, each one it could cancel; let go where it came down. */
const FINGER = `(async () => {
  const v = document.querySelector('section.dlv:not([data-placement=inline]) .dla-media video');
  const r = v.getBoundingClientRect();
  const x = r.left + r.width / 2, y = r.top + r.height / 3;
  const touch = (type, dy) => {
    const at = new Touch({ identifier: 7, target: v, clientX: x, clientY: y + dy });
    const on = type === 'touchend' ? [] : [at];
    v.dispatchEvent(new TouchEvent(type, { bubbles: true, composed: true, cancelable: true, touches: on, targetTouches: on, changedTouches: [at] }));
  };
  touch('touchstart', 0);
  for (const dy of [20, 60, 120, 60, 20, 0]) { await new Promise((r) => setTimeout(r, 30)); touch('touchmove', dy); }
  await new Promise((r) => setTimeout(r, 120));
  touch('touchend', 0);
  return true;
})()`;
const mid = (app, sel) => app.run(`(() => { const r = ${sel}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
const MAIN = `section.dlv:not([data-placement=inline])`;
const fileOf = async (app, key) => {
  const f = (await showcaseFiles()).find((x) => x.key === key);
  const id = registerKept(app.hub, { project: app.seeded.project, thread: app.seeded.poster, name: f.name, mime: f.mime, bytes: f.revisions[0].bytes });
  await sleep(500);
  await app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
  return id;
};
const DEVICES = [["a phone", 390, 844], ["an iPad upright", 834, 1194]];

test("a finger turning a model, or filling a sheet down, never pulls the file away", { timeout: 300_000 }, async (t) => {
  for (const [device, width, height] of DEVICES) await t.test(`a model on ${device}`, async (t) => {
    const app = await opened(t, { width, height, finger: true, webgl: true });
    try {
      await fileOf(app, "glb");
      const HOST = `document.querySelector('${MAIN} .dla-3d-host')`;
      await app.until(`!!${HOST}?.querySelector('canvas') && !${HOST}.querySelector('.dla-wait')`, 40_000);
      await sleep(600);
      await app.run(COUNT);
      const [x, y] = await mid(app, HOST);
      await drag(app, line(x, y - 100, 0, 320));
      await sleep(700);
      assert.equal(await app.run(`window.__pulls`), 0);
      assert.equal(await app.run(`!!${HOST}`), true, "still open");
    } finally {
      await app.close();
    }
  });
  await t.test("a sheet's fill handle on an iPad", async (t) => {
    const app = await opened(t, { width: 834, height: 1194, finger: true });
    try {
      await fileOf(app, "xlsx");
      const CELL = `document.querySelector('${MAIN} td[data-cell="2:2"]')`;
      await app.until(`!!${CELL}`, 40_000);
      await sleep(900);
      const at = await mid(app, CELL);
      await touchTo(app, "touchStart", at);
      await touchTo(app, "touchEnd");
      const HANDLE = `document.querySelector('${MAIN} .dlv-fill-handle')`;
      await app.until(`!!${HANDLE}`, 10_000);
      await sleep(300);
      await app.run(COUNT);
      const [x, y] = await mid(app, HANDLE);
      await touchTo(app, "touchStart", [x, y]);
      for (const p of line(x, y, 0, 220).slice(1)) await sleep(16), await touchTo(app, "touchMove", p);
      await sleep(150);
      assert.ok(await app.run(`document.querySelectorAll('${MAIN} td.is-fill-preview').length`) > 1, "the drag is the sheet's");
      await touchTo(app, "touchEnd");
      await sleep(500);
      assert.equal(await app.run(`window.__pulls`), 0);
      assert.equal(await app.run(`!!${CELL}`), true, "still open");
    } finally {
      await app.close();
    }
  });
});

test("a finger on a video's seek bar, or in full screen, never pulls the video away; one on its picture does", { timeout: 300_000 }, async (t) => {
  for (const [device, width, height] of DEVICES) await t.test(device, async (t) => {
    const app = await opened(t, { width, height, finger: true });
    try {
      await fileOf(app, "mp4");
      const SKIN = `document.querySelector('${MAIN} video-skin')?.shadowRoot`;
      await app.until(`!!${SKIN}?.querySelector('media-time-slider') && document.querySelector('${MAIN} .dla-media video')?.readyState >= 1`, 40_000);
      // Started, then held: its bar is up and stays.
      await app.run(`(async () => { const v = document.querySelector('${MAIN} .dla-media video'); v.muted = true; await v.play(); await new Promise((r) => setTimeout(r, 400)); v.pause(); return true; })()`);
      await app.until(`!!${SKIN}.querySelector('.video-controls-content[data-visible]')`, 10_000);
      await sleep(600);
      const bar = await app.run(`(() => { const r = ${SKIN}.querySelector('media-time-slider').getBoundingClientRect(); return [r.left + r.width * 0.7, r.top + r.height / 2]; })()`);
      const under = await app.run(`(() => { const e = ${SKIN}.elementFromPoint(${bar[0]}, ${bar[1]}); return { bar: !!e?.closest('media-time-slider'), role: !!e?.closest('[role=slider]') }; })()`);
      assert.deepEqual(under, { bar: true, role: false }, "on the bar, and not on its thumb");
      await app.run(COUNT);
      await drag(app, line(bar[0], bar[1], 0, Math.min(320, height - bar[1] - 4)));
      await sleep(700);
      assert.equal(await app.run(`window.__pulls`), 0, "the drag is the player's");
      assert.equal(await app.run(`!!${SKIN}`), true, "still open");
      // In the browser's full screen the page is out of sight: a finger down the video leaves it as it is. Chrome's own
      // touches there can't be cancelled, and none of those begins a pull anyway: these can, as anywhere else.
      await app.run(FINGER);
      await sleep(900);
      assert.ok(await app.run(`window.__pulls > 0 && !!${SKIN}`), "out of full screen the same finger begins one, and it springs back");
      await app.run(`(window.__pulls = 0, true)`);
      assert.equal(await app.run(`${SKIN}.querySelector('media-container').requestFullscreen().then(() => true, String)`, { userGesture: true }), true, "in full screen");
      await sleep(600);
      await app.run(FINGER);
      await sleep(700);
      assert.deepEqual(await app.run(`({ pulls: window.__pulls, full: !!document.fullscreenElement, open: !!${SKIN} })`), { pulls: 0, full: true, open: true });
      await app.run(`document.exitFullscreen().then(() => true)`);
      await app.until(`!document.fullscreenElement`, 5000);
      await sleep(600);
      // Its picture is no control: a finger there takes the video away, as it does a picture.
      const [x, y] = await mid(app, `document.querySelector('${MAIN} .dla-media video')`);
      await drag(app, line(x, y - 40, 0, 320));
      await app.until(`window.__pulls > 0 && !${SKIN}`, 5000);
    } finally {
      await app.close();
    }
  });
});

test("a file over an ask is pulled away in its overlay, and the app behind it never moves", { timeout: 300_000 }, async (t) => {
  for (const [device, width, height] of DEVICES) await t.test(device, async (t) => {
    const app = await opened(t, { width, height, finger: true });
    try {
      const NAME = "release-notes.md";
      const TITLE = "Approve the release notes";
      const att = uploadKept(app.hub, NAME, "text/markdown", Buffer.from("# Release notes\n\nShips Friday at ten.\n", "utf8"));
      // By the member, on the thread: the file is the member's upload, never carried to it.
      cmd(app.hub, "ask.raise", { thread: app.seeded.plan, title: TITLE, blocking: false, context: "The notes go out with the release on Friday.", attachments: [{ kind: "file", at: `pill-att://${att}`, title: NAME, media_type: "text/markdown" }], parts: [{ kind: "approve", action: "Publish the notes", does: "Publishes them.", where: "the site", undo: "Take them down" }] });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE).id;
      await app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      const FILE = `[...document.querySelectorAll('.main.akv .lge li button.ln')].find((b) => b.textContent.trim() === ${J(NAME)})`;
      await app.until(`!!${FILE}`, 20_000);
      await sleep(700);
      const boxes = `(() => { const b = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map(Math.round); }; const o = document.querySelector('.dlo'); return { pane: b(document.querySelector('.main.akv')), ask: b(document.querySelector('.akv-a')), dlo: b(o), how: o && getComputedStyle(o).position, z: o && getComputedStyle(o).zIndex }; })()`;
      const OPEN = `/Ships Friday/.test(document.querySelector('.dlo')?.textContent ?? '')`;
      await app.run(`${FILE}.click()`);
      await app.until(OPEN, 20_000);
      await sleep(700);
      const rest = await app.run(boxes);
      assert.equal(rest.how, "fixed");
      const [x, y] = [width / 2, height * 0.45];
      await touchTo(app, "touchStart", [x, y]);
      for (const p of line(x, y, 0, 100).slice(1)) await sleep(12), await touchTo(app, "touchMove", p);
      await sleep(150);
      assert.equal(await app.run(`!!document.querySelector('.dlo[data-pull]')`), true, "in the hand");
      assert.deepEqual(await app.run(boxes), rest, "the overlay stands where it stood, and so does what is behind it");
      assert.ok(await app.run(`document.querySelector('.dlo section.dlv').getBoundingClientRect().top`) > 40, "the file alone has come with the finger");
      await sleep(120);
      await touchTo(app, "touchEnd");
      await sleep(900);
      assert.equal(await app.run(OPEN), true, "a short pull springs back");
      assert.deepEqual(await app.run(boxes), rest);
      await drag(app, line(x, y, 0, 300));
      await app.until(`!document.querySelector('.dlo')`, 5000);
      await sleep(500);
      assert.deepEqual(await app.run(`({ left: document.querySelectorAll('[data-pull], .pull-room, [inert].main').length, ask: document.querySelector('.main.akv[data-ask]')?.dataset.ask })`), { left: 0, ask });
    } finally {
      await app.close();
    }
  });
});

test("a picture over an ask leaves its small one empty while it is in the hand, and there again after", { timeout: 300_000 }, async (t) => {
  const art = (await showcaseFiles()).find((x) => x.key === "png");
  for (const [device, width, height] of DEVICES) await t.test(device, async (t) => {
    const app = await opened(t, { width, height, finger: true });
    try {
      const TITLE = "Approve the key art";
      const att = uploadKept(app.hub, art.name, art.mime, art.revisions[0].bytes);
      // By the member, on the thread: the file is the member's upload, never carried to it.
      cmd(app.hub, "ask.raise", { thread: app.seeded.plan, title: TITLE, blocking: false, context: "The art goes out with the release on Friday.", attachments: [{ kind: "file", at: `pill-att://${att}`, title: art.name, media_type: art.mime }], parts: [{ kind: "approve", action: "Use the art", does: "Uses it.", where: "the site", undo: "Take it down" }] });
      const ask = rows(app.hub, "ask").find((a) => a.title === TITLE).id;
      await app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
      const SEAT = `document.querySelector('.main.akv .lge-pic img')`;
      await app.until(`${SEAT}?.naturalWidth > 0`, 20_000);
      await sleep(700);
      const seat = `(() => { const e = ${SEAT}; return { seen: getComputedStyle(e).opacity, own: e.style.opacity }; })()`;
      // Focused as a press focuses it: what opened it is where it goes back to.
      await app.run(`(() => { const b = ${SEAT}.closest('button'); b.focus(); b.click(); return true; })()`);
      const OPEN = `!!document.querySelector('.dlo .dla-stage:not([data-wait]) .dla-img')`;
      await app.until(OPEN, 20_000);
      await sleep(900);
      assert.deepEqual(await app.run(seat), { seen: "1", own: "" }, "untouched until it is pulled");
      const [x, y] = await mid(app, `document.querySelector('.dlo .dla-img')`);
      await touchTo(app, "touchStart", [x, y]);
      for (const p of line(x, y, 0, 100).slice(1)) await sleep(12), await touchTo(app, "touchMove", p);
      await sleep(150);
      assert.equal(await app.run(`!!document.querySelector('.dlo[data-pull=alone]')`), true, "in the hand");
      assert.equal((await app.run(seat)).seen, "0", "never seen twice");
      await touchTo(app, "touchEnd");
      await sleep(900);
      assert.equal(await app.run(OPEN), true, "a short pull springs back");
      assert.deepEqual(await app.run(seat), { seen: "1", own: "" });
      await drag(app, line(x, y, 0, 300));
      await app.until(`!document.querySelector('.dlo')`, 5000);
      await sleep(500);
      assert.deepEqual(await app.run(seat), { seen: "1", own: "" }, "landed: it is there, and nothing left on it");
      assert.equal(await app.run(`document.querySelectorAll('[data-pull], .pull-room').length`), 0);
    } finally {
      await app.close();
    }
  });
});

// ------------------------------------------------------------------------------------------------ what it is asked, and when

/** Every upload the page sends from here on is refused by the hub, until `__refuse` is off. */
const REFUSE = `(() => {
  window.__refuse = true;
  const P = Worker.prototype;
  const post = P.postMessage;
  const walk = (o, seen, d) => {
    if (!o || typeof o !== "object" || d > 8 || seen.has(o) || ArrayBuffer.isView(o) || o instanceof ArrayBuffer || o instanceof Blob) return;
    seen.add(o);
    for (const k of Object.keys(o)) o[k] === "attachment.upload" ? (o[k] = "attachment.upload_refused") : walk(o[k], seen, d + 1);
  };
  P.postMessage = function (m, ...rest) {
    if (window.__refuse) walk(m, new WeakSet(), 0);
    return post.call(this, m, ...rest);
  };
  window.__asked = [];
  window.confirm = (words) => {
    const d = document.querySelector('${MAIN}');
    const r = d.getBoundingClientRect();
    window.__asked.push({ words, top: Math.round(r.top), opacity: getComputedStyle(d).opacity, pull: !!document.querySelector('[data-pull], .pull-room, .pull-under, .pull-cover') });
    return false;
  };
  return true;
})()`;

test("a file with unsaved edits is home, whole and in sight, before it is asked about; saved, it goes", { timeout: 300_000 }, async (t) => {
  for (const [device, width, height] of DEVICES) await t.test(device, async (t) => {
    const app = await opened(t, { width, height, finger: true });
    try {
      await thread(app);
      const BRIEF = `[...document.querySelectorAll('.th [data-deliverable]')].find((c) => /Launch brief/.test(c.textContent) || /Launch brief/.test(c.getAttribute('aria-label') ?? ''))`;
      const id = await app.run(`${BRIEF}.dataset.deliverable`);
      await app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
      const EDIT = `[...document.querySelectorAll('${MAIN} button')].find((b) => (b.getAttribute('aria-label') || b.textContent.trim()) === 'Edit' && !b.disabled)`;
      await app.until(`!!${EDIT}`, 30_000);
      await sleep(700);
      await app.run(REFUSE);
      await app.run(`${EDIT}.click()`);
      const FIELD = `document.querySelector('${MAIN} .dla-ed-text')`;
      await app.until(`!!${FIELD}`, 10_000);
      await app.run(`(() => { const f = ${FIELD}; f.focus(); f.setSelectionRange(0, 0); return true; })()`);
      await app.send("Input.insertText", { text: "Kept words. " });
      await app.until(`!!document.querySelector('${MAIN} .dlv-save.is-error')`, 15_000);
      await app.run(`(document.activeElement.blur(), getSelection().removeAllRanges(), true)`);
      const top = await app.run(`Math.round(document.querySelector('${MAIN}').getBoundingClientRect().top)`);
      const [x, y] = await mid(app, `document.querySelector('${MAIN} > .dlv-bar')`);
      await drag(app, line(x, y, 0, 320));
      await app.until(`window.__asked.length > 0`, 8000);
      await sleep(800);
      const asked = await app.run(`window.__asked`);
      assert.equal(asked.length, 1, J(asked));
      assert.deepEqual({ top: asked[0].top, opacity: asked[0].opacity, pull: asked[0].pull }, { top, opacity: "1", pull: false }, "asked of a file in sight, at rest");
      assert.ok(await app.run(`${FIELD}?.value.startsWith('Kept words. ')`), "kept open, its words in it");
      assert.equal(await app.run(`document.querySelectorAll('[data-pull], .pull-room, .pull-under, .pull-cover').length`), 0);

      // The hub takes it now: the same pull saves it, asks nothing, and goes.
      await app.run(`(window.__refuse = false, true)`);
      await drag(app, line(x, y, 0, 320));
      await app.until(`!!document.querySelector('.app.r27 > .th') && !document.querySelector('.dlv-page')`, 15_000);
      assert.equal(await app.run(`window.__asked.length`), 1, "asked no more");
      await sleep(1600);
      assert.equal(await app.run(`document.querySelectorAll('[data-pull], .pull-room, .pull-under, .pull-cover').length`), 0);
    } finally {
      await app.close();
    }
  });
});

test("caught as it springs back it goes on from there; left another way part way through, nothing plays on", { timeout: 300_000 }, async (t) => {
  const app = await opened(t, { width: 834, height: 1194, finger: true });
  try {
    await thread(app);
    await app.run(`${POSTER}.scrollIntoView({ block: 'center' })`);
    await sleep(700);
    const OPEN = `!!document.querySelector('.dlv[data-placement=fullpage] .dla-stage:not([data-wait]) .dla-img')`;
    const open = async () => {
      await app.run(`${POSTER}.querySelector('img').click()`);
      await app.until(OPEN, 20_000);
      await sleep(700);
    };
    await open();
    await app.send("Animation.enable");
    const rate = (r) => app.send("Animation.setPlaybackRate", { playbackRate: r });
    const Y = `parseFloat((getComputedStyle(document.querySelector('.dlv[data-placement=fullpage]')).translate.split(' ')[1] ?? '0'))`;
    const RUNS = `document.getAnimations().filter((a) => a.id === 'n9e').length`;

    // A short pull, let go; its way home slowed down so a machine of any speed catches it there.
    await touchTo(app, "touchStart", [400, 400]);
    for (const p of line(400, 400, 0, 118).slice(1)) await sleep(12), await touchTo(app, "touchMove", p);
    // The card it came from is empty while it is in the hand.
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.pull-under [data-deliverable] img')).opacity`), "0");
    await sleep(120);
    await rate(0.02);
    await touchTo(app, "touchEnd");
    await app.until(`${RUNS} > 0`, 3000);
    await sleep(400);
    const before = await app.run(Y);
    assert.ok(before > 20 && before < 140, `on its way: ${before}`);
    await touchTo(app, "touchStart", [420, 500]);
    await app.until(`${RUNS} === 0`, 3000);
    const at = await app.run(Y);
    assert.ok(Math.abs(at - before) < 8, `it stops where it is: ${J({ before, at })}`);
    await rate(1);
    await touchTo(app, "touchMove", [420, 503]);
    await sleep(120);
    assert.ok(Math.abs((await app.run(Y)) - at - 3) < 4, `and goes on from there: ${J({ at, now: await app.run(Y) })}`);
    for (const p of line(420, 503, 0, 180).slice(1)) await sleep(12), await touchTo(app, "touchMove", p);
    await sleep(90);
    await touchTo(app, "touchEnd");
    await app.until(`!!document.querySelector('.app.r27 > .th') && !document.querySelector('.dlv-page')`, 5000);
    await sleep(1600);
    assert.equal(await app.run(`document.querySelectorAll('.pull-under, .pull-cover, .pull-room, [data-pull]').length`), 0);

    // Landing, slowed; the browser's Back meanwhile: its moves end with it, whatever holds the file next.
    await open();
    await rate(0.02);
    await app.run(`document.querySelector('section.dlv .dlv-bar .dlv-close').click()`);
    await app.until(`${RUNS} > 0`, 3000);
    await app.run(`history.back()`);
    await app.until(`!!document.querySelector('.app.r27 > .th') && !document.querySelector('.dlv-page')`, 5000);
    assert.equal(await app.run(RUNS), 0, "nothing plays on");
    await rate(1);
  } finally {
    await app.close();
  }
});

test("of two files pinned to an ask, the one expanded is the one carried", { timeout: 240_000 }, async (t) => {
  const app = await opened(t);
  try {
    const TITLE = "Sign off the poster and the brief";
    cmd(app.hub, "ask.raise", { title: TITLE, blocking: false, context: "Both go to the printer and the team once they are final.", parts: [{ kind: "approve", action: "Sign off both", does: "Marks both final.", where: "Northwind", undo: "Reopen them" }] }, app.seeded.poster);
    const ask = rows(app.hub, "ask").find((a) => a.title === TITLE).id;
    const files = rows(app.hub, "deliverable").filter((d) => /^(Northwind poster|Launch brief)/.test(d.name));
    assert.equal(files.length, 2);
    cmd(app.hub, "deliverable.pin", { ask, deliverables: files.map((d) => ({ deliverable: d.id, revision: d.head_revision })) });
    await app.run(`__pill.go({ project: ${J(app.seeded.project)}, screen: { kind: "needs", ask: ${J(ask)} } })`);
    const FRAMES = `[...document.querySelectorAll('.main.akv .akp-file')]`;
    const EXPAND = `[...(${FRAMES}[1]?.querySelectorAll('.dlv-bar button') ?? [])].find((b) => /^Expand/.test(b.getAttribute('aria-label') ?? b.title ?? ''))`;
    await app.until(`${FRAMES}.length === 2 && !!${EXPAND}`, 30_000);
    await sleep(900);
    const named = await app.run(`(async () => { ${EXPAND}.click(); for (let i = 0; i < 400; i++) { const at = ${FRAMES}.findIndex((f) => f.querySelector('section.dlv')?.style.viewTransitionName === 'dlv-file'); if (at >= 0) return at; await new Promise((r) => setTimeout(r, 2)); } return -1; })()`);
    assert.equal(named, 1);
    await app.until(`!document.documentElement.hasAttribute('data-morph')`, 10_000);
    assert.equal(await app.run(`${FRAMES}[1].dataset.placement`), "fullpage");
    assert.equal(await app.run(`[...document.querySelectorAll('*')].filter((e) => e.style?.viewTransitionName).length`), 0);
  } finally {
    await app.close();
  }
});
