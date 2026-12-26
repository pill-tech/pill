// What Enter does in a message field (thread/composerKeys.ts): on a desktop Enter sends and Shift+Enter starts a new
// line; where the only pointer is a finger Enter and Shift+Enter start a new line and only Cmd/Ctrl+Enter sends. And
// Stop answers the press at once (thread/stopping.ts): the thread is stopping for that turn until it ends, another turn
// starts or the hub refuses, a second press asks nothing again, and each thread has its own.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const { shouldQueueOnEnter, shouldSubmitOnEnter, isTouchOnlyPointer } = await load("thread/composerKeys");
const { requestStop, isStopping, settleStop } = await load("thread/stopping");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const settle = () => new Promise((r) => setTimeout(r, 0));

const key = (over = {}) => ({ key: "Enter", shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, isComposing: false, keyCode: 13, ...over });

test("desktop: Enter sends, Shift+Enter is a new line, Cmd/Ctrl+Enter sends", () => {
  assert.equal(shouldSubmitOnEnter(key(), false), true, "Enter");
  assert.equal(shouldSubmitOnEnter(key({ shiftKey: true }), false), false, "Shift+Enter");
  assert.equal(shouldSubmitOnEnter(key({ metaKey: true }), false), true, "Cmd+Enter");
  assert.equal(shouldSubmitOnEnter(key({ ctrlKey: true }), false), true, "Ctrl+Enter");
  assert.equal(shouldSubmitOnEnter(key({ altKey: true }), false), false, "Alt+Enter");
  assert.equal(shouldSubmitOnEnter(key({ isComposing: true }), false), false, "an IME composing");
  assert.equal(shouldSubmitOnEnter(key({ keyCode: 229 }), false), false, "a key the IME holds");
  assert.equal(shouldSubmitOnEnter(key({ key: "a", keyCode: 65 }), false), false, "another key");
});

test("finger only: Enter and Shift+Enter are a new line, Cmd/Ctrl+Enter sends", () => {
  assert.equal(shouldSubmitOnEnter(key(), true), false, "Enter");
  assert.equal(shouldSubmitOnEnter(key({ shiftKey: true }), true), false, "Shift+Enter");
  assert.equal(shouldSubmitOnEnter(key({ metaKey: true }), true), true, "Cmd+Enter");
  assert.equal(shouldSubmitOnEnter(key({ ctrlKey: true }), true), true, "Ctrl+Enter");
  assert.equal(shouldSubmitOnEnter(key({ metaKey: true, isComposing: true }), true), false, "an IME composing");
  assert.equal(shouldSubmitOnEnter(key({ ctrlKey: true, keyCode: 229 }), true), false, "a key the IME holds");
  assert.equal(shouldSubmitOnEnter(key({ metaKey: true, altKey: true }), true), false, "Alt held");
});

test("Cmd/Ctrl+Shift+Enter queues, and nothing near it does", () => {
  assert.equal(shouldQueueOnEnter(key({ metaKey: true, shiftKey: true })), true, "Cmd+Shift+Enter");
  assert.equal(shouldQueueOnEnter(key({ ctrlKey: true, shiftKey: true })), true, "Ctrl+Shift+Enter");
  for (const [over, what] of [
    [{}, "Enter"],
    [{ shiftKey: true }, "Shift+Enter"],
    [{ metaKey: true }, "Cmd+Enter"],
    [{ metaKey: true, shiftKey: true, altKey: true }, "Alt held"],
    [{ metaKey: true, shiftKey: true, isComposing: true }, "an IME composing"],
    [{ metaKey: true, shiftKey: true, keyCode: 229 }, "a key the IME holds"],
    [{ metaKey: true, shiftKey: true, key: "a", keyCode: 65 }, "another key"],
  ]) assert.equal(shouldQueueOnEnter(key(over)), false, what);
  // Read before Send's own rule, which Ctrl+Shift+Enter also is under a finger; and only where a turn runs.
  const c = source("thread/Composer.tsx");
  assert.ok(c.indexOf("if (shouldQueueOnEnter(e) && steers() && !editing())") > 0 && c.indexOf("shouldQueueOnEnter(e)") < c.indexOf("shouldSubmitOnEnter(e, touchOnly())"));
});

/** A `matchMedia` that answers `(pointer: coarse)` and `(any-hover: hover)` as told. */
const mm = (coarse, anyHover) => (q) => ({ matches: q === "(pointer: coarse)" ? coarse : q === "(any-hover: hover)" ? anyHover : false });

test("only a finger, with nothing that hovers, makes Enter a new line", () => {
  assert.equal(isTouchOnlyPointer(mm(false, true)), false, "desktop");
  assert.equal(isTouchOnlyPointer(mm(false, true)), false, "laptop with a touchscreen: its first pointer is fine");
  assert.equal(isTouchOnlyPointer(mm(true, false)), true, "phone, or an iPad with a finger alone");
  assert.equal(isTouchOnlyPointer(mm(true, true)), false, "iPad with a Magic Keyboard: coarse, but a trackpad hovers");
  assert.equal(isTouchOnlyPointer(undefined), false, "no matchMedia");
  assert.equal(typeof globalThis.matchMedia, "undefined");
  assert.equal(isTouchOnlyPointer(), false, "no matchMedia here");
});

/** A `send` that records what it was asked and answers as told. */
function sender(answer = () => Promise.resolve({ ok: true })) {
  const calls = [];
  const fn = (name, args) => (calls.push([name, args]), { answer: answer() });
  return { calls, fn };
}

test("Stop is stopping at once, and a second press sends nothing", () => {
  const s = sender(() => new Promise(() => {}));
  assert.equal(isStopping("t-a", true, "trn_1"), false);
  assert.equal(requestStop("t-a", "trn_1", s.fn), true);
  assert.equal(isStopping("t-a", true, "trn_1"), true, "before any answer");
  assert.deepEqual(s.calls, [["thread.interrupt", { thread: "t-a" }]]);
  assert.equal(requestStop("t-a", "trn_1", s.fn), false);
  assert.equal(s.calls.length, 1, "deduped");
  settleStop("t-a", false, "trn_1");
});

test("stopping ends with the turn, and a new turn is not stopping", async () => {
  const s = sender();
  requestStop("t-b", "trn_1", s.fn);
  await settle();
  assert.equal(isStopping("t-b", true, "trn_1"), true, "the hub took it; the turn still runs");
  assert.equal(isStopping("t-b", false, "trn_1"), false, "the turn ended");
  assert.equal(isStopping("t-b", true, "trn_2"), false, "another turn runs");
  settleStop("t-b", true, "trn_2");
  assert.equal(isStopping("t-b", true, "trn_1"), false, "the mark is gone");
  assert.equal(requestStop("t-b", "trn_2", s.fn), true, "the new turn can be stopped");
  settleStop("t-b", false, "trn_2");
  assert.equal(isStopping("t-b", true, "trn_2"), false, "gone once it ends");
});

test("a refused or failed interrupt lets Stop be pressed again", async () => {
  const refused = sender(() => Promise.resolve({ ok: false, reason: "not_running" }));
  requestStop("t-c", "trn_1", refused.fn);
  assert.equal(isStopping("t-c", true, "trn_1"), true);
  await settle();
  assert.equal(isStopping("t-c", true, "trn_1"), false, "refused");

  const failed = sender(() => Promise.reject(new Error("line closed")));
  requestStop("t-c", "trn_1", failed.fn);
  await settle();
  assert.equal(isStopping("t-c", true, "trn_1"), false, "rejected");

  const threw = () => {
    throw new Error("no hub");
  };
  assert.equal(requestStop("t-c", "trn_1", threw), false, "not sent");
  assert.equal(isStopping("t-c", true, "trn_1"), false, "threw");
});

test("a settled stop's timer never ends the next turn's stop", async () => {
  const never = () => ({ answer: new Promise(() => {}) });
  requestStop("t-g", "trn_A", never, 5);
  settleStop("t-g", true, "trn_B");
  assert.equal(requestStop("t-g", "trn_B", never, 10_000), true);
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(isStopping("t-g", true, "trn_B"), true, "trn_A's timer is gone");
  settleStop("t-g", false, "trn_B");
  assert.equal(isStopping("t-g", true, "trn_B"), false);
});

test("a stop still on its way after a while can be pressed again", async () => {
  const s = sender(() => new Promise(() => {}));
  requestStop("t-d", "trn_1", s.fn, 5);
  assert.equal(isStopping("t-d", true, "trn_1"), true);
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(isStopping("t-d", true, "trn_1"), false);
  assert.equal(requestStop("t-d", "trn_1", s.fn, 5), true);
  await new Promise((r) => setTimeout(r, 20));
});

test("each thread stops on its own", () => {
  const s = sender(() => new Promise(() => {}));
  requestStop("t-e", "trn_1", s.fn);
  assert.equal(isStopping("t-e", true, "trn_1"), true);
  assert.equal(isStopping("t-f", true, "trn_1"), false);
  assert.equal(requestStop("t-f", "trn_1", s.fn), true);
  settleStop("t-e", false, "trn_1");
  assert.equal(isStopping("t-f", true, "trn_1"), true, "untouched by the other thread ending");
  settleStop("t-f", false, "trn_1");
});

test("the composer and the comment box send on Enter by shouldSubmitOnEnter, with a Return key on a phone", () => {
  for (const path of ["thread/Composer.tsx", "attach/CommentBox.tsx"]) {
    const s = source(path);
    assert.match(s, /shouldSubmitOnEnter\(e, touchOnly\(\)\)/, path);
    assert.match(s, /useTouchOnlyPointer\(\)/, path);
    assert.match(s, /enterkeyhint=\{touchOnly\(\) \? "enter" : undefined\}/, path);
    assert.doesNotMatch(s, /e\.key === "Enter" && !e\.shiftKey/, `${path}: no bare Enter send left`);
  }
  // The @ list keeps Enter to take a tag.
  const c = source("thread/Composer.tsx");
  const kept = c.indexOf("if (listKeeps(e)) return;");
  assert.ok(kept > 0 && kept < c.indexOf("shouldSubmitOnEnter(e, touchOnly())"));
});

test("every Stop goes through requestStop and rests while stopping", () => {
  const c = source("thread/Composer.tsx");
  assert.match(c, /requestStop\(props\.thread, turnId\(\), send, /);
  assert.match(c, /isStopping\(props\.thread, !!props\.running, turnId\(\), props\.openSeq\)/);
  assert.match(c, /aria-label=\{stopping\(\) \? "Stopping" : "Stop"\}/);
  assert.match(c, /disabled=\{stopping\(\)\}/);
  const t = source("thread/Thread.tsx");
  assert.match(t, /isStopping\(props\.id, running\(\), turnId\(\), activeOpenSeq\(\)\)/);
  assert.match(t, /requestStop\(props\.id, turnId\(\), send, /);
  assert.match(t, /row\(\) === undefined \? null/, "never settled before the row is read");
  assert.match(t, /settleStop\(state\[0\], state\[1\], state\[2\], state\[3\]\)/);
  // Stopping wins over a sandbox's waking words (readying() is empty while stopping), and both over Thinking.
  assert.match(t, /props\.stopping \? "Stopping" : readying\(\) \|\| "Thinking"/);
  assert.match(t, /const readying = \(\) => \(props\.running && !props\.stopping && /, "no waking words while stopping");
  for (const s of [c, t]) assert.doesNotMatch(s, /send\("thread\.interrupt"/, "no Stop sends the interrupt itself");
  assert.equal((t.match(/disabled=\{props\.stopping\}/g) ?? []).length, 3, "the live line's three Stops");
});
