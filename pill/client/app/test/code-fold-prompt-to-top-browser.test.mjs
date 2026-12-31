// Long code in a reply to a message sent from the composer: Prompt-to-Top (thread/promptAnchor.ts) holds the message at
// the top of the screen while the reply unfolds, and the code is cut, or left open, once as the reply ends
// (md/Words.tsx `foldCode`, `readBlocks`; thread/heldEnd.ts). A held screen is not one that follows the end, so what is
// on it is read as a reader's own place: lines past the cut in sight keep the block whole, with Show less.
//
//   - code right after a line of words, on a desktop: its later lines are in sight, so it stays open;
//   - the same after nine short paragraphs: only its first lines are in sight, so it is cut;
//   - a thread's first message, on a tall window: open;
//   - a phone, under a finger: on one 874 tall its lines are in sight down into the fade a cut would draw over them
//     (`CUT_FADE`), short of the cut itself: open; after nine short paragraphs: cut;
//   - Jump to latest pressed as the reply streams: followed again, so it is cut, the thread at its end.
//
// In every one but the last, the message sent stays within 2px of where it landed in every frame drawn, the reply's end
// included. A real hub, the stand-in node's reply to a real send (demo/seed.mjs `codeReply`), real input.
//
//   CHROME=/path/to/chrome node --test test/code-fold-prompt-to-top-browser.test.mjs
//
// With PLAYWRIGHT_DIR (as test/code-fold-end-browser.test.mjs) the first two are run in WebKit too.
// CODE_FOLD_SHOTS=<dir>: 48 and 200 lines right after a line of words, at 1440x900 in Ink and Paper, and 48 at 402x874
// under a finger, drawn as the reply has ended and again after Jump to latest, with what was drawn in shots.json.
// CODE_FOLD_DIST=<built app>: another build's app drawn there instead, held to nothing.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { openApp, ownThread } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const PW_DIR = process.env.PLAYWRIGHT_DIR;
const SHOTS = process.env.CODE_FOLD_SHOTS ? resolve(process.env.CODE_FOLD_SHOTS) : "";
const DIST = (SHOTS && process.env.CODE_FOLD_DIST) || "";

const DESKTOP = { width: 1440, height: 900 };
const TALL = { width: 1440, height: 1200 };
const PHONE = { width: 390, height: 844, finger: true };
/** A phone whose screen ends in the fade of a cut, about its middle (at 390x844 it ends a few pixels above the fade). */
const PHONE_FADE = { width: 402, height: 874, finger: true };

const MSGS = `document.querySelector('.th .msgs')`;
const JUMP = ".th .desk-dn";
/** The only code block in the thread: each case has a thread of its own, and nothing before the message holds code. */
const BLOCK = `document.querySelector('.th .msgs [data-markdown=root] [data-markdown=code-block]')`;
const LINES = `(${BLOCK}?.querySelector('pre code')?.textContent.replace(/\\n$/, '').split('\\n').length ?? 0)`;
const LIVE = `!!${BLOCK}?.closest('[data-markdown=root]').hasAttribute('data-streaming')`;
const RUNS = (id) => `['running', 'queued'].includes(__pill.the().row('thread', ${J(id)})?.state)`;
const STATE = `(() => {
  const s = ${MSGS}, t = s.getBoundingClientRect(), me = [...s.querySelectorAll(':scope > article.me')].pop(), b = ${BLOCK}, p = b?.querySelector(':scope > pre');
  return { me: me ? Math.round(me.getBoundingClientRect().top - t.top) : null, inset: Math.round(parseFloat(getComputedStyle(s).paddingTop)), anchor: s.dataset.anchor ?? null,
    top: Math.round(s.scrollTop), view: s.clientHeight, gap: Math.round(s.scrollHeight - s.scrollTop - s.clientHeight), jump: !!document.querySelector(${J(JUMP)}),
    lines: ${LINES}, live: ${LIVE}, cut: !!b?.hasAttribute('data-cut'), whole: !!b?.hasAttribute('data-whole'), says: b?.querySelector(':scope > .pz-more')?.textContent ?? null,
    preTop: p ? Math.round(p.getBoundingClientRect().top - t.top) : null, preH: p?.clientHeight ?? null };
})()`;
/**
 * Every frame as it is about to be drawn, from here until `FRAMES_OFF`: read in a resize watch, after the page's own
 * layout, so no layout is forced that the app did not make.
 */
const FRAMES_ON = `(() => {
  const box = document.createElement('div');
  box.style.cssText = 'position:fixed;left:0;top:0;height:1px;width:1px;opacity:0;pointer-events:none';
  document.body.append(box);
  const w = (window.__cfp = { on: true, frames: [] });
  new ResizeObserver(() => { if (w.on) w.frames.push(${STATE}); }).observe(box);
  let n = 0;
  const tick = () => { box.style.width = ((++n % 2) + 1) + 'px'; if (w.on) requestAnimationFrame(tick); else box.remove(); };
  requestAnimationFrame(tick);
  return true;
})()`;
const FRAMES = `window.__cfp.frames.slice()`;
const FRAMES_OFF = `(window.__cfp.on = false, true)`;

let app;
let member;
// The app outlives `before`: its launch takes a signal of the file's own, aborted by `after` (open-app-signal.test.mjs).
const stop = new AbortController();
before(async () => {
  app = await openApp({ ...DESKTOP, hover: true, room: 40, signal: stop.signal, ...(DIST ? { dist: resolve(DIST) } : {}) });
  await app.until(`!!__pill.the().status?.member`, 30_000);
  member = { kind: "member", member: await app.run(`__pill.the().status.member`) };
});
after(async () => {
  await app?.close();
  stop.abort();
});

/** A thread of its own, `earlier` with a few screens of words in it; open in `page` at its end. */
async function open(page, size, mode, title, earlier) {
  const { id } = await ownThread(app, title);
  if (earlier) {
    const text = Array.from({ length: 40 }, (_, i) => `Host ${i + 1} is on the old release, healthy, with room beside it for the new one.`).join("\n\n");
    const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", headers: { "content-type": "application/json" }, body: J({ thread: id, entries: [{ kind: "message", from: member, text: "Is every host ready?" }, { kind: "text", text }], every_ms: 5, chunk: 200 }) }).then((r) => r.json());
    assert.ok(said.ok, `say: ${J(said)}`);
  }
  await page.size(size, mode);
  await page.run(`(__pill.go({ project: null, screen: { kind: "thread", id: ${J(id)} } }), true)`);
  await page.until(`!!${MSGS} && location.hash.includes(${J(id)}) && !!document.querySelector('.th #msg')?.__api && !(${RUNS(id)})`, 30_000);
  if (earlier) await page.until(`(() => { const s = ${MSGS}; return !!s && s.textContent.includes('Host 40 ') && s.scrollHeight > s.clientHeight * 2 && s.scrollHeight - s.scrollTop - s.clientHeight <= 2; })()`, 30_000);
  // Opened: past the time a thread is held at its end whatever the reader does (`OPEN_MS`).
  await sleep(1_500);
  return id;
}

/** `lines` of code asked for from the composer, seen to land at the top of the screen; `ended` once its reply is all in. */
async function send(page, id, lines, long) {
  await page.type(`Show me ${lines} lines of code that roll out the release${long ? ", with the reasons first" : ""}`);
  await page.run(FRAMES_ON);
  await page.press(".th .sendc .snd");
  await page.until(`${LINES} > 1 && ${LIVE}`, 30_000);
  return {
    ended: async () => {
      await page.until(`${LINES} >= ${lines} && !(${LIVE}) && !(${RUNS(id)})`, 120_000);
      // Past the fold (the next frame), the live row gone, and the look that follows the turn's end.
      await sleep(1_500);
      const frames = await page.run(FRAMES);
      await page.run(FRAMES_OFF);
      return { left: await page.run(STATE), frames };
    },
  };
}

/** The message at the top of the screen, and in every frame from there on within 2px of where it landed. */
function still(frames) {
  const from = frames.findIndex((f) => f.anchor === "anchored" && f.me !== null && f.me >= 0 && f.me <= f.inset + 16);
  assert.ok(from >= 0, `sent: the message at the top of the screen: ${J(frames.slice(0, 3))}`);
  const tail = frames.slice(from);
  assert.ok(tail.some((f) => f.live) && tail.some((f) => !f.live && f.lines > 1), `drawn as the reply streamed and after its end: ${tail.length} frames`);
  const moved = tail.filter((f) => f.me === null || Math.abs(f.me - tail[0].me) > 2);
  assert.equal(moved.length, 0, `the message stays where it landed: ${J({ landed: tail[0], moved: moved.slice(0, 3) })}`);
}
const isOpen = (left) => assert.deepEqual([left.live, left.whole, left.cut, left.says], [false, true, false, "Show less"], `open, with Show less: ${J(left)}`);
const isCut = (left, lines) => assert.deepEqual([left.live, left.whole, left.cut, left.says], [false, false, true, `Show all ${lines} lines`], `cut: ${J(left)}`);

let n = 0;
const titled = () => `Roll out the release ${++n}`;

function desktop(page) {
  test("1440x900, 48 lines right after a line of words: open as the reply ends, the message still", async () => {
    const id = await open(page(), DESKTOP, "ink", titled(), true);
    const { left, frames } = await (await send(page(), id, 48, false)).ended();
    still(frames);
    isOpen(left);
  });

  test("1440x900, 48 lines after nine short paragraphs: cut as the reply ends, the message still", async () => {
    const id = await open(page(), DESKTOP, "ink", titled(), true);
    const { left, frames } = await (await send(page(), id, 48, true)).ended();
    still(frames);
    isCut(left, 48);
  });
}

describe("in Chrome", () => {
  let touched = false;
  const page = {
    run: (e) => app.run(e),
    until: (e, ms) => app.until(e, ms),
    size: async ({ width, height, finger = false }, mode) => {
      if (touched && !finger) await app.renew();
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      touched = finger;
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .app') && !!__pill.the().status?.member`, 30_000);
      assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), finger, "the pointer asked for");
    },
    type: async (text) => {
      await app.run(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
      await app.send("Input.insertText", { text });
      await app.until(`document.querySelector('.th #msg').textContent.includes(${J(text)})`, 5_000);
    },
    press: async (sel) => {
      const p = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      if (touched) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else {
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...p });
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
      }
    },
  };
  desktop(() => page);

  test("1440x1200, a thread's first message, 36 lines: open as the reply ends, the message still", async () => {
    const id = await open(page, TALL, "ink", titled(), false);
    const { left, frames } = await (await send(page, id, 36, false)).ended();
    still(frames);
    isOpen(left);
  });

  test("1440x900, Jump to latest pressed as the reply streams: cut as it ends, the thread at its end", async () => {
    const id = await open(page, DESKTOP, "ink", titled(), true);
    const sent = await send(page, id, 130, false);
    await page.until(`(() => { const s = ${STATE}; return s.anchor === 'parked' && s.jump; })()`, 60_000);
    await page.press(JUMP);
    const back = await page.until(`(() => { const s = ${STATE}; return s.gap <= 2 && !s.jump && !s.anchor && s; })()`, 10_000);
    assert.ok(back.live && back.lines < 125 && back.whole, `at the end mid-stream: ${J(back)}`);
    const { left } = await sent.ended();
    isCut(left, 130);
    assert.ok(left.gap <= 2 && !left.jump && !left.anchor, `at its end: ${J(left)}`);
  });

  test("402x874 under a finger, 48 lines, in sight down into a cut's fade: open as the reply ends, the message still", async () => {
    const id = await open(page, PHONE_FADE, "ink", titled(), true);
    const { left, frames } = await (await send(page, id, 48, false)).ended();
    still(frames);
    // The band itself: short of the cut (448px, board9a.css), within its fade's 56. Asked first: out of it, whether the
    // block is open says nothing of the fade, and the size above is what to look at.
    const seen = left.view - left.preTop;
    assert.ok(seen > 448 - 56 && seen <= 448, `the lines in sight end in the fade: ${seen}px of ${J(left)}`);
    isOpen(left);
  });

  test("390x844 under a finger, 48 lines after nine short paragraphs: cut as the reply ends, the message still", async () => {
    const id = await open(page, PHONE, "ink", titled(), true);
    const { left, frames } = await (await send(page, id, 48, true)).ended();
    still(frames);
    isCut(left, 48);
  });

  test("shots: 48 and 200 lines right after a line of words, in Ink and Paper", { skip: !SHOTS && "CODE_FOLD_SHOTS is not set" }, async () => {
    mkdirSync(SHOTS, { recursive: true });
    const shots = [];
    for (const [mode, theme] of [["ink", "dark"], ["paper", "light"]]) {
      for (const [what, size, lines] of [["desktop", DESKTOP, 48], ["desktop", DESKTOP, 200], ["phone", PHONE_FADE, 48]]) {
        const id = await open(page, size, mode, "Roll out the release", true);
        const { left, frames } = await (await send(page, id, lines, false)).ended();
        const shot = async (when, state) => {
          const file = `composer-send-${lines}-lines-${what}-${size.width}x${size.height}-${theme}-${when}.png`;
          await app.shot(join(SHOTS, file));
          shots.push({ file, ...state });
        };
        await shot("1-reply-ended", left);
        if (!DIST) still(frames), isOpen(left);
        else if (!left.jump) continue;
        await page.press(JUMP);
        const end = await page.until(`(() => { const s = ${STATE}; return s.gap <= 2 && !s.jump && s; })()`, 10_000);
        await sleep(600);
        await shot("2-after-jump-to-latest", end);
        if (!DIST) isOpen(end);
      }
    }
    writeFileSync(join(SHOTS, "shots.json"), J(shots, null, 2));
  });
});

describe("in WebKit", { skip: !PW_DIR && "PLAYWRIGHT_DIR is not set" }, () => {
  let browser;
  let page;
  before(async () => {
    const { webkit } = createRequire(join(resolve(PW_DIR), "package.json"))("playwright");
    browser = await webkit.launch();
    const p = await (await browser.newContext({ viewport: DESKTOP })).newPage();
    await p.addInitScript(() => void (globalThis.__PILL_TEST__ = true));
    page = {
      run: (e) => p.evaluate(e),
      until: async (e, ms = 10_000) => (await p.waitForFunction(e, null, { timeout: ms, polling: 50 })).jsonValue(),
      size: async ({ width, height }, mode) => {
        await p.setViewportSize({ width, height });
        await p.goto(`http://127.0.0.1:${app.port}/?mode=${mode}`);
        await page.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col') && !!__pill.the().status?.member`, 60_000);
      },
      type: async (text) => {
        await page.run(`(() => { const m = document.querySelector('.th #msg'); m.focus(); m.__api.focus(); return true; })()`);
        await p.keyboard.insertText(text);
        await page.until(`document.querySelector('.th #msg').textContent.includes(${J(text)})`, 5_000);
      },
      press: (sel) => p.locator(sel).first().click(),
    };
    console.log(`webkit ${browser.version()}`);
  });
  after(async () => {
    await browser?.close();
  });
  desktop(() => page);
});
