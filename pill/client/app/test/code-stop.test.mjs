// A code block's `pre` as a tab stop (`md/codeStop`): a command's (`jobs/Play`) read again once the code face is in, as
// JetBrains Mono's swap widens its lines with no change to the `pre`'s own box (#51214 m2). No browser, no hub, so CI's
// browser-free selection runs it; the same tab stop at work in a headless Chrome is peer-consult-cards.test.mjs (N1).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");

test("a command's pre (Play) is read again once the code face is in: a swap that widens its lines makes it a tab stop, never after it left (#51214 m2)", async () => {
  const S = await load("md/codeStop");
  // A pre as the page has it: its attributes, its frame's width and its lines', and whether it is still in the page.
  const preOf = (scrollWidth, clientWidth = 600) => {
    const at = new Map();
    return { scrollWidth, clientWidth, isConnected: true, getAttribute: (k) => at.get(k) ?? null, setAttribute: (k, v) => void at.set(k, String(v)), removeAttribute: (k) => void at.delete(k) };
  };
  // `document.fonts` with a `ready` the test settles: the faces in, or failed.
  const facesOf = () => {
    let resolve, reject;
    const ready = new Promise((y, n) => ((resolve = y), (reject = n)));
    return { ready, resolve, reject };
  };
  const tick = () => new Promise((r) => setImmediate(r));
  // Play's own read, after the faces: `stop()` is `commandStop(pre, wrap())`.
  const watch = (pre, wrapped = false) => {
    const faces = facesOf();
    const seen = { reads: 0 };
    seen.release = S.afterFonts(pre, () => (seen.reads++, S.commandStop(pre, wrapped)), faces);
    return { faces, seen };
  };

  // Fits in the fallback face: no stop. JetBrains Mono swaps in and the lines widen past the frame, which keeps its
  // width (so no ResizeObserver fires): read again once the faces are in, it is a stop.
  const pre = preOf(560);
  S.commandStop(pre, false);
  assert.equal(pre.getAttribute("tabindex"), null, "a command that fits: no stop");
  const a = watch(pre);
  pre.scrollWidth = 640;
  await tick();
  assert.deepEqual([a.seen.reads, pre.getAttribute("tabindex")], [0, null], "nothing read before the faces are in");
  a.faces.resolve();
  await tick();
  assert.deepEqual([a.seen.reads, pre.getAttribute("tabindex")], [1, "0"], "the face in, its lines scroll: a tab stop");
  // A face that narrows the lines back inside the frame: no dead stop left.
  const narrow = preOf(640);
  S.commandStop(narrow, false);
  assert.equal(narrow.getAttribute("tabindex"), "0");
  const b = watch(narrow);
  narrow.scrollWidth = 600.5;
  b.faces.resolve();
  await tick();
  assert.deepEqual([b.seen.reads, narrow.getAttribute("tabindex")], [1, null], "within a pixel of the frame: it fits, no stop");
  // Wrapped, its lines widened all the same: none.
  const wrapped = preOf(560);
  const c = watch(wrapped, true);
  wrapped.scrollWidth = 900;
  c.faces.resolve();
  await tick();
  assert.deepEqual([c.seen.reads, wrapped.getAttribute("tabindex")], [1, null], "wrapped: never a stop");

  // The block gone from the page before the faces came: nothing read, nothing written.
  const gone = preOf(560);
  const d = watch(gone);
  gone.scrollWidth = 640;
  gone.isConnected = false;
  d.faces.resolve();
  await tick();
  assert.deepEqual([d.seen.reads, gone.getAttribute("tabindex")], [0, null], "a pre that left: ignored");
  // Let go first (Play went, or a new pre came): never read, though it is still in the page.
  const left = preOf(560);
  const e = watch(left);
  e.seen.release();
  left.scrollWidth = 640;
  e.faces.resolve();
  await tick();
  assert.deepEqual([e.seen.reads, left.getAttribute("tabindex")], [0, null], "let go: ignored");

  // A `ready` that fails, a set with none, or no `document.fonts` at all (an older engine): nothing, and no rejection
  // left unhandled.
  const unhandled = [];
  const on = (why) => unhandled.push(String(why));
  process.on("unhandledRejection", on);
  try {
    const f = watch(preOf(640));
    f.faces.reject(new Error("the faces did not load"));
    await tick();
    await tick();
    assert.equal(f.seen.reads, 0, "a failed ready reads nothing");
    for (const none of [undefined, null, {}]) assert.doesNotThrow(() => S.afterFonts(preOf(640), () => assert.fail("read with no faces"), none)(), String(none));
    await tick();
  } finally {
    process.off("unhandledRejection", on);
  }
  assert.deepEqual(unhandled, [], "no unhandled rejection");
  assert.doesNotThrow(() => S.commandStop(undefined, false), "no pre: nothing");

  // Play reads its pre through these: a fresh watch on each pre (the last let go), and let go as it goes, settled or not.
  const play = readFileSync(resolve(APP, "src/jobs/Play.tsx"), "utf8");
  assert.match(play, /import \{ CODE_FACE, afterFonts, commandStop \} from "\.\.\/md\/codeStop";/);
  assert.match(play, /const stop = \(\) => commandStop\(pre, wrap\(\)\);/);
  assert.match(play, /const watch = \(el: HTMLPreElement\) => \{\s*pre = el;\s*sizes\?\.disconnect\(\);\s*fonts\?\.\(\);\s*fonts = afterFonts\(el, \(\) => stop\(\), undefined, CODE_FACE\);/);
  assert.doesNotMatch(play, /onSettled\(/, "no release that waits for it to settle (#53348 m1)");
  assert.match(play, /onCleanup\(\(\) => \{\s*sizes\?\.disconnect\(\);\s*sizes = undefined;\s*fonts\?\.\(\);\s*fonts = undefined;\s*\}\);/);
});

test("a cold load: `ready` settled before the code face started, the face asked for outright and any later face read, its listener let go (#51924 m1)", async () => {
  const S = await load("md/codeStop");
  assert.equal(S.CODE_FACE, '1em "JetBrains Mono"', "the face fonts.css declares");
  const tick = () => new Promise((r) => setImmediate(r));
  const preOf = (scrollWidth, clientWidth = 600) => {
    const at = new Map();
    return { scrollWidth, clientWidth, isConnected: true, getAttribute: (k) => at.get(k) ?? null, setAttribute: (k, v) => void at.set(k, String(v)), removeAttribute: (k) => void at.delete(k) };
  };
  // `document.fonts` as a cold page has it once its first faces are in: `ready` long settled, the code face not yet
  // started. `load` hands back a promise the test settles (the face fetched, or failed); `loadingdone` is an event
  // the test fires, and the set keeps count of who listens.
  const coldOf = () => {
    const asked = [];
    const heard = new Set();
    const loads = [];
    const set = {
      ready: Promise.resolve(),
      load(font) {
        asked.push(font);
        let y, n;
        const p = new Promise((a, b) => ((y = a), (n = b)));
        loads.push({ resolve: y, reject: n });
        return p;
      },
      addEventListener: (type, f) => type === "loadingdone" && heard.add(f),
      removeEventListener: (type, f) => type === "loadingdone" && heard.delete(f),
      fire: () => [...heard].forEach((f) => f()),
    };
    return { set, asked, heard, loads };
  };
  const watch = (pre, cold, face = S.CODE_FACE) => {
    const seen = { reads: 0 };
    seen.release = S.afterFonts(pre, () => (seen.reads++, S.commandStop(pre, false)), cold.set, face);
    return seen;
  };

  // Fits in the fallback face. The settled `ready` reads it at once (nothing changed yet), the code face is asked for
  // by name, and once it is in, its widened lines make the pre a stop.
  const pre = preOf(560);
  const cold = coldOf();
  const a = watch(pre, cold);
  assert.deepEqual(cold.asked, [S.CODE_FACE], "the code face asked for outright");
  assert.equal(cold.heard.size, 1, "and every later face listened for");
  await tick();
  assert.deepEqual([a.reads, pre.getAttribute("tabindex")], [1, null], "the settled ready: read once, it fits");
  pre.scrollWidth = 640;
  cold.loads[0].resolve([]);
  await tick();
  assert.deepEqual([a.reads, pre.getAttribute("tabindex")], [2, "0"], "the face in: its lines scroll, a tab stop");
  // A later face (a weight first used further down) narrows the lines back: read again, no dead stop left.
  pre.scrollWidth = 600;
  cold.set.fire();
  assert.deepEqual([a.reads, pre.getAttribute("tabindex")], [3, null], "a later face: read again");
  // Let go: the listener goes too, and nothing reads after it.
  a.release();
  assert.equal(cold.heard.size, 0, "let go: no listener left");
  pre.scrollWidth = 640;
  cold.set.fire();
  await tick();
  assert.deepEqual([a.reads, pre.getAttribute("tabindex")], [3, null], "let go: never read again");
  assert.doesNotThrow(() => a.release(), "let go twice: nothing");

  // Let go before the face came: its load settling reads nothing.
  const early = coldOf();
  const b = watch(preOf(640), early);
  await tick();
  b.release();
  early.loads[0].resolve([]);
  await tick();
  assert.deepEqual([b.reads, early.heard.size], [1, 0], "let go before the face: only the settled ready read");

  // The block left the page with no let-go (a caller that never called it): the next face that loads lets the listener go
  // by itself, and reads nothing.
  const left = preOf(560);
  const leftCold = coldOf();
  const c = watch(left, leftCold);
  await tick();
  left.isConnected = false;
  leftCold.set.fire();
  assert.deepEqual([c.reads, leftCold.heard.size], [1, 0], "a pre that left: its listener goes, nothing read");
  leftCold.loads[0].resolve([]);
  await tick();
  assert.equal(c.reads, 1, "nor once the face is in");

  // No face named (the Picker's row): `ready` and later faces only, nothing asked for.
  const plain = coldOf();
  const d = watch(preOf(560), plain, null);
  assert.deepEqual([plain.asked, plain.heard.size], [[], 1], "no face named: none asked for, later faces heard");
  d.release();
  assert.equal(plain.heard.size, 0);

  // The words drawn in it (a draft's field): asked for with the face, so a sign's own file comes too.
  const texts = [];
  const words = coldOf();
  S.afterFonts(preOf(560), () => {}, { ...words.set, load: (...a) => (texts.push(a), Promise.resolve([])) }, "600 1em Face", "\u20b9 40")();
  assert.deepEqual(texts, [["600 1em Face", "\u20b9 40"]], "the face, with the words");

  // A face that fails to load, or a `load` that throws (a face it cannot parse): nothing, no rejection unhandled.
  const unhandled = [];
  const on = (why) => unhandled.push(String(why));
  process.on("unhandledRejection", on);
  try {
    const bad = coldOf();
    const e = watch(preOf(640), bad);
    bad.loads[0].reject(new Error("the face did not load"));
    await tick();
    await tick();
    assert.equal(e.reads, 1, "a failed load reads nothing past the settled ready");
    e.release();
    const throwing = { ...coldOf().set, load: () => { throw new SyntaxError("not a font"); } };
    assert.doesNotThrow(() => S.afterFonts(preOf(640), () => {}, throwing, "nonsense")(), "a load that throws: nothing");
    await tick();
  } finally {
    process.off("unhandledRejection", on);
  }
  assert.deepEqual(unhandled, [], "no unhandled rejection");

  // The Picker's row reads through the same: once the faces are in and as later ones load, let go with the row.
  const picker = readFileSync(resolve(APP, "src/thread/Picker.tsx"), "utf8");
  assert.match(picker, /import \{ afterFonts \} from "\.\.\/md\/codeStop";/);
  assert.match(picker, /const faces = afterFonts\(row, fit\);/);
  assert.match(picker, /return \(\) => \{\s*faces\(\);\s*ro\?\.disconnect\(\);/);
  assert.doesNotMatch(picker, /document\.fonts\?\.ready/, "no bare ready left in the Picker");
});

test("a ref armed before its element is placed: a read that finds it not yet in waits, and lets go only once it has been in and left (#52710 M1)", async () => {
  const S = await load("md/codeStop");
  const tick = () => new Promise((r) => setImmediate(r));
  // A set whose `ready` is long settled (so its first read comes on the next microtask), a `load` the test settles,
  // and `loadingdone` as an event the test fires.
  const heard = new Set();
  const loads = [];
  const set = {
    ready: Promise.resolve(),
    load() {
      let y;
      const p = new Promise((a) => (y = a));
      loads.push(y);
      return p;
    },
    addEventListener: (type, f) => type === "loadingdone" && heard.add(f),
    removeEventListener: (type, f) => type === "loadingdone" && heard.delete(f),
    fire: () => [...heard].forEach((f) => f()),
  };
  // Armed from its ref: not in the page yet.
  const el = { isConnected: false };
  let reads = 0;
  const release = S.afterFonts(el, () => reads++, set, S.CODE_FACE);
  await tick();
  assert.deepEqual([reads, heard.size], [0, 1], "the settled ready finds it not yet in: nothing read, still listening");
  set.fire();
  assert.deepEqual([reads, heard.size], [0, 1], "a face before it is placed: nothing read, still listening");
  // Placed: the code face coming in, and any later face, read it.
  el.isConnected = true;
  loads[0]([]);
  await tick();
  assert.equal(reads, 1, "placed, the face in: read");
  set.fire();
  assert.deepEqual([reads, heard.size], [2, 1], "a later face: read again");
  // Gone from the page: the next face lets go by itself, reads nothing, and nothing reads after it.
  el.isConnected = false;
  set.fire();
  assert.deepEqual([reads, heard.size], [2, 0], "left after being in: let go by itself");
  el.isConnected = true;
  set.fire();
  await tick();
  assert.equal(reads, 2, "let go: never read again");
  assert.doesNotThrow(() => release(), "let go after letting go by itself: nothing");

  // Never placed, then let go (its owner went first): its listener goes with it.
  const never = { isConnected: false };
  const n = S.afterFonts(never, () => assert.fail("read while never placed"), set);
  await tick();
  assert.equal(heard.size, 1);
  n();
  assert.equal(heard.size, 0, "let go before placed: no listener left");
});

test("the effort slider's stop names are fitted again as a face comes in, through `afterFonts`, never before their first fit, and let go with it (#52710 M2)", () => {
  const mp = readFileSync(resolve(APP, "src/kit/ModelPicker.tsx"), "utf8");
  assert.match(mp, /import \{ afterFonts \} from "\.\.\/md\/codeStop";/);
  assert.doesNotMatch(mp, /document\.fonts/, "no bare document.fonts left in the ModelPicker");
  // Fitted first (the ResizeObserver's first call) before a face fits them again: no layout forced as it opens.
  assert.match(mp, /let fitted = typeof ResizeObserver === "undefined";\s*const fit = \(\) => \{\s*if \(!names\) return;\s*const g = names\.getBoundingClientRect\(\);\s*if \(!g\.width\) return;\s*fitted = true;/);
  // Armed once the names are drawn, unless it already went; let go as it goes.
  assert.match(mp, /queueMicrotask\(\(\) => \{\s*if \(names && !left\) faces = afterFonts\(names, \(\) => fitted && fit\(\)\);\s*\}\);\s*onCleanup\(\(\) => \{\s*left = true;\s*faces\?\.\(\);\s*\}\);/);
});

// The browser's Solid (Node resolves its server build, which settles nothing).
const { createRoot, flush, onCleanup, onSettled } = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));

/**
 * A component's own lines, from `from` up to and with `to`, run as they are shipped (their types dropped) with `given`
 * in scope; `back` is what they hand back. For a lifecycle, with no page to draw the component in.
 */
function linesOf(path, from, to, given, back) {
  const src = readFileSync(resolve(APP, path), "utf8");
  const start = src.indexOf(from);
  const end = src.indexOf(to, start);
  assert.ok(start >= 0 && end > start, `${path}: its lines are found`);
  const js = ts.transpileModule(src.slice(start, end + to.length), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  return new Function(...Object.keys(given), `${js}\nreturn ${back};`)(...Object.values(given));
}

/** `document.fonts` with a settled `ready` and a count of who listens; and a ResizeObserver that says what it is asked. */
function pageOf() {
  const heard = new Set();
  const fonts = {
    ready: Promise.resolve(),
    load: () => new Promise(() => {}),
    addEventListener: (type, f) => type === "loadingdone" && heard.add(f),
    removeEventListener: (type, f) => type === "loadingdone" && heard.delete(f),
  };
  const calls = [];
  class ResizeObserver {
    observe() {
      calls.push("observe");
    }
    disconnect() {
      calls.push("disconnect");
    }
  }
  return { heard, fonts, calls, ResizeObserver };
}

test("Play dropped before it settles, its pre never placed, leaves no `loadingdone` listener; nor does one that settled (#53348 m1)", async () => {
  const S = await load("md/codeStop");
  for (const settles of [false, true]) {
    const page = pageOf();
    const given = {
      onCleanup,
      onSettled,
      commandStop: () => assert.fail("read while never placed"),
      wrap: () => false,
      CODE_FACE: S.CODE_FACE,
      afterFonts: (el, again, _fonts, face) => S.afterFonts(el, again, page.fonts, face),
      ResizeObserver: page.ResizeObserver,
    };
    const dispose = createRoot((d) => {
      const watch = linesOf("src/jobs/Play.tsx", "let pre: HTMLPreElement", "sizes.observe(el);\n  };", given, "watch");
      watch({ isConnected: false });
      return d;
    });
    assert.deepEqual([page.heard.size, page.calls], [1, ["observe"]], "armed from its ref");
    if (settles) flush();
    dispose();
    const how = settles ? "settled, then dropped" : "dropped before it settled";
    assert.deepEqual([page.heard.size, page.calls], [0, ["observe", "disconnect"]], `${how}: 0 listeners left, its observer let go`);
    flush();
    await new Promise((r) => setImmediate(r));
    assert.equal(page.heard.size, 0, `${how}: nor any later`);
  }
});

test("an effort slider dropped before its microtasks observes nothing and listens for no face; one that stays does both, and lets both go (#53348 N2)", async () => {
  const S = await load("md/codeStop");
  const armed = () => {
    const page = pageOf();
    const given = {
      onCleanup,
      onSettled,
      names: { isConnected: true },
      fit: () => {},
      fitted: false,
      afterFonts: (el, again) => S.afterFonts(el, again, page.fonts),
      ResizeObserver: page.ResizeObserver,
    };
    const dispose = createRoot((d) => {
      linesOf("src/kit/ModelPicker.tsx", "let left = false;", "faces?.();\n  });", given, "undefined");
      return d;
    });
    return { page, dispose };
  };
  const tick = () => new Promise((r) => setImmediate(r));

  const early = armed();
  early.dispose();
  await tick();
  assert.deepEqual([early.page.calls, early.page.heard.size], [["disconnect"], 0], "dropped first: never observed after its disconnect, no listener");

  const stays = armed();
  await tick();
  assert.deepEqual([stays.page.calls, stays.page.heard.size], [["observe"], 1], "it stays: both armed once its names are drawn");
  stays.dispose();
  assert.deepEqual([stays.page.calls, stays.page.heard.size], [["observe", "disconnect"], 0], "then let go together");
});
