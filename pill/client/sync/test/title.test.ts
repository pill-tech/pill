// What a thread is named from its first message (src/title.ts), on the cases the hub's own rule is held to
// (record/src/reduce/run.rs `title_from`): the name drawn at Send is the one the hub's row brings.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { titleFrom, titleOfPlain } from "../src/title.js";
import { PREDICT } from "../src/predict.js";
import type { Json, Row } from "../src/frames.js";

const here = dirname(fileURLToPath(import.meta.url));
const { cases } = JSON.parse(readFileSync(resolve(here, "../../../../crates/proto/fixtures/thread_titles.json"), "utf8")) as { cases: { text: string; title: string }[] };
const marked = (text: string) => text.includes("](pill-") || text.includes("<!-- pill:");

test("a title is the first line that says anything, whole up to sixty characters, else cut at a word", () => {
  const plain = cases.filter((c) => !marked(c.text));
  assert.ok(plain.length > 8);
  for (const c of plain) {
    assert.equal(titleFrom(c.text), c.title, JSON.stringify(c.text));
    assert.equal(titleOfPlain(c.text), c.title);
  }
});

test("words with a chip or a long paste in them are not named here: the page reads what each is called", () => {
  const held = cases.filter((c) => marked(c.text));
  assert.ok(held.length >= 4);
  for (const c of held) assert.equal(titleOfPlain(c.text), "");
  assert.equal(titleOfPlain("Look at [[pill:ref:thread:thr_01JD0000000000000000000001]]"), "");
});

const send = (row: Row, args: Record<string, Json>, name = "thread.send") =>
  PREDICT[name]!({ thread: "thr_t", ...args } as Json, { id: "cmd_t1", member: "mem_me", now: 5, all: () => [], get: (kind, key) => (kind === "thread" && key === "thr_t" ? row : undefined) })[0]!.row!;

test("a thread with no title is drawn named from the message sent into it, so a reload draws the name too", () => {
  const row: Row = { id: "thr_t", title: "", queued: [], rev: 0 };
  assert.equal(send(row, { text: "Plan the launch\nthen rest" }).title, "Plan the launch");
  assert.equal(send({ ...row, rev: 4, named_by: "auto" }, { text: "Plan the launch" }).title, "Plan the launch", "the hub's row, its name not in yet");
  assert.equal(send(row, { text: "Plan it", refs: [{ kind: "thread", id: "thr_x" }] }, "thread.send_attached").title, "Plan it");
  assert.equal(send({ ...row, title: "Mine" }, { text: "Plan the launch" }).title, "Mine");
  assert.equal(send({ ...row, rev: 4, named_by: "member" }, { text: "Plan the launch" }).title, "", "a member's own blank name stands");
  assert.equal(send(row, { text: "[[pill:ref:thread:thr_01JD0000000000000000000001]]" }, "thread.send_attached").title, "");
});
