// A turn's height before it is drawn (thread/turnHeight.ts): from what it holds and the pane's width, no page read.
// Longer words, a narrower pane, code and cards make it taller; the same turn at the same width is worked out once.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const [{ textHeight, turnHeight, turnEstimator }, { setMetrics }, { DEVICE_DEFAULTS }] = await loadMany(["thread/turnHeight", "appearance/metrics", "appearance/device"]);

const ag = (key, blocks) => ({ kind: "ag", key, head: key, harness: null, model: null, at: 0, end: 0, blocks, live: false, how: null, error: null, ended: null });
const text = (t) => ({ kind: "text", key: "x", text: t, open: true, at: 0, end: 0 });

test("longer words and a narrower pane are taller; a blank line is a gap, not a line", () => {
  const para = "word ".repeat(200);
  assert.ok(textHeight(para, 400) > textHeight(para, 1000));
  assert.ok(textHeight(para + para, 700) > textHeight(para, 700));
  assert.ok(textHeight("a\n\nb", 700) < textHeight("a\nx\nb", 700));
});

test("code lines are not wrapped unless the member has them wrap, each its own line", () => {
  const code = "```\n" + Array.from({ length: 30 }, () => "x".repeat(300)).join("\n") + "\n```";
  const h = textHeight(code, 400);
  assert.ok(h >= 30 * 20 && h < 30 * 20 + 80, `${h}`);
});

test("with long lines wrapped a long line of code is as many lines as the block is wide for, and an estimate kept is worked out again", (t) => {
  const code = (n) => "```\n" + Array.from({ length: 30 }, () => "x".repeat(n)).join("\n") + "\n```";
  const est = turnEstimator();
  const long = ag("long", [text(code(300))]);
  const [flat, short, kept] = [textHeight(code(300), 400), textHeight(code(20), 400), est(long, 400)];
  t.after(() => setMetrics(DEVICE_DEFAULTS));
  setMetrics(DEVICE_DEFAULTS, false, true);
  // 376px between the block's paddings holds 48 characters of 7.8px: 300 take 7 lines.
  assert.equal(textHeight(code(300), 400) - flat, 30 * 6 * 20);
  assert.equal(textHeight(code(20), 400), short, "a line that fits is one line");
  assert.ok(textHeight(code(300), 800) < textHeight(code(300), 400), "a wider pane, fewer");
  assert.ok(est(long, 400) > kept + 30 * 5 * 20);
  setMetrics(DEVICE_DEFAULTS);
  assert.equal(est(long, 400), kept);
});

test("a reply with cards and work is taller than its words alone, and each estimate errs tall of the words", () => {
  const words = ag("a", [text("hello ".repeat(80))]);
  const more = ag("b", [text("hello ".repeat(80)), { kind: "work", key: "w", items: [], from: 0, to: 0, open: false }, { kind: "ask", key: "k", ask: "a", at: 0, end: 0 }]);
  assert.ok(turnHeight(more, 800) > turnHeight(words, 800));
  assert.ok(turnHeight(words, 800) >= textHeight("hello ".repeat(80), 800 - 24));
  const me = { kind: "me", key: "m", text: "short", at: 0, from: null, mentions: [] };
  assert.ok(turnHeight(me, 390) >= 40 && turnHeight(me, 390) < 120, `${turnHeight(me, 390)}`);
  assert.ok(turnHeight({ kind: "sys", key: "s", summary: "x", text: "x", at: 0, from: null }, 800) < 80);
});

test("a long paste sent is as tall as its chip; an outside sender's marks are as tall as their words", () => {
  const log = Array.from({ length: 84 }, (_, i) => `2026-12-21T10:00:00Z INFO hub: tick ${i}`).join("\n");
  const me = (words, more = {}) => ({ kind: "me", key: "m", text: words, at: 0, from: { kind: "member", member: "mem_1" }, mentions: [], ...more });
  const sent = `<!-- pill:paste:sp_a -->\n${log}\n<!-- /pill:paste:sp_a -->`;
  assert.equal(turnHeight(me(sent), 900), turnHeight(me("Log, 84 lines"), 900));
  assert.ok(turnHeight(me(sent), 900) < 120, `${turnHeight(me(sent), 900)}`);
  assert.equal(turnHeight(me(`This is Log A: \n\n${sent.replace("sp_a -->", "sp_a join=both -->")}\n\n and more`), 900), turnHeight(me("This is Log A: Log, 84 lines and more"), 900));
  // Drawn whole: as tall as it is.
  assert.ok(turnHeight(me(sent, { via: "iMessage" }), 900) > 84 * 20);
  assert.ok(turnHeight(me(log), 900) > 84 * 20, "words sent as words too");
});

test("an unlaid-out pane (width 0) is taken as a usual one, never as no room", () => {
  const t = ag("a", [text("hello ".repeat(300))]);
  assert.ok(Number.isFinite(turnHeight(t, 0)) && turnHeight(t, 0) < turnHeight(t, 300));
});

test("kept by turn and width: the same turn made anew is not worked out again, another width or more words is", () => {
  const est = turnEstimator();
  const a = ag("a", [text("hello ".repeat(100))]);
  const h = est(a, 800);
  assert.equal(est({ ...a }, 800), h);
  assert.ok(est(a, 400) > h);
  assert.ok(est(ag("a", [text("hello ".repeat(400))]), 800) > h);
});

test("worked out for widths in 16px steps: a pane resized a pixel at a time gives the same estimate until it crossed one", () => {
  const est = turnEstimator();
  const a = ag("a", [text("hello ".repeat(1000))]);
  // Worked out at each width as it is, these differ; asked in steps, both are 800's.
  assert.notEqual(turnHeight(a, 793), turnHeight(a, 807), "the widths wrap the words otherwise");
  assert.equal(est(a, 793), turnHeight(a, 800));
  assert.equal(est(a, 807), turnHeight(a, 800));
  assert.equal(est(a, 830), turnHeight(a, 832));
  // Not laid out yet (no width): as before, a usual pane.
  assert.equal(est(ag("b", [text("hi")]), 0), turnHeight(ag("b", [text("hi")]), 0));
});
