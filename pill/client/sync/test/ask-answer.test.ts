// What an answer draws ahead of the hub (src/predict.ts `ask.answer`): the part answered, and the ask gone from the
// copy once every part asked now and required has its answer. A follow-up a condition leaves out (`when`) is not asked,
// so it never keeps an ask open; one a pick brings in is asked, and does.

import { test } from "node:test";
import assert from "node:assert/strict";

import { PREDICT } from "../src/predict.js";
import { activePartIds, evalWhen } from "../src/when.js";
import type { Value } from "../src/when.js";
import type { Json, Row } from "../src/frames.js";

const ASK = "ask_branch";
const choice = (id: string, options: string[], extra: Row = {}): Row => ({
  id,
  required: true,
  spec: { kind: "choice", question: `${id}?`, options: options.map((o) => ({ id: o, label: o })) },
  ...extra,
});
const followUp = (id: string, on: string, option: string, extra: Row = {}): Row => ({
  id,
  required: true,
  spec: { kind: "text", question: `${id}?` },
  when: { selected: { part: on, option } },
  ...extra,
});

/** The ask as the copy holds it after one answer drawn over it: null once it has left the copy. */
function answer(ask: Row, part: string, value: Json): Row | null | undefined {
  const out = PREDICT["ask.answer"]!({ ask: String(ask.id), part, value }, { id: "cmd_1", member: "mem_me", now: 1, all: () => [], get: (kind, key) => (kind === "ask" && key === ask.id ? ask : undefined) });
  assert.equal(out.length, 1);
  return out[0]!.row;
}

test("activePartIds: a follow-up is asked only while the option it hangs on is picked, answered or staged", () => {
  const parts = [choice("venue", ["hall", "park"]), followUp("rain", "venue", "park")];
  assert.deepEqual([...activePartIds(parts)], ["venue"]);
  assert.deepEqual([...activePartIds(parts, (p) => (p === "venue" ? { kind: "chosen", options: ["park"] } : null))], ["venue", "rain"]);
  const answered = [{ ...parts[0], answer: { value: { kind: "chosen", options: ["park"] } } }, parts[1]!];
  assert.deepEqual([...activePartIds(answered)], ["venue", "rain"]);
  // A condition on itself, or on a part it brings in, reads as not holding.
  assert.deepEqual([...activePartIds([{ id: "a", when: { answered: { part: "a" } } }])], []);
});

test("an answer that leaves a follow-up out closes the ask: the part never asked does not keep it open", () => {
  const ask: Row = { id: ASK, state: "open", parts: [choice("venue", ["hall", "park"]), followUp("rain", "venue", "park")] };
  assert.equal(answer(ask, "venue", { kind: "chosen", options: ["hall"] }), null, "gone from the copy: answered");
});

test("an answer that brings a follow-up in keeps the ask open until that is answered too", () => {
  const ask: Row = { id: ASK, state: "open", parts: [choice("venue", ["hall", "park"]), followUp("rain", "venue", "park")] };
  const after = answer(ask, "venue", { kind: "chosen", options: ["park"] });
  assert.ok(after, "still in the copy");
  const parts = after!.parts as Row[];
  assert.deepEqual((parts[0]!.answer as Row).value, { kind: "chosen", options: ["park"] });
  assert.equal(parts[1]!.answer, undefined);
  assert.equal(answer(after!, "rain", { kind: "text", text: "Tents" }), null, "the follow-up answered: gone");
});

test("an optional part asked now never keeps the ask open; a required one does", () => {
  const ask: Row = { id: ASK, state: "open", parts: [choice("a", ["x"]), choice("b", ["y"], { required: false })] };
  assert.equal(answer(ask, "a", { kind: "chosen", options: ["x"] }), null);
  const both: Row = { id: ASK, state: "open", parts: [choice("a", ["x"]), choice("b", ["y"])] };
  assert.ok(answer(both, "a", { kind: "chosen", options: ["x"] }));
});

test("several answers at once draw as one each would: a trigger and its follow-up together leave the copy", () => {
  const ask: Row = { id: ASK, state: "open", parts: [choice("venue", ["hall", "park"]), followUp("rain", "venue", "park"), choice("food", ["us"], { required: false })] };
  const other: Row = { id: "ask_other", state: "open", parts: [choice("p", ["x", "y"])] };
  const get = (kind: string, key: string) => (kind === "ask" ? ({ [ASK]: ask, ask_other: other } as Record<string, Row>)[key] : undefined);
  const out = PREDICT["ask.answer_many"]!(
    {
      answers: [
        { ask: ASK, part: "venue", value: { kind: "chosen", options: ["park"] } },
        { ask: ASK, part: "rain", value: { kind: "text", text: "Tents" } },
        { ask: "ask_other", part: "p", value: { kind: "chosen", options: ["x"] } },
      ],
      through: "web",
    },
    { id: "cmd_2", member: "mem_me", now: 2, all: () => [], get },
  );
  assert.deepEqual(
    out.map((e) => [e.key, e.row]),
    [
      [ASK, null],
      ["ask_other", null],
    ],
    "both answered whole, the optional part left out",
  );
  const half = PREDICT["ask.answer_many"]!({ answers: [{ ask: ASK, part: "venue", value: { kind: "chosen", options: ["park"] } }] }, { id: "cmd_3", member: "mem_me", now: 3, all: () => [], get });
  assert.ok(half[0]!.row, "the follow-up still to answer keeps it in the copy");
});

test("several answers at once: one that brings in a required follow-up keeps the ask, in whatever order they come", () => {
  const ask: Row = { id: ASK, state: "open", parts: [choice("budget", ["low"]), choice("more", ["yes", "no"], { required: false }), followUp("what", "more", "yes")] };
  const given = [
    { ask: ASK, part: "budget", value: { kind: "chosen", options: ["low"] } },
    { ask: ASK, part: "more", value: { kind: "chosen", options: ["yes"] } },
  ];
  const draw = (answers: Json[]) => PREDICT["ask.answer_many"]!({ answers, through: "web" }, { id: "cmd_6", member: "mem_me", now: 1, all: () => [], get: (kind, key) => (kind === "ask" && key === ASK ? ask : undefined) });
  for (const answers of [given, [...given].reverse()]) {
    const out = draw(answers);
    assert.equal(out.length, 1);
    assert.ok(out[0]!.row, "the follow-up is still to answer");
    assert.deepEqual((out[0]!.row!.parts as Row[]).map((p) => !!p.answer), [true, true, false]);
    assert.deepEqual(draw([...answers, { ask: ASK, part: "what", value: { kind: "text", text: "Flowers" } }]).map((e) => e.row), [null], "answered too: gone");
  }
});

// Asks v2, slice 5b: a `file` part answered with uploaded files (`AnswerValue::Files`), as `when.rs` reads it.
const filePart = (id: string, extra: Row = {}): Row => ({ id, required: true, spec: { kind: "file", question: `${id}?`, accept: [".pdf"], several: true }, ...extra });

test("files: answered, and not empty with a file in them; never words, so never equal, any of, or selected", () => {
  const files: Value = { kind: "files", files: ["att_01"] };
  const none: Value = { kind: "files", files: [] };
  const look = (v: Value) => (p: string) => (p === "f" ? v : null);
  assert.equal(evalWhen({ answered: { part: "f" } }, look(files)), true);
  assert.equal(evalWhen({ non_empty: { part: "f" } }, look(files)), true);
  assert.equal(evalWhen({ answered: { part: "f" } }, look(none)), true, "an empty list is an answer still");
  assert.equal(evalWhen({ non_empty: { part: "f" } }, look(none)), false, "but an empty one");
  assert.equal(evalWhen({ non_empty: { part: "f" } }, look({ kind: "files" })), false, "no list: empty");
  for (const leaf of [{ equals: { part: "f", value: "att_01" } }, { any_of: { part: "f", values: ["att_01", ""] } }, { selected: { part: "f", option: "att_01" } }]) {
    assert.equal(evalWhen(leaf, look(files)), false, JSON.stringify(leaf));
  }
  assert.equal(evalWhen({ answered: { part: "f" } }, () => null), false, "not asked: unanswered");
});

test("files staged on a part bring in a follow-up that waits on them, and take it out once removed", () => {
  const parts = [filePart("docs"), { id: "why", required: true, spec: { kind: "text", question: "Why?" }, when: { non_empty: { part: "docs" } } }];
  assert.deepEqual([...activePartIds(parts)], ["docs"]);
  assert.deepEqual([...activePartIds(parts, (p) => (p === "docs" ? { kind: "files", files: ["att_01"] } : null))], ["docs", "why"]);
  assert.deepEqual([...activePartIds(parts, (p) => (p === "docs" ? { kind: "files", files: [] } : null))], ["docs"]);
});

test("ask.answer with files draws the part answered as sent, no `stored` until the hub says it", () => {
  const ask: Row = { id: ASK, state: "open", parts: [filePart("docs"), { id: "more", required: true, spec: { kind: "text", question: "More?" }, when: { answered: { part: "docs" } } }] };
  const after = answer(ask, "docs", { kind: "files", files: ["att_01", "att_02"] });
  assert.ok(after, "the follow-up it brings in keeps it open");
  const docs = (after!.parts as Row[])[0]!;
  assert.deepEqual((docs.answer as Row).value, { kind: "files", files: ["att_01", "att_02"] });
  assert.equal("stored" in ((docs.answer as Row).value as Row), false);
  assert.equal(answer(after!, "more", { kind: "text", text: "That's all" }), null);
  // A single required file part, answered: gone from the copy.
  assert.equal(answer({ id: ASK, state: "open", parts: [filePart("one")] }, "one", { kind: "files", files: ["att_09"] }), null);
});

test("ask.answer_many with files and words together answers the ask whole", () => {
  const ask: Row = { id: ASK, state: "open", parts: [filePart("docs"), { id: "note", required: true, spec: { kind: "text", question: "Note?" } }] };
  const out = PREDICT["ask.answer_many"]!(
    { answers: [{ ask: ASK, part: "docs", value: { kind: "files", files: ["att_01"] } }, { ask: ASK, part: "note", value: { kind: "text", text: "Q3" } }], through: "web" },
    { id: "cmd_2", member: "mem_me", now: 1, all: () => [], get: (kind, key) => (kind === "ask" && key === ASK ? ask : undefined) },
  );
  assert.deepEqual(out.map((e) => [e.kind, e.key, e.row]), [["ask", ASK, null]]);
  // Only the files part: still open, the files drawn as sent.
  const half = PREDICT["ask.answer_many"]!({ answers: [{ ask: ASK, part: "docs", value: { kind: "files", files: ["att_01"] } }] }, { id: "cmd_3", member: "mem_me", now: 1, all: () => [], get: (kind, key) => (kind === "ask" && key === ASK ? ask : undefined) });
  assert.deepEqual(((half[0]!.row!.parts as Row[])[0]!.answer as Row).value, { kind: "files", files: ["att_01"] });
});

// A `model` part's answer (`AnswerValue::Model`), read as `when.rs` reads it (`a_model_answer_reads_as_its_name_or_default`,
// the same cases): a model picked is its name, trimmed; "Use default" is `default`; both are answered; only a model picked
// is not empty; and it is never an option, so never `selected`.
test("a model answer reads as its name or default, as the record reads it", () => {
  const picked: Value = { kind: "model", model: { model: "  claude-opus-5-5 ", harness: "claude-code", effort: "high" } };
  const byDefault: Value = { kind: "model" };
  const blank: Value = { kind: "model", model: { model: "  " } };
  const look = (v: Value) => (p: string) => (p === "p1" ? v : null);
  assert.equal(evalWhen({ equals: { part: "p1", value: "claude-opus-5-5" } }, look(picked)), true);
  assert.equal(evalWhen({ any_of: { part: "p1", values: ["gpt", "claude-opus-5-5"] } }, look(picked)), true);
  assert.equal(evalWhen({ equals: { part: "p1", value: "default" } }, look(byDefault)), true);
  assert.equal(evalWhen({ equals: { part: "p1", value: "default" } }, look(picked)), false);
  assert.equal(evalWhen({ selected: { part: "p1", option: "claude-opus-5-5" } }, look(picked)), false);
  for (const value of [picked, byDefault, blank]) assert.equal(evalWhen({ answered: { part: "p1" } }, look(value)), true, JSON.stringify(value));
  assert.equal(evalWhen({ non_empty: { part: "p1" } }, look(picked)), true);
  assert.equal(evalWhen({ non_empty: { part: "p1" } }, look(byDefault)), false);
  assert.equal(evalWhen({ non_empty: { part: "p1" } }, look(blank)), false);
  // The record writes "Use default" with no `model`; a `null` one reads the same.
  assert.equal(evalWhen({ equals: { part: "p1", value: "default" } }, look({ kind: "model", model: null })), true);
});

const modelPart = (id: string, extra: Row = {}): Row => ({ id, required: true, spec: { kind: "model", question: `${id}?`, allow_clear: true }, ...extra });

test("ask.answer with a model draws it as the record writes it, and the ask leaves the copy on its last required part", () => {
  const ask: Row = {
    id: ASK,
    state: "open",
    parts: [modelPart("hive"), { id: "why", required: true, spec: { kind: "text", question: "Why?" }, when: { equals: { part: "hive", value: "default" } } }],
  };
  const picked = { kind: "model", model: { model: " claude-opus-5-5 ", harness: "claude-code ", effort: "" } };
  // A model picked: the follow-up on "default" is not asked, so the ask is answered and leaves the copy.
  assert.equal(answer(ask, "hive", picked), null);
  // Drawn trimmed, an empty effort left out.
  const kept = answer({ ...ask, parts: [modelPart("hive"), modelPart("workhorse")] }, "hive", picked);
  assert.deepEqual(((kept!.parts as Row[])[0]!.answer as Row).value, { kind: "model", model: { model: "claude-opus-5-5", harness: "claude-code" } });
  // "Use default" brings in the follow-up, so the ask stays open until it is answered.
  const after = answer(ask, "hive", { kind: "model" });
  assert.ok(after, "the follow-up on default keeps it open");
  assert.deepEqual(((after!.parts as Row[])[0]!.answer as Row).value, { kind: "model" });
  assert.equal(answer(after!, "why", { kind: "text", text: "Cheaper" }), null);
});

test("ask.answer draws the comment with its files and references, each once, as the hub keeps them on the answer", () => {
  const ask: Row = { id: ASK, state: "open", parts: [choice("venue", ["hall", "park"]), followUp("rain", "venue", "park")] };
  const out = PREDICT["ask.answer"]!(
    {
      ask: ASK,
      part: "venue",
      value: { kind: "chosen", options: ["park"] },
      note: "  See the floor plan.  ",
      note_files: ["att_plan", "att_plan", "att_photo"],
      note_refs: [
        { kind: "item", id: "itm_1", title: "Book the venue" },
        { kind: "thread", id: "thr_1" },
        { kind: "item", id: "itm_1" },
        { kind: "", id: "x" },
      ],
    },
    { id: "cmd_4", member: "mem_me", now: 1, all: () => [], get: (kind, key) => (kind === "ask" && key === ASK ? ask : undefined) },
  );
  const given = ((out[0]!.row!.parts as Row[])[0]!.answer ?? {}) as Row;
  assert.equal(given.note, "See the floor plan.");
  assert.deepEqual(given.note_files, ["att_plan", "att_photo"]);
  assert.equal("note_stored" in given, false, "what the hub kept of each file is the hub's alone to say");
  assert.deepEqual(given.note_refs, [
    { kind: "task", id: "itm_1", title: "Book the venue", read_with: [] },
    { kind: "thread", id: "thr_1", title: "", read_with: [] },
  ]);
  // An attachment-only comment: no note, the files still drawn; nothing at all leaves every field out.
  const bare = answer({ id: ASK, state: "open", parts: [choice("venue", ["hall", "park"]), followUp("rain", "venue", "park")] }, "venue", { kind: "chosen", options: ["park"] });
  const none = ((bare!.parts as Row[])[0]!.answer ?? {}) as Row;
  for (const k of ["note", "note_files", "note_refs"]) assert.equal(k in none, false, k);
});

test("ask.answer_many draws each answer's comment files and references, words answers too", () => {
  const ask: Row = { id: ASK, state: "open", parts: [filePart("docs"), { id: "why", required: true, spec: { kind: "text", question: "Why?" } }, { id: "more", required: true, spec: { kind: "text", question: "More?" } }] };
  const out = PREDICT["ask.answer_many"]!(
    {
      answers: [
        { ask: ASK, part: "docs", value: { kind: "files", files: ["att_01"] }, note_files: ["att_shot"] },
        { ask: ASK, part: "why", value: { kind: "text", text: "Q3" }, note_refs: [{ kind: "project", id: "prj_1" }] },
      ],
      through: "web",
    },
    { id: "cmd_5", member: "mem_me", now: 1, all: () => [], get: (kind, key) => (kind === "ask" && key === ASK ? ask : undefined) },
  );
  const parts = out[0]!.row!.parts as Row[];
  assert.deepEqual((parts[0]!.answer as Row).note_files, ["att_shot"]);
  assert.deepEqual((parts[1]!.answer as Row).note_refs, [{ kind: "project", id: "prj_1", title: "", read_with: [] }]);
  assert.equal((parts[1]!.answer as Row).through, "web");
});
