// What the member does elsewhere that the hub tells a thread, drawn on that thread ahead of the hub's answer
// (src/predict.ts `wakeEdits`): an ask answered (`ask.answer`, `ask.answer_many`) or dismissed with a note
// (`ask.withdraw`), a deliverable's notes sent (`deliverable.note_send_batch`, `deliverable.note_add` with `send`,
// drawn from the command's words alone: the copy holds no deliverable rows, `frames.ts` `KINDS`). Drawn as the hub's
// message waiting in the thread's queue (`local`), the thread woken where nothing holds it (`woke`); once the hub's own
// message holds it, nothing more is drawn, then or after. Every row these tests hand the predictors is of a kind the
// copy holds.

import { test } from "node:test";
import assert from "node:assert/strict";

import { PREDICT } from "../src/predict.js";
import type { Edit } from "../src/predict.js";
import { KINDS } from "../src/frames.js";
import type { Json, Row } from "../src/frames.js";

const T = "thr_asker";
const T2 = "thr_merged";
const ME = "mem_me";
let n = 0;
/** A fresh command id: what a wake saw first, and the hub's copy it took, are kept by it. */
const cmd = () => `cmd_wake_${++n}`;

type Rows = Record<string, Record<string, Row>>;
const HELD = new Set(Object.values(KINDS).flat());
function run(name: string, args: Json, rows: Rows, id = cmd(), now = 5_000): Edit[] {
  // Only kinds the copy holds: a predictor reading any other would read nothing in the app (`copy.ts` drops them).
  for (const kind of Object.keys(rows)) assert.ok(HELD.has(kind), `${kind} is a kind the copy holds`);
  return PREDICT[name]!(args, {
    id,
    member: ME,
    now,
    get: (kind, key) => rows[kind]?.[key],
    all: (kind) => Object.entries(rows[kind] ?? {}),
  });
}
const threadEdit = (edits: Edit[], key = T) => edits.find((e) => e.kind === "thread" && e.key === key)?.row ?? undefined;
const queuedOf = (row: Row | undefined) => (row?.queued ?? []) as Row[];

const thread = (state: string, more: Row = {}): Row => ({ id: T, state, queued: [], ...more });
const textAsk = (more: Row = {}): Row => ({
  id: "ask_a",
  state: "open",
  title: " Ship it? ",
  thread: T,
  parts: [{ id: "p", required: true, spec: { kind: "text", question: "?" } }],
  ...more,
});
const ANSWERED = "What happened:\n- The member answered your ask \u201cShip it?\u201d:\n  If you still need something from them, raise a new ask.";

test("an answer that closes an ask draws the hub's told message on the asking thread, and wakes it", () => {
  const id = cmd();
  const out = run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } }, { ask: { ask_a: textAsk() }, thread: { [T]: thread("asleep") } }, id);
  assert.deepEqual(out[0], { kind: "ask", key: "ask_a", row: null });
  const row = threadEdit(out)!;
  assert.equal(row.state, "running");
  assert.deepEqual(queuedOf(row), [
    { id: `${id}:${T}`, text: ANSWERED, by: { kind: "hub" }, at: 5_000, local: true, cmd: id, heads: ["The member answered your ask \u201cShip it?\u201d"], directed_by: { member: ME, depth: 0, root_thread: T }, woke: true },
  ]);
  // Warm wakes too.
  assert.equal(threadEdit(run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } }, { ask: { ask_a: textAsk() }, thread: { [T]: thread("warm") } }))!.state, "running");
});

test("an answer's wake carries the member's word where the hub's told message will, and only there", () => {
  // `reduce/ask.rs::told_asker` (`hands_word`, `carries_word`), `tell_each`, `reduce/direct.rs::of_message`.
  const mine = { member: ME, depth: 0, root_thread: T };
  const wordOf = (edits: Edit[]) => queuedOf(threadEdit(edits)).at(-1)!.directed_by;
  const one = (spec: Row, value: Row, id = "p", on: Row = {}) =>
    wordOf(run("ask.answer", { ask: "ask_a", part: id, value }, { ask: { ask_a: textAsk({ parts: [{ id, required: true, spec }] }) }, thread: { [T]: thread("asleep", on) } }));
  const text = { kind: "text", text: "Go on." };
  const yes = { kind: "yes" };
  const job = (args: Row): Row => ({ kind: "change", of: { kind: "setting", command: { name: "job.start", args } } });
  const choice: Row = { kind: "choice", options: [{ id: "a", label: "A" }] };
  const chosen = { kind: "chosen", options: ["a"] };
  for (const [why, spec, value] of [
    ["a yes", { kind: "approve" }, yes],
    ["words where words were asked", { kind: "text" }, text],
    ["an option", choice, chosen],
    ["a job on its own machine", job({ command: "ls" }), yes],
  ] as Array<[string, Row, Row]>) assert.deepEqual(one(spec, value), mine, why);
  for (const [why, spec, value, id] of [
    ["a no", { kind: "approve" }, { kind: "no" }],
    ["words in place of a yes", { kind: "approve" }, text],
    ["words in place of an option", choice, text],
    ["a command on another machine", job({ command: "ls", node: "nod_1" }), yes],
    ["a card's share", choice, chosen, "share"],
  ] as Array<[string, Row, Row, string?]>) assert.equal(one(spec, value, id), undefined, why);

  // A contact's conversation and a routine's thread carry none; the owner's own assistant thread does.
  assert.equal(one({ kind: "approve" }, yes, "p", { origin: { kind: "routine", routine: "rtn_1" } }), undefined);
  assert.equal(one({ kind: "approve" }, yes, "p", { assistant: { contact_id: "ctc_1", contact_tier: "trusted" } }), undefined);
  assert.deepEqual(one({ kind: "approve" }, yes, "p", { origin: { kind: "member", member: ME }, assistant: { contact_id: "ctc_1", contact_tier: "owner" } }), mine);

  // A dismissal's note never does.
  assert.equal(wordOf(run("ask.withdraw", { ask: "ask_a", note: "Not now." }, { ask: { ask_a: textAsk() }, thread: { [T]: thread("asleep") } })), undefined);

  // Every answer told must hand it on: another part's no, given before or in the same batch (an optional one after the
  // ask closed too), or another ask's.
  const part = (id: string, more: Row = {}): Row => ({ id, required: true, spec: { kind: "approve" }, ...more });
  const no = { value: { kind: "no" }, by: ME, at: 1 };
  assert.equal(wordOf(run("ask.answer", { ask: "ask_a", part: "p", value: yes }, { ask: { ask_a: textAsk({ parts: [part("p"), part("q", { answer: no })] }) }, thread: { [T]: thread("asleep") } })), undefined);
  const many = (parts: Row[], answers: Row[], others: Record<string, Row> = {}) =>
    wordOf(run("ask.answer_many", { answers }, { ask: { ask_a: textAsk({ parts }), ...others }, thread: { [T]: thread("asleep") } }));
  const say = (id: string, value: Row, ask = "ask_a"): Row => ({ ask, part: id, value });
  const optional = [part("p"), part("q", { required: false })];
  assert.deepEqual(many(optional, [say("p", yes), say("q", yes)]), mine);
  assert.equal(many(optional, [say("p", yes), say("q", { kind: "no" })]), undefined);
  assert.equal(many(optional, [say("q", { kind: "no" }), say("p", yes)]), undefined);
  const other = { ask_b: textAsk({ id: "ask_b", title: "Where?", parts: [part("p")] }) };
  assert.deepEqual(many([part("p")], [say("p", yes), say("p", yes, "ask_b")], other), mine);
  assert.equal(many([part("p")], [say("p", yes), say("p", { kind: "no" }, "ask_b")], other), undefined);
});

test("an ask Hive answered a part of is told as Hive's answer, as the hub's `who` says", () => {
  const ask = textAsk({ parts: [{ id: "h", required: true, spec: { kind: "text" }, answer: { value: { kind: "text", text: "ok" }, by: null, hive: "thr_hive", at: 1 } }, { id: "p", required: true, spec: { kind: "text" } }] });
  const row = threadEdit(run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } }, { ask: { ask_a: ask }, thread: { [T]: thread("asleep") } }))!;
  assert.deepEqual(queuedOf(row)[0]!.heads, ["Hive answered your ask \u201cShip it?\u201d"]);
  // A member's earlier answer is the member's.
  const member = textAsk({ parts: [{ id: "h", required: true, spec: { kind: "text" }, answer: { value: { kind: "text", text: "ok" }, by: "mem_x", at: 1 } }, { id: "p", required: true, spec: { kind: "text" } }] });
  const theirs = threadEdit(run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } }, { ask: { ask_a: member }, thread: { [T]: thread("asleep") } }))!;
  assert.deepEqual(queuedOf(theirs)[0]!.heads, ["The member answered your ask \u201cShip it?\u201d"]);
});

test("an answer that leaves the ask open, a secret's, or one to a harness's ask wakes nobody", () => {
  const two = textAsk({ parts: [{ id: "p", required: true, spec: { kind: "text" } }, { id: "q", required: true, spec: { kind: "text" } }] });
  const partial = run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } }, { ask: { ask_a: two }, thread: { [T]: thread("asleep") } });
  assert.equal(partial.length, 1);
  assert.equal(partial[0]!.kind, "ask");
  const secret = textAsk({ parts: [{ id: "p", required: true, spec: { kind: "secret" } }] });
  assert.deepEqual(run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "given", value: "hunter2" } }, { ask: { ask_a: secret }, thread: { [T]: thread("asleep") } }), []);
  const harness = run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } }, { ask: { ask_a: textAsk({ from: "harness" }) }, thread: { [T]: thread("asleep") } });
  assert.deepEqual(harness, [{ kind: "ask", key: "ask_a", row: null }]);
  // No thread in the copy: the ask alone.
  assert.deepEqual(run("ask.answer", { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } }, { ask: { ask_a: textAsk() } }), [{ kind: "ask", key: "ask_a", row: null }]);
});

test("a settled thread is never brought back; one running, waiting, parked or held by its project is queued for, not woken", () => {
  const ans = { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } };
  assert.equal(threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread("archived") } })), undefined);
  for (const state of ["running", "queued", "parked"]) {
    const row = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread(state) } }))!;
    assert.equal(row.state, state, state);
    assert.equal(queuedOf(row).length, 1, state);
    assert.equal(queuedOf(row)[0]!.woke, undefined, `${state}: not woken here`);
  }
  for (const state of ["paused", "stopped", "archived"]) {
    const row = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread("asleep", { project: "prj_1" }) }, project: { prj_1: { id: "prj_1", state } } }))!;
    assert.equal(row.state, "asleep", `project ${state}`);
    assert.equal(queuedOf(row).length, 1, `project ${state}`);
  }
  const active = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread("asleep", { project: "prj_1" }) }, project: { prj_1: { id: "prj_1", state: "active" } } }))!;
  assert.equal(active.state, "running");
});

test("a thread woken reads as the hub writes one that begins to run: what its turn takes unsaid, nothing left of a turn before", () => {
  // `record/src/ctx.rs`, `stored!(Thread)`: written running, `turn_message` is none and `turn_unsaid` true, until the
  // hub says which message the turn took. Its head may be a member's, waiting there before the wake.
  const ans = { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } };
  const mine: Row = { id: "msg_1", text: "Next.", by: { kind: "member", member: ME }, at: 1 };
  for (const state of ["warm", "asleep"]) {
    for (const queued of [[], [mine]]) {
      const id = cmd();
      const row = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread(state, { queued }) } }, id))!;
      assert.equal(row.state, "running", state);
      assert.equal(row.turn_unsaid, true, state);
      assert.equal("turn_message" in row, false, state);
      assert.deepEqual(queuedOf(row).map((q) => [q.id, q.woke]), [...queued.map((q) => [q.id, undefined]), [`${id}:${T}`, true]], "the wake after what waited");
    }
  }
  // Settled while a turn ran, then restored, both ahead of the hub: the row still says what that turn took, when it
  // began, where it ran and what it waited for. None of it is the new turn's.
  const old: Row = {
    turn_message: "msg_0",
    running_since: 7,
    sandbox_status: { state: "waking", since: 7 },
    lease_wait: { kind: "account", since: 7 },
    turn_in_sandbox: true,
    turn_sandbox_provider: "sbx_1",
    turn_sandbox_workspace: "/workspace",
    turn_in_vm: true,
    turn_off_machines: "trn_1",
    turn_node: "nod_1",
  };
  const rows: Rows = { ask: { ask_a: textAsk() }, thread: { [T]: thread("running", { turn: "trn_1", ...old, queued: [mine] }) } };
  for (const name of ["thread.archive", "thread.unarchive"]) rows.thread![T] = threadEdit(run(name, { thread: T }, rows))!;
  assert.equal(rows.thread![T]!.state, "asleep", "the premise: restored");
  for (const [k, v] of Object.entries(old)) assert.deepEqual(rows.thread![T]![k], v, `the premise: the old turn's ${k} still said`);
  const again = threadEdit(run("ask.answer", ans, rows))!;
  assert.deepEqual([again.state, again.turn_unsaid], ["running", true]);
  assert.deepEqual(Object.keys(old).filter((k) => k in again), [], "nothing of the turn before");
});

test("a thread woken with work its runtime still holds keeps where that work runs, as the hub does", () => {
  // `record/src/ctx.rs`, `stored!(Thread)`: `works_on`, held work in a thread neither put away nor asleep.
  const ans = { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } };
  const place: Row = { turn_in_sandbox: true, turn_sandbox_provider: "sbx_1", turn_sandbox_workspace: "/workspace", turn_in_vm: true };
  const turns: Row = { turn_message: "msg_0", running_since: 7, sandbox_status: { state: "waking", since: 7 }, lease_wait: { kind: "account", since: 7 }, turn_off_machines: "trn_1", turn_node: "nod_1" };
  const woken = (state: string, more: Row) => threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread(state, { ...place, ...turns, ...more }) } }))!;
  const held = woken("warm", { holds_work: true });
  assert.deepEqual([held.state, held.turn_unsaid, held.holds_work], ["running", true, true]);
  for (const [k, v] of Object.entries(place)) assert.deepEqual(held[k], v, `${k} is the held work's`);
  assert.deepEqual(Object.keys(turns).filter((k) => k in held), [], "the rest was the turn before's alone");
  for (const [state, more] of [["warm", {}], ["warm", { holds_work: false }], ["asleep", { holds_work: true }]] as [string, Row][]) {
    const row = woken(state, more);
    assert.equal(row.state, "running", state);
    assert.deepEqual(Object.keys({ ...place, ...turns }).filter((k) => k in row), [], `nothing works on: ${state} ${JSON.stringify(more)}`);
  }
});

test("a thread the wake does not start keeps what its row says of its turn", () => {
  const ans = { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } };
  const said = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread("running", { turn_message: "msg_1", running_since: 7 }) } }))!;
  assert.deepEqual([said.state, said.turn_message, said.running_since, "turn_unsaid" in said], ["running", "msg_1", 7, false]);
  // The node has the message its turn took: nothing queued is that turn's.
  const has = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread("running") } }))!;
  assert.equal("turn_unsaid" in has, false);
  const unsaid = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread("running", { turn_unsaid: true }) } }))!;
  assert.equal(unsaid.turn_unsaid, true);
  for (const state of ["queued", "parked"]) assert.equal("turn_unsaid" in threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread(state) } }))!, false, state);
  const paused = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk() }, thread: { [T]: thread("warm", { project: "prj_1" }) }, project: { prj_1: { id: "prj_1", state: "paused" } } }))!;
  assert.deepEqual([paused.state, "turn_unsaid" in paused], ["warm", false]);
  const blocked = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk(), ask_b: { id: "ask_b", state: "open", blocking: true, thread: T, title: "Other", parts: [] } }, thread: { [T]: thread("warm") } }))!;
  assert.deepEqual([blocked.state, "turn_unsaid" in blocked], ["warm", false]);
});

test("another open blocking ask of the thread's keeps it from waking; the one answered, or one not blocking, does not", () => {
  const ans = { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } };
  const blocking = (thread: string, more: Row = {}): Row => ({ id: "ask_b", state: "open", blocking: true, thread, title: "Other", parts: [], ...more });
  const held = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk({ blocking: true }), ask_b: blocking(T) }, thread: { [T]: thread("asleep") } }))!;
  assert.equal(held.state, "asleep");
  assert.equal(queuedOf(held).length, 1);
  // Only an ask the thread raised holds it, as the hub's `blocked_by` and the app's `takesNow` read it: never one a draft
  // of the thread's was merged into.
  const merged = threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk(), ask_b: blocking("thr_x", { merged: [{ thread: T }] }) }, thread: { [T]: thread("asleep") } }))!;
  assert.equal(merged.state, "running");
  for (const other of [blocking(T, { blocking: false }), blocking(T, { state: "answered" }), blocking("thr_x")]) {
    assert.equal(threadEdit(run("ask.answer", ans, { ask: { ask_a: textAsk({ blocking: true }), ask_b: other }, thread: { [T]: thread("asleep") } }))!.state, "running");
  }
});

test("once the hub's told message holds the answer, nothing more is drawn, nor after a turn took it", () => {
  const id = cmd();
  const ans = { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } };
  const ask = { ask_a: textAsk() };
  assert.equal(queuedOf(threadEdit(run("ask.answer", ans, { ask, thread: { [T]: thread("asleep") } }, id))).length, 1);
  // The hub's batch is in before its answer: its told message, in its own words, holds the answer.
  const hubs = { id: "told:01", text: "What happened:\n- The member answered your ask \u201cShip it?\u201d:\n  - Ship it?: yes\n  If you still need something from them, raise a new ask.", by: { kind: "hub" }, at: 5_001 };
  assert.deepEqual(run("ask.answer", ans, { ask, thread: { [T]: thread("running", { queued: [hubs] }) } }, id), [{ kind: "ask", key: "ask_a", row: null }]);
  // A turn took it before the answer came: still nothing drawn again.
  assert.deepEqual(run("ask.answer", ans, { ask, thread: { [T]: thread("running") } }, id), [{ kind: "ask", key: "ask_a", row: null }]);
});

test("joined into the hub's told message still waiting, it is the hub's copy; one that held it before is not", () => {
  const ans = { ask: "ask_a", part: "p", value: { kind: "text", text: "yes" } };
  const ask = { ask_a: textAsk() };
  const waiting = { id: "told:01", text: "What happened:\n- Check-in: look over running work.", by: { kind: "hub" }, at: 1 };
  const id = cmd();
  const first = threadEdit(run("ask.answer", ans, { ask, thread: { [T]: thread("queued", { queued: [waiting] }) } }, id))!;
  assert.deepEqual(queuedOf(first).map((q) => q.id), ["told:01", `${id}:${T}`]);
  const joined = { ...waiting, text: `${waiting.text}\n- The member answered your ask \u201cShip it?\u201d:\n  - Ship it?: yes` };
  assert.deepEqual(run("ask.answer", ans, { ask, thread: { [T]: thread("queued", { queued: [joined] }) } }, id), [{ kind: "ask", key: "ask_a", row: null }]);

  // An older told message of the same words, waiting when first drawn, is not this answer's copy.
  const old = { id: "told:00", text: "What happened:\n- The member answered your ask \u201cShip it?\u201d:\n  - Ship it?: no", by: { kind: "hub" }, at: 1 };
  const other = cmd();
  const drawn = threadEdit(run("ask.answer", ans, { ask, thread: { [T]: thread("queued", { queued: [old] }) } }, other))!;
  assert.deepEqual(queuedOf(drawn).map((q) => q.id), ["told:00", `${other}:${T}`]);
  // Nor is the member's own message, nor a local copy, nor one not told (`told:`).
  const notCopies: Row[] = [
    { id: "m1", text: ANSWERED, by: { kind: "member", member: ME }, at: 1 },
    { id: "x1", text: ANSWERED, by: { kind: "hub" }, at: 1, local: true },
    { id: "deliverable-notes:1", text: ANSWERED, by: { kind: "hub" }, at: 1 },
  ];
  const third = cmd();
  run("ask.answer", ans, { ask, thread: { [T]: thread("queued") } }, third);
  const after = threadEdit(run("ask.answer", ans, { ask, thread: { [T]: thread("queued", { queued: notCopies }) } }, third))!;
  assert.equal(queuedOf(after).at(-1)!.id, `${third}:${T}`);
});

test("a dismissal without a note goes quietly; with one, each thread that asked is told it in the hub's words", () => {
  const ask = textAsk({ id: "ask_d", title: "Deploy?", merged: [{ thread: T2 }, { thread: T }, { thread: null }] });
  const rows: Rows = { ask: { ask_d: ask }, thread: { [T]: thread("asleep"), [T2]: { ...thread("warm"), id: T2 } } };
  for (const note of [undefined, "", "  \n\t "]) assert.deepEqual(run("ask.withdraw", note === undefined ? { ask: "ask_d" } : { ask: "ask_d", note }, rows), [{ kind: "ask", key: "ask_d", row: null }], String(note));
  const id = cmd();
  const out = run("ask.withdraw", { ask: "ask_d", note: "  Not now.\nAsk again next week.  " }, rows, id);
  const why = "The member dismissed your ask \u201cDeploy?\u201d (ask_d) with a note:\n  Not now.\n  Ask again next week.\n  Dismissing is not an answer; do not treat it as approval. Act on the note above, or raise a new ask if you still need a decision.";
  assert.deepEqual(out.map((e) => [e.kind, e.key]), [["ask", "ask_d"], ["thread", T], ["thread", T2]]);
  for (const key of [T, T2]) {
    const row = threadEdit(out, key)!;
    assert.equal(row.state, "running");
    assert.deepEqual(queuedOf(row), [{ id: `${id}:${key}`, text: `What happened:\n- ${why}`, by: { kind: "hub" }, at: 5_000, local: true, cmd: id, heads: [why], woke: true }]);
  }
  // A note of any length, many paragraphs past 25,000 characters: told whole, so the wake is drawn.
  const long = Array.from({ length: 800 }, (_, i) => `Paragraph ${i}: what to do instead.`).join("\n\n");
  const drawn = run("ask.withdraw", { ask: "ask_d", note: long }, rows);
  assert.equal(drawn.length, 3);
  const queued = queuedOf(threadEdit(drawn, T));
  assert.ok(String(queued[queued.length - 1]?.text).includes("Paragraph 799: what to do instead."));
});

test("a dismissal with files or references wakes each thread that asked, with a note's words or none", () => {
  const ask = textAsk({ id: "ask_f", title: " Deploy? ", merged: [{ thread: T2 }] });
  const rows: Rows = { ask: { ask_f: ask }, thread: { [T]: thread("asleep"), [T2]: { ...thread("warm"), id: T2 } } };
  const ends = (what: string) => `\n  Dismissing is not an answer; do not treat it as approval. Act on ${what}, or raise a new ask if you still need a decision.`;
  const bare = "The member dismissed your ask \u201cDeploy?\u201d (ask_f) with:";
  const noted = "The member dismissed your ask \u201cDeploy?\u201d (ask_f) with a note:\n  Use this.\n  Then ask.";
  const files = { note_files: ["att_1"] };
  const refs = { note_refs: [{ kind: "project", id: "prj_1" }] };
  for (const [args, head, what] of [
    [files, bare, "what is attached"],
    [{ note: " \n ", ...refs }, bare, "what is attached"],
    [{ note: " Use this.\nThen ask. ", ...files, ...refs }, noted, "the note above"],
  ] as Array<[Row, string, string]>) {
    const id = cmd();
    const out = run("ask.withdraw", { ask: "ask_f", ...args }, rows, id);
    assert.deepEqual(out.map((e) => [e.kind, e.key]), [["ask", "ask_f"], ["thread", T], ["thread", T2]]);
    for (const key of [T, T2]) {
      const row = threadEdit(out, key)!;
      assert.equal(row.state, "running");
      assert.deepEqual(queuedOf(row), [{ id: `${id}:${key}`, text: `What happened:\n- ${head}${ends(what)}`, by: { kind: "hub" }, at: 5_000, local: true, cmd: id, heads: [head], woke: true }]);
    }
    // The hub's own copy names what was attached between the two: known by its start, nothing more is drawn.
    const hubs = { id: "told:0f", text: `What happened:\n- ${head}\n  Attached: 1 file: shot.png (image/png, 2 KB)\n  The files uploaded come with this message.${ends(what)}`, by: { kind: "hub" }, at: 1 };
    assert.deepEqual(run("ask.withdraw", { ask: "ask_f", ...args }, { ...rows, thread: { [T]: thread("asleep", { queued: [hubs] }) } }), [{ kind: "ask", key: "ask_f", row: null }]);
  }
  // Named with nothing in them, they are no note.
  for (const none of [{ note_files: [], note_refs: [] }, { note_files: [""], note_refs: [{ kind: "project" }] }, { note_files: null, note_refs: null }]) {
    assert.deepEqual(run("ask.withdraw", { ask: "ask_f", note: "", ...none } as Json, rows), [{ kind: "ask", key: "ask_f", row: null }]);
  }
});

test("a dismissal's told message is known as its copy even when it was waiting when first drawn (read back after a reload)", () => {
  const ask = textAsk({ id: "ask_r", title: "Deploy?" });
  const why = "The member dismissed your ask \u201cDeploy?\u201d (ask_r) with a note:\n  No.\n  Dismissing is not an answer; do not treat it as approval. Act on the note above, or raise a new ask if you still need a decision.";
  const hubs = { id: "told:09", text: `What happened:\n- ${why}`, by: { kind: "hub" }, at: 1 };
  assert.deepEqual(run("ask.withdraw", { ask: "ask_r", note: "No." }, { ask: { ask_r: ask }, thread: { [T]: thread("asleep", { queued: [hubs] }) } }), [{ kind: "ask", key: "ask_r", row: null }]);
});

test("answers to several asks wake each asking thread once, with a line for each ask they close", () => {
  const a = textAsk({ id: "ask_1", title: "One" });
  const b = textAsk({ id: "ask_2", title: "Two" });
  const open = textAsk({ id: "ask_3", title: "Three", parts: [{ id: "p", required: true, spec: { kind: "text" } }, { id: "q", required: true, spec: { kind: "text" } }] });
  const c = textAsk({ id: "ask_4", title: "Four", thread: T2 });
  const value = { kind: "text", text: "ok" };
  const id = cmd();
  const out = run(
    "ask.answer_many",
    { answers: ["ask_1", "ask_2", "ask_3", "ask_4"].map((ask) => ({ ask, part: "p", value })) },
    { ask: { ask_1: a, ask_2: b, ask_3: open, ask_4: c }, thread: { [T]: thread("asleep"), [T2]: { ...thread("running"), id: T2 } } },
    id,
  );
  assert.deepEqual(out.filter((e) => e.kind === "ask").map((e) => [e.key, e.row === null]), [["ask_1", true], ["ask_2", true], ["ask_3", false], ["ask_4", true]]);
  const mine = threadEdit(out)!;
  assert.equal(mine.state, "running");
  assert.deepEqual(queuedOf(mine).map((q) => q.text), [
    "What happened:\n- The member answered your ask \u201cOne\u201d:\n  If you still need something from them, raise a new ask.\n- The member answered your ask \u201cTwo\u201d:\n  If you still need something from them, raise a new ask.",
  ]);
  const theirs = threadEdit(out, T2)!;
  assert.equal(theirs.state, "running");
  assert.equal(queuedOf(theirs).length, 1);
  // The hub's told message must hold every line to be the copy.
  const one = { id: "told:1", text: "What happened:\n- The member answered your ask \u201cOne\u201d:\n  - p: ok", by: { kind: "hub" }, at: 1 };
  const again = run("ask.answer_many", { answers: [{ ask: "ask_1", part: "p", value }, { ask: "ask_2", part: "p", value }] }, { ask: { ask_1: a, ask_2: b }, thread: { [T]: thread("asleep", { queued: [one] }) } }, id);
  assert.equal(queuedOf(threadEdit(again)).length, 2);
  const both = { ...one, text: `${one.text}\n- The member answered your ask \u201cTwo\u201d:\n  - p: ok` };
  assert.equal(threadEdit(run("ask.answer_many", { answers: [{ ask: "ask_1", part: "p", value }, { ask: "ask_2", part: "p", value }] }, { ask: { ask_1: a, ask_2: b }, thread: { [T]: thread("asleep", { queued: [both] }) } }, id)), undefined);
});

const D = "del_01ARZ3NDEKTSV4RRFFQ69G5FA1";
const REVIEWED = `(${D}) came from a person's review:`;

test("a batch of notes sent wakes the thread it names, from the command's words alone", () => {
  const rows: Rows = { thread: { [T]: thread("asleep"), thr_other: { ...thread("warm"), id: "thr_other" } } };
  const id = cmd();
  const out = run("deliverable.note_send_batch", { deliverable: D, thread: T, notes: ["dnt_b", "dnt_a", "dnt_b"] }, rows, id);
  const row = threadEdit(out)!;
  assert.equal(row.state, "running");
  // The notes by id, in the hub's order (by id), and never the id drawn as the deliverable's name.
  assert.deepEqual(queuedOf(row), [
    {
      id: `${id}:${T}`,
      text: `2 notes on deliverable ${REVIEWED}\n1. dnt_a\n2. dnt_b`,
      by: { kind: "hub" },
      at: 5_000,
      local: true,
      cmd: id,
      heads: [REVIEWED, ". dnt_a at "],
      woke: true,
    },
  ]);
  assert.equal(threadEdit(out, "thr_other"), undefined);
  // None named: every draft of the sender's, how many the copy does not know.
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", { deliverable: D, thread: T }, rows)))[0]!.text, `Notes on deliverable ${REVIEWED}`);
  // Edits alone; edits with notes (the hub's edits first, `fit_parts`).
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", { deliverable: D, thread: T, notes: [], edits_from: "rev_1" }, rows)))[0]!.text, `A person edited deliverable (${D}).`);
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", { deliverable: D, thread: T, notes: ["dnt_a"], edits_from: "rev_1" }, rows)))[0]!.text, `A person edited deliverable (${D}).\n1 note on deliverable ${REVIEWED}\n1. dnt_a`);
  // No thread named (the copy holds no deliverable to read one from), none to send, or a thread not held: nothing.
  assert.deepEqual(run("deliverable.note_send_batch", { deliverable: D, notes: ["dnt_a"] }, rows), []);
  assert.deepEqual(run("deliverable.note_send_batch", { deliverable: D, thread: T, notes: [] }, rows), []);
  assert.deepEqual(run("deliverable.note_send_batch", { thread: T, notes: ["dnt_a"] }, rows), []);
  assert.deepEqual(run("deliverable.note_send_batch", { deliverable: D, thread: "thr_gone", notes: ["dnt_a"] }, rows), []);
  assert.deepEqual(run("deliverable.note_send_batch", { deliverable: D, thread: T, notes: ["dnt_a"] }, { thread: { [T]: thread("archived") } }), []);
});

test("a note added and sent at once (`send`) wakes the thread it names; a draft, or any other field, wakes nobody", () => {
  const rows: Rows = { thread: { [T]: thread("asleep") } };
  const add = (more: Row) => run("deliverable.note_add", { deliverable: D, thread: T, selector: { kind: "text" }, body: "  Tighten this  ", ...more }, rows);
  assert.deepEqual(add({}), []);
  assert.deepEqual(add({ send: false }), []);
  // `send_now` is no field of the command (the hub refuses one that carries it).
  assert.deepEqual(add({ send_now: true }), []);
  const row = threadEdit(add({ send: true }))!;
  assert.equal(row.state, "running");
  assert.equal(queuedOf(row)[0]!.text, `1 note on deliverable ${REVIEWED}\n1. Tighten this`);
  assert.deepEqual(queuedOf(row)[0]!.heads, [REVIEWED]);
  assert.deepEqual(run("deliverable.note_add", { deliverable: D, thread: T, body: "   ", send: true }, rows), []);
  assert.deepEqual(run("deliverable.note_add", { deliverable: D, body: "x", send: true }, rows), []);
});

test("a review's answer draws nothing of its own: the ask's answer sent with it wakes the thread", () => {
  assert.equal(PREDICT["deliverable.answer_review"], undefined);
});

test("a deliverable's wake is known by the hub's own message naming the deliverable and each note, whatever else it says", () => {
  const rows = (queued: Row[]): Rows => ({ thread: { [T]: thread("asleep", { queued }) } });
  const args = { deliverable: D, thread: T, notes: ["dnt_a"] };
  const id = cmd();
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", args, rows([]), id))).length, 1);
  // Another batch's wake on the same deliverable (another note) is not this one's copy.
  const other = { id: "q_other", text: `1 note on deliverable "Plan" ${REVIEWED}\n1. dnt_z at line 1 [kept] (on r1): Other\nPinned: {}`, by: { kind: "hub" }, at: 2 };
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", args, rows([other]), id))).length, 2);
  const hubs = { id: "q_hub", text: `A person edited deliverable "Plan" (${D}): revision r1 (seq 1) \u2192 r2 (seq 2).\n1 note on deliverable "Plan" ${REVIEWED}\n1. dnt_a at line 3 [kept] (on r2): Fix\nPinned: {}`, by: { kind: "hub" }, at: 2 };
  assert.deepEqual(run("deliverable.note_send_batch", args, rows([other, hubs]), id), []);
  assert.deepEqual(run("deliverable.note_send_batch", args, rows([]), id), []);
});

test("a long batch the hub cut short of its later notes (`WAKE_MOST`) is still known by the deliverable and its first note", () => {
  const rows = (queued: Row[]): Rows => ({ thread: { [T]: thread("asleep", { queued }) } });
  const notes = Array.from({ length: 30 }, (_, i) => `dnt_${String(i).padStart(2, "0")}`).reverse();
  const args = { deliverable: D, thread: T, notes };
  const id = cmd();
  assert.deepEqual(queuedOf(threadEdit(run("deliverable.note_send_batch", args, rows([]), id)))[0]!.heads, [REVIEWED, ". dnt_00 at "]);
  // `fit_keeping_tail`: the first note lines kept, the rest cut before the `Pinned:` line.
  const cut = { id: "q_cut", text: `30 notes on deliverable "Plan" ${REVIEWED}\n1. dnt_00 at line 1 [kept] (on r1): A\n2. dnt_01 at line 2 [ke\u2026\nPinned: {}`, by: { kind: "hub" }, at: 2 };
  assert.deepEqual(run("deliverable.note_send_batch", args, rows([cut]), id), []);
  // Another batch on the same deliverable, opening with another note, is not this one's copy (a command of its own:
  // the one above is known as taken by `cut` already). Drawn first over an empty queue, so `other` comes after the
  // first look and could be taken as the copy, were the first note not part of what it is known by.
  const other = { ...cut, id: "q_other", text: cut.text.replace("1. dnt_00", "1. dnt_99") };
  const id2 = cmd();
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", args, rows([]), id2))).length, 1);
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", args, rows([other]), id2))).length, 2);
  // The same batch, opening with this one's first note, under the same look: its copy.
  const id3 = cmd();
  assert.equal(queuedOf(threadEdit(run("deliverable.note_send_batch", args, rows([]), id3))).length, 1);
  assert.deepEqual(run("deliverable.note_send_batch", args, rows([{ ...other, text: cut.text }]), id3), []);
});

test("a refused command takes its wake back with it: the thread's row is the copy's again once the command is gone", () => {
  // Every row drawn ahead comes from a command still waiting (engine.ts `rebuildOverlay`): one refused draws nothing,
  // so the thread reads as the copy has it. What the prediction drew is only ever over the copy's own row, unchanged.
  const original = thread("asleep", { queued: [{ id: "told:7", text: "What happened:\n- Check-in: x", by: { kind: "hub" }, at: 1 }] });
  const copy = structuredClone(original);
  run("ask.withdraw", { ask: "ask_d", note: "No" }, { ask: { ask_d: textAsk({ id: "ask_d" }) }, thread: { [T]: original } });
  assert.deepEqual(original, copy);
});
