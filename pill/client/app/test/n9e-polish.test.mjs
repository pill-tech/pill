// Wave N9e, the second wave of motion, without a page: which way an ask leaves and the next comes (kit/handoff.ts), when a
// pull takes a file away and where it lands (kit/pullAway.ts), and the stylesheet read as source (design/polish.css). In
// the real app: n9e-polish-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const src = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
const css = src("design/polish.css").replace(/\/\*[\s\S]*?\*\//g, "");
const H = await load("kit/handoff");
const P = await load("kit/pullAway");
const K = await load("kit/pieces");

test("the next ask comes to rest from where the one before went, and Undo is the same way back", () => {
  const from = H.comesFrom;
  assert.ok(from("answered").y > 0 && from("answered").x === 0, "sent: the next from below");
  assert.ok(from("dismissed").y > 0 && from("dismissed").y < from("answered").y, "let go: from below, less");
  assert.equal(Math.sign(from("snoozed").x), -Math.sign(from("snoozed", true).x), "for later: along the line, whichever way the page reads");
  assert.ok(from("undone").y < 0, "undone: down from above");
  assert.equal(Math.sign(from("next", false, true).x), -Math.sign(from("previous", false, true).x));
});

test("the next ask is read and pressed from its first frame: no opacity is touched, nothing is copied or waited for", () => {
  for (const v of ["answered", "dismissed", "snoozed", "undone", "next", "previous"]) {
    const frames = H.inFrames(H.comesFrom(v));
    for (const f of frames) assert.deepEqual(Object.keys(f), ["translate"], v);
    assert.equal(frames.at(-1).translate, "0px 0px", "it ends at rest");
  }
  assert.ok(H.IN_MS <= 200);
  const code = src("kit/handoff.ts").replace(/^\s*\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(code, /cloneNode|picture\(|opacity|setTimeout|visibility:/, "nothing of the one that leaves is copied, held or faded");
});

test("a file goes with a pull far enough, or a flick, and never with one pushed back", () => {
  const h = 844;
  assert.equal(P.goesAway(40, 0, h), false);
  assert.equal(P.goesAway(140, 0, h), true);
  assert.equal(P.goesAway(30, 0.6, h), true, "flicked");
  assert.equal(P.goesAway(12, 2, h), false, "a tap that slipped is no flick");
  assert.equal(P.goesAway(300, -0.5, h), false, "pushed back up as it was let go");
  assert.equal(P.goesAway(-80, 1, h), false);
});

test("it follows the finger down one to one, grows smaller to a point, and gives little upward", () => {
  assert.equal(P.pulled(0, 100, 844).y, 100);
  assert.equal(P.pulled(30, 100, 844).x, 30);
  assert.ok(P.pulled(0, 200, 844).scale < P.pulled(0, 100, 844).scale);
  assert.equal(P.pulled(0, 5000, 844).scale, P.LEAST);
  assert.equal(P.pulled(0, 5000, 844).cover, 0);
  const up = P.pulled(0, -300, 844);
  assert.ok(up.y > -110 && up.y < -40 && up.scale === 1 && up.cover === 1, String(up.y));
});

test("it lands with its picture over the card's, and only the card's part of it seen", () => {
  const shown = { left: 20, top: 100, width: 350, height: 437.5 };
  const card = { left: 16, top: 300, width: 200, height: 120 };
  const to = P.landing(shown, card);
  const at = (x, y) => [to.x + x * to.scale, to.y + y * to.scale];
  const [cx, cy] = at(shown.left + shown.width / 2, shown.top + shown.height / 2);
  assert.ok(Math.abs(cx - 116) < 0.01 && Math.abs(cy - 360) < 0.01, "centred on it");
  assert.ok(shown.width * to.scale >= card.width - 0.01 && shown.height * to.scale >= card.height - 0.01, "covers it");
  const [t, r, b, l] = to.inset;
  const [x0, y0] = at(l, t);
  const [x1, y1] = at(r, b);
  assert.deepEqual([x0, y0, x1, y1].map((n) => Math.round(n)), [16, 300, 216, 420]);
  assert.equal(Math.round(P.landing(shown, card, true).y + shown.top * P.landing(shown, card, true).scale), 300, "a page lands by its head");
});

test("a build anyone uses plays the pieces", () => {
  assert.equal(K.REVIEW, false);
  for (const p of ["handoff", "seal", "files"]) {
    K.setPlays(p, false);
    assert.equal(K.plays(p), true, "no switch turns one off there");
    K.setPlays(p, true);
  }
});

test("the stylesheet: tokens for colour, nothing that runs at rest, no :has()", () => {
  assert.doesNotMatch(css, /:has\(/);
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgba?\(/i);
  assert.doesNotMatch(css, /infinite/);
  // Drawn for a moment alone: at rest neither is seen.
  assert.match(css, /\.aclr-ln\{[^}]*opacity:0/);
  assert.match(css, /\.seal-r\{[^}]*opacity:0/);
});

const B = await load("asks/byHand");
const settled = () => new Promise((r) => setTimeout(r, 0));

test("an ask is let go of by the member's own command alone, for as long as it is on its way and a moment after", async () => {
  assert.deepEqual(B.letGoBy("ask.answer", { ask: "a" }), ["a"]);
  assert.deepEqual(B.letGoBy("ask.answer_many", { answers: [{ ask: "a", part: "1" }, { ask: "a", part: "2" }, { ask: "b" }] }), ["a", "b"]);
  assert.deepEqual(B.letGoBy("ask.withdraw", { ask: "a", note: "" }), ["a"]);
  assert.deepEqual(B.letGoBy("vault.unlock_for_ask", { ask: "a", part: "1", password: "typed" }), ["a"], "answered with the Vault password");
  assert.deepEqual(B.letGoBy("vault.replace_secret_for_ask", { ask: "a", part: "1", secret: "typed", password: "typed" }), ["a"], "a locked login replaced with it");
  assert.deepEqual(B.letGoBy("vault.settings_unlock", { password: "typed" }), [], "which answers no ask");
  assert.deepEqual(B.letGoBy("thread.snooze", { thread: "t", until: 9 }), ["t"]);
  assert.deepEqual(B.letGoBy("thread.snooze", { thread: "t", until: null }), [], "woken, nothing leaves");
  assert.deepEqual(B.letGoBy("thread.rename", { thread: "t" }), []);

  let at = 1000;
  const now = () => at;
  assert.equal(B.byHand(["remote", "its-thread"], at), false, "taken back by its asker: nobody here did it");
  let took;
  B.sentByHand("ask.answer", { ask: "a1" }, new Promise((r) => (took = r)), now);
  at += 60_000;
  assert.equal(B.byHand(["a1"], at), true, "a slow hub: still on its way");
  took({ ok: true });
  await settled();
  assert.equal(B.byHand(["a1"], at + B.HAND_MS), true);
  assert.equal(B.byHand(["a1"], at + B.HAND_MS + 1), false, "answered in part, and taken back long after: not this member's doing");

  B.sentByHand("ask.withdraw", { ask: "a2" }, Promise.resolve({ ok: false }), now);
  await settled();
  assert.equal(B.byHand(["a2"], at), false, "refused");
  B.sentByHand("vault.unlock_for_ask", { ask: "v1", part: "1", password: "typed" }, Promise.resolve({ ok: true }), now);
  B.sentByHand("vault.unlock_for_ask", { ask: "v2", part: "1", password: "not it" }, Promise.resolve({ ok: false }), now);
  await settled();
  assert.deepEqual([B.byHand(["v1"], at), B.byHand(["v2"], at)], [true, false], "unlocked on its card, and a wrong password");
  B.sentByHand("ask.answer", { ask: "a3" }, Promise.reject(new Error("the line dropped")), now);
  await settled();
  assert.equal(B.byHand(["a3"], at), false, "never sent");
  B.sentByHand("thread.snooze", { thread: "t1", until: 9 }, Promise.resolve({ ok: true }), now);
  await settled();
  assert.equal(B.byHand(["any ask of it", "t1"], at), true, "gone with its thread");
  B.sentByHand("ask.answer", { ask: "a4" }, Promise.resolve({ ok: true }), now);
  await settled();
  B.sentByHand("ask.take_back", { ask: "a4", part: "1" }, Promise.resolve({ ok: true }), now);
  assert.equal(B.byHand(["a4"], at), false, "taken back, it waits again");
});

test("All clear and the hand-over are the member's own: a review whose last ask left by itself is only complete", () => {
  const cleared = src("asks/cleared.ts");
  assert.doesNotMatch(cleared, /handled\(/, "never any press at all, as an answer");
  assert.match(cleared, /was\.length > 0 && was\.every\(/);
  assert.match(cleared, /on\(\) \|\| \(REVIEW && sample\(\)\)/);
  const view = src("asks/AskView.tsx");
  assert.match(view, /if \(hand\) handOff\(rootEl, hand\);/);
  assert.match(view, /completeReviewQueue\(\{ remote: !hand \}\);\s*if \(hand\) leaveLast\(hand, gone\);\s*else backToList\(\);/);
  assert.match(view, /rqMoveOn\(kind, undefined, byHand\(\[props\.id, untrack\(threadId\)\]\) \? kind : null\)/);
  // The header's Snooze beside the list: the review's own while one runs; else it hands over as every other answer does.
  assert.match(view, /const snoozedBeside = \(\) => \{\s*if \(rqOn\(\)\) return void rqSnoozed\(\);/);
  assert.match(view, /handOff\(rootEl, "snoozed"\);\s*openAsk\(next, \{ replace: true \}\);\s*\} else leaveLast\("snoozed", same\);/);
  assert.match(src("asks/NeedsYou.tsx"), /registerReviewQueueSource\([^\n]*untrack\(queueAll\)/, "a review started with no ids of its own opens no ask just acted on");
  assert.match(src("asks/ReviewQueueBar.tsx"), /when=\{props\.waiting > 0 \|\| props\.remote \|\| !plays\("handoff"\)\}/);
  assert.match(src("asks/NeedsYou.tsx"), /announce\("All clear"\)/, "heard as well as seen");
});

test("Quick review in the command bar neither counts nor opens an ask just acted on, though it is still listed", async () => {
  const opened = (globalThis.__n9eOpened = []);
  const [Q, C] = await loadMany(["asks/reviewQueue", "asks/reviewQueuePalette"], {
    "./openAsk": "const openAsk = (id, opts) => void globalThis.__n9eOpened.push([id, opts.project]); const onAskOpenedFromList = () => () => {};",
    "../route": "const place = () => ({ project: null, screen: { kind: 'thread' } });",
  });
  const ask = (id, project, created_at) => ({ id, project, created_at, state: "open", blocking: false, thread: `t-${id}` });
  const asks = [ask("a", "p1", 4), ask("b", "p1", 3), ask("c", "p2", 2), ask("d", "p2", 1)];
  const read = { asks: () => asks, askThreads: () => new Map(), projectOf: (a) => a.project };
  const ctx = { project: "p1", screen: "thread" };
  const bar = () => C.quickReviewCommands(read, ctx)[0];
  const toasts = [];
  const run = (cmd) => cmd.run(ctx, { toast: (x) => toasts.push(x) });
  assert.equal(bar().meta, "2 waiting");

  // One answered in a review, its row not gone yet: neither counted nor opened.
  assert.equal(Q.startReviewQueue("p1", ["a", "b"]), true);
  Q.recordQueueAction("answered", "a");
  assert.equal(bar().meta, "1 waiting");
  run(bar());
  assert.deepEqual(opened.at(-1), ["b", "p1"]);

  // Every one of the place shown acted on: every place's, less those.
  for (const [kind, id] of [["answered", "a"], ["snoozed", "b"], ["dismissed", "c"]]) Q.recordQueueAction(kind, id);
  assert.equal(bar().meta, "1 waiting");
  const drawn = bar();
  run(drawn);
  assert.deepEqual(opened.at(-1), ["d", null]);

  // Acted on after the bar was drawn, the last of them: nothing opens.
  for (const id of ["a", "b", "c", "d"]) Q.recordQueueAction("answered", id);
  assert.deepEqual([bar().meta, bar().offer], ["Inbox clear", "query"]);
  const before = opened.length;
  run(drawn);
  assert.equal(opened.length, before);
  assert.deepEqual(toasts, ["No asks waiting"]);
  Q.clearReviewQueue();
});

test("Jump to next waiting Ask neither counts nor opens an ask just acted on, nor a channel thread's", async () => {
  const [Q, C, S] = await loadMany(["asks/reviewQueue", "asks/reviewQueuePalette", "search/commands"], {
    "./openAsk": "const openAsk = () => {}; const onAskOpenedFromList = () => () => {};",
    "../route": "const place = () => ({ project: null, screen: { kind: 'thread' } });",
  });
  const ask = (id, project, over = {}) => ({ id, project, state: "open", blocking: false, thread: `t-${id}`, ...over });
  const asks = [ask("chat", "p1", { blocking: true }), ask("a", "p1"), ask("b", "p2", { blocking: true }), ask("c", "")];
  const threads = new Map([["t-chat", { id: "t-chat", origin: { kind: "channel" } }]]);
  const read = { asks: () => asks, askThreads: () => threads, projectOf: (a) => a.project };
  const next = () => {
    const ctx = { project: "p1", screen: "thread", asks: C.nextWaitingAsk(read), deliverable: {}, idle: [] };
    const opened = [];
    const cmd = S.paletteCommands(ctx, S.BUILT_IN).find((c) => c.id === "asks.next");
    cmd.run(ctx, { openAsk: (...to) => opened.push(to) });
    return [cmd.meta, ...opened];
  };
  assert.deepEqual(next(), ["3 waiting", ["p2", "b"]], "the blocking one first, wherever it is");

  assert.equal(Q.startReviewQueue(null, ["b", "a", "c"]), true);
  Q.recordQueueAction("answered", "b");
  assert.deepEqual(next(), ["2 waiting", ["p1", "a"]], "answered, its row not gone yet");
  Q.recordQueueAction("snoozed", "a");
  assert.deepEqual(C.nextWaitingAsk(read), { count: 1, first: { id: "c", project: null } }, "one of no project");
  assert.equal(C.quickReviewCommands(read, { project: null, screen: "thread" })[0].meta, next()[0], "as Quick review beside it says");
  Q.recordQueueAction("dismissed", "c");
  assert.deepEqual(next(), ["Inbox clear", ["p1", null]], "none left: the Inbox");
  // An answer that never landed waits again.
  Q.unrecordQueueAction("b");
  assert.deepEqual(next(), ["1 waiting", ["p2", "b"]]);
  Q.clearReviewQueue();
});

test("no pull begins while the browser shows something full screen, by either name it has for it", async () => {
  class El extends EventTarget {
    scrollTop = 0;
    matches = () => false;
    contains = (n) => n === this;
  }
  const was = Object.fromEntries(["Element", "document", "getSelection"].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
  // The moves are listened for on the document (test/after-toast-touch-browser.test.mjs), the finger's down and up on the file.
  const doc = new EventTarget();
  Object.assign(globalThis, { Element: El, document: doc, getSelection: () => null });
  try {
    const root = new El();
    // What it pulls is asked for as a pull begins, and at no other time.
    let begun = 0;
    const stop = P.pullAway(root, { held: () => (begun++, null), leave: () => true });
    const touch = (type, y) => {
      const e = Object.assign(new Event(type, { cancelable: true }), { touches: y === undefined ? [] : [{ identifier: 1, clientX: 100, clientY: y }] });
      (type === "touchmove" ? doc : root).dispatchEvent(e);
      return e.defaultPrevented;
    };
    const pull = () => {
      begun = 0;
      touch("touchstart", 100);
      const taken = touch("touchmove", 180);
      touch("touchend");
      return { begun, taken };
    };
    assert.equal(pull().begun, 1, "a finger down the file begins one");
    for (const name of ["fullscreenElement", "webkitFullscreenElement"]) {
      doc[name] = new El();
      assert.deepEqual(pull(), { begun: 0, taken: false }, name);
      begun = 0;
      assert.equal(stop.land(), false, `${name}: nor does Back carry it to its card`);
      assert.equal(begun, 0);
      doc[name] = null;
      assert.equal(pull().begun, 1, `${name}: left again, it does`);
    }
    stop();
  } finally {
    for (const [k, d] of Object.entries(was)) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
  }
});

test("a finger's drag that is a surface's own is never a pull; a picture's frame, which always says so, still is", () => {
  const list = P.KEEPS.split(", ").map((s) => s.trim());
  assert.ok(list.includes("[data-no-swipe-back]:not(.dla-viewport)"), "a model, a slide's shape, a page's picture, a PDF being edited");
  assert.ok(!list.includes("[data-no-swipe-back]"));
  // A video's controls are in a shadow root, and its bars say no role: named, and looked for on the touch's whole way.
  for (const bar of ["media-time-slider", "media-volume-slider"]) assert.ok(list.includes(bar), bar);
  assert.match(src("kit/pullAway.ts"), /e\.composedPath\(\)[\s\S]{0,200}?path\.some\(\(el\) => el\.matches\(KEEPS\)\)/);
  for (const own of [".dla-3d-host", ".pdfe-overlay[data-drawing]", ".dlv-fill-handle", ".dlv-row-rs", ".dlv-col-rs", "[data-annotating]", ".dla-viewport:not([data-fitted])", "[data-no-pull]"]) assert.ok(list.includes(own), own);
  // The markers it reads are the ones those surfaces draw.
  const adapters = "deliverables/adapters/";
  assert.match(src(`${adapters}ImageAdapter.tsx`), /class="dla-viewport"[\s\S]{0,700}?data-no-swipe-back=/);
  assert.match(src(`${adapters}Model3dAdapter.tsx`), /class="dla-3d-host" data-no-swipe-back=/);
  assert.match(src(`${adapters}PdfAdapter.tsx`), /data-no-swipe-back=\{edit\.active\(\) \? "" : undefined\}/);
  assert.match(src("deliverables/pdf/PdfPageOverlay.tsx"), /data-drawing=\{drawing\(\)/);
  for (const c of ["dlv-fill-handle", "dlv-row-rs", "dlv-col-rs"]) assert.ok(src("deliverables/office/SpreadsheetEditor.tsx").includes(`class="${c}"`), c);
});

test("its bars are all there at rest, and gone once it has come away", () => {
  assert.equal(P.barsAt(1), 1);
  assert.equal(P.barsAt(0.9), 0);
  assert.ok(P.barsAt(0.98) > 0.5, "a flick lets go with them still in sight");
});

test("what a pull is told by its hosts: what is unsaved, its close steps, and only then the way out", () => {
  const page = src("deliverables/DeliverablePage.tsx");
  assert.match(page, /unsaved: \(\) => !!save && save\(\) !== null,\s*steps: async \(\) => !check \|\| \(await check\(\)\),/);
  // Only a picture that holds the file's card stands in for the screen, and only as that screen is truly left.
  assert.match(page, /onLeave\(\(\) => \{[\s\S]{0,420}?if \(seen && cardIn\(seen\.el, props\.id\)\) coverUntilDrawn\([\s\S]{0,140}?markSwipeBackCommitted\(\);\s*landed\(\);\s*\}\);/);
  assert.match(src("deliverables/DeliverableOverlay.tsx"), /unsaved: [^\n]+\n\s*steps: [^\n]+\n\s*leave: \(landed\) => \{\s*closeDeliverableOverlay\(o, \{ landed \}\);/);
  for (const host of ["asks/AskPin.tsx", "asks/NoticeView.tsx"]) assert.match(src(host), /<PinFrame [^\n]*unsaved=\{\(\) => !expanded\(\) && [^\n]*steps=\{async \(\) => expanded\(\) \|\| /, `${host}: from Expanded nothing is closed, so nothing is asked`);
});

test("the stylesheet: a pull lifts the page's pane alone, Compare turns round, its curve is the token", () => {
  assert.match(css, /\.app\.r27>\.main\[data-pull\]\{position:relative;z-index:1\}/);
  assert.doesNotMatch(css, /\.app\.r27>\[data-pull\]/, "never the Deliverable Overlay, which is fixed over the window");
  assert.match(css, /html\[data-morph\]\[dir="rtl"\]\{--mf-start:100%;--mf-out:-48px\}/);
  assert.match(css, /old\(dlv-before\):only-child\{animation:mf-beside 260ms var\(--u-ease-nav\) reverse both,mf-out 90ms linear both\}/, "read no more before the next bar is");
  assert.doesNotMatch(css, /cubic-bezier\(0\.32, ?0\.72, ?0, ?1\)|font:600 /);
  for (const f of ["kit/lockIn.ts", "kit/pullAway.ts"]) assert.doesNotMatch(src(f), /linear\(0, 0\.07/, `${f}: the one spring is spatialTransition.ts's`);
});

test("one move at a time, of the file it is, and each milestone once", () => {
  const morph = src("shell/morph.ts");
  assert.match(morph, /for \(;;\) \{\s*(\/\/[^\n]*\s*)?if \(now !== vt\) return;\s*const at = surface\(\);\s*if \(at\?\.dataset\.placement === to\) return wear\(at\);/);
  assert.match(src("deliverables/DeliverableSurface.tsx"), /morph\(from, p, go, sectionEl\(\)\)/);
  assert.match(src("thread/ThreadLayout.tsx"), /if \(!from \|\| morphing\(\)\) return;/);
  assert.match(src("onboarding/steps.tsx"), /const still = sealedBefore\(\);/);
  assert.match(src("onboarding/host.ts"), /export function forgetVisit\(\): void \{\s*sealed = false;/);
  const devices = src("settings/Devices.tsx");
  assert.match(devices, /str\(d\.member\) === me/, "another member's device is not this code's");
  assert.match(devices, /when=\{!stale\(\) \|\| joined\.device\(\)\}/, "the next link running out does not take Paired away");
  const lock = src("kit/lockIn.ts");
  assert.match(lock, /if \(reducedMotion\(\)\) return void hapticDetent\(\);/);
  assert.equal([...lock.matchAll(/return felt\(/g)].length, 2, "a tap still to come goes with what it belongs to");
});
