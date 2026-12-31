// A long list of models scrolled in a real browser (settings/virtualList.tsx in test/fixtures/model-lists-lab): the row being
// read moves with the scroll and by nothing else, met from below, with a row kept drawn over it, and up to the first; and a
// short list grown long under the reader leaves them where they were. In Chrome, whose scroll takes a write under a finger too,
// and in WebKit, every iPhone and iPad's, where one would stop a fling.
//
//   CHROME=/path/to/chrome node --test test/model-lists-browser.test.mjs
//   PLAYWRIGHT_DIR=<folder> BROWSER=webkit node --test test/model-lists-browser.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { freePort } from "./browser.mjs";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const J = JSON.stringify;
let server, base, browser;
before(async () => {
  const port = await freePort();
  server = await createServer({ configFile: false, root: APP, logLevel: "error", appType: "spa", optimizeDeps: { entries: ["test/fixtures/model-lists-lab/main.tsx"] }, resolve: { alias: SYNC_ALIAS }, server: { port, strictPort: true, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } }, plugins: [solid()], css: { postcss: { plugins: [] } } });
  await server.listen();
  base = `http://127.0.0.1:${port}/test/fixtures/model-lists-lab/index.html`;
  browser = await launchBrowser();
});
after(async () => {
  await browser?.close();
  await server?.close();
});

/** What the page is asked. */
const KIT = () => {
  const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
  const two = async () => (await frame(), await frame());
  const pane = document.querySelector(".main");
  const rows = () => [...document.querySelectorAll("li[data-model]")];
  const on = () => rows().map((e) => [e.dataset.model, e.getBoundingClientRect()]).filter(([, b]) => b.bottom > 0 && b.top < innerHeight);
  const bare = () => Math.max(0, ...[...document.querySelectorAll(".acx-vpad")].map((e) => e.getBoundingClientRect()).map((b) => Math.min(b.bottom, innerHeight) - Math.max(b.top, 0)));
  /** Scrolled `by` a step, `steps` of them or to either end: how far a row on screen ever moved by more than the scroll, and what was bare. */
  const scroll = async (by, steps = 1e4) => {
    const said = { steps: 0, jump: 0, at: 0, bare: 0, wrote: 0, rows: 0 };
    for (; said.steps < steps; said.steps++) {
      const was = pane.scrollTop;
      const tops = new Map(on().map(([k, b]) => [k, b.top]));
      pane.scrollTop = was + by;
      const to = pane.scrollTop;
      if (to === was) break;
      await two();
      // None of the rows there before is there still: the page went somewhere else altogether.
      const both = on().filter(([k]) => tops.has(k));
      const off = both.length || Math.abs(by) >= innerHeight / 2 || !tops.size ? Math.max(0, ...both.map(([k, b]) => Math.abs(tops.get(k) - (to - was) - b.top))) : 1e6;
      if (off > said.jump) Object.assign(said, { jump: off, at: to });
      said.bare = Math.max(said.bare, bare());
      said.wrote = Math.max(said.wrote, Math.abs(pane.scrollTop - to));
      said.rows = Math.max(said.rows, rows().length);
    }
    return said;
  };
  const to = async (part) => ((pane.scrollTop = Math.round(pane.scrollHeight * part)), await two(), await two());
  const first = () => on().map(([k, b]) => [k, Math.round(b.top * 10) / 10])[0] ?? null;
  const touch = (type, on = document.querySelector("li")) => on.dispatchEvent(Object.assign(new Event(type, { bubbles: true }), { touches: type === "touchstart" ? [1] : [] }));
  /** Until the scroll has stood still for a while: longer than the list waits before it gives back what it held. */
  const settled = async () => {
    for (let [was, since] = [pane.scrollTop, performance.now()], end = since + 15_000; performance.now() < Math.min(end, since + 700); await frame()) if (pane.scrollTop !== was) [was, since] = [pane.scrollTop, performance.now()];
  };
  window.__k = { settled, touch, frame, two, pane, rows, on, bare, scroll, to, first };
};
async function open(query, run, finger = false) {
  const ctx = await browser.newContext({ viewport: { width: 1000, height: 878 }, hasTouch: finger });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  try {
    await page.goto(`${base}?${new URLSearchParams(query)}`);
    await page.waitForFunction(() => !!globalThis.__lab && document.querySelectorAll("li[data-model]").length > 5, null, { timeout: 45_000 });
    await page.evaluate(KIT);
    // WebKit's touch emulation leaves `maxTouchPoints` at 0: the first touch says it.
    if (finger) await page.evaluate(() => (__k.touch("touchstart"), __k.touch("touchend")));
    const got = await run(page);
    assert.deepEqual(errors, []);
    return got;
  } finally {
    await ctx.close();
  }
}
/** The wheel turned `times` by `by`, as a hand does: 24 notches, or six flicks (Chrome loses its place to those alone). */
const wheel = async (page, by, times = 24, ms = 40) => {
  for (let i = 0; i < times; i++) await page.mouse.wheel(0, by), await new Promise((r) => setTimeout(r, ms));
};
const told = (t, what, got) => t.diagnostic(`${BROWSER} ${what}: ${J(got)}`);
const still = (got, what) => assert.ok(got.jump < 1.5 && got.bare <= 0 && got.rows <= 47, `${what}: ${J(got)}`);
const HEIGHTS = ["mixed", "grouped"];

test("read on with a row kept drawn over the screen, its editor open or the keyboard in it, no row jumps", async (t) => {
  const all = [];
  for (const heights of HEIGHTS)
    for (const by of ["editor", "keyboard"])
      for (const way of [60, -60]) {
        const got = await open({ heights }, (page) =>
          page.evaluate(async ([by, way]) => {
            await __k.to(0.6);
            const [key] = __k.on()[4];
            if (by === "editor") {
              __lab.keep(key);
              await new Promise((r) => setTimeout(r, 500));
            } else document.querySelector(`[data-model="${key}"] button`).focus({ preventScroll: true });
            return { ...(await __k.scroll(way, 72)), kept: !!document.querySelector(`[data-model="${key}"]`), focus: by === "editor" || !!document.activeElement.closest(`[data-model="${key}"]`) };
          }, [by, way]),
        );
        told(t, `${heights}, ${by}, ${way} a step`, got);
        all.push([got, `${heights}, ${by}, ${way}`]);
      }
  for (const [got, said] of all) {
    still(got, said);
    assert.ok(got.kept && got.focus, `${said}: ${J(got)}`);
  }
});

// WebKit takes a row out of the page to move it, and the keyboard with it, which on a phone closes.
test("the page leaps over a row with the keyboard in it, and back, and past it: it keeps the keyboard all the way", async (t) => {
  for (const heights of HEIGHTS) {
    const got = await open({ heights }, (page) =>
      page.evaluate(async () => {
        await __k.to(0.5);
        await new Promise((r) => setTimeout(r, 500));
        const row = document.querySelector(`[data-model="${__k.on()[4][0]}"]`), said = { lost: 0, order: true, kept: true, looks: 0 };
        row.querySelector("button").focus({ preventScroll: true });
        row.addEventListener("focusout", () => said.lost++);
        const look = async () => {
          await __k.two();
          const at = __k.rows().map((e) => Number(e.dataset.model.slice(1)));
          said.order &&= at.every((n, i) => !i || n > at[i - 1]);
          said.kept &&= row.isConnected && row.contains(document.activeElement);
          said.looks++;
        };
        const from = __k.pane.scrollTop;
        for (const by of [9000, -9000, 9000, 0, 1300, 0, -1300, 0, 700, -700]) (__k.pane.scrollTop = from + by), await look();
        for (const [at, by] of [[4000, -240], [-4000, 240], [4000, -700], [-4000, 700]]) {
          __k.pane.scrollTop = from + at;
          await look();
          for (let i = 0; i < 8000 / Math.abs(by); i++) (__k.pane.scrollTop += by), await look();
        }
        return said;
      }),
    );
    told(t, `${heights}, leapt over`, got);
    assert.deepEqual([got.lost, got.order, got.kept], [0, true, true], J(got));
  }
});

// By real clicks, keys and wheel: a scroll written to by a script hides what the browser does of its own to one it runs.
test("a row's switch clicked, Home, End and the wheel go all the way, and the switch keeps the keyboard", async (t) => {
  const all = [];
  for (const heights of ["even", ...(BROWSER === "chromium" ? ["mixed"] : [])])
    await open({ heights }, async (page) => {
      for (const [what, act] of [["Home", (p) => p.keyboard.press("Home")], ["End", (p) => p.keyboard.press("End")], ["wheel up", (p) => wheel(p, -120)], ["wheel down", (p) => wheel(p, 120)], ["flicked up", (p) => wheel(p, -480, 6, 60)], ["flicked down", (p) => wheel(p, 480, 6, 60)]])
        for (let i = 0; i < 4; i++) {
          const at = await page.evaluate(async () => {
            await __k.to(0.5);
            await __k.settled();
            const b = __k.on()[5][1];
            window.__on = document.querySelector(`[data-model="${__k.on()[5][0]}"] button`);
            const c = __on.getBoundingClientRect();
            return { x: c.x + c.width / 2, y: c.y + c.height / 2, top: b.top };
          });
          await page.mouse.click(at.x, at.y);
          await page.evaluate(() => {
            // Safari on a Mac gives a button clicked no focus.
            window.__clicked = document.activeElement === __on;
            if (!__clicked) __on.focus({ preventScroll: true });
            window.__lost = 0;
            __on.addEventListener("focusout", () => __lost++);
          });
          await act(page);
          const got = await page.evaluate(async (was) => {
            await __k.settled();
            const p = __k.pane;
            return { top: p.scrollTop, left: Math.round(p.scrollHeight - p.clientHeight - p.scrollTop), moved: Math.round(__on.closest("li").getBoundingClientRect().top - was), bare: __k.bare(), clicked: __clicked, focus: document.activeElement === __on, lost: __lost };
          }, at.top);
          told(t, `${heights}, clicked, ${what}`, got);
          all.push([heights, what, got]);
        }
    });
  for (const [heights, what, got] of all) {
    // The list puts right what it guessed of rows not met before, and Chrome moves the end of its own scroll by as much: Home
    // and End then stop up to some tens of pixels short, with or without a click. Rows of one height leave nothing to put right.
    const short = heights === "even" ? 1 : 132;
    const there = what === "Home" ? got.top < short : what === "End" ? got.left <= short : Math.abs(got.moved - (/up/.test(what) ? 2880 : -2880)) < 2;
    assert.ok(there && got.focus && !got.lost && got.bare <= 0, `${heights}, ${what}: ${J(got)}`);
  }
});

const UP = [[0.6, 240], [0.3, 240], [0.12, 240], [0.3, 60]];
const readUp = (heights, part, step, finger) =>
  open({ heights }, (page) =>
    page.evaluate(async ([part, step]) => {
      const [, at] = __k.first();
      await __k.to(part);
      const up = await __k.scroll(-step);
      const end = { first: __k.first(), at, over: document.querySelector("ul").firstElementChild.className };
      await new Promise((r) => setTimeout(r, 500));
      return { ...up, ...end, rested: __k.first() };
    }, [part, step]), finger);

test("jumped down the list and read back up with no rest, the first row comes in at its place, and nothing jumps or is bare", async (t) => {
  const all = [];
  for (const heights of HEIGHTS)
    for (const [part, step] of UP) {
      const got = await readUp(heights, part, step, false);
      const said = `${heights}, from ${part}, ${step} a step`;
      told(t, said, got);
      all.push([got, said]);
    }
  for (const [got, said] of all) {
    assert.deepEqual([got.first, got.over, got.rested], [["m0", got.at], "", ["m0", got.at]], `${said}: ${J(got)}`);
    still(got, said);
  }
});

// A finger's scroll is never written to on an iPhone or iPad, so what the rows came out other than guessed goes into how fast they move by: a
// hundredth or so where rows vary as models do, up to a third where sixty short ones are followed by sixty tall, over
// thousands of pixels. Never one step that is not of the scroll. Chrome's takes the write: there, nothing jumps at all.
test("under a finger on an iPhone or iPad nothing is written, and the rows move with it, a little faster or slower at most", async (t) => {
  const all = [];
  for (const heights of HEIGHTS)
    for (const [part, step] of UP) {
      const got = await readUp(heights, part, step, true);
      const said = `${heights}, from ${part}, ${step} a step`;
      told(t, `finger, ${said}, ${Math.round((got.jump / step) * 1000) / 10}% of a step`, got);
      all.push([got, said, BROWSER === "chromium" ? 1.5 : step * (heights === "mixed" ? 0.03 : 0.4)]);
    }
  for (const [got, said, most] of all) {
    assert.deepEqual([got.first, got.over, got.rested], [["m0", got.at], "", ["m0", got.at]], `${said}: ${J(got)}`);
    assert.ok(got.jump <= most && got.bare <= 0 && got.rows <= 47 && (BROWSER === "chromium" || got.wrote === 0), `${said}: ${J(got)}`);
  }
});

test("held still under a finger the list waits, and is written to once it is let go and rests, with nothing on screen moved", async (t) => {
  const got = await open({ heights: "grouped" }, (page) =>
    page.evaluate(async () => {
      await __k.to(0.6);
      const on = document.querySelector(`[data-model="${__k.on()[2][0]}"]`);
      __k.touch("touchstart", on);
      const up = await __k.scroll(-60, 12);
      const [held, at] = [__k.pane.scrollTop, __k.first()];
      await new Promise((r) => setTimeout(r, 800));
      const during = { wrote: __k.pane.scrollTop - held, moved: __k.first()[1] - at[1] };
      __k.touch("touchend", on);
      await new Promise((r) => setTimeout(r, 900));
      return { up, during, after: { wrote: __k.pane.scrollTop - held, moved: __k.first()[1] - at[1], row: __k.first()[0] === at[0] } };
    }), true);
  told(t, "held", got);
  assert.deepEqual([got.up.wrote, got.during.wrote, got.during.moved, got.after.row], [0, 0, 0, true], J(got));
  assert.ok(got.after.wrote !== 0 && Math.abs(got.after.moved) < 1.5, J(got));
});

test("a short list grown long under the reader leaves them where they were, at its end too", async (t) => {
  for (const heights of HEIGHTS)
    for (const [what, n, list] of [["45, then 460, at the end", 45, [[460]]], ["50, then 51, at the end", 50, [[51]]], ["460, then 30, then 460", 460, [[30], [460]]], ["460, every tenth, then 460", 460, [[460, 10], [460]]]]) {
      const got = await open({ heights, n }, (page) =>
        page.evaluate(async ([list, end]) => {
          for (const l of list.slice(0, -1)) __lab.list(...l);
          await __k.two();
          __k.pane.scrollTop = end ? 1e9 : 1571;
          await new Promise((r) => setTimeout(r, 500));
          const was = { top: __k.pane.scrollTop, first: __k.first() };
          __lab.list(...list.at(-1));
          let bare = 0;
          for (let i = 0; i < 6; i++) await __k.frame(), (bare = Math.max(bare, __k.bare()));
          const now = { top: __k.pane.scrollTop, first: __k.first() };
          await new Promise((r) => setTimeout(r, 700));
          return { was, now, rested: { top: __k.pane.scrollTop, first: __k.first() }, bare, rows: __k.rows().length };
        }, [list, n <= 50]),
      );
      told(t, `${heights}, ${what}`, got);
      const where = `${heights}, ${what}: ${J(got)}`;
      assert.ok(got.bare <= 0 && got.rows <= 47, where);
      for (const now of [got.now, got.rested]) assert.ok(Math.abs(now.top - got.was.top) < 1.5, where);
      // The rows on screen are the same ones, unless others came in among them.
      if (!what.includes("tenth")) assert.deepEqual([got.now.first, got.rested.first], [got.was.first, got.was.first], where);
    }
});

test("a long list just opened and taken to its end is there, and stays there", async (t) => {
  for (const heights of HEIGHTS)
    for (const finger of [false, true]) {
      const got = await open({ heights }, (page) =>
        page.evaluate(async () => {
          __k.pane.scrollTop = 1e9;
          const all = [];
          for (let i = 0; i < 40; i++) {
            await __k.frame();
            const add = document.querySelector(".acx-addrow").getBoundingClientRect(), last = __k.rows().at(-1);
            all.push([last.dataset.model, Math.round(add.top - last.getBoundingClientRect().bottom), add.bottom > 0 && add.top < innerHeight, __k.bare()]);
            if (i === 20) __k.pane.scrollTop = 1e9;
          }
          return all.at(-1);
        }), finger);
      told(t, `${heights}${finger ? ", finger" : ""}, at the end`, got);
      assert.deepEqual(got, ["m459", 0, true, 0]);
    }
});

test("what the list ends with opens and closes, and the list is as tall as what is in it", async (t) => {
  const got = await open({}, (page) =>
    page.evaluate(async () => {
      const add = document.querySelector(".acx-addrow"), ul = add.parentElement, all = [];
      const over = () => Math.round(ul.getBoundingClientRect().bottom - add.getBoundingClientRect().bottom);
      __k.pane.scrollTop = 1e9;
      await __k.two();
      for (const h of ["300px", ""]) (add.style.height = h), await __k.two(), all.push(over());
      __lab.list(30), await __k.two(), all.push(over(), ul.style.minHeight);
      return all;
    }));
  told(t, "opened, closed, then short", got);
  assert.deepEqual(got, [6, 6, 6, ""], "what the list keeps under its last");
});

// As tall as an editor gets (about 230) and well past it, by less than what is drawn beyond the screen (600): one closed by
// more would leave the rows below it a frame late.
test("a row opened and closed again moves none over it, and the browser has nothing to say of it", async (t) => {
  for (const heights of HEIGHTS) {
    const got = await open({ heights }, (page) =>
      page.evaluate(async () => {
        const said = [];
        addEventListener("error", (e) => said.push(e.message));
        await __k.to(0.4);
        const on = __k.on()[3][0], row = document.querySelector(`[data-model="${on}"]`), was = __k.first(), tall = row.style.height;
        let moved = 0, bare = 0;
        for (const h of ["260px", tall, "600px", tall]) {
          row.style.height = h;
          for (let i = 0; i < 12; i++) await __k.frame(), (moved = Math.max(moved, Math.abs(__k.first()[1] - was[1]))), (bare = Math.max(bare, __k.bare()));
        }
        return { said, moved, bare, same: __k.first()[0] === was[0] };
      }));
    told(t, `${heights}, opened and closed`, got);
    assert.deepEqual(got, { said: [], moved: 0, bare: 0, same: true });
  }
});

// A real fling, by the browser's own touch input: what Android does. The first row comes near midway, so the scroll is written
// to as it glides: the rows are to glide on through that as they do in the list drawn whole.
test("a finger's fling up to the first rows glides on through the write in Chrome", { skip: BROWSER !== "chromium" }, async (t) => {
  const fling = (query) =>
    open(query, async (page) => {
      const cdp = await page.context().newCDPSession(page);
      let at = 0;
      const finger = (type, y) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: 500, y, id: 1 }], timestamp: (at += 0.016) });
      // Read up from a jump down with no rest, so the list still has all to give back.
      await page.evaluate(async () => {
        await __k.to(0.3);
        while (Number(__k.first()[0].slice(1)) > 20) await __k.scroll(-240, 1);
        const f = (window.__f = { frames: [], lift: -1, on: true });
        addEventListener("touchend", () => (f.lift = f.frames.length), { capture: true, passive: true });
        const tops = () => new Map(__k.on().map(([k, b]) => [k, b.top]));
        let [was, top] = [tops(), __k.pane.scrollTop];
        const tick = () => {
          const [now, to] = [tops(), __k.pane.scrollTop];
          const both = [...now].filter(([k]) => was.has(k));
          const row = both.length ? both[0][1] - was.get(both[0][0]) : 1e6;
          if (row || to !== top) f.frames.push({ row, scroll: top - to, bare: __k.bare() });
          [was, top] = [now, to];
          if (f.on) requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      });
      at = Date.now() / 1000;
      await finger("touchStart", 150);
      for (let y = 220; y <= 640; y += 70) await finger("touchMove", y);
      await finger("touchEnd");
      await new Promise((r) => setTimeout(r, 2500));
      return page.evaluate(() => ((__f.on = false), { ...__f, first: __k.first() }));
    }, true);
  for (const heights of HEIGHTS) {
    const said = {};
    for (const [how, more] of [["whole", { plain: "" }], ["windowed", {}]]) {
      // A slow machine may make the finger look held still before it lifts, and then nothing glides.
      for (let i = 0; i < 4 && !(said[how]?.glide.length > 12); i++) {
        const { frames, lift, first } = await fling({ heights, ...more });
        said[how] = { frames, first, glide: lift < 0 ? [] : frames.slice(lift).filter((f) => f.row) };
      }
      const { frames, glide, first } = said[how];
      told(t, `${heights}, ${how}, flung`, { frames: frames.length, glide: glide.map((f) => (Math.abs(f.row - f.scroll) > 1.5 ? [f.row, f.scroll] : [f.row]).map(Math.round).join("/")).join(" "), first });
    }
    const { frames, glide } = said.windowed;
    const wrote = glide.findLastIndex((f) => Math.abs(f.row - f.scroll) > 10);
    const went = (g) => g.reduce((sum, f) => sum + f.row, 0);
    assert.ok(wrote > 0 && glide.length - wrote > 5, `${heights}: last written to at ${wrote} of ${glide.length} frames of the glide`);
    // Never back, never a leap: at most what two late frames bring.
    const most = Math.max(...said.whole.glide.map((f) => f.row));
    assert.ok(glide.every((f) => f.row > 0 && f.row < most * 3), `${heights}: ${J(glide)}`);
    assert.ok(Math.abs(went(glide) / went(said.whole.glide) - 1) < 0.25, `${heights}: ${went(glide)} of ${went(said.whole.glide)}`);
    assert.ok(frames.every((f) => f.bare < 1), `${heights}: bare`);
  }
});

for (const [what, cut] of [["one that only hides what sticks out of it", ""], ["one that scrolls by the little that does", "auto"]]) {
  test(`what the rows took up goes back to the box that scrolls, not to ${what}`, async (t) => {
    const got = await open({ heights: "grouped" }, (page) =>
      page.evaluate(async (over) => {
        const inner = document.querySelector(".cut");
        inner.style.overflowY = over;
        dispatchEvent(new Event("resize"));
        await __k.two();
        await __k.to(0.6);
        if (over) (inner.scrollTop = 2), await __k.two();
        await __k.scroll(-60, 20);
        if (over) (inner.scrollTop = 3), await __k.two();
        const at = __k.first(), was = inner.scrollTop;
        await new Promise((r) => setTimeout(r, 600));
        return { at, now: __k.first(), cut: inner.scrollTop - was, over: inner.scrollHeight - inner.clientHeight };
      }, cut),
    );
    told(t, "at rest", got);
    assert.ok(got.over > 1 && got.cut === 0 && got.now[0] === got.at[0] && Math.abs(got.now[1] - got.at[1]) < 1.5, J(got));
  });
}
