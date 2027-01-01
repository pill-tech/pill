// Which draws a file that may take for ever: the app's shell first, where it has a view for it, then a frame of the app's
// own, then the app itself (`src/deliverables/library/offstage.ts`, `nativeStage.ts`). Here the shell is a stand-in that
// answers as `pill/desktop/src/offstage.rs` does, and time is told, not waited for. The frame's script in such a view, and
// real files in it, are `deliverables-library-offstage.test.mjs`'s; the view itself is the desktop's own tests'.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const STUBS = { "./offstage.frame.ts?worker&url": 'const scriptUrl = "/frame.js";' };
const CODE = "the frame's script";
/** A PNG of so many points, as far as it is read before it is unpacked. */
const pngOf = (across, down, more = 0) => {
  const b = new Uint8Array(45 + more);
  b.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52]);
  new DataView(b.buffer).setUint32(16, across);
  new DataView(b.buffer).setUint32(20, down);
  return b;
};

/** The modules anew, as a page that has just opened has them, in a page that has `shell`. */
async function page(t, shell) {
  const [stage, native, keep, bounds] = await loadMany(["deliverables/library/offstage", "deliverables/library/nativeStage", "deliverables/library/keep", "deliverables/library/bounds"], STUBS, "import.meta.env = { DEV: false };");
  const was = ["document", "fetch", "ImageBitmap", "createImageBitmap", "__PILL_DESKTOP__"].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  t.after(() => was.forEach(([k, d]) => (d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k])));
  const put = (k, value) => Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  class Points {
    constructor(width, height) {
      Object.assign(this, { width, height, closed: false });
    }
    close() {
      this.closed = true;
    }
  }
  const made = [];
  put("ImageBitmap", Points);
  put("createImageBitmap", async (blob) => {
    assert.equal(blob.type, "image/png");
    const head = new DataView(await blob.arrayBuffer());
    made.push(new Points(head.getUint32(16), head.getUint32(20)));
    return made.at(-1);
  });
  put("fetch", async (url) => (assert.equal(url, "/frame.js"), { ok: true, text: async () => CODE }));
  put("document", {
    hidden: false,
    createElement: (tag) => {
      throw new Error(`asked for an ${tag}`);
    },
  });
  if (shell) put("__PILL_DESKTOP__", { offstage: shell });
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  return { ...stage, ...native, ...keep, ...bounds, made };
}
/** What is left to run now has run. */
const settle = async () => {
  for (let i = 0; i < 8; i++) await new Promise((r) => setImmediate(r));
};
/** So long goes by, and what waited for it runs as it comes. */
const pass = async (t, ms) => {
  for (; ms > 0; ms -= 250) (await settle(), t.mock.timers.tick(Math.min(ms, 250)));
  await settle();
};
/** The shell: what it was asked, and its answers, each of them another's if a test gives one. */
const shellOf = (own = {}) => {
  const asked = [];
  let sessions = 0;
  const answers = {
    open: async ({ text }) => ({ sessionId: `s${sessions}`, drawn: true, title: text.slice(0, 9), blurb: "" }),
    paint: async ({ across, down }) => pngOf(across, down).buffer,
    close: async () => undefined,
    ...own,
  };
  const on = (name) => (req) => {
    asked.push([name, req]);
    if (name === "open" && asked.filter(([n]) => n !== "paint").at(-2)?.[0] !== "open") sessions++;
    return answers[name](req, asked);
  };
  return { asked, of: (name) => asked.filter(([n]) => n === name).map(([, req]) => req), open: on("open"), paint: on("paint"), close: on("close") };
};
const never = () => new Promise(() => undefined);
const live = () => new AbortController().signal;
const isProbe = ({ as, text }) => as === "site" && text === "<!doctype html><title>-</title>";
/** As `open` is answered, but for what starts the view. */
const onceUp = (then) => (req, asked) => (isProbe(req) ? { sessionId: "s1", drawn: false, title: "-", blurb: "" } : then(req, asked));

test("the shell's view comes before the app's own frame, and has the file, its size, and no more", async (t) => {
  const shell = shellOf();
  const { offstage, made } = await page(t, shell);
  const got = await offstage(live(), async (s) => {
    const said = await s.open("drawing", "<svg/>", 640);
    return [said, await s.paint(320, 200, -4, 0, 328.5, 200)];
  });
  assert.deepEqual(got[0], { drawn: true, title: "<svg/>", blurb: "" });
  assert.equal(got[1], made[0]);
  const [probe, open] = shell.of("open");
  assert.ok(isProbe(probe) && probe.code === CODE && probe.side === 0);
  assert.deepEqual(open, { code: CODE, as: "drawing", text: "<svg/>", side: 640, timeoutMs: 5_000 });
  assert.deepEqual(shell.of("paint"), [{ sessionId: "s1", across: 320, down: 200, x: -4, y: 0, w: 328.5, h: 200, timeoutMs: 5_000 }]);
  // The next has the same view, which was started once.
  await offstage(live(), (s) => s.open("site", "<p>Two"));
  assert.equal(shell.of("open").filter(isProbe).length, 1);
  assert.deepEqual(shell.of("close"), []);
});

test("with no such shell, or half of one, the app's own frame is asked for", async (t) => {
  const { nativeTransport, offstage } = await page(t, null);
  await assert.rejects(offstage(live(), async () => 1), /asked for an iframe/);
  const fn = () => undefined;
  const has = (api) => nativeTransport({ __PILL_DESKTOP__: api }) !== null;
  assert.ok(has({ offstage: { open: fn, paint: fn, close: fn } }));
  for (const api of [undefined, null, {}, { offstage: null }, { offstage: { open: fn, paint: fn } }, { offstage: { open: fn, paint: fn, close: 1 } }]) assert.ok(!has(api), JSON.stringify(api));
  assert.equal(nativeTransport({ get __PILL_DESKTOP__() { throw new Error("no"); } }), null);
});

test("a shell that lets this page ask for nothing is asked once, and the app's own frame from then on", async (t) => {
  for (const why of ["unavailable", "not allowed", new Error("Command pill_offstage_open not found"), undefined]) {
    await t.test(String(why), async (t) => {
      const shell = shellOf({ open: () => Promise.reject(why) });
      const { offstage } = await page(t, shell);
      for (let i = 0; i < 2; i++) await assert.rejects(offstage(live(), async () => 1), /asked for an iframe/);
      assert.equal(shell.of("open").length, 1);
    });
  }
});

test("a view that does not start is asked for with the next file, and after two the app's own frame is", async (t) => {
  const shell = shellOf({ open: never });
  const { offstage, Unread } = await page(t, shell);
  const first = assert.rejects(offstage(live(), async () => 1), (e) => e instanceof Unread && /did not start/.test(e.message));
  await pass(t, 7_500);
  assert.deepEqual(shell.of("close"), [], "it has eight seconds");
  await pass(t, 750);
  await first;
  assert.deepEqual(shell.of("close"), [{ kill: true }]);
  const second = assert.rejects(offstage(live(), async () => 1), /asked for an iframe/);
  await pass(t, 8_250);
  await second;
  await assert.rejects(offstage(live(), async () => 1), /asked for an iframe/);
  assert.equal(shell.of("open").length, 2);
});

test("put away, or once it has started, a view that does not start settles nothing", async (t) => {
  let works = false;
  const shell = shellOf({ open: () => (works ? Promise.resolve({ sessionId: "s1", drawn: true, title: "", blurb: "" }) : Promise.reject("died")) });
  const { offstage, Unread } = await page(t, shell);
  document.hidden = true;
  for (let i = 0; i < 4; i++) await assert.rejects(offstage(live(), async () => 1), Unread);
  [document.hidden, works] = [false, true];
  assert.equal(await offstage(live(), async () => 1), 1);
  await pass(t, 8_000);
  works = false;
  for (let i = 0; i < 4; i++) await assert.rejects(offstage(live(), async () => 1), Unread);
});

test("while another of Pill's windows has the view this one waits its turn, and is not done with it", async (t) => {
  let left = 6;
  const shell = shellOf({ open: async () => (left-- > 0 ? Promise.reject("busy") : { sessionId: "s1", drawn: true, title: "", blurb: "" }) });
  const { offstage, Unread } = await page(t, shell);
  const got = offstage(live(), async () => "drawn");
  await pass(t, 2_000);
  assert.equal(await got, "drawn");
  await pass(t, 8_000);
  left = Infinity;
  for (let i = 0; i < 3; i++) {
    const wait = assert.rejects(offstage(live(), async () => 1), Unread);
    await pass(t, 8_250);
    await wait;
  }
});

test("a file past its time is slow, whether the page or the shell says so, its view is ended, and the next has a new one", async (t) => {
  const ways = {
    "the page's time": [never, 5_000],
    "the shell's time": [() => Promise.reject("timeout"), 0],
    "its process died of it": [() => Promise.reject(new Error("died")), 0],
  };
  for (const [name, [open, ms]] of Object.entries(ways)) {
    await t.test(name, async (t) => {
      let harm = true;
      const shell = shellOf({ open: onceUp((req) => (harm ? open() : { sessionId: "s1", drawn: true, title: "After", blurb: "" })) });
      const { offstage, Slow } = await page(t, shell);
      let ended = false;
      const got = assert.rejects(offstage(live(), (s) => s.open("site", "<p>")).finally(() => (ended = true)), Slow);
      if (ms) {
        await pass(t, ms - 250);
        assert.equal(ended, false, "not before its time");
      }
      await pass(t, 250);
      await got;
      assert.deepEqual(shell.of("close"), [{ sessionId: "s1", kill: true }]);
      harm = false;
      assert.equal((await offstage(live(), (s) => s.open("site", "<p>After"))).title, "After");
      assert.equal(shell.of("open").filter(isProbe).length, 2);
    });
  }
});

test("put away, or asleep, nothing is known of a file that was not drawn in time", async (t) => {
  const shell = shellOf({ open: onceUp(never) });
  const { offstage, Slow, Unread } = await page(t, shell);
  const got = offstage(live(), (s) => s.open("site", "<p>")).catch((e) => e);
  await settle();
  document.hidden = true;
  await pass(t, 5_000);
  const why = await got;
  assert.ok(why instanceof Unread && !(why instanceof Slow));
});

test("a view that went, or was taken, says nothing of the file", async (t) => {
  for (const word of ["gone", "busy"]) {
    await t.test(word, async (t) => {
      const shell = shellOf({ paint: () => Promise.reject(word) });
      const { offstage, Unread } = await page(t, shell);
      await assert.rejects(offstage(live(), (s) => s.paint(9, 9, 0, 0, 9, 9)), Unread);
      assert.deepEqual(shell.of("close"), [{ sessionId: "s1", kill: true }]);
    });
  }
});

test("a file that does not draw leaves the view as it was", async (t) => {
  const shell = shellOf({ paint: () => Promise.reject("failed") });
  const { offstage, Unread, Slow, TooLarge } = await page(t, shell);
  await assert.rejects(offstage(live(), (s) => s.paint(9, 9, 0, 0, 9, 9)), (e) => !(e instanceof Unread) && !(e instanceof Slow) && !(e instanceof TooLarge));
  await offstage(live(), (s) => s.open("site", "<p>"));
  assert.deepEqual(shell.of("close"), []);
  assert.equal(shell.of("open").filter(isProbe).length, 1);
});

test("its tile gone, a file is stopped where it is, and the next waits until that is done", async (t) => {
  let closed;
  const shell = shellOf({ open: onceUp((req) => (req.text === "harm" ? never() : { sessionId: "s2", drawn: true, title: "", blurb: "" })), close: () => new Promise((ok) => (closed = ok)) });
  const { offstage } = await page(t, shell);
  const ctl = new AbortController();
  const got = assert.rejects(offstage(ctl.signal, (s) => s.open("site", "harm")), { name: "AbortError" });
  await settle();
  ctl.abort();
  await got;
  assert.deepEqual(shell.of("close"), [{ sessionId: "s1", kill: true }]);
  const next = offstage(live(), (s) => s.open("site", "<p>"));
  await settle();
  assert.equal(shell.of("open").length, 2, "nothing is opened in a view being ended");
  closed();
  assert.equal((await next).drawn, true);
  // One whose tile has gone before its turn asks for nothing.
  const before = shell.asked.length;
  await assert.rejects(offstage(ctl.signal, async () => 1), { name: "AbortError" });
  assert.equal(shell.asked.length, before);
});

test("a tile gone while the view starts ends it, though what it is called comes later", async (t) => {
  let answer;
  const shell = shellOf({ open: () => new Promise((ok) => (answer = ok)) });
  const { offstage } = await page(t, shell);
  const ctl = new AbortController();
  const got = assert.rejects(offstage(ctl.signal, async () => 1), { name: "AbortError" });
  await settle();
  ctl.abort();
  await got;
  assert.deepEqual(shell.of("close"), [{ kill: true }]);
  answer({ sessionId: "late", drawn: false, title: "", blurb: "" });
  await settle();
  assert.deepEqual(shell.of("close"), [{ kill: true }, { sessionId: "late", kill: true }]);
});

test("eight seconds after its last file the view goes, with nothing to stop in it", async (t) => {
  const shell = shellOf();
  const { offstage } = await page(t, shell);
  await offstage(live(), (s) => s.open("site", "<p>"));
  await pass(t, 7_000);
  await offstage(live(), (s) => s.open("site", "<p>"));
  await pass(t, 7_750);
  assert.deepEqual(shell.of("close"), [], "counted from the last");
  await pass(t, 500);
  assert.deepEqual(shell.of("close"), [{ sessionId: "s1", kill: false }]);
});

test("no more points are asked for than a canvas may have, and none taken that are not as many", async (t) => {
  let answer = pngOf(9, 9).buffer;
  const shell = shellOf({ paint: async () => answer });
  const { offstage, TooLarge, CANVAS_MOST, made } = await page(t, shell);
  const paint = (across, down, x = 0) => offstage(live(), (s) => s.paint(across, down, x, 0, 9, 9));
  assert.equal(CANVAS_MOST, 4_000_000);
  for (const [across, down, x] of [[0, 9], [9, 0], [-1, 9], [1.5, 9], [NaN, 9], [16_384, 1], [1, 16_384], [2_001, 2_000], [9, 9, NaN], [9, 9, Infinity]]) await assert.rejects(paint(across, down, x), TooLarge, `${across} by ${down}`);
  assert.deepEqual(shell.of("paint"), [], "the shell is not asked");
  answer = pngOf(2_000, 2_000).buffer;
  assert.equal((await paint(2_000, 2_000)).width, 2_000);
  const before = made.length;
  // Not a PNG, one of another size, nothing, and more than any is: none is unpacked.
  for (const bad of [new ArrayBuffer(0), new ArrayBuffer(99), pngOf(9, 10).buffer, pngOf(10, 9), null, "x", {}, { pngBase64: 5 }, { pngBase64: "%" }, pngOf(9, 9, CANVAS_MOST * 4 + 1024 * 1024).buffer]) {
    answer = bad;
    await assert.rejects(paint(9, 9), TooLarge);
  }
  assert.equal(made.length, before);
  // However the shell's bridge carries it, it is the same PNG.
  for (const good of [pngOf(9, 9), pngOf(9, 9).buffer, [...pngOf(9, 9)], { pngBase64: Buffer.from(pngOf(9, 9)).toString("base64") }]) {
    answer = good;
    assert.equal((await paint(9, 9)).height, 9);
  }
  // What it says it is, and what it turns out to be.
  const { createImageBitmap: real } = globalThis;
  let odd;
  globalThis.createImageBitmap = async () => (odd = new ImageBitmap(9, 8));
  await assert.rejects(paint(9, 9), TooLarge);
  assert.equal(odd.closed, true);
  globalThis.createImageBitmap = real;
  assert.deepEqual(shell.of("close"), [], "and the view is as it was");
});
