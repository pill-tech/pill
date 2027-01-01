// Computer use taken over (`thread/cua.ts`, `thread/cuaInput.ts`): who drives, as the machine's row says it; where a press
// lands on the picture, its bars left out; and what the keys, the clicks and the wheel say to the machine. The rules run as
// they are. In Chrome, against a real hub: cua-takeover-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const [C, I, V] = await loadMany(["thread/cua", "thread/cuaInput", "thread/vnc/touch"]);
const T = "thr_this";

test("the machine's row says who drives, and whether it can be taken over; one from before says neither", () => {
  const lease = { holder: T, since: 5 };
  assert.deepEqual(C.leaseFromNode({ lease }, T), { state: "active", at: 5 });
  assert.deepEqual(C.leaseFromNode({ lease: { ...lease, controller: "agent" } }, T), { state: "active", at: 5 });
  assert.deepEqual(C.leaseFromNode({ lease: { ...lease, controller: "human", human_since: 9 } }, T), { state: "active", at: 5, controller: "human", humanSince: 9 });
  assert.equal(C.leaseFromNode({ lease: { ...lease, controller: "human" } }, "thr_other"), null);
  assert.equal(C.takeoverSupportedFromNode({ takeover_supported: true }), true);
  for (const none of [undefined, null, {}, { takeover_supported: "yes" }, { takeover_supported: false }]) assert.equal(C.takeoverSupportedFromNode(none), false);
});

test("a frame says what it is a picture of, from a machine that says", () => {
  const f = { thread_id: T, seq: 1, mime_type: "image/jpeg", data_base64: "AA", width: 800, height: 480 };
  assert.equal(C.nextFrame(null, f, T).target, "");
  assert.equal(C.nextFrame(null, { ...f, target_kind: "window" }, T).target, "window");
  assert.equal(C.nextFrame(null, { ...f, target_kind: "hologram" }, T).target, "");
});

test("a point is on the picture, never its bars, whatever the zoom; nothing is where there is no picture", () => {
  const box = { left: 100, top: 50, width: 800, height: 800 };
  const wide = { width: 1600, height: 800 };
  const rect = C.containRect(box, wide);
  assert.deepEqual(rect, { left: 100, top: 250, width: 800, height: 400 });
  assert.deepEqual(C.containRect(box, { width: 100, height: 200 }), { left: 300, top: 50, width: 400, height: 800 });
  assert.deepEqual(C.normPoint({ x: 100, y: 250 }, rect), { x: 0, y: 0 });
  assert.deepEqual(C.normPoint({ x: 900, y: 650 }, rect), { x: 1, y: 1 });
  assert.deepEqual(C.normPoint({ x: 500, y: 350 }, rect), { x: 0.5, y: 0.25 });
  assert.equal(C.normPoint({ x: 500, y: 240 }, rect), null, "the bar over it");
  assert.deepEqual(C.normPoint({ x: 2000, y: 0 }, rect, true), { x: 1, y: 0 }, "a drag's end is held to the edge");
  // Zoomed twice about its middle: its box is that much larger, and so is what a px of the page is of it.
  const zoomed = C.containRect({ left: -300, top: -350, width: 1600, height: 1600 }, wide);
  assert.deepEqual(C.normPoint({ x: 500, y: 450 }, zoomed), { x: 0.5, y: 0.5 });
  assert.deepEqual(C.normPoint({ x: 100, y: 450 }, zoomed), { x: 0.25, y: 0.5 });
  for (const none of [{ width: 0, height: 0 }, { width: 800, height: 0 }, { width: NaN, height: 1 }]) {
    assert.equal(C.containRect(box, none), null, "a picture of no size is nothing to point at");
    assert.equal(C.normPoint({ x: 500, y: 450 }, C.containRect(box, none)), null);
  }
  assert.equal(C.containRect({ ...box, width: 0 }, wide), null);
});

test("a key that types is its character; with Control, Alt or Command it is a key, by where it stands", () => {
  const pc = { mac: false, toMac: false };
  const key = (key, code, more = {}, on = pc) => I.keyInput({ key, code, ...more }, on);
  assert.deepEqual(key("a", "KeyA"), { kind: "type_text", text: "a" });
  assert.deepEqual(key("A", "KeyA", { shiftKey: true }), { kind: "type_text", text: "A" });
  assert.deepEqual(key("é", "Digit2"), { kind: "type_text", text: "é" });
  assert.deepEqual(key(" ", "Space"), { kind: "type_text", text: " " });
  assert.deepEqual(key("@", "KeyQ", { ctrlKey: true, altKey: true, altGraph: true }), { kind: "type_text", text: "@" }, "AltGr says Control and Alt");
  assert.deepEqual(key("c", "KeyC", { ctrlKey: true }), { kind: "press_key", key: "c", modifiers: ["ctrl"] });
  assert.deepEqual(key("Z", "KeyZ", { ctrlKey: true, shiftKey: true }), { kind: "press_key", key: "z", modifiers: ["ctrl", "shift"] });
  assert.deepEqual(key("с", "KeyC", { ctrlKey: true }), { kind: "press_key", key: "c", modifiers: ["ctrl"] }, "a Cyrillic layout's shortcut");
  assert.deepEqual(key(" ", "Space", { ctrlKey: true }), { kind: "press_key", key: "space", modifiers: ["ctrl"] });
  assert.deepEqual(key("Enter", "Enter"), { kind: "press_key", key: "enter" });
  assert.deepEqual(key("Tab", "Tab", { shiftKey: true }), { kind: "press_key", key: "tab", modifiers: ["shift"] });
  assert.deepEqual(key("Escape", "Escape"), { kind: "press_key", key: "escape" });
  assert.deepEqual([key("PageDown", "PageDown").key, key("ArrowLeft", "ArrowLeft").key, key("F12", "F12").key], ["pagedown", "left", "f12"]);
  for (const none of ["Shift", "Control", "Alt", "Meta", "CapsLock", "Dead", "Unidentified", "F13", "AudioVolumeUp"]) assert.equal(key(none, ""), null, none);
});

test("a Mac's Command is Control on a machine that is none, and Command on one that is", () => {
  const c = { key: "c", code: "KeyC", metaKey: true };
  assert.deepEqual(I.keyInput(c, { mac: true, toMac: false }).modifiers, ["ctrl"]);
  assert.deepEqual(I.keyInput(c, { mac: true, toMac: true }).modifiers, ["cmd"]);
  assert.deepEqual(I.keyInput(c, { mac: false, toMac: true }).modifiers, ["cmd"], "the Windows key");
  assert.deepEqual(I.keyInput({ key: "ø", code: "KeyO", altKey: true }, { mac: true, toMac: true }), { kind: "type_text", text: "ø" }, "Option writes it");
  assert.deepEqual(I.keyInput({ key: "f", code: "KeyF", altKey: true }, { mac: false, toMac: false }), { kind: "press_key", key: "f", modifiers: ["alt"] });
});

test("a long paste goes in pieces a machine takes, no character cut in two", () => {
  const long = "é😀".repeat(3000);
  const pieces = I.textInputs(long);
  assert.deepEqual(pieces.map((p) => [...p.text].length), [4096, 1904]);
  assert.equal(pieces.map((p) => p.text).join(""), long);
  assert.deepEqual(I.textInputs("a\r\nb\rc"), [{ kind: "type_text", text: "a\nb\nc" }]);
  assert.deepEqual(I.textInputs(""), []);
});

/** Hands with a clock of the test's own. */
function hands(toMac = false) {
  const sent = [];
  let now = 0;
  const due = new Set();
  const h = I.createHands({
    send: (e) => sent.push(e),
    toMac: () => toMac,
    after: (ms, fn) => {
      const timer = { at: now + ms, fn };
      due.add(timer);
      return () => due.delete(timer);
    },
  });
  const wait = (ms) => {
    now += ms;
    for (const timer of [...due]) if (timer.at <= now) (due.delete(timer), timer.fn());
  };
  return { ...h, sent, wait, take: () => sent.splice(0) };
}

test("a long paste goes a piece at a time, what is done meanwhile after it; one too long is not taken at all", () => {
  const h = hands();
  const long = "x".repeat(I.PASTE_MOST);
  assert.equal(h.type(long), true);
  h.wait(I.TYPE_GATHER_MS);
  assert.deepEqual(h.take().map((e) => e.text.length), [I.TEXT_MOST], "the first piece alone");
  h.say({ kind: "press_key", key: "enter" });
  h.type("after");
  let all = [];
  for (let i = 2; i < 8; i++) {
    h.wait(I.PIECE_GAP_MS - 1);
    assert.deepEqual(h.take(), [], `piece ${i} waits`);
    h.wait(1);
    const got = h.take();
    assert.equal(got.length, 1, `piece ${i}`);
    all.push(...got);
  }
  h.wait(I.PIECE_GAP_MS);
  all.push(...h.take());
  assert.deepEqual(all.slice(-3).map((e) => e.kind === "type_text" ? e.text.length : e.key), [I.TEXT_MOST, "enter", 5], "in the order it was done");
  assert.ok(all.length + 1 < 32, "fewer than the machine keeps waiting");
  h.wait(5000);
  assert.deepEqual(h.take(), []);

  assert.equal(h.type(`${long}y`), false, "one character more");
  assert.equal(h.type("😀".repeat(I.PASTE_MOST)), true, "counted in characters, as the machine counts them");
  h.drop();
  h.wait(5000);
  assert.deepEqual(h.take(), []);
});

test("a long paste let go of half way is known to be: the machine has a part of it", () => {
  const h = hands();
  h.type("x".repeat(I.TEXT_MOST + 1));
  h.wait(I.TYPE_GATHER_MS);
  assert.equal(h.take().length, 1);
  assert.equal(h.drop(), true);
  h.wait(5000);
  assert.deepEqual(h.take(), []);
  h.type("short");
  assert.equal(h.drop(), false, "nothing of it was told");
  h.type("short");
  h.wait(I.TYPE_GATHER_MS);
  assert.equal(h.drop(), false, "all of it was");
});
const at = { x: 0.5, y: 0.5 };

test("typing is gathered, and goes before whatever comes after it", () => {
  const h = hands();
  for (const c of "hello") h.type(c);
  assert.deepEqual(h.take(), []);
  h.wait(I.TYPE_GATHER_MS);
  assert.deepEqual(h.take(), [{ kind: "type_text", text: "hello" }]);
  h.type("a");
  h.say({ kind: "press_key", key: "enter" });
  h.type("b");
  h.wait(1000);
  assert.deepEqual(h.take(), [{ kind: "type_text", text: "a" }, { kind: "press_key", key: "enter" }, { kind: "type_text", text: "b" }]);
});

test("two clicks in a row are one double click; one alone goes a moment later, or before what follows it", () => {
  const h = hands();
  const click = (count, more = {}) => ({ kind: "click", ...at, button: "left", count, ...more });
  h.click(at, 1);
  h.wait(I.DOUBLE_WAIT_MS - 1);
  assert.deepEqual(h.take(), []);
  h.click(at, 2);
  h.wait(1000);
  assert.deepEqual(h.take(), [click(2)]);
  h.click(at, 3);
  assert.deepEqual(h.take(), [click(1)], "the third of a triple: two were told");
  h.click(at, 1, ["ctrl"]);
  h.type("a");
  h.wait(1000);
  assert.deepEqual(h.take(), [click(1, { modifiers: ["ctrl"] }), { kind: "type_text", text: "a" }]);
  h.click(at, 1);
  h.click({ x: 0.1, y: 0.1 }, 1);
  h.wait(1000);
  assert.deepEqual(h.take().map((e) => [e.x, e.count]), [[0.5, 1], [0.1, 1]]);
});

test("a slow second click never makes three: told alone, or whole where the machine goes by what a click says", () => {
  for (const [toMac, counts] of [[false, [1, 1, 1]], [true, [1, 2, 3]]]) {
    const h = hands(toMac);
    for (const count of [1, 2, 3]) {
      h.click(at, count);
      h.wait(I.DOUBLE_WAIT_MS + 50);
    }
    assert.deepEqual(h.take().map((e) => e.count), counts, toMac ? "a Mac" : "any other");
    // A new press train counts from its own first.
    h.click(at, 1);
    h.click(at, 2);
    assert.deepEqual(h.take().map((e) => e.count), [2]);
  }
});

test("the wheel is told in whole notches, what is left of one kept for the next", () => {
  const h = hands();
  for (let i = 0; i < 5; i++) h.scroll(at, 0, 0.3);
  h.wait(I.SCROLL_GATHER_MS);
  assert.deepEqual(h.take(), [{ kind: "scroll", ...at, dx: 0, dy: 1 }]);
  h.scroll(at, 0, 0.6);
  h.wait(I.SCROLL_GATHER_MS);
  assert.deepEqual(h.take().map((e) => e.dy), [1]);
  h.scroll(at, -500, 0);
  h.wait(I.SCROLL_GATHER_MS);
  assert.deepEqual(h.take().map((e) => e.dx), [-50]);
});

test("handed back, what still waits is let go", () => {
  const h = hands();
  h.type("secret");
  h.click(at, 1);
  h.scroll(at, 0, 9);
  h.type("more");
  h.click(at, 1);
  h.take();
  h.drop();
  h.wait(5000);
  assert.deepEqual(h.take(), []);
});

test("nothing is said to a machine unless the hub, the machine and the owner's own row allow it", () => {
  const thread = source("thread/Thread.tsx");
  const owner = /hasFeature\("cua_takeover"\) && takesCuaTakeover\(\) && (?:cuaM|m)ember\(\)\?\.role === "owner" && !(?:cuaM|m)ember\(\)\?\.revoked/;
  assert.match(thread, new RegExp(`const cuaOwner = \\(\\) => ${owner.source};`));
  assert.match(thread, /can: \(\) => cuaOwner\(\) && takeoverSupportedFromNode\(node\(\)\?\.computer_use\) && !offline\(\),\s+owner: cuaOwner,/);
  assert.match(source("shell/MiniActivityPill.tsx"), new RegExp(`const handsBack = \\(\\) => human\\(\\) && ${owner.source};`));
  const takeover = source("thread/cuaTakeover.ts");
  assert.doesNotMatch(takeover + source("thread/cuaScreen.ts") + source("thread/cuaInput.ts"), /console\.|localStorage|sessionStorage|indexedDB/, "what is typed is kept nowhere");
});

test("a picture smaller than its stage is held by its own edges: in the middle until it fills it, and never a gap after", () => {
  // 400 by 250 in the middle of a stage of 400 by 400.
  const [stage, inside] = [{ width: 400, height: 400 }, { x: 0, y: 75, width: 400, height: 250 }];
  const held = (zoom, x, y) => V.heldIn({ zoom, x, y }, stage, inside);
  /** The picture's own edges on the stage, in `v`. */
  const edges = (v) => [v.y + inside.y * v.zoom, v.y + (inside.y + inside.height) * v.zoom];
  for (const [x, y] of [[0, 0], [90, -90], [-999, 999]]) assert.deepEqual(held(1, x, y), V.WHOLE, "1x: where it was, wherever it is dragged");
  assert.deepEqual(edges(held(1.5, -50, 300)), [12.5, 387.5], "smaller than the stage still: in its middle");
  assert.deepEqual(held(3, 50, 50), { zoom: 3, x: 0, y: -225 });
  assert.deepEqual(edges(held(3, 0, 50)), [0, 750], "3x, dragged down: its top edge is the stage's");
  assert.deepEqual(edges(held(3, 0, -999)), [-350, 400], "dragged up: its bottom edge is");
  assert.deepEqual(held(3, -999, -300), { zoom: 3, x: -800, y: -300 }, "between them it goes where it is dragged");
  assert.deepEqual(edges(held(4, 0, 0)), [0, 1000]);
  assert.deepEqual(edges(held(4, 0, -9999)), [-600, 400]);

  const at = { x: 200, y: 200 };
  const still = { dx: 0, dy: 0 };
  assert.deepEqual(V.zoomAt(V.WHOLE, 3, at, still, stage, inside), { zoom: 3, x: -400, y: -400 }, "what is under the fingers stays there");
  const most = V.zoomAt(V.WHOLE, 9, { x: 0, y: 0 }, still, stage, inside);
  assert.deepEqual([most.zoom, ...edges(most)], [4, 0, 1000], "4x at most, no gap over it");
  assert.deepEqual(V.zoomAt(most, 0.01, at, { dx: 30, dy: 30 }, stage, inside), V.WHOLE, "and back to 1x, whole in its middle");
});

// ── Who may, and what goes where (`createCuaTakeover`), on the browser build of Solid, with a hub of the test's own ──
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createRoot, createSignal, flush } = await import(SOLID);
const K = await load("thread/cuaTakeover", {
  "solid-js": `import { createEffect, createMemo, createSignal, onCleanup, untrack } from ${JSON.stringify(SOLID)};`,
  "../sync": "const link = () => globalThis.__cua.link(), status = () => ({ line: 'open' }), takeOverCua = (...a) => ({ answer: globalThis.__cua.take(...a) }), sendCuaInput = (...a) => globalThis.__cua.input(...a);",
  "../kit/Toast": "const toast = (said) => globalThis.__cua.toast(said);",
  "./parked": "const onPark = () => {}, useParked = () => () => false;",
});
const settled = async () => {
  for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r));
  flush();
};
const typed = (text) => ({ kind: "type_text", text });

/** A device on a hub that answers as `answers` says: who it is, and everything it sent and said. */
function device(t, { owner = true, here = false } = {}) {
  const [human, setHuman] = createSignal(false);
  const [may, setMay] = createSignal(owner);
  const [online, setOnline] = createSignal(true);
  const [link, setLink] = createSignal(1);
  const d = { log: [], toasts: [], refuse: () => null, takes: () => ({ ok: true }), setHuman: (v) => (setHuman(v), flush()), setMay: (v) => (setMay(v), flush()), setOnline: (v) => (setOnline(v), flush()), setLink: (v) => (setLink(v), flush()) };
  globalThis.__cua = {
    link,
    take: async (_, mode) => (d.log.push(mode), d.takes(mode)),
    input: async (_, event) => {
      const why = await d.refuse(event);
      d.log.push(why ? `${event.text}?` : event.text);
      if (why) throw new Error(why);
    },
    toast: (said) => d.toasts.push(typeof said === "string" ? said : said.text),
  };
  createRoot((dispose) => {
    t.after(dispose);
    d.c = K.createCuaTakeover({ thread: () => T, node: () => null, can: () => may() && online(), owner: may, active: () => true, human, here: () => here });
  });
  flush();
  /** Taken over from here. */
  d.drive = async () => {
    d.c.take();
    await settled();
    d.setHuman(true);
    await settled();
    assert.equal(d.c.mine(), true);
    d.log.length = 0;
  };
  return d;
}

test("anyone but the owner, or a hub that no longer offers it, changes nothing: nothing is sent", async (t) => {
  const d = device(t, { owner: false });
  d.c.take();
  d.setHuman(true);
  assert.deepEqual([d.c.held(), d.c.owner(), d.c.mine()], [true, false, false]);
  assert.equal(K.controlSaid(d.c), "Taken over");
  d.c.take();
  d.c.handBack();
  d.c.input(typed("a"));
  await settled();
  assert.deepEqual([d.log, d.toasts], [[], []]);

  const o = device(t);
  await o.drive();
  o.setMay(false);
  assert.equal(o.c.mine(), false, "and it drives no more");
  o.c.input(typed("a"));
  o.c.handBack();
  await settled();
  assert.deepEqual(o.log, []);
});

test("refused as not driving, it is taken over again once, and what was typed goes in order after it", async (t) => {
  const d = device(t);
  await d.drive();
  let taken = false;
  d.refuse = () => (taken ? null : K.NOT_DRIVING);
  d.takes = () => ((taken = true), { ok: true });
  d.c.input(typed("a"));
  d.c.input(typed("b"));
  await settled();
  d.c.input(typed("c"));
  await settled();
  assert.deepEqual(d.log, ["a?", "b?", "human", "a", "b", "c"]);
  assert.deepEqual([d.toasts, d.c.mine()], [[], true]);
});

test("what is typed while it is taken over again waits its turn", async (t) => {
  const d = device(t);
  await d.drive();
  let answer;
  let taken = false;
  d.refuse = () => (taken ? null : K.NOT_DRIVING);
  d.takes = () => new Promise((r) => (answer = () => ((taken = true), r({ ok: true }))));
  d.c.input(typed("a"));
  await settled();
  d.c.input(typed("b"));
  await settled();
  assert.deepEqual(d.log, ["a?", "human"]);
  answer();
  await settled();
  assert.deepEqual(d.log, ["a?", "human", "a", "b"]);
});

/** Answers each input by its own text, as the test says: null taken, else why it was refused. */
function answers(d) {
  const waiting = new Map();
  d.refuse = (event) => new Promise((r) => waiting.set(event.text, r));
  return async (text, why) => {
    waiting.get(text)(why);
    waiting.delete(text);
    await settled();
  };
}

test("on a new line what is typed waits until the desktop is taken over again, then goes in order", async (t) => {
  const d = device(t);
  await d.drive();
  let answer;
  d.takes = () => new Promise((r) => (answer = r));
  d.setLink(2);
  await settled();
  for (const text of ["a", "b"]) d.c.input(typed(text));
  await settled();
  assert.deepEqual(d.log, ["human"], "nothing goes ahead of it, to be refused");
  // Another new line before that is answered: the last one's answer counts.
  const before = answer;
  d.setLink(3);
  await settled();
  before({ ok: false });
  await settled();
  assert.deepEqual([d.log, d.c.mine()], [["human", "human"], true]);
  d.c.input(typed("c"));
  answer({ ok: true });
  await settled();
  d.c.input(typed("d"));
  await settled();
  assert.deepEqual([d.log, d.toasts], [["human", "human", "a", "b", "c", "d"], []]);
});

test("not given back on a new line, this device drives no more, and only what did not go is said", async (t) => {
  for (const text of [null, "a"]) {
    const d = device(t);
    await d.drive();
    d.takes = () => ({ ok: false });
    d.setLink(2);
    if (text) d.c.input(typed(text));
    await settled();
    assert.deepEqual([d.log, d.toasts, d.c.mine()], [["human"], text ? ["Couldn't send input"] : [], false]);
  }
});

test("input refused once a later one was taken is never sent after it: it is said", async (t) => {
  const d = device(t);
  await d.drive();
  const say = answers(d);
  d.c.input(typed("1"));
  d.c.input(typed("2"));
  let taken;
  d.takes = () => new Promise((r) => (taken = r));
  d.setLink(2);
  await settled();
  // The take over is on its way: the second is taken, then the first's refusal comes.
  await say("2", null);
  d.c.input(typed("3"));
  await say("1", K.NOT_DRIVING);
  assert.deepEqual([d.toasts, d.c.mine()], [["Couldn't send input"], true]);
  d.refuse = () => null;
  taken({ ok: true });
  await settled();
  assert.deepEqual(d.log.filter((said) => said === "human"), ["human"], "nor is it taken over once more for it");
  assert.deepEqual(d.log, ["human", "2", "1?", "3"]);
});

test("one refused first waits for the answers of those sent after it: taken, it is not sent behind them", async (t) => {
  for (const second of [null, "the line dropped", K.NOT_DRIVING]) {
    const d = device(t);
    await d.drive();
    const say = answers(d);
    d.c.input(typed("1"));
    d.c.input(typed("2"));
    await settled();
    await say("1", K.NOT_DRIVING);
    assert.deepEqual(d.log, ["1?", "human"], "taken over again, and not sent while the second may yet be done");
    d.refuse = () => null;
    const from = d.log.length;
    await say("2", second);
    assert.equal(d.c.mine(), true);
    if (second === K.NOT_DRIVING) assert.deepEqual([d.log.slice(from), d.toasts], [["2?", "1", "2"], []], "neither was done: both, in order");
    else assert.deepEqual([d.log.slice(from), d.toasts.length > 0], [[second ? "2?" : "2"], true], "it was done, or may have been");
  }
});

test("what waited as the desktop was handed back and taken again is let go", async (t) => {
  const d = device(t);
  await d.drive();
  const say = answers(d);
  d.c.input(typed("1"));
  d.c.input(typed("2"));
  await settled();
  await say("1", K.NOT_DRIVING);
  d.c.handBack();
  d.setHuman(false);
  await settled();
  d.c.take();
  await settled();
  d.setHuman(true);
  await settled();
  d.log.length = 0;
  await say("2", null);
  d.refuse = () => null;
  d.c.input(typed("3"));
  await settled();
  assert.deepEqual([d.log, d.toasts], [["2", "3"], []]);
});

test("its machine offline, what another device drives cannot be taken over from here, and its button says so", async (t) => {
  const d = device(t);
  d.setHuman(true);
  assert.deepEqual([d.c.elsewhere(), d.c.can()], [true, true]);
  d.setOnline(false);
  assert.deepEqual([d.c.elsewhere(), d.c.can()], [true, false]);
  d.c.take();
  await settled();
  assert.deepEqual(d.log, []);
  assert.match(source("thread/CuaPreview.tsx"), /class="btn cua-here" aria-disabled=\{!props\.takeover!\.can\(\) \? "true" : undefined\}/);
});

test("refused again, or not given back, this device drives no more and the person is told", async (t) => {
  for (const ok of [true, false]) {
    const d = device(t);
    await d.drive();
    d.refuse = () => K.NOT_DRIVING;
    d.takes = () => ({ ok });
    d.c.input(typed("a"));
    await settled();
    assert.deepEqual(d.log, ok ? ["a?", "human", "a?"] : ["a?", "human"], "once, never round and round");
    assert.deepEqual([d.toasts, d.c.mine()], [["Couldn't send input"], false]);
  }
});

test("any other refusal is said and never sent again; handed back meanwhile, none is", async (t) => {
  const d = device(t);
  await d.drive();
  d.refuse = () => "the line dropped";
  d.c.input(typed("a"));
  await settled();
  assert.deepEqual([d.log, d.toasts, d.c.mine()], [["a?"], ["Couldn't send input"], true], "it may have been done");
  d.toasts.length = 0;
  d.c.input(typed("b"));
  d.c.handBack();
  flush();
  await settled();
  assert.deepEqual(d.toasts, []);
});

test("on the computer that is driven nothing says by itself that its person is still there", async (t) => {
  t.mock.timers.enable({ apis: ["setInterval", "setTimeout", "Date"] });
  const d = device(t, { here: true });
  await d.drive();
  t.mock.timers.tick(20 * 60_000);
  await settled();
  assert.deepEqual(d.log, []);
});

test("the words a refusal is known by are the hub's own", () => {
  const hub = readFileSync(resolve(SRC, "../../../crates/hub/src/cua_takeover.rs"), "utf8");
  assert.ok(hub.includes(`pub const NOT_DRIVING: &str = ${JSON.stringify(K.NOT_DRIVING)};`));
  const node = readFileSync(resolve(SRC, "../../../crates/node/src/cua/takeover.rs"), "utf8");
  assert.ok(I.PASTE_MOST / I.TEXT_MOST < Number(/const QUEUE_MOST: usize = (\d+);/.exec(node)?.[1]), "a paste fits what the machine keeps waiting");
});
