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
const [C, I] = await loadMany(["thread/cua", "thread/cuaInput"]);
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
  assert.match(thread, /can: \(\) => hasFeature\("cua_takeover"\) && takesCuaTakeover\(\) && takeoverSupportedFromNode\(node\(\)\?\.computer_use\) && cuaMember\(\)\?\.role === "owner"/);
  const takeover = source("thread/cuaTakeover.ts");
  assert.match(takeover, /if \(!untrack\(held\) \|\| !untrack\(mine\) \|\| untrack\(asking\)\) return;\s+sendCuaInput/, "input goes from the device that took it alone");
  assert.doesNotMatch(takeover + source("thread/cuaScreen.ts") + source("thread/cuaInput.ts"), /console\.|localStorage|sessionStorage|indexedDB/, "what is typed is kept nowhere");
});
