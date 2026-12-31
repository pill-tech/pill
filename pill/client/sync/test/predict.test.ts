// What a `thread.send` draws ahead of the hub's answer (src/predict.ts): the device's own copy in the thread's queue,
// marked as such so a page knows it after a reload, and never beside the hub's copy of the same message while the
// answer is on its way. The copy here is folded the way the engine does it: every waiting command over the device's
// copy, in order, each reading what the ones before it drew.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { PREDICT, isUnsafe } from "../src/predict.js";
import { applyMemberUiPrefsPatch, AUTO_LOCALE, CODE_FONTS, CUSTOM_THEMES_MAX, CUSTOM_THEME_NAME_MAX, CUSTOM_THEME_PREFIX, DEFAULT_ACCENT, DEFAULT_THEME, heldMemberUiPrefs, mergeMemberUiPrefs, READING_FONTS, resolveMemberUiPrefs, UI_FONTS, UI_LOCALES } from "../src/uiPrefs.js";
import type { Json, Row } from "../src/frames.js";

const MEMBER = "mem_me";
const T = "thr_predict";

interface Cmd {
  id: string;
  name: string;
  args: Json;
  made: number;
}

/** The thread row as the page reads it: the device's copy with every waiting command drawn over it. */
function drawn(copy: Row | undefined, waiting: Cmd[], member = MEMBER): Row | undefined {
  const next = new Map<string, Row | null>();
  const get = (kind: string, key: string) => {
    const place = `${kind}:${key}`;
    if (next.has(place)) return next.get(place) ?? undefined;
    return kind === "thread" && key === T ? copy : undefined;
  };
  for (const w of waiting) for (const e of PREDICT[w.name]!(w.args, { id: w.id, member, now: w.made, all: () => [], get })) next.set(`${e.kind}:${e.key}`, e.row);
  return next.has(`thread:${T}`) ? (next.get(`thread:${T}`) ?? undefined) : copy;
}
const row = (queued: Row[]): Row => ({ id: T, state: "running", queued });
const hub = (id: string, text: string, member = MEMBER): Row => ({ id, text, by: { kind: "member", member }, at: 1 });
const send = (id: string, text: string): Cmd => ({ id, name: "thread.send", args: { thread: T, text }, made: 1_000 });
// The hub's ids are unique, as its ULIDs are: a taken one stays its command's across these cases.
const queue = (r: Row | undefined) => ((r?.queued as Row[] | undefined) ?? []).map((m) => [m.id, m.local === true, m.cmd ?? null]);

test("a message queued here is the device's own copy, marked with its command", () => {
  const c = send("cmd_mark_1", "plan the launch");
  assert.deepEqual(queue(drawn(row([]), [c])), [["cmd_mark_1", true, "cmd_mark_1"]]);
  const m = (drawn(row([]), [c])!.queued as Row[])[0]!;
  assert.deepEqual(m.by, { kind: "member", member: MEMBER });
  assert.equal(m.text, "plan the launch");
  // Worked out again the same from the kept outbox (a reload): the mark does not hang on the page remembering it.
  assert.deepEqual(queue(drawn(row([]), [c])), queue(drawn(row([]), [c])));
});

test("a message queued for another target is drawn with it from the first frame (NH-4)", () => {
  const target = { harness: "pi", model: "Opus 5.5", effort: "high" };
  const c: Cmd = { id: "cmd_target_1", name: "thread.send", args: { thread: T, text: "carry on in Pi", execution_target: target }, made: 1_000 };
  const m = (drawn(row([]), [c])!.queued as Row[])[0]!;
  assert.deepEqual(m.execution_target, target);
  // None sent, none drawn.
  assert.equal((drawn(row([]), [send("cmd_target_2", "plain")])!.queued as Row[])[0]!.execution_target, undefined);
});

test("the hub's row holds the message before its answer comes: listed once, the hub's entry naming the command", () => {
  const c = send("cmd_swap_1", "time the cold start");
  const before = row([hub("01OLDER", "something else")]);
  const lengths: number[] = [];
  // Sent: the device's copy.
  let r = drawn(before, [c]);
  lengths.push((r!.queued as Row[]).length);
  assert.deepEqual(queue(r), [["01OLDER", false, null], ["cmd_swap_1", true, "cmd_swap_1"]]);
  // The hub's batch lands first, the answer still on its way: the hub's entry, marked, and nothing added.
  const applied = row([hub("01OLDER", "something else"), hub("01HUBNEW", "time the cold start")]);
  r = drawn(applied, [c]);
  lengths.push((r!.queued as Row[]).length);
  assert.deepEqual(queue(r), [["01OLDER", false, null], ["01HUBNEW", false, "cmd_swap_1"]]);
  // The answer: the hub's row as it is.
  r = drawn(applied, []);
  lengths.push((r!.queued as Row[]).length);
  assert.deepEqual(queue(r), [["01OLDER", false, null], ["01HUBNEW", false, null]]);
  assert.deepEqual(lengths, [2, 2, 2], "never listed twice");
});

test("two sends of the same words each take their own entry of the hub's, oldest first", () => {
  const c1 = send("cmd_same_1", "continue");
  const c2 = send("cmd_same_2", "continue");
  assert.deepEqual(queue(drawn(row([]), [c1, c2])), [["cmd_same_1", true, "cmd_same_1"], ["cmd_same_2", true, "cmd_same_2"]]);
  // The hub has the first only.
  assert.deepEqual(queue(drawn(row([hub("01H1", "continue")]), [c1, c2])), [["01H1", false, "cmd_same_1"], ["cmd_same_2", true, "cmd_same_2"]]);
  // Both.
  assert.deepEqual(queue(drawn(row([hub("01H1", "continue"), hub("01H2", "continue")]), [c1, c2])), [
    ["01H1", false, "cmd_same_1"],
    ["01H2", false, "cmd_same_2"],
  ]);
  // The first answered: the second still takes its own.
  assert.deepEqual(queue(drawn(row([hub("01H1", "continue"), hub("01H2", "continue")]), [c2])), [["01H1", false, null], ["01H2", false, "cmd_same_2"]]);
});

test("a message of the same words already waiting when it was sent is never taken for its copy", () => {
  const c = send("cmd_older_1", "continue");
  const waiting = row([hub("01W0", "continue")]);
  assert.deepEqual(queue(drawn(waiting, [c])), [["01W0", false, null], ["cmd_older_1", true, "cmd_older_1"]]);
  assert.deepEqual(queue(drawn(row([hub("01W0", "continue"), hub("01W1", "continue")]), [c])), [
    ["01W0", false, null],
    ["01W1", false, "cmd_older_1"],
  ]);
});

test("another member's message, or other words, is never taken for its copy", () => {
  const c = send("cmd_other_1", "ship it");
  drawn(row([]), [c]);
  assert.deepEqual(queue(drawn(row([hub("01X1", "ship it", "mem_someone")]), [c])), [
    ["01X1", false, null],
    ["cmd_other_1", true, "cmd_other_1"],
  ]);
  assert.deepEqual(queue(drawn(row([hub("01X2", "ship it now")]), [c])), [["01X2", false, null], ["cmd_other_1", true, "cmd_other_1"]]);
  // A device that does not know its member yet takes nothing for its copy.
  const d = send("cmd_other_2", "ship it");
  drawn(row([]), [d], "");
  assert.deepEqual(queue(drawn(row([hub("01X3", "ship it")]), [d], "")), [["01X3", false, null], ["cmd_other_2", true, "cmd_other_2"]]);
});

test("a thread not in the copy when the message was sent: nothing the hub has by then is taken for its copy", () => {
  const c = send("cmd_unseen_1", "first words");
  assert.equal(drawn(undefined, [c]), undefined, "nothing to draw on");
  // The row comes with the hub's entry already in it: it may be older, so it is listed, and the device's copy beside it.
  assert.deepEqual(queue(drawn(row([hub("01U1", "first words")]), [c])), [["01U1", false, null], ["cmd_unseen_1", true, "cmd_unseen_1"]]);
});

test("a new thread's first message: drawn on the thread its creation draws, then on the hub's row, once", () => {
  const create: Cmd = { id: "cmd_new_t", name: "thread.create", args: { id: T, title: "" }, made: 1_000 };
  const first = send("cmd_new_1", "plan my week");
  assert.deepEqual(queue(drawn(undefined, [create, first])), [["cmd_new_1", true, "cmd_new_1"]]);
  // Until thread.create is answered, its drawn row stands for the thread: the device's copy, once.
  assert.deepEqual(queue(drawn(row([hub("01NEW1", "plan my week")]), [create, first])), [["cmd_new_1", true, "cmd_new_1"]]);
  assert.deepEqual(queue(drawn(row([hub("01NEW1", "plan my week")]), [first])), [["01NEW1", false, "cmd_new_1"]]);
});

// Wave LAT-B: a new discussion's drawn row keeps where it was sent to run, so the page never says the project's
// (a wrong "Cloud sandbox") until the hub's row comes; one sent with none names none, never a guess.
test("a new thread's drawn row keeps the target it was sent with, and names none where none was sent", () => {
  const made = (args: Row): Row => drawn(undefined, [{ id: "cmd_new_tg", name: "thread.create", args: { id: T, title: "", ...args } as Json, made: 1_000 }])!;
  const sent = made({ project: "prj_a", target: "node:nod_mac" });
  assert.equal(sent.target, "node:nod_mac");
  assert.equal(sent.role, null, "no role named: the hub assigns the project's Hive");
  assert.equal(sent.rev, 0);
  assert.equal(sent.created_rev, 0);
  assert.equal((sent.origin as Row).kind, "member");
  assert.equal(made({ project: "prj_a", target: "sandbox:auto" }).target, "sandbox:auto");
  // None named: none, not undefined (the hub's row carries `target: null` the same way).
  const bare = made({ project: "prj_a" });
  assert.ok("target" in bare);
  assert.equal(bare.target, null);
  // `anywhere` (Default picked over the project's discussion target): still none here, and the flag is not a row field.
  const anywhere = made({ project: "prj_a", anywhere: true });
  assert.equal(anywhere.target, null);
  assert.ok(!("anywhere" in anywhere));
  // A role named keeps it, beside its target.
  const worker = made({ project: "prj_a", role: "rol_work", target: "vm:nod_x" });
  assert.equal(worker.role, "rol_work");
  assert.equal(worker.target, "vm:nod_x");
});

// Review 1 P2-1: a member's discussion with Hive that names no target takes the project's discussion target, as the
// hub's `named` gives it (reduce/run.rs), so the header and the chip say it from the first frame.
test("a new discussion that names no target draws the project's discussion target, as the hub gives it", () => {
  const projects: Record<string, Row> = {
    prj_dt: { id: "prj_dt", target: "sandbox:auto", discussion_target: "vm:nod_studio" },
    prj_none: { id: "prj_none", target: "sandbox:auto", discussion_target: null },
  };
  const create = (args: Row): Row => {
    const edits = PREDICT["thread.create"]!({ id: T, title: "", ...args } as Json, { id: "cmd_dt", member: MEMBER, now: 1_000, all: () => [], get: (kind, key) => (kind === "project" ? projects[key] : undefined) });
    return edits[0]!.row as Row;
  };
  assert.equal(create({ project: "prj_dt" }).target, "vm:nod_studio", "the project's discussion target");
  assert.equal(create({ project: "prj_none" }).target, null, "none set: none (Hive's or the project's, as the page reads them)");
  assert.equal(create({ project: "prj_missing" }).target, null, "a project not in the copy: none");
  assert.equal(create({}).target, null, "Home: no project, none");
  // What the hub does not give it: a target named wins; `anywhere` asks for the tasks' place; a role named, a thread
  // started by another (parent) or an origin of its own is not the member's discussion with Hive.
  assert.equal(create({ project: "prj_dt", target: "node:nod_mac" }).target, "node:nod_mac");
  assert.equal(create({ project: "prj_dt", anywhere: true }).target, null);
  assert.equal(create({ project: "prj_dt", role: "rol_work" }).target, null);
  assert.equal(create({ project: "prj_dt", parent: { thread: "thr_p" } as unknown as Json }).target, null);
  assert.equal(create({ project: "prj_dt", origin: { kind: "routine", routine: "rtn_1" } as unknown as Json }).target, null);
});

test("a later command drawing the same thread keeps the mark", () => {
  const c = send("cmd_handed_1", "go on");
  drawn(row([hub("01Q1", "first")]), [c]);
  const sent: Cmd = { id: "cmd_qs", name: "hub.queued_sent", args: { thread: T, message: "01Q1" }, made: 1_100 };
  assert.deepEqual(queue(drawn(row([hub("01Q1", "first"), hub("01Q2", "go on")]), [c, sent])), [["01Q2", false, "cmd_handed_1"]]);
});

// Review 1 (Step 4): the hub queues sends in the order they were made, so a send's copy is the one after those of the
// sends of the same words still on their way when it was made, whether they take theirs or not.
test("an earlier send of the same words answered before its batch keeps its copy: the later one never takes it", () => {
  const c0 = send("cmd_order_0", "go on");
  const c1 = send("cmd_order_1", "go on");
  // Both on their way.
  assert.deepEqual(queue(drawn(row([]), [c0, c1])), [["cmd_order_0", true, "cmd_order_0"], ["cmd_order_1", true, "cmd_order_1"]]);
  // c0's answer came first, so it draws nothing once its batch is in: the hub's copy of c0 is not c1's.
  assert.deepEqual(queue(drawn(row([hub("01O0", "go on")]), [c1])), [["01O0", false, null], ["cmd_order_1", true, "cmd_order_1"]]);
  // c1's own copy comes: that one it takes.
  assert.deepEqual(queue(drawn(row([hub("01O0", "go on"), hub("01O1", "go on")]), [c1])), [["01O0", false, null], ["01O1", false, "cmd_order_1"]]);
});

test("a copy another send took is never taken, whatever this one saw", () => {
  // As the review put it: c1 took its copy, then is answered; c2 still waits.
  const c1 = send("cmd_owned_1", "retry");
  const c2 = send("cmd_owned_2", "retry");
  drawn(row([]), [c1, c2]);
  assert.deepEqual(queue(drawn(row([hub("01P1", "retry")]), [c1, c2])), [["01P1", false, "cmd_owned_1"], ["cmd_owned_2", true, "cmd_owned_2"]]);
  assert.deepEqual(queue(drawn(row([hub("01P1", "retry")]), [c2])), [["01P1", false, null], ["cmd_owned_2", true, "cmd_owned_2"]]);
  // And where nothing was ahead of it: the copy is the other's, all the same.
  const c4 = send("cmd_owned_4", "retry");
  drawn(row([]), [c4]);
  const c3 = send("cmd_owned_3", "retry");
  drawn(row([]), [c3]);
  assert.deepEqual(queue(drawn(row([hub("01P3", "retry")]), [c3])), [["01P3", false, "cmd_owned_3"]]);
  assert.deepEqual(queue(drawn(row([hub("01P3", "retry")]), [c4])), [["01P3", false, null], ["cmd_owned_4", true, "cmd_owned_4"]]);
});

test("the hub's copy it took leaves the queue before the answer comes: nothing is drawn again", () => {
  const c = send("cmd_left_1", "then deploy");
  drawn(row([]), [c]);
  assert.deepEqual(queue(drawn(row([hub("01L1", "then deploy")]), [c])), [["01L1", false, "cmd_left_1"]]);
  // Handed to a turn (or removed), its answer still on its way.
  assert.deepEqual(queue(drawn(row([]), [c])), []);
});

test("an earlier send of the same words refused: the later one takes nothing, and is listed beside its copy until answered", () => {
  const c0 = send("cmd_refused_0", "ship it");
  const c1 = send("cmd_refused_1", "ship it");
  drawn(row([]), [c0, c1]);
  // c0 refused: it is no longer waiting. The safe way: one update listed twice, never another's copy taken.
  assert.deepEqual(queue(drawn(row([hub("01R1", "ship it")]), [c1])), [["01R1", false, null], ["cmd_refused_1", true, "cmd_refused_1"]]);
});

// Review 2 M4: the member's message of the same words from another device. The hub stamps a queued message with its
// own time when it applies the send, so one stamped well before this send was made is not its copy, whatever the copy
// held at the first look (a page opened from the device, or offline a while, looks before its catch-up).
const MADE = 50_000_000;
const sendAt = (id: string, text: string): Cmd => ({ id, name: "thread.send", args: { thread: T, text }, made: MADE });
const stamped = (id: string, text: string, at: number): Row => ({ ...hub(id, text), at });

test("the member's same words from another device, applied before this send was made, are never taken for its copy", () => {
  const c = sendAt("cmd_device_1", "continue");
  // First drawn on a copy from before the catch-up: the other device's message is not in it yet.
  assert.deepEqual(queue(drawn(row([]), [c])), [["cmd_device_1", true, "cmd_device_1"]]);
  // The catch-up brings it, sent from the phone five minutes before: listed as it is, and the device's copy beside it.
  const phone = stamped("01D0", "continue", MADE - 5 * 60_000);
  assert.deepEqual(queue(drawn(row([phone]), [c])), [["01D0", false, null], ["cmd_device_1", true, "cmd_device_1"]]);
  // This send's own copy comes: that one it takes.
  const own = stamped("01D1", "continue", MADE + 40);
  assert.deepEqual(queue(drawn(row([phone, own]), [c])), [["01D0", false, null], ["01D1", false, "cmd_device_1"]]);
});

test("an older message from another device is not counted among the sends ahead: each send takes its own", () => {
  const c0 = sendAt("cmd_device_ahead_0", "go");
  const c1 = sendAt("cmd_device_ahead_1", "go");
  drawn(row([]), [c0, c1]);
  const phone = stamped("01E0", "go", MADE - 2 * 60_000);
  const h0 = stamped("01E1", "go", MADE + 30);
  const h1 = stamped("01E2", "go", MADE + 35);
  assert.deepEqual(queue(drawn(row([phone, h0, h1]), [c0, c1])), [
    ["01E0", false, null],
    ["01E1", false, "cmd_device_ahead_0"],
    ["01E2", false, "cmd_device_ahead_1"],
  ]);
});

test("a device clock a little ahead of the hub's: its own copy, stamped before it was made, is still taken", () => {
  const c = sendAt("cmd_skew_1", "deploy");
  drawn(row([]), [c]);
  // The device's clock runs 30 s ahead: the hub stamps the copy 30 s before the device says the send was made.
  assert.deepEqual(queue(drawn(row([stamped("01S1", "deploy", MADE - 30_000)]), [c])), [["01S1", false, "cmd_skew_1"]]);
});

// Review 1 (#1771) P2-1: a send ahead made long before this one, on a copy that stood still in between, has its copy
// stamped more than `SKEW` before this send was made. It still counts among the sends ahead; where it cannot be told
// from another device's message, nothing is taken rather than another send's copy.
const MIN = 60_000;
const sendMade = (id: string, text: string, made: number): Cmd => ({ ...sendAt(id, text), made });

test("a send ahead the hub applied long before this one was made still counts ahead: each takes its own", () => {
  const c0 = sendMade("cmd_stale_0", "yes", MADE - 5 * MIN);
  const c1 = sendMade("cmd_stale_1", "yes", MADE);
  const c2 = sendMade("cmd_stale_2", "yes", MADE + 10_000);
  drawn(row([]), [c0, c1, c2]);
  const h = [stamped("01Z0", "yes", MADE - 5 * MIN + 50), stamped("01Z1", "yes", MADE + MIN), stamped("01Z2", "yes", MADE + MIN + 10)];
  assert.deepEqual(queue(drawn(row(h), [c0, c1, c2])), [["01Z0", false, "cmd_stale_0"], ["01Z1", false, "cmd_stale_1"], ["01Z2", false, "cmd_stale_2"]]);
});

test("two sends minutes apart on a copy that stood still: the later takes its own once it comes, never the earlier's", () => {
  const c0 = sendMade("cmd_stale2_0", "next", MADE - 5 * MIN);
  const c1 = sendMade("cmd_stale2_1", "next", MADE);
  drawn(row([]), [c0, c1]);
  const h0 = stamped("01Y0", "next", MADE - 5 * MIN + 50);
  // Only c0's copy is in: c0 takes it, c1 stays the device's own.
  assert.deepEqual(queue(drawn(row([h0]), [c0, c1])), [["01Y0", false, "cmd_stale2_0"], ["cmd_stale2_1", true, "cmd_stale2_1"]]);
  assert.deepEqual(queue(drawn(row([h0, stamped("01Y1", "next", MADE + 30)]), [c0, c1])), [
    ["01Y0", false, "cmd_stale2_0"],
    ["01Y1", false, "cmd_stale2_1"],
  ]);
});

test("a send ahead answered before its batch, made long before: the later ones take nothing rather than another's copy", () => {
  const c0 = sendMade("cmd_stale3_0", "ok", MADE - 5 * MIN);
  const c1 = sendMade("cmd_stale3_1", "ok", MADE);
  const c2 = sendMade("cmd_stale3_2", "ok", MADE + 10_000);
  drawn(row([]), [c0, c1, c2]);
  // c0 answered before its batch: no longer drawn, so its copy is marked by none and taken by none. It cannot be told
  // from another device's message: c1 and c2 are listed beside their copies until answered (the safe way).
  const h = [stamped("01X0", "ok", MADE - 5 * MIN + 50), stamped("01X1", "ok", MADE + MIN), stamped("01X2", "ok", MADE + MIN + 10)];
  assert.deepEqual(queue(drawn(row(h), [c1, c2])), [
    ["01X0", false, null],
    ["01X1", false, null],
    ["01X2", false, null],
    ["cmd_stale3_1", true, "cmd_stale3_1"],
    ["cmd_stale3_2", true, "cmd_stale3_2"],
  ]);
});

// Review 2 (#1871) note 1: an old entry another command took, after that command settled, still counts ahead.
test("a send ahead that took its stale copy and settled before the next one's came: the next takes its own", () => {
  const c0 = sendMade("cmd_stale4_0", "fine", MADE - 5 * MIN);
  const c1 = sendMade("cmd_stale4_1", "fine", MADE);
  drawn(row([]), [c0, c1]);
  const h0 = stamped("01T0", "fine", MADE - 5 * MIN + 50);
  assert.deepEqual(queue(drawn(row([h0]), [c0, c1])), [["01T0", false, "cmd_stale4_0"], ["cmd_stale4_1", true, "cmd_stale4_1"]]);
  // c0 answered and settled: no longer drawn, so only what it took marks its copy, which is still a send ahead's.
  const h1 = stamped("01T1", "fine", MADE + 30);
  assert.deepEqual(queue(drawn(row([h0, h1]), [c1])), [["01T0", false, null], ["01T1", false, "cmd_stale4_1"]]);
});

// #1771 N3: the hub puts a member's words back in the queue (`hub.steer_folded`), freshly stamped and often first.
test("the hub's put-backs of the member's same words are never taken for a send's copy, nor counted ahead", () => {
  const c0 = sendAt("cmd_putback_0", "carry on");
  const c1 = sendAt("cmd_putback_1", "carry on");
  drawn(row([]), [c0, c1]);
  const failed = stamped("failed-01F0", "carry on", MADE + 20);
  const folded = stamped("folded-01F1", "carry on", MADE + 25);
  assert.deepEqual(queue(drawn(row([failed, folded]), [c0, c1])), [
    ["failed-01F0", false, null],
    ["folded-01F1", false, null],
    ["cmd_putback_0", true, "cmd_putback_0"],
    ["cmd_putback_1", true, "cmd_putback_1"],
  ]);
  const h = [stamped("01F2", "carry on", MADE + 40), stamped("01F3", "carry on", MADE + 45)];
  assert.deepEqual(queue(drawn(row([failed, folded, ...h]), [c0, c1])), [
    ["failed-01F0", false, null],
    ["folded-01F1", false, null],
    ["01F2", false, "cmd_putback_0"],
    ["01F3", false, "cmd_putback_1"],
  ]);
});

// #1771 N4: the hub names the command each member's message came with (`sent_with`). Then a send takes the entry
// named with its command and no other, whatever the words, the times or what it saw first.
const named = (queued: Row[], sent: Record<string, string>): Row => ({ ...row(queued), sent_with: sent });

test("the hub names each message's command: another device's same words, inside the window and first, are never taken", () => {
  const c = sendAt("cmd_named_1", "continue");
  drawn(row([]), [c]);
  // From the phone a moment ago, and a put-back: both the member's same words, neither named with this send's command.
  const phone = stamped("01A0", "continue", MADE + 10);
  const folded = stamped("folded-01A1", "continue", MADE + 15);
  assert.deepEqual(queue(drawn(named([phone, folded], { "01A0": "cmd_phone_1" }), [c])), [
    ["01A0", false, null],
    ["folded-01A1", false, null],
    ["cmd_named_1", true, "cmd_named_1"],
  ]);
  const own = stamped("01A2", "continue", MADE + 40);
  const both = named([phone, folded, own], { "01A0": "cmd_phone_1", "01A2": "cmd_named_1" });
  assert.deepEqual(queue(drawn(both, [c])), [["01A0", false, null], ["folded-01A1", false, null], ["01A2", false, "cmd_named_1"]]);
  // Listed once all along, and the hub's row as it is once answered.
  assert.deepEqual(queue(drawn(both, [])), [["01A0", false, null], ["folded-01A1", false, null], ["01A2", false, null]]);
});

test("taken by its words before the hub named commands, another's message is given back once it does", () => {
  const c = sendAt("cmd_named_2", "ship it");
  drawn(row([]), [c]);
  // A row from a hub that names none: the phone's message, inside the window, is all the words can go by.
  const phone = stamped("01B0", "ship it", MADE + 10);
  assert.deepEqual(queue(drawn(row([phone]), [c])), [["01B0", false, "cmd_named_2"]]);
  // The hub names it another command's: not this send's copy, which is drawn again as the device's own, not lost.
  assert.deepEqual(queue(drawn(named([phone], { "01B0": "cmd_phone_2" }), [c])), [["01B0", false, null], ["cmd_named_2", true, "cmd_named_2"]]);
  const own = stamped("01B1", "ship it", MADE + 30);
  assert.deepEqual(queue(drawn(named([phone, own], { "01B0": "cmd_phone_2", "01B1": "cmd_named_2" }), [c])), [
    ["01B0", false, null],
    ["01B1", false, "cmd_named_2"],
  ]);
});

test("the hub's copy already queued when the send was first drawn is still its own, when the hub names it", () => {
  // Read back from the outbox after the hub applied it: by its words alone the copy is one it saw before, never taken.
  const c = sendAt("cmd_named_3", "rerun");
  const own = stamped("01C0", "rerun", MADE + 20);
  assert.deepEqual(queue(drawn(row([own]), [c])), [["01C0", false, null], ["cmd_named_3", true, "cmd_named_3"]]);
  const c2 = sendAt("cmd_named_4", "rerun again");
  const own2 = stamped("01C1", "rerun again", MADE + 20);
  assert.deepEqual(queue(drawn(named([own2], { "01C1": "cmd_named_4" }), [c2])), [["01C1", false, "cmd_named_4"]]);
});

test("a send ahead answered before its batch, made long before: with the commands named, each later one takes its own", () => {
  const c0 = sendMade("cmd_named5_0", "ok", MADE - 5 * MIN);
  const c1 = sendMade("cmd_named5_1", "ok", MADE);
  const c2 = sendMade("cmd_named5_2", "ok", MADE + 10_000);
  drawn(row([]), [c0, c1, c2]);
  const h = [stamped("01G0", "ok", MADE - 5 * MIN + 50), stamped("01G1", "ok", MADE + MIN), stamped("01G2", "ok", MADE + MIN + 10)];
  const sent = { "01G0": "cmd_named5_0", "01G1": "cmd_named5_1", "01G2": "cmd_named5_2" };
  // Where the words alone list all five (the doubt), the names pair each exactly.
  assert.deepEqual(queue(drawn(named(h, sent), [c1, c2])), [["01G0", false, null], ["01G1", false, "cmd_named5_1"], ["01G2", false, "cmd_named5_2"]]);
});

test("its copy named and gone from the queue before the answer: nothing is drawn again, while others' stay named", () => {
  const c = sendAt("cmd_named_6", "wrap up");
  drawn(row([]), [c]);
  const own = stamped("01J0", "wrap up", MADE + 20);
  const other = stamped("01J1", "something else", MADE + 25);
  assert.deepEqual(queue(drawn(named([own, other], { "01J0": "cmd_named_6", "01J1": "cmd_other_6" }), [c])), [
    ["01J0", false, "cmd_named_6"],
    ["01J1", false, null],
  ]);
  // Handed to a turn: the hub names only what still waits.
  assert.deepEqual(queue(drawn(named([other], { "01J1": "cmd_other_6" }), [c])), [["01J1", false, null]]);
});

// #24966: a message sent with an upload placed among its words (`thread.send_attached`) is queued as `thread.send` is:
// listed from Send as the device's own, then as the hub's entry named with its command, though the hub queues it in its
// own words (the chip written in as a link, the list and block after them) — never both, never neither.
const ATT = "att_01M9G78RXTJ85ZRKCV6SQNH5RN";
const WORDS = `QA pending transition — reply OK and take no action.\n\n- first\n- second\n\n[[pill:att:${ATT}:shot.png]]`;
const HUB_WORDS = `QA pending transition — reply OK and take no action.\n\n- first\n- second\n\n![shot.png (${ATT})](pill-att://${ATT})\n\nAttached:\n\n\`\`\`pill-attached\n{"v":1,"notes":[],"refs":[],"events":[],"attachments":[{"id":"${ATT}","name":"shot.png","mime":"image/png","inline":true}]}\n\`\`\``;
const attached = (id: string, args: Record<string, Json> = {}): Cmd => ({
  id,
  name: "thread.send_attached",
  args: { thread: T, text: WORDS, notes: [], refs: [], attachments: [ATT], ...args },
  made: MADE,
});

test("a message sent with an upload in place: listed at once as the device's own, then as the hub's entry, once (#24966)", () => {
  const c = attached("cmd_att_1");
  const lengths: number[] = [];
  let r = drawn(row([]), [c]);
  lengths.push((r!.queued as Row[]).length);
  assert.deepEqual(queue(r), [["cmd_att_1", true, "cmd_att_1"]]);
  assert.equal((r!.queued as Row[])[0]!.text, WORDS, "in the composer's words, the chip as its token");
  // The hub's batch lands first, in its own words, the answer still on its way: its entry, named with the command.
  const own = stamped("01K0", HUB_WORDS, MADE + 20);
  r = drawn(named([own], { "01K0": "cmd_att_1" }), [c]);
  lengths.push((r!.queued as Row[]).length);
  assert.deepEqual(queue(r), [["01K0", false, "cmd_att_1"]]);
  // Answered: the hub's row as it is.
  r = drawn(named([own], { "01K0": "cmd_att_1" }), []);
  lengths.push((r!.queued as Row[]).length);
  assert.deepEqual(queue(r), [["01K0", false, null]]);
  assert.deepEqual(lengths, [1, 1, 1], "never listed twice, never missing");
  // Handed to a turn before the answer came: nothing is drawn again.
  assert.deepEqual(queue(drawn(named([], {}), [c])), []);
});

test("a message sent with what it carries is never queued here as a steer, nor with no words of the member's", () => {
  assert.deepEqual(queue(drawn(row([]), [attached("cmd_att_steer", { steer: true })])), []);
  assert.deepEqual(queue(drawn(row([]), [attached("cmd_att_blank", { text: "  " })])), []);
  assert.deepEqual(queue(drawn(row([]), [attached("cmd_att_view", { text: "pick", events: [{ view: "v", event: "e" }] })])), []);
});

// What a `thread.queued_move` draws ahead of the hub's answer: the message taken out and put back at `to`, as the
// hub's `queued_move` does (`remove(at)`, then `insert(min(to, len))`).
const move = (id: string, message: string, to: unknown): Cmd => ({ id, name: "thread.queued_move", args: { thread: T, message, to } as Json, made: 2_000 });
const ids = (r: Row | undefined) => ((r?.queued as Row[] | undefined) ?? []).map((m) => m.id);
const three = () => row([hub("01Q0", "first"), hub("01Q1", "second"), hub("01Q2", "third")]);

test("a queued message moved is drawn in its new place at once, the others in their order", () => {
  assert.deepEqual(ids(drawn(three(), [move("cmd_mv_1", "01Q2", 0)])), ["01Q2", "01Q0", "01Q1"], "the last to the front");
  assert.deepEqual(ids(drawn(three(), [move("cmd_mv_2", "01Q0", 2)])), ["01Q1", "01Q2", "01Q0"], "the first to the end");
  assert.deepEqual(ids(drawn(three(), [move("cmd_mv_3", "01Q0", 1)])), ["01Q1", "01Q0", "01Q2"], "one down");
  assert.deepEqual(ids(drawn(three(), [move("cmd_mv_4", "01Q1", 1)])), ["01Q0", "01Q1", "01Q2"], "to where it is: unchanged");
  // The rows it does not move are the copy's own, untouched.
  const before = three();
  const after = drawn(before, [move("cmd_mv_5", "01Q2", 0)])!;
  assert.equal((after.queued as Row[])[1], (before.queued as Row[])[0]);
  assert.deepEqual(ids(before), ["01Q0", "01Q1", "01Q2"], "the copy itself is not changed");
});

test("a move past the end puts the message last, as the hub clamps it", () => {
  assert.deepEqual(ids(drawn(three(), [move("cmd_mv_end", "01Q0", 99)])), ["01Q1", "01Q2", "01Q0"]);
});

test("moves waiting one behind another fold in order, each reading what the one before drew", () => {
  const waiting = [move("cmd_fold_1", "01Q2", 0), move("cmd_fold_2", "01Q2", 1), move("cmd_fold_3", "01Q0", 2)];
  // [Q2 Q0 Q1], then [Q0 Q2 Q1], then [Q2 Q1 Q0].
  assert.deepEqual(ids(drawn(three(), waiting)), ["01Q2", "01Q1", "01Q0"]);
  // The first refused (gone from the outbox): only the ones after it are drawn over the hub's copy.
  const two = [move("cmd_fold_4", "01Q2", 0), move("cmd_fold_5", "01Q1", 0)];
  assert.deepEqual(ids(drawn(three(), two)), ["01Q1", "01Q2", "01Q0"]);
  assert.deepEqual(ids(drawn(three(), two.slice(1))), ["01Q1", "01Q0", "01Q2"]);
});

test("a move the hub would refuse draws nothing", () => {
  const r = three();
  for (const [what, args] of [
    ["a message not in the queue", { thread: T, message: "01GONE", to: 0 }],
    ["no place", { thread: T, message: "01Q0" }],
    ["a negative place", { thread: T, message: "01Q0", to: -1 }],
    ["a place not whole", { thread: T, message: "01Q0", to: 1.5 }],
    ["no thread", { message: "01Q0", to: 0 }],
    ["no message", { thread: T, to: 0 }],
    ["an empty message", { thread: T, message: "", to: 0 }],
    ["a message not a string", { thread: T, message: 7, to: 0 }],
  ] as const) {
    const edits = PREDICT["thread.queued_move"]!(args as unknown as Json, { id: "cmd_bad", member: MEMBER, now: 1, all: () => [], get: (k, key) => (k === "thread" && key === T ? r : undefined) });
    assert.deepEqual(edits, [], what);
  }
  // A queued row with no id of its own is not what a move naming no message means.
  const odd = row([{ text: "no id" } as Row, hub("01Q1", "second")]);
  const missing = PREDICT["thread.queued_move"]!({ thread: T, to: 1 }, { id: "cmd_missing", member: MEMBER, now: 1, all: () => [], get: (k, key) => (k === "thread" && key === T ? odd : undefined) });
  assert.deepEqual(missing, [], "no message named: nothing moves, not even a row with no id");
  const none = PREDICT["thread.queued_move"]!({ thread: T, message: "01Q0", to: 0 }, { id: "cmd_none", member: MEMBER, now: 1, all: () => [], get: () => undefined });
  assert.deepEqual(none, [], "a thread the copy does not hold");
});

test("a move after a send still waiting keeps the device's own copy where the send drew it", () => {
  const waiting = [send("cmd_mvsend_1", "fourth"), move("cmd_mvsend_2", "01Q0", 2)];
  assert.deepEqual(ids(drawn(three(), waiting)), ["01Q1", "01Q2", "01Q0", "cmd_mvsend_1"]);
});

// ---- Settings sent as they are chosen: a Hive Review schedule, Hive check-in and Stuck if silent for ---------------
// Drawn at once, as the record writes them (`reduce/wiki.rs` `review_schedule_set`, `reduce/project.rs`
// `set_hive_heartbeat` and `set_stuck_if_silent`), so a select or switch shows the member's choice while the answer is
// on its way and never goes back to what was saved before it. A switch the record keeps on unless turned off
// (`skip_serializing_if = "is_true"`) is left out of the row while on, as the hub writes it (G35).

const P = "prj_predict";

/**
 * The device's copy and what it draws, folded as `engine.ts` folds it: each waiting command over the copy in order,
 * one answered `done` at a revision standing until the copy gets there, one refused dropped at once.
 */
class Copy {
  rows = new Map<string, Row>();
  rev = 0;
  waiting: Array<Cmd & { doneAt?: number }> = [];
  constructor(rows: Array<[string, string, Row]> = []) {
    for (const [kind, key, row] of rows) this.rows.set(`${kind}:${key}`, row);
  }
  send(id: string, name: string, args: Json, made = 1_000) {
    this.waiting.push({ id, name, args, made });
  }
  done(id: string, rev: number) {
    const w = this.waiting.find((x) => x.id === id && x.doneAt === undefined)!;
    if (this.rev < rev) w.doneAt = rev;
    else this.waiting = this.waiting.filter((x) => x !== w);
  }
  refused(id: string) {
    this.waiting = this.waiting.filter((x) => x.id !== id);
  }
  /** The hub's batch: its rows, at its revision. */
  batch(rev: number, rows: Array<[string, string, Row | null]>) {
    for (const [kind, key, row] of rows) {
      if (row) this.rows.set(`${kind}:${key}`, row);
      else this.rows.delete(`${kind}:${key}`);
    }
    this.rev = rev;
    this.waiting = this.waiting.filter((w) => w.doneAt === undefined || w.doneAt > rev);
  }
  read(kind: string, key: string): Row | undefined {
    const next = new Map<string, Row | null>();
    const get = (k: string, id: string) => {
      const place = `${k}:${id}`;
      return next.has(place) ? (next.get(place) ?? undefined) : this.rows.get(place);
    };
    for (const w of this.waiting) {
      if (w.doneAt !== undefined && this.rev >= w.doneAt) continue;
      const predict = PREDICT[w.name];
      if (!predict) continue;
      for (const e of predict(w.args, { id: w.id, member: MEMBER, now: w.made, all: () => [], get })) next.set(`${e.kind}:${e.key}`, e.row);
    }
    const place = `${kind}:${key}`;
    return next.has(place) ? (next.get(place) ?? undefined) : this.rows.get(place);
  }
}
const has = (row: Row | undefined, field: string) => !!row && Object.prototype.hasOwnProperty.call(row, field);
const H6 = 6 * 60 * 60_000;
const sched = (r: Row | undefined) => (r ? { cadence: r.cadence, skip: has(r, "skip_when_inactive") ? r.skip_when_inactive : "left out" } : null);

test("a Hive Review schedule with none yet: drawn at once, Off before it, the skip left out as the hub writes it (G35)", () => {
  const copy = new Copy();
  assert.equal(copy.read("wiki_review_schedule", P), undefined);
  copy.send("cmd_rs_1", "wiki.review_schedule_set", { project: P, cadence: "every_6h" }, 5_000);
  const row = copy.read("wiki_review_schedule", P)!;
  assert.deepEqual(row, {
    project: P,
    cadence: "every_6h",
    runs: 0,
    thread_runs: 0,
    rev: 0,
    created_rev: 0,
    next_run_at: 5_000 + H6,
    set_at: 5_000,
    set_by: { kind: "member", member: MEMBER },
  });
  assert.equal(has(row, "skip_when_inactive"), false, "never `skip_when_inactive: true` on a change of cadence alone");
  // The switch alone on a first schedule: Off kept, the skip off, and no next run.
  const skipOnly = new Copy();
  skipOnly.send("cmd_rs_2", "wiki.review_schedule_set", { project: P, skip_when_inactive: false });
  const s = skipOnly.read("wiki_review_schedule", P)!;
  assert.deepEqual([s.cadence, s.skip_when_inactive, has(s, "next_run_at")], ["off", false, false]);
});

test("a Hive Review schedule's choices chained while the first is on its way: each drawn over the one before", () => {
  const copy = new Copy();
  copy.send("cmd_rc_1", "wiki.review_schedule_set", { project: P, cadence: "every_6h" }, 1_000);
  copy.send("cmd_rc_2", "wiki.review_schedule_set", { project: P, skip_when_inactive: false }, 2_000);
  assert.deepEqual(sched(copy.read("wiki_review_schedule", P)), { cadence: "every_6h", skip: false });
  // Turning the skip off keeps the member's grid: the next run is the cadence's.
  assert.equal(copy.read("wiki_review_schedule", P)!.next_run_at, 1_000 + H6);
  copy.send("cmd_rc_3", "wiki.review_schedule_set", { project: P, skip_when_inactive: true }, 3_000);
  assert.deepEqual(sched(copy.read("wiki_review_schedule", P)), { cadence: "every_6h", skip: "left out" });
  assert.equal(copy.read("wiki_review_schedule", P)!.next_run_at, 1_000 + H6);
  // The first refused: the later choices still stand, over the copy without it.
  copy.refused("cmd_rc_1");
  assert.deepEqual(sched(copy.read("wiki_review_schedule", P)), { cadence: "off", skip: "left out" });
});

test("a Hive Review schedule the copy has: what it keeps, what it changes, and the same again draws nothing", () => {
  const saved: Row = { project: P, cadence: "every_day", next_run_at: 9_999, last_run_at: 50, last_thread: "thr_last", runs: 4, thread_runs: 2, set_at: 10, skip_when_inactive: false, rev: 7, created_rev: 3 };
  const get = (kind: string, key: string) => (kind === "wiki_review_schedule" && key === P ? saved : undefined);
  const predict = (args: Json) => PREDICT["wiki.review_schedule_set"]!(args, { id: "cmd_rk", member: MEMBER, now: 20_000, all: () => [], get });
  // A new cadence: the skip off kept, the next run moved, the rest as it was.
  const [e] = predict({ project: P, cadence: "every_6h" });
  assert.deepEqual(e, {
    kind: "wiki_review_schedule",
    key: P,
    row: { ...saved, cadence: "every_6h", next_run_at: 20_000 + H6, set_at: 20_000, set_by: { kind: "member", member: MEMBER } },
  });
  // Off: no next run.
  assert.equal(has(predict({ project: P, cadence: "off" })[0]!.row!, "next_run_at"), false);
  // The skip turned back on: left out, the cadence and the grid kept.
  const on = predict({ project: P, skip_when_inactive: true })[0]!.row!;
  assert.deepEqual([on.cadence, has(on, "skip_when_inactive"), on.next_run_at, on.set_at], ["every_day", false, 9_999, 10]);
  // The same again: the hub skips it ("it is that already").
  assert.deepEqual(predict({ project: P, cadence: "every_day" }), []);
  assert.deepEqual(predict({ project: P, skip_when_inactive: false }), []);
  assert.deepEqual(predict({ project: P, cadence: "every_day", skip_when_inactive: false }), []);
  // What the hub refuses draws nothing.
  for (const bad of [{ project: P }, { cadence: "every_6h" }, { project: P, cadence: "every_2h" }, { project: P, cadence: 6 }, { project: P, skip_when_inactive: "no" }, null]) {
    assert.deepEqual(predict(bad as Json), [], JSON.stringify(bad));
  }
});

test("a Hive Review schedule answered before its rows come: drawn until the copy gets there, never Off between", () => {
  const copy = new Copy();
  copy.rev = 9;
  copy.send("cmd_rd_1", "wiki.review_schedule_set", { project: P, cadence: "every_6h" });
  const shown = [copy.read("wiki_review_schedule", P)?.cadence];
  copy.done("cmd_rd_1", 10);
  shown.push(copy.read("wiki_review_schedule", P)?.cadence);
  // A batch from before it (another row changed): still drawn.
  copy.batch(9, [["thread", "thr_other", { id: "thr_other" }]]);
  shown.push(copy.read("wiki_review_schedule", P)?.cadence);
  // The hub's row, at the answer's revision: the copy's own from then on, nothing drawn over it.
  const hubs: Row = { project: P, cadence: "every_6h", next_run_at: 1, runs: 0, thread_runs: 0, rev: 10, created_rev: 10 };
  copy.batch(10, [["wiki_review_schedule", P, hubs]]);
  shown.push(copy.read("wiki_review_schedule", P)?.cadence);
  assert.deepEqual(shown, ["every_6h", "every_6h", "every_6h", "every_6h"]);
  assert.equal(copy.read("wiki_review_schedule", P), hubs);
  assert.equal(copy.waiting.length, 0);
});

test("a Hive Review schedule refused: back to what is saved, or to none", () => {
  const none = new Copy();
  none.send("cmd_rr_1", "wiki.review_schedule_set", { project: P, cadence: "every_week" });
  assert.equal(none.read("wiki_review_schedule", P)?.cadence, "every_week");
  none.refused("cmd_rr_1");
  assert.equal(none.read("wiki_review_schedule", P), undefined);
  const saved: Row = { project: P, cadence: "every_1h", runs: 1, thread_runs: 1, rev: 4, created_rev: 2 };
  const some = new Copy([["wiki_review_schedule", P, saved]]);
  some.send("cmd_rr_2", "wiki.review_schedule_set", { project: P, cadence: "every_week" });
  some.send("cmd_rr_3", "wiki.review_schedule_set", { project: P, skip_when_inactive: false });
  assert.deepEqual(sched(some.read("wiki_review_schedule", P)), { cadence: "every_week", skip: false });
  some.refused("cmd_rr_2");
  some.refused("cmd_rr_3");
  assert.equal(some.read("wiki_review_schedule", P), saved);
});

const project = (settings: Row): Row => ({ id: P, name: "Atlas", state: "running", settings, rev: 5, created_rev: 1 });

test("Hive check-in: minutes drawn at once, the skip alone keeps them, and the skip is left out while on", () => {
  const copy = new Copy([["project", P, project({ hive_heartbeat_mins: 30, gates: [] })]]);
  copy.send("cmd_hb_1", "project.set_hive_heartbeat", { project: P, minutes: 60 }, 7_000);
  let row = copy.read("project", P)!;
  assert.deepEqual(row.settings, { hive_heartbeat_mins: 60, gates: [] });
  assert.equal(row.hive_beat_at, 7_000, "a new interval counts again from now");
  // The skip alone, while the first is on its way: the interval kept, the skip off.
  copy.send("cmd_hb_2", "project.set_hive_heartbeat", { project: P, skip_when_inactive: false }, 8_000);
  row = copy.read("project", P)!;
  assert.deepEqual(row.settings, { hive_heartbeat_mins: 60, gates: [], hive_check_in_skip_when_inactive: false });
  assert.equal(row.hive_beat_at, 7_000, "the skip alone keeps the count");
  // On again: left out, as the hub writes it.
  copy.send("cmd_hb_3", "project.set_hive_heartbeat", { project: P, skip_when_inactive: true });
  assert.deepEqual(copy.read("project", P)!.settings, { hive_heartbeat_mins: 60, gates: [] });
  // Refused, each: back to what is saved.
  for (const id of ["cmd_hb_1", "cmd_hb_2", "cmd_hb_3"]) copy.refused(id);
  assert.deepEqual(copy.read("project", P)!.settings, { hive_heartbeat_mins: 30, gates: [] });
});

test("Hive check-in: left out is the hub's own, 0 is off, out of bounds or the same again draws nothing", () => {
  const saved = project({ hive_heartbeat_mins: 30, hive_check_in_skip_when_inactive: false });
  const get = (kind: string, key: string) => (kind === "project" && key === P ? saved : undefined);
  const predict = (args: Json) => PREDICT["project.set_hive_heartbeat"]!(args, { id: "cmd_hk", member: MEMBER, now: 1, all: () => [], get });
  // Minutes left out, with no skip: the hub's own (the field left out), the skip off kept.
  assert.deepEqual(predict({ project: P })[0]!.row!.settings, { hive_check_in_skip_when_inactive: false });
  assert.deepEqual(predict({ project: P, minutes: null })[0]!.row!.settings, { hive_check_in_skip_when_inactive: false });
  assert.equal((predict({ project: P, minutes: 0 })[0]!.row!.settings as Row).hive_heartbeat_mins, 0, "off");
  assert.equal((predict({ project: P, minutes: 10_080 })[0]!.row!.settings as Row).hive_heartbeat_mins, 10_080);
  for (const bad of [3, 10_081, -5, 7.5, "30"]) assert.deepEqual(predict({ project: P, minutes: bad }), [], String(bad));
  assert.deepEqual(predict({ project: P, minutes: 30 }), [], "the same again");
  assert.deepEqual(predict({ project: P, skip_when_inactive: false }), [], "the same again");
  assert.deepEqual(predict({ minutes: 30 }), []);
  assert.deepEqual(PREDICT["project.set_hive_heartbeat"]!({ project: P, minutes: 60 }, { id: "x", member: MEMBER, now: 1, all: () => [], get: () => undefined }), [], "a project not in the copy");
});

test("Stuck if silent for: drawn at once, none is the hub's own (null), and refused it goes back", () => {
  const copy = new Copy([["project", P, project({ stuck_if_silent: null, hive_heartbeat_mins: 30 })]]);
  copy.send("cmd_st_1", "project.set_stuck_if_silent", { project: P, minutes: 60 });
  assert.deepEqual(copy.read("project", P)!.settings, { stuck_if_silent: 60, hive_heartbeat_mins: 30 });
  copy.send("cmd_st_2", "project.set_stuck_if_silent", { project: P, minutes: 120 });
  assert.equal((copy.read("project", P)!.settings as Row).stuck_if_silent, 120);
  copy.refused("cmd_st_1");
  assert.equal((copy.read("project", P)!.settings as Row).stuck_if_silent, 120, "a later choice on its way stays");
  copy.refused("cmd_st_2");
  assert.deepEqual(copy.read("project", P)!.settings, { stuck_if_silent: null, hive_heartbeat_mins: 30 });
  // A row kept before as `quiet_after`: the hub writes it back as `stuck_if_silent`.
  const old = new Copy([["project", P, project({ quiet_after: 30 })]]);
  old.send("cmd_st_3", "project.set_stuck_if_silent", { project: P, minutes: 10 });
  assert.deepEqual(old.read("project", P)!.settings, { stuck_if_silent: 10 });
  old.send("cmd_st_4", "project.set_stuck_if_silent", { project: P, minutes: null });
  assert.deepEqual(old.read("project", P)!.settings, { stuck_if_silent: null });
  // `0`, the same again, or nothing to draw on: nothing.
  const get = (kind: string, key: string) => (kind === "project" && key === P ? project({ stuck_if_silent: 30 }) : undefined);
  const predict = (args: Json) => PREDICT["project.set_stuck_if_silent"]!(args, { id: "cmd_sk", member: MEMBER, now: 1, all: () => [], get });
  for (const bad of [0, -1, 1.5, "30"]) assert.deepEqual(predict({ project: P, minutes: bad }), [], String(bad));
  assert.deepEqual(predict({ project: P, minutes: 30 }), []);
  assert.deepEqual(predict({ project: "prj_other", minutes: 60 }), []);
});

test("Memory filters: Filter out by default and the interests' mode drawn at once, as the hub writes Memory", () => {
  const north = project({});
  const copy = new Copy([
    ["project", P, project({ memory: { on: true, since: null }, hive_heartbeat_mins: 30 })],
    ["project", "prj_north", { ...north, id: "prj_north" }],
    ["project", "prj_south", { ...north, id: "prj_south" }],
  ]);
  const memory = () => (copy.read("project", P)!.settings as Row).memory;
  copy.send("cmd_mf_1", "project.set_memory_filters", { project: P, default_excluded: true });
  assert.deepEqual(memory(), { on: true, since: null, default_excluded: true });
  // Only selected, none ticked yet: the mode alone (no `projects`, no `projectless`).
  copy.send("cmd_mf_2", "project.set_memory_filters", { project: P, interests: { mode: "only", projects: [], projectless: false } });
  assert.deepEqual(memory(), { on: true, since: null, default_excluded: true, interests: { mode: "only" } });
  // Named twice, and the project itself: each other one once, in order.
  copy.send("cmd_mf_3", "project.set_memory_filters", { project: P, interests: { mode: "except", projects: ["prj_south", P, "prj_north", "prj_south"], projectless: true } });
  assert.deepEqual(memory(), { on: true, since: null, default_excluded: true, interests: { mode: "except", projects: ["prj_south", "prj_north"], projectless: true } });
  // All: left out; Filter out by default off: left out. The other settings untouched throughout.
  copy.send("cmd_mf_4", "project.set_memory_filters", { project: P, default_excluded: false, interests: { mode: "all" } });
  assert.deepEqual(memory(), { on: true, since: null });
  assert.equal((copy.read("project", P)!.settings as Row).hive_heartbeat_mins, 30);
  // Refused, each: back to what is saved.
  for (const id of ["cmd_mf_1", "cmd_mf_2", "cmd_mf_3", "cmd_mf_4"]) copy.refused(id);
  assert.deepEqual(memory(), { on: true, since: null });
});

test("Memory filters: memory off and its time kept; none in the copy reads as the default; refused or the same draws nothing", () => {
  const saved = project({ memory: { on: false, since: null, interests: { mode: "only", projects: ["prj_north"] } } });
  const rows: Record<string, Row> = { [P]: saved, prj_north: { ...project({}), id: "prj_north" } };
  const get = (kind: string, key: string) => (kind === "project" ? rows[key] : undefined);
  const predict = (args: Json) => PREDICT["project.set_memory_filters"]!(args, { id: "cmd_mk", member: MEMBER, now: 1, all: () => [], get });
  // Memory off stays off; the interests kept where only the switch changes.
  assert.deepEqual((predict({ project: P, default_excluded: true })[0]!.row!.settings as Row).memory, {
    on: false,
    since: null,
    default_excluded: true,
    interests: { mode: "only", projects: ["prj_north"] },
  });
  // The same again, however written: the hub skips it.
  assert.deepEqual(predict({ project: P, default_excluded: false }), []);
  assert.deepEqual(predict({ project: P, interests: { mode: "only", projects: ["prj_north", P, "prj_north"] } }), []);
  // A project with no `memory` in the copy: the record's default (on, from the start).
  const bare = project({});
  const fromBare = PREDICT["project.set_memory_filters"]!({ project: P, interests: { mode: "only" } }, { id: "x", member: MEMBER, now: 1, all: () => [], get: (k, key) => (k === "project" && key === P ? bare : undefined) });
  assert.deepEqual((fromBare[0]!.row!.settings as Row).memory, { on: true, since: null, interests: { mode: "only" } });
  assert.deepEqual(PREDICT["project.set_memory_filters"]!({ project: P, interests: { mode: "all" } }, { id: "y", member: MEMBER, now: 1, all: () => [], get: (k, key) => (k === "project" && key === P ? bare : undefined) }), [], "all on the default: already so");
  // What the hub refuses draws nothing: nothing named, a project it does not have (even under `all`), a bad mode or field.
  for (const bad of [
    { project: P },
    { project: P, interests: { mode: "only", projects: ["prj_gone"] } },
    { project: P, interests: { mode: "all", projects: ["prj_gone"] } },
    { project: P, interests: { mode: "some" } },
    { project: P, interests: "only" },
    { project: P, interests: { mode: "only", projectless: "yes" } },
    { project: P, interests: { mode: "only", projects: "prj_north" } },
    { project: P, default_excluded: "yes" },
    { project: "prj_unknown", default_excluded: true },
  ]) {
    assert.deepEqual(predict(bad as unknown as Json), [], JSON.stringify(bad));
  }
});

test("not drawn ahead: Memory (it may ask first) and Can notify you (no such command in the record yet, G38)", () => {
  assert.equal(PREDICT["project.set_memory"], undefined);
  assert.equal(PREDICT["project.set_notices"], undefined);
});

// ------------------------------------------------------------ member.set_ui_prefs
//
// What `member.set_ui_prefs` draws ahead of the hub's answer, and the patch as the hub keeps it
// (`applyMemberUiPrefsPatch`, the hub's `apply_patch`). The copy is folded as the engine does it: every waiting
// command over the device's copy, in order; one the hub took drawn until the copy reaches the revision it was applied
// at; one refused taken away at once.

const UI_ME = "mem_me";


interface Waiting {
  id: string;
  args: Json;
  /** The hub took it at this revision; drawn until the copy reaches it. */
  doneAt?: number;
}

/** The device's copy of the member row, and the commands waiting on it, as the engine holds them. */
class UiDevice {
  rev: number;
  row: Row;
  waiting: Waiting[] = [];
  private n = 0;
  constructor(rev: number, row: Row) {
    this.rev = rev;
    this.row = row;
  }
  send(args: Json): string {
    const id = `cmd_${++this.n}`;
    this.waiting.push({ id, args });
    return id;
  }
  /** The hub's answer: taken at `rev`, or refused (`rev` left out). */
  answer(id: string, rev?: number) {
    const at = this.waiting.findIndex((w) => w.id === id && w.doneAt === undefined);
    if (rev !== undefined && this.rev < rev) this.waiting[at]!.doneAt = rev;
    else this.waiting.splice(at, 1);
  }
  /** A batch from the hub: the member row at `rev`. */
  rows(rev: number, row: Row) {
    this.rev = rev;
    this.row = row;
    this.waiting = this.waiting.filter((w) => w.doneAt === undefined || w.doneAt > rev);
  }
  /** The member row as the page reads it. */
  drawn(): Row {
    let drawn: Row | undefined;
    const get = (kind: string, key: string) => (kind === "member" && key === UI_ME ? (drawn ?? this.row) : undefined);
    for (const w of this.waiting) {
      if (w.doneAt !== undefined && this.rev >= w.doneAt) continue;
      for (const e of PREDICT["member.set_ui_prefs"]!(w.args, { id: w.id, member: UI_ME, now: 0, all: () => [], get })) if (e.kind === "member" && e.key === UI_ME) drawn = e.row ?? undefined;
    }
    return drawn ?? this.row;
  }
  switches(): [boolean, boolean, boolean] {
    const p = resolveMemberUiPrefs(this.drawn());
    return [p.hideSettledOutcomes, p.hideSettledThreads, p.hideSettledDiscussions];
  }
}

const memberRow = (ui_prefs?: Json, more: Row = {}): Row => ({ id: UI_ME, name: "Me", role: "owner", revoked: false, rev: 5, created_rev: 1, ...(ui_prefs === undefined ? {} : { ui_prefs }), ...more });

test("a switch is drawn on the member row at once, the others and every other pref kept", () => {
  const d = new UiDevice(5, memberRow({ sidebar_order: ["discussions", "outcomes"], hide_settled_discussions: true }));
  d.send({ hide_settled_outcomes: true });
  assert.deepEqual(d.switches(), [true, false, true]);
  assert.deepEqual(d.drawn().ui_prefs, { sidebar_order: ["discussions", "outcomes"], hide_settled_discussions: true, hide_settled_outcomes: true });
  assert.equal(d.drawn().name, "Me");
});

test("two quick changes from one revision: both drawn throughout, while their answers and rows land in any order", () => {
  const d = new UiDevice(5, memberRow());
  const a = d.send({ hide_settled_outcomes: true });
  const b = d.send({ hide_settled_threads: true });
  const seen = [d.switches()];
  // Both answers come before either row.
  d.answer(a, 6);
  seen.push(d.switches());
  d.answer(b, 7);
  seen.push(d.switches());
  // The first change's row: the second still drawn over it.
  d.rows(6, { ...memberRow({ hide_settled_outcomes: true }), rev: 6 });
  seen.push(d.switches());
  d.rows(7, { ...memberRow({ hide_settled_outcomes: true, hide_settled_threads: true }), rev: 7 });
  seen.push(d.switches());
  assert.deepEqual(seen, Array(5).fill([true, true, false]), JSON.stringify(seen));
  assert.equal(d.waiting.length, 0, "every change settled");
});

test("one switch on then off at once: the last word is drawn, never the first coming back", () => {
  const d = new UiDevice(5, memberRow());
  const on = d.send({ hide_settled_threads: true });
  const off = d.send({ hide_settled_threads: false });
  const seen = [d.switches()[1]];
  d.answer(on, 6);
  d.answer(off, 7);
  d.rows(6, { ...memberRow({ hide_settled_threads: true }), rev: 6 });
  seen.push(d.switches()[1]);
  d.rows(7, { ...memberRow(), rev: 7 });
  seen.push(d.switches()[1]);
  assert.deepEqual(seen, [false, false, false]);
  assert.equal(d.drawn().ui_prefs, undefined, "off, and nothing else kept: no prefs");
});

test("another change to the member row lands before the hub applies the switch: both drawn", () => {
  const d = new UiDevice(5, memberRow({ favorite_models: [{ harness: "codex", model: "gpt" }] }));
  const a = d.send({ hide_settled_discussions: true });
  // Renamed, What's New marked and the sidebar reordered on another device: the copy moves past the send's revision.
  d.rows(6, { ...memberRow({ favorite_models: [{ harness: "codex", model: "gpt" }], sidebar_order: ["discussions", "outcomes"] }, { name: "Renamed", whats_new_seen: "0.1.2" }), rev: 6 });
  assert.deepEqual(d.switches(), [false, false, true], "still drawn: not answered yet");
  assert.equal(d.drawn().name, "Renamed");
  assert.deepEqual((d.drawn().ui_prefs as Row).sidebar_order, ["discussions", "outcomes"]);
  d.answer(a, 7);
  assert.deepEqual(d.switches(), [false, false, true]);
  d.rows(7, { ...memberRow({ favorite_models: [{ harness: "codex", model: "gpt" }], sidebar_order: ["discussions", "outcomes"], hide_settled_discussions: true }, { name: "Renamed" }), rev: 7 });
  assert.deepEqual(d.switches(), [false, false, true]);
  assert.equal(d.waiting.length, 0);
});

test("a refused change is taken back at once; one the hub would refuse is never drawn", () => {
  const d = new UiDevice(5, memberRow({ hide_settled_outcomes: true }));
  const a = d.send({ hide_settled_threads: true });
  assert.deepEqual(d.switches(), [true, true, false]);
  d.answer(a); // refused (a revoked member, say)
  assert.deepEqual(d.switches(), [true, false, false]);
  for (const bad of [{ hide_settled_threads: "yes" }, { hide_settled_outcomes: 1 }, { search_order: [] }, { hide_settled_threads: true, favorite_models: [{ harness: "", model: "m" }] }] as Json[]) {
    const id = d.send(bad);
    assert.deepEqual(d.switches(), [true, false, false], JSON.stringify(bad));
    d.answer(id);
  }
});

test("a change that changes nothing draws nothing, and its answer leaves the row as it was", () => {
  const d = new UiDevice(5, memberRow({ hide_settled_threads: true }));
  const before = d.drawn();
  const a = d.send({ hide_settled_threads: true });
  assert.equal(d.drawn(), before, "no edit: the copy's own row");
  assert.equal(PREDICT["member.set_ui_prefs"]!({ hide_settled_threads: true }, { id: a, member: UI_ME, now: 0, all: () => [], get: () => before }).length, 0);
  d.answer(a, 5); // skipped: no new revision
  assert.equal(d.waiting.length, 0);
  assert.deepEqual(d.switches(), [false, true, false]);
  // No member row in the copy yet: nothing to draw on.
  assert.deepEqual(PREDICT["member.set_ui_prefs"]!({ hide_settled_threads: true }, { id: "x", member: UI_ME, now: 0, all: () => [], get: () => undefined }), []);
});

test("applyMemberUiPrefsPatch keeps what the hub keeps, and refuses what it refuses", () => {
  const kept = (held: unknown, patch: unknown) => {
    const k = applyMemberUiPrefsPatch(held, patch);
    return k.refused ? "refused" : k.prefs;
  };
  // The last switch off, nothing else kept: no prefs; an emptied list of starred models is kept as one.
  assert.equal(kept({ hide_settled_threads: true }, { hide_settled_threads: false }), null);
  assert.equal(kept(undefined, { hide_settled_outcomes: false }), null);
  assert.deepEqual(kept({ favorite_models: [{ harness: "codex", model: "m" }], hide_settled_threads: true }, { favorite_models: [], hide_settled_threads: false }), { favorite_models: [] });
  // Orders completed; folds merged with `false` dropped; starred models trimmed and kept once; null left out.
  assert.deepEqual(kept({ search_collapsed: { tasks: true, files: true } }, { search_order: ["outcomes"], search_collapsed: { threads: true, tasks: false }, sidebar_order: null }), { search_collapsed: { threads: true }, search_order: ["outcomes", "discussions", "threads", "tasks"] });
  assert.deepEqual(kept({}, { sidebar_collapsed: { outcomes: false } }), null);
  assert.deepEqual(kept({}, { favorite_models: [{ harness: " codex ", model: " m " }, { harness: "codex", model: "m" }] }), { favorite_models: [{ harness: "codex", model: "m" }] });
  // Refused, as the hub refuses them.
  for (const bad of [
    { search_order: [] },
    { search_order: ["tasks", "tasks"] },
    { search_order: ["files"] },
    { sidebar_order: ["pinned"] },
    { search_collapsed: { files: true } },
    { sidebar_collapsed: { outcomes: "yes" } },
    { favorite_models: Array(101).fill({ harness: "h", model: "m" }) },
    { favorite_models: [{ harness: "   ", model: "m" }] },
    { favorite_models: [{ harness: "h".repeat(65), model: "m" }] },
    { favorite_models: [{ harness: "h", model: "m".repeat(201) }] },
    { favorite_models: [{ harness: "co\u0000dex", model: "m" }] },
    { hide_settled_discussions: {} },
    "not a patch",
  ]) {
    assert.equal(kept({ hide_settled_threads: true }, bad), "refused", JSON.stringify(bad));
  }
  // At the edges: kept.
  assert.notEqual(kept({}, { favorite_models: [{ harness: "h".repeat(64), model: "m".repeat(200) }] }), "refused");
});

test("a revoked member, an empty patch or no member at all draws nothing", () => {
  const ctx = (row: Row | undefined, member = UI_ME) => ({ id: "cmd_x", member, now: 0, all: () => [], get: (kind: string, key: string) => (kind === "member" && key === UI_ME ? row : undefined) });
  const set = PREDICT["member.set_ui_prefs"]!;
  assert.deepEqual(set({ hide_settled_threads: true }, ctx(memberRow(undefined, { revoked: true }))), [], "revoked: the hub refuses it");
  assert.deepEqual(set({}, ctx(memberRow())), [], "nothing given: skipped");
  assert.deepEqual(set({ hide_settled_threads: null, sidebar_order: null }, ctx(memberRow())), [], "null is left out: skipped");
  assert.deepEqual(set({ hide_settled_threads: true }, ctx(memberRow(), "")), [], "a device that does not know its member yet");
  // Off while off, with nothing else kept: the hub skips it.
  assert.deepEqual(set({ hide_settled_outcomes: false, hide_settled_threads: false, hide_settled_discussions: false }, ctx(memberRow())), []);
  // Each switch alone, the others and the row kept.
  for (const field of ["hide_settled_outcomes", "hide_settled_threads", "hide_settled_discussions"]) {
    const [edit] = set({ [field]: true }, ctx(memberRow({ favorite_models: [{ harness: "codex", model: "m" }] })));
    assert.deepEqual(edit!.row!.ui_prefs, { favorite_models: [{ harness: "codex", model: "m" }], [field]: true }, field);
    assert.equal(edit!.key, UI_ME);
    assert.equal(edit!.row!.name, "Me");
  }
});

test("the drawn row reads as the hub writes it: what a later release kept dropped, fields in the hub's order", () => {
  const set = PREDICT["member.set_ui_prefs"]!;
  const get = (row: Row) => ({ id: "cmd_y", member: UI_ME, now: 0, all: () => [], get: () => row });
  const later = memberRow({ hide_settled_threads: "sometimes", search_order: ["files", "tasks"], search_collapsed: { files: true, tasks: true }, later_field: { any: 1 } });
  const [edit] = set({ hide_settled_outcomes: true }, get(later));
  // The hub reads the row back tolerantly (`MemberUiPrefs`) and writes only what it knows, in its field order.
  assert.equal(JSON.stringify(edit!.row!.ui_prefs), JSON.stringify({ search_order: ["tasks"], search_collapsed: { tasks: true }, hide_settled_outcomes: true }));
  // A patch that changes nothing the hub knows is skipped, whatever unknown fields the row holds.
  assert.deepEqual(set({ hide_settled_threads: false }, get(later)), []);
  // Every switch, in the hub's order, whatever order the patches came in.
  const [all] = set({ hide_settled_discussions: true, hide_settled_outcomes: true, sidebar_collapsed: { discussions: true, outcomes: true }, hide_settled_threads: true }, get(memberRow()));
  assert.equal(JSON.stringify(all!.row!.ui_prefs), JSON.stringify({ sidebar_collapsed: { outcomes: true, discussions: true }, hide_settled_outcomes: true, hide_settled_threads: true, hide_settled_discussions: true }));
  // The last thing kept turned off: the row carries no `ui_prefs`, as the hub leaves it out.
  const [cleared] = set({ hide_settled_threads: false }, get(memberRow({ hide_settled_threads: true })));
  assert.equal("ui_prefs" in cleared!.row!, false);
});

test("the sidebar section switches are drawn at once, in the hub's order, refused as the hub refuses them", () => {
  const set = PREDICT["member.set_ui_prefs"]!;
  const get = (row: Row) => ({ id: "cmd_z", member: UI_ME, now: 0, all: () => [], get: () => row });
  // Each alone, the rest of the row kept.
  for (const field of ["show_waiting_section", "hide_working_section", "hide_snoozed_threads"]) {
    const [edit] = set({ [field]: true }, get(memberRow({ hide_settled_threads: true })));
    assert.deepEqual(edit!.row!.ui_prefs, { hide_settled_threads: true, [field]: true }, field);
    assert.deepEqual(set({ [field]: false }, get(memberRow())), [], `${field}: off while off is skipped`);
  }
  // Every switch, in the hub's order (`MemberUiPrefs`'s fields), whatever order the patch names them in.
  const [all] = set({ hide_snoozed_threads: true, show_waiting_section: true, hide_settled_outcomes: true, hide_working_section: true }, get(memberRow()));
  assert.equal(JSON.stringify(all!.row!.ui_prefs), JSON.stringify({ hide_settled_outcomes: true, show_waiting_section: true, hide_working_section: true, hide_snoozed_threads: true }));
  // A later release's shape for a kept switch reads as off; the last one off leaves no prefs.
  const [cleared] = set({ show_waiting_section: false }, get(memberRow({ show_waiting_section: true, hide_working_section: "later" })));
  assert.equal("ui_prefs" in cleared!.row!, false);
  const kept = (held: unknown, patch: unknown) => {
    const k = applyMemberUiPrefsPatch(held, patch);
    return k.refused ? "refused" : k.prefs;
  };
  for (const bad of [{ show_waiting_section: "yes" }, { hide_working_section: 1 }, { hide_snoozed_threads: {} }]) {
    assert.equal(kept({ show_waiting_section: true }, bad), "refused", JSON.stringify(bad));
  }
  assert.deepEqual(kept({ show_waiting_section: true }, { show_waiting_section: null }), { show_waiting_section: true }, "null is left out");
});

// How the app looks (`appearance`). The cases are the hub's own (`crates/proto/src/appearance_cases.json`, which
// `ui_prefs.rs` runs through `apply_patch`), so the two never part.
const PILL_DIR = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
interface LooksCase {
  name: string;
  held: Json;
  patch: Json;
  kept: Json;
}
const LOOKS = JSON.parse(readFileSync(resolve(PILL_DIR, "crates/proto/src/appearance_cases.json"), "utf8")) as LooksCase[];

test("an appearance is kept, cleared and refused as the hub's own cases say, and drawn so on the member row", () => {
  assert.ok(LOOKS.length > 70, String(LOOKS.length));
  const set = PREDICT["member.set_ui_prefs"]!;
  for (const { name, held, patch, kept } of LOOKS) {
    const before = JSON.stringify([held, patch]);
    const got = applyMemberUiPrefsPatch(held, patch);
    // By its text: the hub's field order too.
    assert.equal(JSON.stringify(got.refused ? "refused" : got.prefs), JSON.stringify(kept), name);
    const row = memberRow(held ?? undefined);
    const edits = set(patch, { id: "cmd_l", member: UI_ME, now: 0, all: () => [], get: () => row });
    assert.equal(JSON.stringify([held, patch]), before, `${name}: nothing given is touched`);
    if (kept === "refused" || JSON.stringify(kept) === JSON.stringify(heldMemberUiPrefs(held))) assert.deepEqual(edits, [], `${name}: nothing drawn`);
    else assert.equal(JSON.stringify(edits[0]!.row!.ui_prefs), JSON.stringify(kept ?? undefined), `${name}: drawn`);
    // Sent again: what is kept stays as it is, and draws nothing.
    if (got.refused) continue;
    const again = applyMemberUiPrefsPatch(got.prefs, patch);
    assert.equal(JSON.stringify(again), JSON.stringify(got), `${name}: again`);
  }
});

// The app's language, its cases the hub's own too (`ui_locale_cases.json`).
const LOCALES = JSON.parse(readFileSync(resolve(PILL_DIR, "crates/proto/src/ui_locale_cases.json"), "utf8")) as LooksCase[];

test("a language is kept, cleared and refused as the hub's own cases say, and drawn so on the member row", () => {
  assert.ok(LOCALES.length > 20, String(LOCALES.length));
  const set = PREDICT["member.set_ui_prefs"]!;
  for (const { name, held, patch, kept } of LOCALES) {
    const got = applyMemberUiPrefsPatch(held, patch);
    assert.equal(JSON.stringify(got.refused ? "refused" : got.prefs), JSON.stringify(kept), name);
    const edits = set(patch, { id: "cmd_g", member: UI_ME, now: 0, all: () => [], get: () => memberRow(held ?? undefined) });
    if (kept === "refused" || JSON.stringify(kept) === JSON.stringify(heldMemberUiPrefs(held))) assert.deepEqual(edits, [], `${name}: nothing drawn`);
    else assert.equal(JSON.stringify(edits[0]!.row!.ui_prefs), JSON.stringify(kept ?? undefined), `${name}: drawn`);
    // Read whole, and merged as a screen does it, both come to the same language.
    const locale = got.refused ? resolveMemberUiPrefs(held as never).locale : (got.prefs?.locale ?? null);
    assert.equal(mergeMemberUiPrefs(resolveMemberUiPrefs(held as never), patch as never).locale, locale, `${name}: merged`);
  }
});

test("the languages are the hub's own", () => {
  const rust = readFileSync(resolve(PILL_DIR, "crates/proto/src/ui_prefs.rs"), "utf8");
  const named = /pub enum UiLocale \{([^}]*)\}/.exec(rust)![1]!;
  assert.deepEqual([...named.matchAll(/rename = "([^"]+)"/g)].map((m) => m[1]), [...UI_LOCALES]);
  assert.ok(rust.includes(`rename = "${AUTO_LOCALE}"`));
  assert.equal(resolveMemberUiPrefs(null).locale, null, "none chosen is System");
});

test("an appearance is written in the hub's field order, whatever order it was given in", () => {
  const core = { text_muted: "#000005", text: "#000004", control: "#000003", panel: "#000002", ground: "#000001" };
  const syntax = { renamed: "#000017", modified: "#000016", deleted: "#000015", added: "#000014", name: "#000013", number: "#000012", string: "#000011", key: "#000010" };
  const light = { syntax, fault: "#00000a", on_button: "#000009", button: "#000008", line: "#000007", float: "#000006", ...core };
  const patch = { appearance: { custom_themes: [{ light, dark: core, base: "nord", name: "A", id: "a" }], terminal_sync: false, code_wrap: true, code_font: "fira_code", reading_font: "newsreader", ui_font: "inter", accent: "moss", theme: "custom:a" }, hide_snoozed_threads: true };
  const said =
    '{"hide_snoozed_threads":true,"appearance":{"theme":"custom:a","accent":"moss","ui_font":"inter","reading_font":"newsreader","code_font":"fira_code","code_wrap":true,"terminal_sync":false,"custom_themes":[{"id":"a","name":"A","base":"nord","dark":{"ground":"#000001","panel":"#000002","control":"#000003","text":"#000004","text_muted":"#000005"},"light":{"ground":"#000001","panel":"#000002","control":"#000003","text":"#000004","text_muted":"#000005","float":"#000006","line":"#000007","button":"#000008","on_button":"#000009","fault":"#00000A","syntax":{"key":"#000010","string":"#000011","number":"#000012","name":"#000013","added":"#000014","deleted":"#000015","modified":"#000016","renamed":"#000017"}}}]}}';
  const kept = applyMemberUiPrefsPatch(null, patch);
  assert.equal(JSON.stringify(kept.refused ? null : kept.prefs), said);
});

test("the fonts, their defaults first, and the bounds are the hub's own", () => {
  const rust = readFileSync(resolve(PILL_DIR, "crates/proto/src/ui_prefs.rs"), "utf8");
  // Held there by `every_font_is_said_by_its_name`.
  for (const fonts of [UI_FONTS, READING_FONTS, CODE_FONTS]) assert.ok(rust.includes(`json!([${fonts.map((f) => `"${f}"`).join(", ")}])`), fonts.join());
  const said = (name: string) => new RegExp(`pub const ${name}: [^=]+= "?([^";]+)"?;`).exec(rust)?.[1];
  for (const [name, value] of Object.entries({ CUSTOM_THEMES_MAX, CUSTOM_THEME_NAME_MAX, CUSTOM_THEME_PREFIX, DEFAULT_THEME, DEFAULT_ACCENT })) assert.equal(said(name), String(value), name);
});

test("two quick appearance changes are both drawn, over each other and beside a switch", () => {
  const d = new UiDevice(5, memberRow({ hide_settled_threads: true }));
  d.send({ appearance: { theme: "nord", accent: "moss" } });
  d.send({ appearance: { accent: null, code_wrap: true } });
  assert.deepEqual(d.drawn().ui_prefs, { hide_settled_threads: true, appearance: { theme: "nord", code_wrap: true } });
  d.send({ appearance: { theme: null, code_wrap: false } });
  assert.deepEqual(d.drawn().ui_prefs, { hide_settled_threads: true });
});

test("answers only is drawn at once, after the other switches, and refused as the hub refuses it", () => {
  const set = PREDICT["member.set_ui_prefs"]!;
  const get = (row: Row) => ({ id: "cmd_a", member: UI_ME, now: 0, all: () => [], get: () => row });
  const [on] = set({ answers_only: true }, get(memberRow({ hide_snoozed_threads: true })));
  assert.equal(JSON.stringify(on!.row!.ui_prefs), JSON.stringify({ hide_snoozed_threads: true, answers_only: true }));
  assert.deepEqual(set({ answers_only: true }, get(memberRow({ answers_only: true }))), [], "on while on is skipped");
  assert.deepEqual(set({ answers_only: false }, get(memberRow())), [], "off while off is skipped");
  const [off] = set({ answers_only: false }, get(memberRow({ answers_only: true })));
  assert.equal("ui_prefs" in off!.row!, false, "the last thing kept: no prefs");
  for (const bad of ["yes", 1, {}]) assert.equal(applyMemberUiPrefsPatch({ answers_only: true }, { answers_only: bad }).refused, true, JSON.stringify(bad));
});

// ---- Notifications (Mobile M5): the member's choices, a project's policy and a device's pushes, drawn at once ------
// As the record patches them (`pill_proto::notifications::apply_patch`, `reduce/notifications.rs`), so every switch on
// Settings, Notifications holds what the member chose while the answer is on its way.

const ME: Row = { id: MEMBER, name: "Me", rev: 3, created_rev: 1 };
/** A field of a row, as a row (the copy's values are JSON). */
const sub = (row: Row | undefined, field: string) => (row?.[field] ?? undefined) as Row | undefined;

test("member notification choices: a category off, quiet hours on and off (never start == end), back to every default", () => {
  const copy = new Copy([["member", MEMBER, ME]]);
  copy.send("cmd_np_1", "member.set_notification_prefs", { categories: { agent_pings: false } });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, categories: { agent_pings: false }, suppress_when_focused_elsewhere: true });
  copy.send("cmd_np_2", "member.set_notification_prefs", { quiet_hours: { enabled: true, start_minute: 1320, end_minute: 420, timezone: "Asia/Dubai", allow_blocking_asks: true } });
  assert.deepEqual(sub(sub(copy.read("member", MEMBER), "notification_prefs"), "quiet_hours"), { enabled: true, start_minute: 1320, end_minute: 420, timezone: "Asia/Dubai", allow_blocking_asks: true });
  // Off: let go, the hours never written as all day.
  copy.send("cmd_np_3", "member.set_notification_prefs", { quiet_hours: { enabled: false, start_minute: 1320, end_minute: 420, allow_blocking_asks: false } });
  assert.equal(has(sub(copy.read("member", MEMBER), "notification_prefs"), "quiet_hours"), false);
  // The category back at its default: nothing but defaults left, so the row holds no choices at all.
  copy.send("cmd_np_4", "member.set_notification_prefs", { categories: { agent_pings: true } });
  assert.equal(has(copy.read("member", MEMBER), "notification_prefs"), false);
  // Task done is off by default: turning it on is kept.
  copy.send("cmd_np_5", "member.set_notification_prefs", { categories: { task_done: true }, enabled: false });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: false, categories: { task_done: true }, suppress_when_focused_elsewhere: true });
  // Refused: the switch goes back with it.
  copy.refused("cmd_np_5");
  assert.equal(has(copy.read("member", MEMBER), "notification_prefs"), false);
});

test("member notification defaults: other asks, Agent activity and tasks are kept only when on; the owner's five only when off", () => {
  const copy = new Copy([["member", MEMBER, ME]]);
  copy.send("cmd_nd_1", "member.set_notification_prefs", { categories: { agent_activity: true, inbox_asks_nonblocking: true } });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, categories: { agent_activity: true, inbox_asks_nonblocking: true }, suppress_when_focused_elsewhere: true });
  copy.send("cmd_nd_2", "member.set_notification_prefs", { categories: { agent_activity: false, inbox_asks_nonblocking: false, inbox_asks_blocking: true, agent_pings: true } });
  assert.equal(has(copy.read("member", MEMBER), "notification_prefs"), false, "every one back at its default");
  // On as a push by default but not in the app: a shared switch on is kept, so it reaches the app too.
  copy.send("cmd_nd_2b", "member.set_notification_prefs", { categories: { discussion_done: true } });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, categories: { discussion_done: true }, suppress_when_focused_elsewhere: true });
  copy.send("cmd_nd_3", "member.set_notification_prefs", { categories: { discussion_done: false } });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, categories: { discussion_done: false }, suppress_when_focused_elsewhere: true });
  copy.send("cmd_nd_4", "member.set_notification_prefs", { project_overrides: { prj_a: { categories: { agent_activity: true } } } });
  assert.deepEqual(sub(sub(copy.read("member", MEMBER), "notification_prefs"), "project_overrides"), { prj_a: { categories: { agent_activity: true } } });
});

test("updates: the in-app alerts kept only when off, the push only when on; a device's to choose, never a project's", () => {
  const copy = new Copy([["member", MEMBER, ME]]);
  copy.send("cmd_up_1", "member.set_notification_prefs", { updates_in_app: false });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, suppress_when_focused_elsewhere: true, updates_in_app: false });
  // Another choice keeps it.
  copy.send("cmd_up_2", "member.set_notification_prefs", { categories: { updates: true } });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, categories: { updates: true }, suppress_when_focused_elsewhere: true, updates_in_app: false });
  copy.send("cmd_up_3", "member.set_notification_prefs", { updates_in_app: true, categories: { updates: false } });
  assert.equal(has(copy.read("member", MEMBER), "notification_prefs"), false, "both back at their defaults");
  const get = (kind: string, key: string) => (kind === "member" && key === MEMBER ? ME : undefined);
  const predict = (args: Json) => PREDICT["member.set_notification_prefs"]!(args, { id: "cmd_upx", member: MEMBER, now: 1, all: () => [], get });
  assert.deepEqual(predict({ project_overrides: { prj_a: { categories: { updates: true } } } }), []);
  assert.deepEqual(predict({ updates_in_app: "no" }), []);
  assert.equal(predict({ device_overrides: { dev_a: { categories: { updates: true } } } }).length, 1);
});

test("isUnsafe is the record's `routine::is_unsafe`, code point for code point, U+0000..10FFFF", () => {
  // Read from the sources (dist/test -> pill/): Cc, `is_bidi` and `is_invisible` (`pill_proto::is_invisible` with
  // U+2028 and U+2029); a form these cannot read fails the test.
  const pill = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
  const routine = readFileSync(resolve(pill, "crates/record/src/reduce/routine.rs"), "utf8");
  const proto = readFileSync(resolve(pill, "crates/proto/src/sidebar_page.rs"), "utf8");
  assert.match(routine, /fn is_invisible\(c: char\) -> bool \{\s*pill_proto::is_invisible\(c\) \|\| matches!\(c, '\\u\{2028\}' \| '\\u\{2029\}'\)\s*\}/);
  assert.match(routine, /pub\(crate\) fn is_unsafe\(c: char\) -> bool \{\s*c\.is_control\(\) \|\| is_bidi\(c\) \|\| is_invisible\(c\)\s*\}/);
  const ranges = (src: string, head: RegExp): [number, number][] => {
    const m = src.match(head);
    assert.ok(m, `found: ${head}`);
    return m[1]!
      .split("|")
      .filter((part) => part.trim())
      .map((part) => {
        const one = part.trim().match(/^'\\u\{([0-9a-fA-F]+)\}'(?:\.\.='\\u\{([0-9a-fA-F]+)\}')?$/);
        assert.ok(one, `read as a code point or a range: ${part.trim()}`);
        return [parseInt(one[1]!, 16), parseInt(one[2] ?? one[1]!, 16)];
      });
  };
  const sets: [number, number][] = [
    ...ranges(routine, /fn is_bidi\(c: char\) -> bool \{\s*matches!\(c,([^)]*)\)/),
    ...ranges(proto, /pub fn is_invisible\(c: char\) -> bool \{\s*matches!\(\s*c,([^)]*)\)/),
    [0x2028, 0x2029],
  ];
  assert.ok(sets.length >= 30, `every range read (${sets.length})`);
  const unsafe = (cp: number) => cp <= 0x1f || (cp >= 0x7f && cp <= 0x9f) || sets.some(([lo, hi]) => cp >= lo && cp <= hi);
  const differ: string[] = [];
  for (let cp = 0; cp <= 0x10ffff && differ.length <= 16; cp++) {
    if (cp >= 0xd800 && cp <= 0xdfff) continue; // a Rust char is never a surrogate
    if (unsafe(cp) !== isUnsafe(String.fromCodePoint(cp))) differ.push(cp.toString(16).padStart(4, "0"));
  }
  assert.deepEqual(differ, [], "code points the record and the predictor judge differently");
});

test("a shared switch reaches both ways: one whose push and in-app defaults differ is kept, one each way's default let go", () => {
  const copy = new Copy([["member", MEMBER, ME]]);
  copy.send("cmd_sb_1", "member.set_notification_prefs", { categories: { thread_done: true } });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, categories: { thread_done: true }, suppress_when_focused_elsewhere: true }, "off in the app by default: kept");
  copy.send("cmd_sb_2", "member.set_notification_prefs", { categories: { task_done: false } });
  assert.deepEqual(sub(sub(copy.read("member", MEMBER), "notification_prefs"), "categories"), { thread_done: true }, "off both ways by default: let go");
  copy.send("cmd_sb_3", "member.set_notification_prefs", { categories: { task_done: true } });
  copy.send("cmd_sb_4", "member.set_notification_prefs", { categories: { task_done: false } });
  assert.deepEqual(sub(sub(copy.read("member", MEMBER), "notification_prefs"), "categories"), { thread_done: true });
});

test("member notification defaults: predict.ts names the record's categories, each on or off by default as the record's `on_by_default`", () => {
  // Read from the sources (dist/test -> pill/): a third copy of the defaults, kept to the record's by this check.
  const pill = resolve(dirname(fileURLToPath(import.meta.url)), "../../../..");
  const rust = readFileSync(resolve(pill, "crates/proto/src/notifications.rs"), "utf8");
  const ts = readFileSync(resolve(pill, "client/sync/src/predict.ts"), "utf8");
  const names = rust.slice(rust.indexOf("pub fn as_str(self)"), rust.indexOf("pub fn on_by_default(self)"));
  const variants = [...names.matchAll(/NotificationCategory::(\w+) => "([a-z_]+)"/g)].map((m) => [m[1]!, m[2]!] as const);
  assert.equal(variants.length, 10, "the record's ten");
  const onBlock = rust.slice(rust.indexOf("pub fn on_by_default(self)"), rust.indexOf("pub fn kind(self)"));
  const onArm = onBlock.slice(0, onBlock.indexOf("=> true"));
  const offArm = onBlock.slice(onBlock.indexOf("=> true"), onBlock.indexOf("=> false"));
  const list = (name: string): string[] => {
    const at = ts.indexOf(`const ${name} = [`);
    assert.ok(at >= 0, `predict.ts keeps ${name}`);
    return [...ts.slice(at, ts.indexOf("];", at)).matchAll(/"([a-z_]+)"/g)].map((m) => m[1]!);
  };
  const categories = list("NOTIFY_CATEGORIES");
  const off = list("NOTIFY_OFF_BY_DEFAULT");
  assert.deepEqual([...categories].sort(), variants.map(([, key]) => key).sort(), "the same categories as the record");
  for (const [variant, key] of variants) {
    const on = onArm.includes(`NotificationCategory::${variant}`);
    assert.equal(on, !offArm.includes(`NotificationCategory::${variant}`), `${variant} in exactly one arm`);
    assert.equal(!off.includes(key), on, `${key} on by default as the record says`);
  }
  assert.match(ts, /const notifyOnByDefault = \(c: string\) => !NOTIFY_OFF_BY_DEFAULT\.includes\(c\);/, "the default reads that list");
});

test("member notification overrides: a device's and a project's kept whole, null lets one go; what the hub refuses draws nothing", () => {
  const copy = new Copy([["member", MEMBER, ME]]);
  copy.send("cmd_no_1", "member.set_notification_prefs", { device_overrides: { dev_a: { enabled: false } }, project_overrides: { prj_a: { categories: { agent_pings: false } } } });
  const p = sub(copy.read("member", MEMBER), "notification_prefs")!;
  assert.deepEqual(p.device_overrides, { dev_a: { enabled: false } });
  assert.deepEqual(p.project_overrides, { prj_a: { categories: { agent_pings: false } } });
  copy.send("cmd_no_2", "member.set_notification_prefs", { device_overrides: { dev_a: null }, project_overrides: { prj_a: {} } });
  assert.equal(has(copy.read("member", MEMBER), "notification_prefs"), false);
  const get = (kind: string, key: string) => (kind === "member" && key === MEMBER ? ME : undefined);
  const predict = (args: Json) => PREDICT["member.set_notification_prefs"]!(args, { id: "cmd_nx", member: MEMBER, now: 1, all: () => [], get });
  for (const bad of [{}, { categories: { nope: true } }, { enabled: "yes" }, { quiet_hours: { start_minute: 1440, end_minute: 0 } }, { device_overrides: { d: { enabled: true, extra: 1 } } }, { categories: { agent_pings: true } }]) {
    assert.deepEqual(predict(bad as Json), [], JSON.stringify(bad));
  }
});

test("in-app and push apart: each channel merged, null lets one go, a device's kept whole, Off a device's switch alone; what the hub refuses draws nothing", () => {
  const copy = new Copy([["member", MEMBER, ME]]);
  const prefs = () => sub(copy.read("member", MEMBER), "notification_prefs");
  copy.send("cmd_ch_1", "member.set_notification_prefs", { in_app: { categories: { inbox_asks_blocking: true, agent_pings: false } }, push: { categories: { inbox_asks_nonblocking: true } } });
  assert.deepEqual(prefs(), { enabled: true, suppress_when_focused_elsewhere: true, in_app: { categories: { inbox_asks_blocking: true, agent_pings: false } }, push: { categories: { inbox_asks_nonblocking: true } } });
  // Merged: one let go by null, the switch set; then the switch let go too.
  copy.send("cmd_ch_2", "member.set_notification_prefs", { in_app: { enabled: false, categories: { agent_pings: null } } });
  assert.deepEqual(sub(prefs(), "in_app"), { enabled: false, categories: { inbox_asks_blocking: true } });
  copy.send("cmd_ch_3", "member.set_notification_prefs", { in_app: { enabled: null } });
  assert.deepEqual(sub(prefs(), "in_app"), { categories: { inbox_asks_blocking: true } });
  // A device's channels, whole; empty blocks kept as none; the Off preset its switch alone.
  copy.send("cmd_ch_4", "member.set_notification_prefs", { device_overrides: { dev_a: { badge_source: "inbox_only", in_app: { enabled: false }, push: { categories: { task_done: true, thread_done: null } } } } });
  assert.deepEqual(sub(prefs(), "device_overrides"), { dev_a: { badge_source: "inbox_only", in_app: { enabled: false }, push: { categories: { task_done: true } } } });
  copy.send("cmd_ch_5", "member.set_notification_prefs", { device_overrides: { dev_a: { in_app: {}, push: null } } });
  assert.equal(has(prefs(), "device_overrides"), false, "nothing left for the device");
  copy.send("cmd_ch_6", "member.set_notification_prefs", { device_overrides: { dev_b: { enabled: false } } });
  assert.deepEqual(sub(prefs(), "device_overrides"), { dev_b: { enabled: false } });
  // Every block let go: back to none.
  copy.send("cmd_ch_7", "member.set_notification_prefs", { in_app: null, push: { categories: { inbox_asks_nonblocking: null } }, device_overrides: { dev_b: null } });
  assert.equal(has(copy.read("member", MEMBER), "notification_prefs"), false);
  const get = (kind: string, key: string) => (kind === "member" && key === MEMBER ? ME : undefined);
  const predict = (args: Json) => PREDICT["member.set_notification_prefs"]!(args, { id: "cmd_chx", member: MEMBER, now: 1, all: () => [], get });
  for (const bad of [
    { in_app: { enabld: false } },
    { push: { categories: { calendar: true } } },
    { push: { categories: { task_done: "yes" } } },
    { in_app: { enabled: "no" } },
    { push: [] },
    { device_overrides: { d: { in_app: { style: "banner" } } } },
    { device_overrides: { d: { pushes: { enabled: false } } } },
  ] as unknown as Json[]) {
    assert.deepEqual(predict(bad), [], JSON.stringify(bad));
  }
});

test("IM-2 messaging mode: badge, lock screen and sounds kept unless default; a device's preset whole; a project's switches alone", () => {
  const copy = new Copy([["member", MEMBER, ME]]);
  copy.send("cmd_im_1", "member.set_notification_prefs", { badge_source: "assistant_only", preview_privacy: "private", category_sounds: { in_app_assistant: "subtle" } });
  assert.deepEqual(copy.read("member", MEMBER)!.notification_prefs, { enabled: true, suppress_when_focused_elsewhere: true, badge_source: "assistant_only", preview_privacy: "private", category_sounds: { in_app_assistant: "subtle" } });
  // Back to each default: none kept.
  copy.send("cmd_im_2", "member.set_notification_prefs", { badge_source: "inbox_and_assistant", preview_privacy: "full", category_sounds: { in_app_assistant: null } });
  assert.equal(has(copy.read("member", MEMBER), "notification_prefs"), false);
  // Quiet hours letting the assistant through.
  copy.send("cmd_im_3", "member.set_notification_prefs", { quiet_hours: { enabled: true, start_minute: 1320, end_minute: 420, allow_blocking_asks: false, allow_in_app_assistant: true } });
  assert.equal(sub(sub(copy.read("member", MEMBER), "notification_prefs"), "quiet_hours")!.allow_in_app_assistant, true);
  // Messaging mode on a device, whole.
  const messaging = { enabled: true, categories: { in_app_assistant: true, thread_done: false }, badge_source: "assistant_only", sound: "subtle", category_sounds: { in_app_assistant: "silent" } };
  copy.send("cmd_im_4", "member.set_notification_prefs", { device_overrides: { dev_a: messaging } });
  assert.deepEqual(sub(sub(copy.read("member", MEMBER), "notification_prefs"), "device_overrides"), { dev_a: messaging });
  const get = (kind: string, key: string) => (kind === "member" && key === MEMBER ? ME : undefined);
  const predict = (args: Json) => PREDICT["member.set_notification_prefs"]!(args, { id: "cmd_imx", member: MEMBER, now: 1, all: () => [], get });
  for (const bad of [{ badge_source: "nope" }, { preview_privacy: 1 }, { sound: "loud" }, { category_sounds: { nope: "subtle" } }, { category_sounds: { in_app_assistant: "loud" } }, { device_overrides: { d: { badge_source: "nope" } } }, { device_overrides: { d: { category_sounds: { in_app_assistant: null } } } }, { project_overrides: { p: { badge_source: "assistant_only" } } }, { project_overrides: { p: { sound: "subtle" } } }, { project_overrides: { p: { categories: { in_app_assistant: false } } } }]) {
    assert.deepEqual(predict(bad as unknown as Json), [], JSON.stringify(bad));
  }
});

test("IM-2 the In-app chat read: the member's mark only forward, never past this device's clock, refused when malformed", () => {
  // The copy's own clock is the send's (`made`, 1000 here).
  const copy = new Copy([["member", MEMBER, ME]]);
  copy.send("cmd_ir_1", "member.mark_in_app_read", { read_at: 500 });
  assert.equal(copy.read("member", MEMBER)!.in_app_read_at, 500);
  copy.send("cmd_ir_2", "member.mark_in_app_read", { read_at: 300 });
  assert.equal(copy.read("member", MEMBER)!.in_app_read_at, 500, "an older mark changes nothing");
  // Refused: the mark goes back to what is left.
  copy.refused("cmd_ir_1");
  assert.equal(copy.read("member", MEMBER)!.in_app_read_at, 300);
  copy.refused("cmd_ir_2");
  assert.equal(has(copy.read("member", MEMBER), "in_app_read_at"), false);
  const get = (kind: string, key: string) => (kind === "member" && key === MEMBER ? { ...ME, in_app_read_at: 50 } : undefined);
  const predict = (args: Json) => PREDICT["member.mark_in_app_read"]!(args, { id: "cmd_irx", member: MEMBER, now: 1_000, all: () => [], get });
  assert.equal((predict({ read_at: 9_999_999 })[0]!.row as Row).in_app_read_at, 1_000, "a mark ahead of the clock is kept as now");
  for (const bad of [{ read_at: 50 }, { read_at: 10 }, { read_at: -1 }, { read_at: 1.5 }, { read_at: "x" }, {}]) assert.deepEqual(predict(bad as unknown as Json), [], JSON.stringify(bad));
});

test("a project's Can notify you and Allow agent pings: drawn at once, both on again holds none", () => {
  const copy = new Copy([["project", P, { id: P, name: "P", settings: { places: [] } }]]);
  copy.send("cmd_pn_1", "project.set_notifications", { project: P, can_notify: false });
  assert.deepEqual(sub(sub(copy.read("project", P), "settings"), "notifications"), { can_notify: false, agent_pings_enabled: true });
  copy.send("cmd_pn_2", "project.set_notifications", { project: P, agent_pings_enabled: false });
  assert.deepEqual(sub(sub(copy.read("project", P), "settings"), "notifications"), { can_notify: false, agent_pings_enabled: false });
  copy.send("cmd_pn_3", "project.set_notifications", { project: P, can_notify: true, agent_pings_enabled: true });
  assert.equal(has(sub(copy.read("project", P), "settings"), "notifications"), false);
  assert.deepEqual(sub(copy.read("project", P), "settings")!.places, []);
});

test("a device's pushes switched off, and its registration let go", () => {
  const push = { provider: "apns", environment: "production", push_key_id: "0123456789abcdef", registered_at: 5, enabled: true };
  const copy = new Copy([["device", "dev_p", { id: "dev_p", name: "Phone", push }]]);
  copy.send("cmd_dp_1", "device.set_push_meta", { device: "dev_p", enabled: false });
  assert.equal(sub(copy.read("device", "dev_p"), "push")!.enabled, false);
  copy.send("cmd_dp_2", "device.set_push_meta", { device: "dev_p", clear: true });
  assert.equal(has(copy.read("device", "dev_p"), "push"), false);
});

// A role's limit from the Roles page's stepper (`role.update` with `at_once` or `clear: ["at_once"]`): drawn at once,
// so a save stepped faster than the hub's echo is never read against an older value (waves/active #15670, review
// #24818 Minor 1, #24982 Note 1).
const R = "rol_predict";
const role = (at_once: number | null, rev = 4): Row => ({ id: R, scope: { project: P }, name: "Tester", text: "Flaky tests.", at_once, rev, created_rev: 1 });
const limit = (r: Row | undefined): Json => (r ? (r.at_once ?? null) : "gone");

test("a role's limit: set or taken off at once, the rest of the row as it was", () => {
  const copy = new Copy([["role", R, role(2)]]);
  copy.send("cmd_ro_1", "role.update", { role: R, at_once: 3 });
  assert.deepEqual(copy.read("role", R), { ...role(2), at_once: 3 });
  copy.send("cmd_ro_2", "role.update", { role: R, clear: ["at_once"] });
  assert.deepEqual(copy.read("role", R), { ...role(2), at_once: null });
  // From no limit, a step up: drawn over the clear before it.
  copy.send("cmd_ro_3", "role.update", { role: R, at_once: 1 });
  assert.equal(limit(copy.read("role", R)), 1);
  // Refused, each in turn: the copy's own again once none is left.
  copy.refused("cmd_ro_3");
  assert.equal(limit(copy.read("role", R)), null);
  copy.refused("cmd_ro_2");
  copy.refused("cmd_ro_1");
  assert.equal(copy.read("role", R)?.at_once, 2);
});

test("a role's limit: what the hub refuses, a save of other fields too, or the same again draws nothing", () => {
  const get = (kind: string, key: string) => (kind === "role" && key === R ? role(2) : undefined);
  const predict = (args: Json) => PREDICT["role.update"]!(args, { id: "cmd_rx", member: MEMBER, now: 1_000, all: () => [], get });
  assert.deepEqual(predict({ role: R, at_once: 999 }), [{ kind: "role", key: R, row: { ...role(2), at_once: 999 } }]);
  for (const bad of [
    // The hub's own refusals: none under 1, nothing but a whole number, not both set and emptied, a field it has not.
    { role: R, at_once: 0 },
    { role: R, at_once: -1 },
    { role: R, at_once: 2.5 },
    { role: R, at_once: "3" },
    { role: R, at_once: 2 ** 32 },
    { role: R, at_once: 3, clear: ["at_once"] },
    { role: R, clear: "at_once" },
    { role: R, clear: ["at_once", "nonsense"] },
    // A field the hub checks against what the copy lacks waits for it (a model, a harness), emptied or set.
    { role: R, at_once: 3, model: "Sonnet 5.5" },
    { role: R, clear: ["at_once", "model"] },
    { role: R, harness: "codex" },
    // Nothing to change: the same limit, or nothing given.
    { role: R, at_once: 2 },
    { role: R },
    { role: R, clear: [] },
    // A role not in the copy, or none named.
    { role: "rol_gone", at_once: 3 },
    { at_once: 3 },
    null,
  ]) {
    assert.deepEqual(predict(bad as Json), [], JSON.stringify(bad));
  }
  const free = (kind: string, key: string) => (kind === "role" && key === R ? role(null) : undefined);
  assert.deepEqual(PREDICT["role.update"]!({ role: R, clear: ["at_once"] }, { id: "cmd_rx", member: MEMBER, now: 1_000, all: () => [], get: free }), [], "no limit cleared again");
});

// The hub's row pump sends what a 100 ms batch changed once, after every answer in it: + + − from 2 ([3, 4, 3]) saved
// inside one batch comes back as the three answers, then a single row at 3. The page reads the member's last word the
// whole way (never the hub's 2 while the answers land, never a 4 after the batch), and a later change made elsewhere
// is the copy's own the moment it comes.
test("a role's limit stepped three times inside one hub batch: the last word throughout, then the merged row, then another's change", () => {
  const copy = new Copy([["role", R, role(2, 10)]]);
  copy.rev = 10;
  const shown: Json[] = [];
  const look = () => shown.push(limit(copy.read("role", R)));
  copy.send("cmd_rb_1", "role.update", { role: R, at_once: 3 });
  look();
  copy.send("cmd_rb_2", "role.update", { role: R, at_once: 4 });
  look();
  copy.send("cmd_rb_3", "role.update", { role: R, at_once: 3 });
  look();
  // Answered in order, each at its own revision, before the batch carrying them.
  copy.done("cmd_rb_1", 11);
  look();
  copy.done("cmd_rb_2", 12);
  look();
  copy.done("cmd_rb_3", 13);
  look();
  // The one merged row, at the last answer's revision: nothing drawn over it from then on.
  const merged = role(3, 13);
  copy.batch(13, [["role", R, merged]]);
  look();
  assert.deepEqual(shown, [3, 4, 3, 3, 3, 3, 3]);
  assert.equal(copy.read("role", R), merged);
  assert.equal(copy.waiting.length, 0, "no save left drawn over the hub's row");
  // Set to 4 elsewhere (the CLI, an agent's ask answered): shown as it comes, never taken for an old save's echo.
  copy.batch(14, [["role", R, role(4, 14)]]);
  assert.equal(limit(copy.read("role", R)), 4);
  copy.batch(15, [["role", R, role(3, 15)]]);
  assert.equal(limit(copy.read("role", R)), 3);
});

// ------------------------------------------------------------------ OPT-1: daily actions drawn at once

/**
 * The copy as the page reads it with commands waiting, folded as the engine folds them (`rebuildOverlay`): each command
 * over the copy with what the ones before drew, reading single rows (`get`) and every row of a kind (`all`). A command
 * the hub refused is dropped from `waiting`, and the fold drawn again without it.
 */
function fold(copy: Record<string, Row>, waiting: Cmd[], member = MEMBER): Map<string, Row | null> {
  const next = new Map<string, Row | null>();
  const get = (kind: string, key: string) => {
    const place = `${kind}:${key}`;
    return next.has(place) ? (next.get(place) ?? undefined) : copy[place];
  };
  const all = function* (kind: string): Iterable<[string, Row]> {
    for (const [place, row] of Object.entries(copy)) if (place.startsWith(`${kind}:`) && !next.has(place)) yield [place.slice(kind.length + 1), row];
    for (const [place, row] of next) if (row && place.startsWith(`${kind}:`)) yield [place.slice(kind.length + 1), row];
  };
  for (const w of waiting) {
    const p = PREDICT[w.name];
    assert.ok(p, `${w.name} is drawn ahead`);
    for (const e of p(w.args, { id: w.id, member, now: w.made, get, all })) next.set(`${e.kind}:${e.key}`, e.row);
  }
  return next;
}
/** A row as drawn: the overlay's where a command drew it (`null`: gone), else the copy's. */
const seenAs = (copy: Record<string, Row>, waiting: Cmd[], place: string): Row | null | undefined => {
  const n = fold(copy, waiting);
  return n.has(place) ? n.get(place) : copy[place];
};
const obj = (v: Json | undefined): Row => (v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {});
const J = JSON.stringify;
let cmdN = 0;
const cmd = (name: string, args: Json, made = 5_000): Cmd => ({ id: `cmd_opt_${++cmdN}`, name, args, made });

const live: Row = { id: T, state: "running", turn: "trn_1", turn_by: { kind: "member", member: MEMBER }, waiting_on: { thread: "thr_x" }, holds_work: true, waits_on_helpers: ["thr_h"], helper_wait_armed: true, quiet: { turn: "trn_1" }, queued: [], project: "prj_a", pinned: false, snoozed_until: null, rank: "V00000" };
const base = (): Record<string, Row> => ({
  [`thread:${T}`]: live,
  "project:prj_a": { id: "prj_a", state: "active", name: "Shop", rank: "V00000", icon: null, pause: null, settings: { task_places: [], job_places: [], job_box: "own" } },
  "project:prj_b": { id: "prj_b", state: "active", name: "Ops", rank: "V00001", icon: null, pause: null, settings: {} },
  "project:prj_old": { id: "prj_old", state: "archived", name: "Old", rank: "V00002", icon: null, pause: null, settings: {} },
  "role:rol_hive_a": { id: "rol_hive_a", project_role: "hive", scope: { kind: "project", project: "prj_a" } },
  "role:rol_hive_b": { id: "rol_hive_b", project_role: "hive", scope: { kind: "project", project: "prj_b" } },
  "role:rol_work": { id: "rol_work", scope: { kind: "workspace" } },
  "role:rol_a_only": { id: "rol_a_only", scope: { kind: "project", project: "prj_a" } },
  "place:plc_node": { id: "plc_node", kind: "node" },
  "place:plc_hub": { id: "plc_hub", kind: "hub" },
});

test("Settle: the thread is settled at once, its turn ended as the hub ends it, and it waits on nothing", () => {
  const r = seenAs(base(), [cmd("thread.archive", { thread: T }, 7_000)], `thread:${T}`)!;
  assert.equal(r.state, "archived");
  for (const f of ["turn", "quiet", "waiting_on", "holds_work", "waits_on_helpers", "helper_wait_armed"]) assert.equal(f in r, false, `${f} left out, as the hub leaves it`);
  assert.deepEqual(r.last_turn, { turn: "trn_1", how: "interrupted", reason: "its thread was archived", at: 7_000 });
  // `turn_by` is not the hub's to clear on settle (`turn_gone`).
  assert.deepEqual(r.turn_by, live.turn_by);
  // Settled already: the hub skips it, nothing drawn.
  assert.equal(fold({ [`thread:${T}`]: { ...live, state: "archived" } }, [cmd("thread.archive", { thread: T })]).size, 0);
  // Not in the copy: nothing.
  assert.equal(fold({}, [cmd("thread.archive", { thread: T })]).size, 0);
});

test("Settle then Undo while both are on their way: back asleep at once, and refused Settle leaves Undo drawing nothing", () => {
  const settle = cmd("thread.archive", { thread: T }, 7_000);
  const undo = cmd("thread.unarchive", { thread: T }, 7_100);
  const r = seenAs(base(), [settle, undo], `thread:${T}`)!;
  assert.equal(r.state, "asleep");
  assert.equal(r.settle_after_at, 7_100);
  assert.equal("holds_work" in r, false);
  // The hub refused the settle: dropped from the waiting, Undo finds it unsettled and draws nothing (the hub skips it).
  assert.equal(fold(base(), [undo]).size, 0);
  assert.equal(seenAs(base(), [undo], `thread:${T}`), live);
});

test("Restore: only a settled thread, and only while its project is live and in the copy", () => {
  const settled = { ...live, state: "archived" };
  assert.equal(seenAs({ ...base(), [`thread:${T}`]: settled }, [cmd("thread.unarchive", { thread: T })], `thread:${T}`)!.state, "asleep");
  assert.equal(fold({ ...base(), [`thread:${T}`]: { ...settled, project: "prj_old" } }, [cmd("thread.unarchive", { thread: T })]).size, 0);
  assert.equal(fold({ [`thread:${T}`]: settled }, [cmd("thread.unarchive", { thread: T })]).size, 0, "its project not in the copy");
  assert.equal(seenAs({ [`thread:${T}`]: { ...settled, project: null } }, [cmd("thread.unarchive", { thread: T })], `thread:${T}`)!.state, "asleep", "Home");
});

test("Snooze and wake: the wake drawn at once; woken early it has a whole window, never a shorter one", () => {
  const r = seenAs(base(), [cmd("thread.snooze", { thread: T, until: 99_000 })], `thread:${T}`)!;
  assert.equal(r.snoozed_until, 99_000);
  assert.equal("settle_after_at" in r, false);
  const snoozed = { ...live, snoozed_until: 99_000, settle_after_at: 80_000 };
  const woke = seenAs({ [`thread:${T}`]: snoozed }, [cmd("thread.snooze", { thread: T, until: null }, 50_000)], `thread:${T}`)!;
  assert.equal(woke.snoozed_until, null);
  assert.equal(woke.settle_after_at, 80_000, "max(before, now)");
  // Snooze then Undo (back to none): chained, the last word drawn.
  const chain = seenAs(base(), [cmd("thread.snooze", { thread: T, until: 99_000 }), cmd("thread.snooze", { thread: T, until: null }, 6_000)], `thread:${T}`)!;
  assert.equal(chain.snoozed_until, null);
  assert.equal(chain.settle_after_at, 6_000);
  assert.equal(fold(base(), [cmd("thread.snooze", { thread: T, until: "soon" })]).size, 0);
});

test("Pin and unpin: drawn at once; unpinned, a fresh auto-settle window", () => {
  assert.equal(seenAs(base(), [cmd("thread.pin", { thread: T, on: true })], `thread:${T}`)!.pinned, true);
  const un = seenAs({ [`thread:${T}`]: { ...live, pinned: true } }, [cmd("thread.pin", { thread: T, on: false }, 9_000)], `thread:${T}`)!;
  assert.deepEqual([un.pinned, un.settle_after_at], [false, 9_000]);
  // Left out or `null` is on (`null_as_on`), as the hub reads it; anything else is refused.
  assert.equal(seenAs(base(), [cmd("thread.pin", { thread: T })], `thread:${T}`)!.pinned, true);
  assert.equal(seenAs(base(), [cmd("thread.pin", { thread: T, on: null })], `thread:${T}`)!.pinned, true);
  assert.equal(fold(base(), [cmd("thread.pin", { thread: T, on: "yes" })]).size, 0);
});

test("Don't auto settle: drawn at once, false left out as the hub leaves it; let settle again, a fresh window", () => {
  const off = seenAs(base(), [cmd("thread.set_auto_settle", { thread: T, auto_settle: false }, 4_000)], `thread:${T}`)!;
  assert.equal(off.no_auto_settle, true);
  assert.equal(off.settle_after_at, live.settle_after_at, "kept out moves no window");
  const kept = { ...live, no_auto_settle: true, settle_after_at: 80_000 };
  const back = seenAs({ [`thread:${T}`]: kept }, [cmd("thread.set_auto_settle", { thread: T, auto_settle: true }, 50_000)], `thread:${T}`)!;
  assert.equal("no_auto_settle" in back, false, "false is left out of the row");
  assert.equal(back.settle_after_at, 80_000, "max(before, now)");
  const { settle_after_at: _none, ...unwindowed } = kept;
  const fresh = seenAs({ [`thread:${T}`]: unwindowed }, [cmd("thread.set_auto_settle", { thread: T, auto_settle: true }, 90_000)], `thread:${T}`)!;
  assert.equal(fresh.settle_after_at, 90_000);
  // Already allowed: no window moved.
  const same = seenAs(base(), [cmd("thread.set_auto_settle", { thread: T, auto_settle: true }, 7_000)], `thread:${T}`)!;
  assert.equal("no_auto_settle" in same, false);
  assert.equal(same.settle_after_at, live.settle_after_at);
  // `auto_settle` is required, a boolean, as the hub reads it.
  assert.equal(fold(base(), [cmd("thread.set_auto_settle", { thread: T })]).size, 0);
  assert.equal(fold(base(), [cmd("thread.set_auto_settle", { thread: T, auto_settle: null })]).size, 0);
  assert.equal(fold(base(), [cmd("thread.set_auto_settle", { thread: T, auto_settle: "no" })]).size, 0);
  assert.equal(fold(base(), [cmd("thread.set_auto_settle", { thread: "thr_gone", auto_settle: false })]).size, 0);
});

test("Reorder: the held ranks handed out again in the new order, an unplaced one put between its neighbours", () => {
  const copy: Record<string, Row> = {
    "project:prj_a": { id: "prj_a", state: "active" },
    "thread:t_a": { id: "t_a", project: "prj_a", rank: "V00000" },
    "thread:t_b": { id: "t_b", project: "prj_a", rank: "V00005" },
    "thread:t_c": { id: "t_c", project: "prj_a" },
    "thread:t_d": { id: "t_d", project: "prj_a", rank: "V0000A" },
    "thread:t_home": { id: "t_home", project: null, rank: "V00001" },
  };
  const n = fold(copy, [cmd("thread.reorder", { project: "prj_a", order: ["t_b", "t_c", "t_a"] })]);
  const rank = (id: string) => (n.get(`thread:${id}`) ?? copy[`thread:${id}`])!.rank as string;
  assert.equal(rank("t_b"), "V00000");
  assert.equal(rank("t_a") > rank("t_c") && rank("t_c") > rank("t_b"), true, `${rank("t_b")} < ${rank("t_c")} < ${rank("t_a")}`);
  assert.ok(rank("t_a") < rank("t_d"), "nothing named moves past one left out");
  assert.equal(n.has("thread:t_d"), false);
  // Refused by the hub: named twice, another place's thread, none named, a project not in the copy.
  for (const args of [{ project: "prj_a", order: ["t_a", "t_a"] }, { project: "prj_a", order: ["t_a", "t_home"] }, { project: "prj_a", order: [] }, { project: "prj_z", order: ["t_a"] }]) {
    assert.equal(fold(copy, [cmd("thread.reorder", args)]).size, 0, J(args));
  }
  // Home's threads.
  assert.equal(fold(copy, [cmd("thread.reorder", { project: null, order: ["t_home"] })]).size, 0, "the same order again moves nothing");
});

const TOP = "thr_top";
/** Home's and a project's threads, `TOP` the last one bumped, at 40. */
const bumpable = (more: Row = {}): Record<string, Row> => ({
  ...base(),
  [`thread:${T}`]: { ...live, created_rev: 5, bumped_rev: 6, ...more },
  [`thread:${TOP}`]: { id: TOP, project: "prj_a", state: "asleep", queued: [], created_rev: 7, bumped_rev: 40 },
  "thread:thr_old": { id: "thr_old", project: null, state: "asleep", queued: [], created_rev: 30 },
});
const standing = (r: Row | null | undefined) => [r!.rank, r!.bumped_rev];

test("A message of the member's: the thread goes on top of its list at once, whichever way it is sent", () => {
  for (const [name, args] of [
    ["thread.send", { thread: T, text: "Hi" }],
    ["thread.send_attached", { thread: T, text: "Hi" }],
    ["thread.send_attached", { thread: T, text: "", refs: [{ kind: "item", id: "itm_1" }] }],
    ["thread.send_attached", { thread: T, text: "Hi", steer: true }],
    ["thread.steer", { thread: T, text: "Hi" }],
  ] as Array<[string, Json]>) {
    const why = `${name} ${J(args)}`;
    const r = seenAs(bumpable(), [cmd(name, args)], `thread:${T}`)!;
    assert.deepEqual(standing(r), [undefined, 41], why);
    assert.equal("rank" in r, false, `${why}: left out, as the hub leaves it`);
    // Pinned, it stays where it is.
    assert.deepEqual(standing(seenAs(bumpable({ pinned: true }), [cmd(name, args)], `thread:${T}`)), ["V00000", 6], `${why}, pinned`);
  }
  // Two on their way: the last one sent is on top.
  const both = [cmd("thread.send", { thread: T, text: "Hi" }), cmd("thread.send", { thread: TOP, text: "Hi" })];
  assert.deepEqual([seenAs(bumpable(), both, `thread:${T}`)!.bumped_rev, seenAs(bumpable(), both, `thread:${TOP}`)!.bumped_rev], [41, 42]);
  // A hub from before threads were bumped, and a copy with no revisions at all.
  assert.equal(seenAs({ [`thread:${T}`]: { ...live, created_rev: 5 } }, [cmd("thread.steer", { thread: T, text: "Hi" })], `thread:${T}`)!.bumped_rev, 6);
  assert.equal(seenAs({ [`thread:${T}`]: live }, [cmd("thread.steer", { thread: T, text: "Hi" })], `thread:${T}`)!.bumped_rev, 1);
});

test("A steer the hub refuses, or a thread not in the copy, moves nothing", () => {
  for (const [name, args] of [["thread.steer", { thread: T, text: "Hi" }], ["thread.send_attached", { thread: T, text: "Hi", steer: true }]] as Array<[string, Json]>) {
    assert.equal(fold(bumpable({ state: "asleep" }), [cmd(name, args)]).size, 0, `${name}: no turn runs`);
    assert.equal(fold({}, [cmd(name, args)]).size, 0, `${name}: no such thread`);
  }
  assert.equal(fold(bumpable(), [cmd("thread.steer", { thread: T, text: "  " })]).size, 0, "no words");
});

test("Once the hub's row holds the message, the thread stands where the hub put it", () => {
  const send = cmd("thread.send", { thread: T, text: "Hi" });
  assert.equal(seenAs(bumpable(), [send], `thread:${T}`)!.bumped_rev, 41);
  // Another thread was bumped after it: this one is not drawn back above.
  const { rank: _gone, ...unplaced } = live;
  const taken = { ...unplaced, created_rev: 5, bumped_rev: 50, queued: [{ id: "q1", text: "Hi", by: { kind: "member", member: MEMBER }, at: 5_000 }], sent_with: { q1: send.id } };
  const copy = { ...bumpable(), [`thread:${T}`]: taken, [`thread:${TOP}`]: { ...bumpable()[`thread:${TOP}`]!, bumped_rev: 51 } };
  const r = seenAs(copy, [send], `thread:${T}`)!;
  assert.deepEqual([(r.queued as Row[]).length, r.bumped_rev], [1, 50]);
});

test("Once the hub's row holds a message the queue here never drew, the thread stands where the hub put it", () => {
  for (const [why, args] of [
    ["no words, a reference", { text: "", refs: [{ kind: "item", id: "itm_1" }] }],
    ["no words, a file", { text: " ", files: [{ path: "/tmp/a.txt" }] }],
    ["a view's event", { text: "Hi", events: [{ view: "v", event: "pick", data: 1 }] }],
  ] as Array<[string, Row]>) {
    const send = cmd("thread.send_attached", { thread: T, ...args });
    const at = (copy: Record<string, Row>, waiting = [send]) => standing(seenAs(copy, waiting, `thread:${T}`));
    assert.deepEqual(at(bumpable()), [undefined, 41], why);
    // Another device's message, queued first and named with its own command, is not this one's.
    const other = { id: "q0", text: "Hi", by: { kind: "member", member: MEMBER }, at: 5_000 };
    assert.deepEqual(at(bumpable({ queued: [other], sent_with: { q0: "cmd_phone" } })), [undefined, 41], `${why}: another's`);
    // The hub's row holds it, put somewhere by the member since; another thread was bumped after it.
    const own = { id: "q1", text: "In the hub's words", by: { kind: "member", member: MEMBER }, at: 5_001 };
    const since = (more: Row) => ({ ...bumpable({ bumped_rev: 50, rank: "V00003", ...more }), [`thread:${TOP}`]: { ...bumpable()[`thread:${TOP}`]!, bumped_rev: 51 } });
    const held = since({ queued: [other, own], sent_with: { q0: "cmd_phone", q1: send.id } });
    assert.deepEqual(at(held), ["V00003", 50], `${why}: queued`);
    assert.equal(fold(held, [send]).size, 0, `${why}: nothing drawn`);
    // A turn took it before the answer came: the hub names it no more.
    assert.deepEqual(at(since({ queued: [other], sent_with: { q0: "cmd_phone" } })), ["V00003", 50], `${why}: taken by a turn`);
    assert.deepEqual(at(since({ queued: [] })), ["V00003", 50], `${why}: taken, nothing waits`);
    // The next one sent is a new one.
    const next = cmd("thread.send_attached", { thread: T, ...args });
    assert.deepEqual(at(since({ queued: [] }), [send, next]), [undefined, 52], `${why}: the next one`);
  }
});

test("A message with nothing in it, which the hub refuses, moves nothing", () => {
  const nothing = { text: " \n", notes: [], refs: [], events: [], attachments: [], files: [] };
  for (const args of [{ thread: T }, { thread: T, text: "" }, { thread: T, ...nothing }] as Row[]) {
    for (const steer of [false, true]) assert.equal(fold(bumpable(), [cmd("thread.send_attached", { ...args, steer })]).size, 0, J({ ...args, steer }));
  }
  // Any one of them is something.
  for (const part of ["notes", "refs", "events", "attachments", "files"]) {
    for (const steer of [false, true]) {
      const send = cmd("thread.send_attached", { thread: T, ...nothing, [part]: [{}], steer });
      assert.deepEqual(standing(seenAs(bumpable(), [send], `thread:${T}`)), [undefined, 41], `${part}, steer ${steer}`);
    }
  }
});

test("A thread made or moved is drawn on top of its list", () => {
  const made = seenAs(bumpable(), [cmd("thread.create", { id: "thr_new", project: "prj_a" })], "thread:thr_new")!;
  assert.deepEqual([standing(made), made.rev, made.created_rev], [[undefined, 41], 0, 0]);
  assert.deepEqual(standing(seenAs(bumpable(), [cmd("thread.move", { thread: T, project: "prj_b" })], `thread:${T}`)), [undefined, 41]);
  // Put somewhere by the member: only its rank says where.
  const sentThenPut = [cmd("thread.send", { thread: T, text: "Hi" }), cmd("thread.reorder", { project: "prj_a", order: [TOP, T] })];
  const [first, second] = [TOP, T].map((id) => seenAs(bumpable(), sentThenPut, `thread:${id}`)!.rank);
  assert.ok(typeof first === "string" && typeof second === "string" && first < second, `${first} < ${second}`);
});

test("rankBetween orders as the record's Rank::between", async () => {
  const { rankBetween } = await import("../src/predict.js");
  assert.equal(rankBetween(undefined, undefined).length, 6);
  assert.equal(rankBetween("000001", undefined), "000002");
  assert.equal(rankBetween(undefined, "000002"), "000001");
  assert.equal(rankBetween("000001", "000003"), "000002");
  const mid = rankBetween("000001", "000002");
  assert.ok(mid > "000001" && mid < "000002", mid);
  const lower = rankBetween(undefined, "000000V");
  assert.ok(lower < "000000V", lower);
  assert.equal(rankBetween(undefined, "000000"), "000000", "the very lowest is shared");
  assert.equal(rankBetween("000005", "000001"), "000006", "b ignored when not after a");
});

test("Move to: project changed, outcomes and place let go, a Hive discussion follows its Hive; a project role draws nothing", () => {
  const hiveThread = { ...live, role: "rol_hive_a", outcomes: ["out_1"] };
  const r = seenAs({ ...base(), [`thread:${T}`]: hiveThread }, [cmd("thread.move", { thread: T, project: "prj_b" }, 8_000)], `thread:${T}`)!;
  assert.deepEqual([r.project, r.role, r.outcomes, "rank" in r, r.settle_after_at], ["prj_b", "rol_hive_b", [], false, 8_000]);
  const home = seenAs({ ...base(), [`thread:${T}`]: hiveThread }, [cmd("thread.move", { thread: T })], `thread:${T}`)!;
  assert.deepEqual([home.project, home.role], [null, null]);
  assert.equal(seenAs({ ...base(), [`thread:${T}`]: { ...live, role: "rol_work" } }, [cmd("thread.move", { thread: T, project: "prj_b" })], `thread:${T}`)!.role, "rol_work");
  assert.equal(fold({ ...base(), [`thread:${T}`]: { ...live, role: "rol_a_only" } }, [cmd("thread.move", { thread: T, project: "prj_b" })]).size, 0);
  assert.equal(fold(base(), [cmd("thread.move", { thread: T, project: "prj_old" })]).size, 0, "an archived project");
  assert.equal(fold({ ...base(), [`thread:${T}`]: { ...live, state: "archived" } }, [cmd("thread.move", { thread: T, project: "prj_b" })]).size, 0, "a settled thread");
  assert.equal(fold(base(), [cmd("thread.move", { thread: T, project: "prj_a" })]).size, 0, "where it is already");
});

test("Remove, queued cancel and edit, and where it runs: drawn as the hub writes them", () => {
  assert.equal(seenAs(base(), [cmd("thread.remove", { thread: T })], `thread:${T}`), null);
  // `only_if_empty`: drawn gone only while the copy's row holds nothing, as the hub decides (`holds_nothing`).
  const empty: Row = { id: T, state: "asleep", queued: [], last_seq: 0, project: "prj_a" };
  const only = (row: Row) => fold({ ...base(), [`thread:${T}`]: row }, [cmd("thread.remove", { thread: T, only_if_empty: true })]);
  assert.equal(seenAs({ ...base(), [`thread:${T}`]: empty }, [cmd("thread.remove", { thread: T, only_if_empty: true })], `thread:${T}`), null, "empty: drawn gone");
  assert.equal(only({ ...empty, last_seq: 2 }).size, 0, "its transcript holds something");
  assert.equal(only({ ...empty, queued: [{ id: "q1", text: "one" }] }).size, 0, "a message queued");
  assert.equal(only({ ...empty, turn: "trn_1" }).size, 0, "a turn");
  assert.equal(only(live).size, 0, "running");
  assert.equal(only({ ...empty, state: "warm" }).size, 0, "not asleep");
  assert.equal(fold(base(), [cmd("thread.remove", { thread: "thr_unknown", only_if_empty: true })]).size, 0, "a row the copy does not hold: nothing drawn");
  assert.equal(seenAs(base(), [cmd("thread.remove", { thread: T, only_if_empty: false })], `thread:${T}`), null, "false: as before");
  const q: Row = { ...live, queued: [{ id: "q1", text: "one" }, { id: "q2", text: "two", mentions: [{ kind: "role" }] }], cut_for: { message: "q1" } };
  const c = seenAs({ [`thread:${T}`]: q }, [cmd("thread.queued_cancel", { thread: T, message: "q1" })], `thread:${T}`)!;
  assert.deepEqual([(c.queued as Row[]).map((m) => m.id), "cut_for" in c], [["q2"], false]);
  assert.equal(fold({ [`thread:${T}`]: q }, [cmd("thread.queued_cancel", { thread: T, message: "q9" })]).size, 0);
  const e = seenAs({ [`thread:${T}`]: q }, [cmd("thread.queued_edit", { thread: T, message: "q2", text: "TWO", mentions: [] })], `thread:${T}`)!;
  assert.deepEqual((e.queued as Row[])[1], { id: "q2", text: "TWO" });
  assert.equal(fold({ [`thread:${T}`]: q }, [cmd("thread.queued_edit", { thread: T, message: "q2", text: "  " })]).size, 0, "blank words");
  assert.equal(seenAs(base(), [cmd("thread.set_target", { thread: T, target: "sandbox:auto" })], `thread:${T}`)!.target, "sandbox:auto");
  const cleared = seenAs({ [`thread:${T}`]: { ...live, target: "sandbox:auto" } }, [cmd("thread.set_target", { thread: T, target: null })], `thread:${T}`)!;
  assert.equal("target" in cleared, false);
  assert.equal(fold({ [`thread:${T}`]: { ...live, assistant: { contact_tier: "guest" } } }, [cmd("thread.set_target", { thread: T, target: "sandbox:auto" })]).size, 0);
  assert.equal(fold(base(), [cmd("thread.set_target", { thread: T, target: "sandbox:auto", continue_with: "carry on" })]).size, 0, "what a thread goes on with is the hub's to queue");
});

test("Inbox: a notice dismissed leaves at once; seen marks only go forward; What's New kept in its normal form", () => {
  assert.equal(seenAs({ "notice:ntc_1": { id: "ntc_1", past: false } }, [cmd("notice.dismiss", { notice: "ntc_1" })], "notice:ntc_1"), null);
  const key = `${MEMBER}:workspace:list:needs_you`;
  const s = seenAs({}, [cmd("member.seen", { list: "needs_you", rev: 40 }, 3_000)], `seen:${key}`)!;
  assert.deepEqual([s.member, s.row, s.seen_rev, s.list, s.at], [MEMBER, { kind: "workspace", id: "list:needs_you" }, 40, "needs_you", 3_000]);
  assert.equal(fold({ [`seen:${key}`]: { seen_rev: 50 } }, [cmd("member.seen", { list: "needs_you", rev: 40 })]).size, 0);
  const me = { [`member:${MEMBER}`]: { id: MEMBER, whats_new_seen: "1.2.0" } };
  assert.equal(seenAs(me, [cmd("member.whats_new_seen", { version: "v1.3.0-rc.2+abc" })], `member:${MEMBER}`)!.whats_new_seen, "1.3.0-rc.2");
  assert.equal(fold(me, [cmd("member.whats_new_seen", { version: "1.2.0-rc.9" })]).size, 0, "never back");
  assert.equal(fold(me, [cmd("member.whats_new_seen", { version: "1.2" })]).size, 0, "not a release version");
});

test("Projects: rank, name, description, icon, pause and resume, target and places drawn as the record keeps them", () => {
  const c = base();
  const p = (waiting: Cmd[]) => seenAs(c, waiting, "project:prj_a")!;
  assert.equal(p([cmd("project.rank", { project: "prj_a", rank: "V0000x" })]).rank, "V0000x");
  assert.equal(fold(c, [cmd("project.rank", { project: "prj_a", rank: "V00000" + "0" })]).size, 0, "a rank the record refuses");
  assert.equal(p([cmd("project.rename", { project: "prj_a", name: " Store " })]).name, " Store ");
  assert.equal(p([cmd("project.set_description", { project: "prj_a", description: "  Sells things " })]).description, "Sells things");
  assert.equal("description" in p([cmd("project.set_description", { project: "prj_a", description: "Sells" }), cmd("project.set_description", { project: "prj_a" })]), false);
  assert.equal(fold(c, [cmd("project.set_description", { project: "prj_a", description: "x".repeat(301) })]).size, 0);
  // The record's own set (`routine::is_unsafe`): a variation selector an emoji picker adds, a byte-order mark, a
  // Hangul filler; and its trim (`str::trim`): U+0085 trimmed, U+FEFF kept and so refused.
  for (const d of ["Build tools 🛠️", "Docs\uFEFF", "A\u3164B", "Tag\u{E0041}", "x\u034Fy"]) assert.equal(fold(c, [cmd("project.set_description", { project: "prj_a", description: d })]).size, 0, J(d));
  assert.equal(p([cmd("project.set_description", { project: "prj_a", description: "\u0085Sells\u0085" })]).description, "Sells");
  assert.equal(p([cmd("project.set_description", { project: "prj_a", description: "Build tools 🛠" })]).description, "Build tools 🛠", "an emoji alone is fine");
  assert.deepEqual(p([cmd("project.set_icon", { project: "prj_a", icon: { kind: "glyph", glyph: "leaf" } })]).icon, { kind: "glyph", glyph: "leaf" });
  assert.equal(fold(c, [cmd("project.set_icon", { project: "prj_a", icon: { kind: "glyph", glyph: "rocket" } })]).size, 0);
  const paused = p([cmd("project.pause", { project: "prj_a", reason: "" }, 4_000)]);
  assert.deepEqual([paused.state, paused.pause], ["paused", { reason: "", by: { kind: "member", member: MEMBER }, at: 4_000, keep: { outcomes: [], items: [], routines: [] } }]);
  const back = p([cmd("project.pause", { project: "prj_a", reason: "" }), cmd("project.resume", { project: "prj_a" })]);
  assert.deepEqual([back.state, back.pause], ["active", null]);
  assert.equal(fold(c, [cmd("project.resume", { project: "prj_a" })]).size, 0, "not paused: refused");
  assert.equal(p([cmd("project.set_target", { project: "prj_a", target: "sandbox:auto" })]).target, "sandbox:auto");
  assert.deepEqual(obj(p([cmd("project.set_places", { project: "prj_a", tasks: [{ place: "plc_node", on: true }] })]).settings).task_places, [{ place: "plc_node", on: true }]);
  assert.equal(fold(c, [cmd("project.set_places", { project: "prj_a", threads: [{ place: "plc_hub", on: true }] })]).size, 0, "the hub takes no threads");
});

test("Outcomes: renamed, parked, resumed, and closed only with nothing owed under it", () => {
  const c: Record<string, Row> = {
    "outcome:out_1": { id: "out_1", project: "prj_a", state: "open", title: "Launch", wake: null, offered: true },
    "outcome:out_2": { id: "out_2", project: "prj_a", parent: "out_1", state: "open", title: "Sub" },
    "item:itm_1": { id: "itm_1", outcome: "out_2", state: "later" },
  };
  const o = (waiting: Cmd[]) => seenAs(c, waiting, "outcome:out_1")!;
  assert.equal(o([cmd("outcome.rename", { outcome: "out_1", title: "Ship" })]).title, "Ship");
  assert.deepEqual([o([cmd("outcome.park", { outcome: "out_1", wake: 9 })]).state, o([cmd("outcome.park", { outcome: "out_1", wake: 9 })]).wake], ["later", 9]);
  assert.equal(o([cmd("outcome.park", { outcome: "out_1" }), cmd("outcome.resume", { outcome: "out_1" })]).state, "open");
  assert.equal(fold(c, [cmd("outcome.close", { outcome: "out_1" })]).size, 0, "a task parked under a child is still owed");
  // The task dropped first, both waiting: the outcome closes too.
  const closed = seenAs(c, [cmd("item.drop", { item: "itm_1", note: "no" }), cmd("outcome.close", { outcome: "out_1" })], "outcome:out_1")!;
  assert.deepEqual([closed.state, closed.offered, closed.wake], ["done", false, null]);
});

test("Tasks: hold, park, move, close and drop; a closed or dropped task leaves the open tasks at once", () => {
  const c: Record<string, Row> = {
    ...base(),
    [`member:${MEMBER}`]: { id: MEMBER },
    "outcome:out_1": { id: "out_1", project: "prj_a", state: "open" },
    "outcome:out_2": { id: "out_2", project: "prj_a", state: "open" },
    "outcome:out_b": { id: "out_b", project: "prj_b", state: "open" },
    "item:itm_1": { id: "itm_1", project: "prj_a", outcome: "out_1", state: "open", rank: "V00000", holder: { kind: "agent", role: null }, claim: { thread: "thr_w" }, placing: {}, stuck: {}, wake_due: 50_000, closes_on: { kind: "manual" } },
    "item:itm_2": { id: "itm_2", project: "prj_a", outcome: "out_2", state: "open", rank: "V00003" },
  };
  const i = (waiting: Cmd[]) => seenAs(c, waiting, "item:itm_1");
  const held = i([cmd("item.hold", { item: "itm_1", holder: { kind: "time", until: 20_000 } })])!;
  assert.deepEqual([held.holder, held.claim, "placing" in held, "stuck" in held, held.wake_due, held.state], [{ kind: "time", until: 20_000 }, null, false, false, 20_000, "open"]);
  assert.deepEqual(i([cmd("item.hold", { item: "itm_1", holder: { kind: "member", member: MEMBER } })])!.holder, { kind: "member", member: MEMBER });
  // The note it is handed on with (`hub::note_kept`): trimmed, none when blank.
  assert.equal(i([cmd("item.hold", { item: "itm_1", holder: { kind: "none" }, note: "  check the logs  " })])!.held_note, "check the logs");
  const noted = { ...c, "item:itm_1": { ...c["item:itm_1"]!, held_note: "old" } };
  assert.equal("held_note" in seenAs(noted, [cmd("item.hold", { item: "itm_1", holder: { kind: "none" }, note: "  " })], "item:itm_1")!, false);
  // A note past 2,000 characters (counted as the hub does, untrimmed, by code point) is refused; one at it is kept.
  assert.equal(fold(c, [cmd("item.hold", { item: "itm_1", holder: { kind: "none" }, note: "é".repeat(2_001) })]).size, 0);
  assert.equal(fold(c, [cmd("item.hold", { item: "itm_1", holder: { kind: "none" }, note: "😀".repeat(2_000) })]).size, 1, "2,000 code points, 4,000 UTF-16 units");
  // Turned off (`auto_dispatch: false`): written so, as the hub's row reads back; left out, as it was; on, its count reset.
  const auto = { ...c, "item:itm_1": { ...c["item:itm_1"]!, auto_dispatch: true, auto_dispatches: 2 } };
  const off = seenAs(auto, [cmd("item.hold", { item: "itm_1", holder: { kind: "none" }, auto_dispatch: false })], "item:itm_1")!;
  assert.deepEqual([off.auto_dispatch, off.auto_dispatches], [false, 2]);
  assert.equal(seenAs(auto, [cmd("item.hold", { item: "itm_1", holder: { kind: "none" } })], "item:itm_1")!.auto_dispatch, true);
  const on = seenAs({ ...c, "item:itm_1": { ...c["item:itm_1"]!, auto_dispatch: false, auto_dispatches: 2 } }, [cmd("item.hold", { item: "itm_1", holder: { kind: "none" }, auto_dispatch: true })], "item:itm_1")!;
  assert.deepEqual([on.auto_dispatch, "auto_dispatches" in on], [true, false]);
  assert.equal(fold(c, [cmd("item.hold", { item: "itm_1", holder: { kind: "member", member: "mem_gone" } })]).size, 0);
  assert.equal(fold({ ...c, "item:itm_1": { ...c["item:itm_1"]!, project: "prj_b" } }, [cmd("item.hold", { item: "itm_1", holder: { kind: "agent", role: "rol_a_only" } })]).size, 0, "another project's role");
  // Its wake is the park's time: the wake due before it (no open time wait, no time hold) was a park's, which it replaces.
  const parked = i([cmd("item.park", { item: "itm_1", until: 90_000 })])!;
  assert.deepEqual([parked.state, parked.claim, parked.wake_due], ["later", null, 90_000]);
  assert.equal(fold(c, [cmd("item.park", { item: "itm_1", event: "x" })]).size, 0);
  const moved = i([cmd("item.move", { item: "itm_1", outcome: "out_2" })])!;
  assert.deepEqual([moved.outcome, moved.thread], ["out_2", null]);
  assert.ok((moved.rank as string) > "V00003", "last among its new siblings");
  assert.equal(fold(c, [cmd("item.move", { item: "itm_1", outcome: "out_b" })]).size, 0, "another project waits for the hub");
  // Its gates are the project's (`gates_known`): the four built in when the settings name none; an archived project refuses it.
  const gated = { ...c, "item:itm_1": { ...c["item:itm_1"]!, gate: ["spends"] } };
  assert.equal(seenAs(gated, [cmd("item.move", { item: "itm_1", outcome: "out_2" })], "item:itm_1")!.outcome, "out_2");
  const custom = { ...gated, "project:prj_a": { ...c["project:prj_a"]!, settings: { gates: [{ name: "deploys", decides: {} }] } } };
  assert.equal(fold(custom, [cmd("item.move", { item: "itm_1", outcome: "out_2" })]).size, 0, "a gate the project does not have");
  assert.equal(fold({ ...c, "project:prj_a": { ...c["project:prj_a"]!, state: "archived" } }, [cmd("item.move", { item: "itm_1", outcome: "out_2" })]).size, 0);
  assert.equal(i([cmd("item.close", { item: "itm_1", proof: { kind: "manual", note: "Done." } })]), null);
  assert.equal(fold(c, [cmd("item.close", { item: "itm_1", proof: { kind: "manual", note: " " } })]).size, 0);
  assert.equal(fold({ ...c, "item:itm_1": { ...c["item:itm_1"]!, closes_on: { kind: "check", name: "ci" } } }, [cmd("item.close", { item: "itm_1", proof: { kind: "manual", note: "x" } })]).size, 0);
  assert.equal(i([cmd("item.drop", { item: "itm_1", note: "dup" })]), null);
  // Closed, then refused: the task is back in the list as it was.
  assert.equal(i([]), c["item:itm_1"]);
});

test("Tasks: a park replaces the park before it, keeping a sooner open time wait or time hold", () => {
  const item: Row = { id: "itm_1", project: "prj_a", outcome: "out_1", state: "open", rank: "V00000", holder: { kind: "agent", role: null }, claim: { thread: "thr_w" } };
  const c = (row: Row): Record<string, Row> => ({ ...base(), "outcome:out_1": { id: "out_1", project: "prj_a", state: "open" }, "item:itm_1": { ...item, ...row } });
  const park = (row: Row, until: number) => seenAs(c(row), [cmd("item.park", { item: "itm_1", until })], "item:itm_1")!;
  const timeWait = (at: number, resolved: Json = null) => ({ on: { kind: "time", at }, resolved });
  // An open task with an open time wait sooner than the park: due then. A resolved or later wait, or one on an event,
  // brings nothing forward.
  assert.equal(park({ waits_on: [timeWait(40_000)], wake_due: 40_000 }, 90_000).wake_due, 40_000);
  assert.equal(park({ waits_on: [timeWait(40_000, { at: 1, how: "due" })] }, 90_000).wake_due, 90_000);
  assert.equal(park({ waits_on: [timeWait(120_000)], wake_due: 120_000 }, 90_000).wake_due, 90_000);
  assert.equal(park({ waits_on: [{ on: { kind: "event", pattern: "x" }, resolved: null }] }, 90_000).wake_due, 90_000);
  // Parked already, until 30,000: parked again until 90,000 it comes back then, not at the earlier park's time.
  const later = park({ state: "later", claim: null, wake_due: 30_000 }, 90_000);
  assert.deepEqual([later.state, later.wake_due], ["later", 90_000]);
  // Parked forward again, an earlier park's time pulled back: the new one, sooner.
  assert.equal(park({ state: "later", claim: null, wake_due: 90_000 }, 30_000).wake_due, 30_000);
  // Parked already with a sooner open time wait or time hold: those wakes stay, so it is due at the soonest.
  assert.equal(park({ state: "later", claim: null, wake_due: 30_000, waits_on: [timeWait(60_000)] }, 90_000).wake_due, 60_000);
  assert.equal(park({ state: "later", claim: null, wake_due: 30_000, holder: { kind: "time", until: 70_000 } }, 90_000).wake_due, 70_000);
  assert.equal(park({ state: "later", claim: null, wake_due: 30_000, waits_on: [timeWait(80_000)], holder: { kind: "time", until: 70_000 } }, 90_000).wake_due, 70_000);
});

test("Views: hidden, pinned, deleted, renamed, moved and reordered among every View of its scope", () => {
  const c: Record<string, Row> = {
    "project:prj_a": { id: "prj_a", state: "active" },
    "sidebar_page:v1": { id: "v1", project: "prj_a", slug: "board", title: "Board", icon: "table", rank: "V00000", status: "pinned", ever_pinned: true },
    "sidebar_page:v2": { id: "v2", project: "prj_a", slug: "bugs", title: "Bugs", icon: "bug", rank: "V00001", status: "archived" },
    "sidebar_page:v3": { id: "v3", project: "prj_a", slug: "ops", title: "Ops", icon: "table", rank: "V00002", status: "draft", ever_pinned: false },
    "sidebar_page:vh": { id: "vh", slug: "home", title: "Home", icon: "table", rank: "V00000", status: "pinned" },
  };
  const v = (id: string, waiting: Cmd[]) => seenAs(c, waiting, `sidebar_page:${id}`);
  assert.deepEqual([v("v1", [cmd("sidebar_page.archive", { page: "v1" }, 3)])!.status, v("v1", [cmd("sidebar_page.archive", { page: "v1" }, 3)])!.updated_at], ["archived", 3]);
  const pinned = v("v3", [cmd("sidebar_page.unarchive", { page: "v3" })])!;
  assert.deepEqual([pinned.status, pinned.ever_pinned], ["pinned", true]);
  assert.equal(fold(c, [cmd("sidebar_page.archive", { page: "v2" })]).size, 0, "hidden already");
  assert.equal(v("v1", [cmd("sidebar_page.delete", { page: "v1" })]), null);
  assert.equal(v("v1", [cmd("sidebar_page.update_meta", { page: "v1", title: "  Sales \n board " })])!.title, "Sales board");
  assert.equal(fold(c, [cmd("sidebar_page.update_meta", { page: "v1", title: "Sales 🚀" })]).size, 0, "no emoji");
  // A keycap is refused as the hub refuses it: emoji read in the title as said, its enclosing mark (U+20E3) one.
  for (const title of ["Step 1\uFE0F\u20E3", "Step 1\u20E3", "#\uFE0F\u20E3 tags", "Notes \u00A9\uFE0F"]) assert.equal(fold(c, [cmd("sidebar_page.update_meta", { page: "v1", title })]).size, 0, J(title));
  assert.equal(fold(c, [cmd("sidebar_page.update_meta", { page: "v1", icon: "rocket" })]).size, 0);
  // An icon of its own is drawn as it is chosen, its standard one kept beside it; a `file` is the hub's to read.
  const own = (custom_icon: Json) => cmd("sidebar_page.update_meta", { page: "v1", custom_icon });
  const github = { kind: "brand", brand: "github" };
  assert.deepEqual(v("v1", [own(github)])!.icon_custom, github);
  assert.equal(v("v1", [own(github)])!.icon, "table");
  assert.deepEqual(v("v1", [own({ kind: "picture", at: "sha256:ab", extra: 1 })])!.icon_custom, { kind: "picture", at: "sha256:ab" }, "nothing but what the row keeps");
  assert.equal("icon_custom" in v("v1", [own(github), own({ kind: "none" })])!, false, "let go, the row says none");
  for (const waits of [{ kind: "file", path: "icon.svg" }, { kind: "brand" }, "github"] as Json[]) assert.equal(fold(c, [own(waits)]).size, 0, JSON.stringify(waits));
  // Put before the archived one: between its neighbours, whatever their status.
  const r = v("v3", [cmd("sidebar_page.update_meta", { page: "v3", before: "v2" })])!.rank as string;
  assert.ok(r > "V00000" && r < "V00001", r);
  const after = v("v1", [cmd("sidebar_page.update_meta", { page: "v1", after: "v3" })])!.rank as string;
  assert.ok(after > "V00002", after);
  assert.equal(fold(c, [cmd("sidebar_page.update_meta", { page: "v1", before: "vh" })]).size, 0, "another scope's View");
  const home = v("v1", [cmd("sidebar_page.update_meta", { page: "v1", home: true })])!;
  assert.deepEqual(["project" in home, (home.rank as string) > "V00000"], [false, true]);
});

test("Views: a pinned wiki doc stays on its own project's sidebar and an archived doc's pin is never put back", () => {
  const c: Record<string, Row> = {
    "project:prj_a": { id: "prj_a", state: "active" },
    "project:prj_b": { id: "prj_b", state: "active" },
    "wiki_page:wk_1": { id: "wk_1", project: "prj_a", slug: "spec", archived: false, pinned: false },
    "wiki_page:wk_2": { id: "wk_2", project: "prj_a", slug: "old", archived: true, pinned: false },
    "sidebar_page:w1": { id: "w1", project: "prj_a", wiki_page: "wk_1", slug: "wk-spec", title: "Spec", icon: "book-open", rank: "V00000", status: "archived", ever_pinned: true },
    "sidebar_page:w2": { id: "w2", project: "prj_a", wiki_page: "wk_2", slug: "wk-old", title: "Old", icon: "book-open", rank: "V00001", status: "archived", ever_pinned: true },
  };
  const v = (id: string, waiting: Cmd[]) => seenAs(c, waiting, `sidebar_page:${id}`);
  assert.equal(fold(c, [cmd("sidebar_page.update_meta", { page: "w1", project: "prj_b" })]).size, 0, "never moved off its project");
  assert.equal(fold(c, [cmd("sidebar_page.update_meta", { page: "w1", home: true })]).size, 0, "never moved to Home");
  assert.equal(v("w1", [cmd("sidebar_page.update_meta", { page: "w1", icon: "book-open", title: "Launch spec" })])!.title, "Launch spec");
  assert.equal(v("w1", [cmd("sidebar_page.unarchive", { page: "w1" })])!.status, "pinned");
  assert.equal(fold(c, [cmd("sidebar_page.unarchive", { page: "w2" })]).size, 0, "an archived doc's pin waits for the hub");
  assert.equal(v("w2", [cmd("sidebar_page.delete", { page: "w2" })]), null, "and is still unpinned at once");
  // Pinning to the sidebar never draws the doc prompt-pinned.
  assert.equal(seenAs(c, [cmd("sidebar_page.unarchive", { page: "w1" })], "wiki_page:wk_1")!.pinned, false);
});

test("Wiki docs: found by wiki and trimmed slug; pin, archive, verify and flag drawn as the record writes them", () => {
  const c: Record<string, Row> = {
    "project:prj_a": { id: "prj_a", state: "active" },
    "contact:ctc_1": { id: "ctc_1" },
    "wiki_page:wp_rules": { id: "wp_rules", project: "prj_a", slug: "rules", pinned: true, archived: false, version: 3 },
    "wiki_page:wp_g": { id: "wp_g", project: "prj_a", slug: "guide", pinned: false, archived: false, version: 2, verified_at: 1, stale_reason: "old", stale_at: 5, needs_review: true, review_paths: ["a"] },
    "wiki_page:wp_c": { id: "wp_c", contact: "ctc_1", slug: "guide", pinned: false, archived: true, version: 1 },
  };
  const on = { project: "prj_a", slug: " guide " };
  assert.equal(seenAs(c, [cmd("wiki.pin", { ...on, pinned: true })], "wiki_page:wp_g")!.pinned, true);
  assert.equal(fold(c, [cmd("wiki.pin", { project: "prj_a", slug: "rules", pinned: false })]).size, 0, "Rules stay pinned");
  const arch = seenAs(c, [cmd("wiki.archive", on, 77)], "wiki_page:wp_g")!;
  assert.deepEqual([arch.archived, arch.updated_at, arch.updated_by], [true, 77, { kind: "member", member: MEMBER }]);
  assert.equal(fold(c, [cmd("wiki.archive", { project: "prj_a", slug: "rules" })]).size, 0);
  assert.equal(seenAs(c, [cmd("wiki.unarchive", { contact: "ctc_1", slug: "guide" })], "wiki_page:wp_c")!.archived, false, "a contact's wiki");
  const v = seenAs(c, [cmd("wiki.verify", { ...on, version: 2 }, 88)], "wiki_page:wp_g")!;
  assert.deepEqual([v.verified_at, "stale_reason" in v, "stale_at" in v, v.needs_review, "review_paths" in v], [88, false, false, false, false]);
  assert.equal(fold(c, [cmd("wiki.verify", { ...on, version: 1 })]).size, 0, "another version: a conflict");
  const f = seenAs(c, [cmd("wiki.flag_stale", { ...on, reason: " moved " }, 99)], "wiki_page:wp_g")!;
  assert.deepEqual([f.stale_reason, f.stale_at, f.needs_review], ["moved", 99, true]);
  assert.equal(fold(c, [cmd("wiki.flag_stale", { ...on, reason: "old" })]).size, 0, "the same reason");
  assert.equal(fold(c, [cmd("wiki.archive", { project: "prj_a", contact: "ctc_1", slug: "guide" })]).size, 0, "two wikis named");
});

test("Routines and the queue: off, on and Test where nothing runs a program; removed; cancelled and run next", () => {
  const c: Record<string, Row> = {
    "routine:rt_a": { id: "rt_a", state: "on", when: { kind: "every", interval: 60_000 }, does: { kind: "file" }, pending: { x: 1 }, next_at: 9 },
    "routine:rt_s": { id: "rt_s", state: "off", when: { kind: "every", interval: 60_000 }, does: { kind: "script" } },
    "routine:rt_b": { id: "rt_b", state: "off", when: { kind: "every", interval: 60_000 }, does: { kind: "file" }, failures: 3, since_on: 2, limited: 5 },
    "routine:rt_run": { id: "rt_run", state: "on", running: { run: "run_1" } },
    "queue_entry:thread:thr_q": { who: { kind: "thread", thread: "thr_q" }, run_next: null },
  };
  const off = seenAs(c, [cmd("routine.turn_off", { routine: "rt_a" })], "routine:rt_a")!;
  assert.deepEqual([off.state, "pending" in off, "next_at" in off], ["off", false, false]);
  const on = seenAs(c, [cmd("routine.turn_on", { routine: "rt_b" })], "routine:rt_b")!;
  assert.deepEqual([on.state, on.failures, "since_on" in on, "limited" in on], ["on", 0, false, false]);
  assert.equal(seenAs(c, [cmd("routine.test", { routine: "rt_b" })], "routine:rt_b")!.state, "test");
  assert.equal(fold(c, [cmd("routine.turn_on", { routine: "rt_s" })]).size, 0, "a script waits for the hub");
  assert.equal(seenAs(c, [cmd("routine.remove", { routine: "rt_a" })], "routine:rt_a"), null);
  assert.equal(fold(c, [cmd("routine.remove", { routine: "rt_run" })]).size, 0, "a run is going");
  assert.equal(seenAs(c, [cmd("queue.run_next", { who: { kind: "thread", thread: "thr_q" } }, 42)], "queue_entry:thread:thr_q")!.run_next, 42);
  assert.equal(seenAs(c, [cmd("queue.cancel", { who: { kind: "thread", thread: "thr_q" } })], "queue_entry:thread:thr_q"), null);
});

test("every new predictor leaves the copy and its args as they were, and a refused one is simply dropped", () => {
  const c = base();
  const before = structuredClone(c);
  const waiting = [
    cmd("thread.pin", { thread: T, on: true }),
    cmd("thread.snooze", { thread: T, until: 99_000 }),
    cmd("thread.archive", { thread: T }),
    cmd("project.rename", { project: "prj_a", name: "Store" }),
  ];
  const n = fold(c, waiting);
  assert.deepEqual(c, before);
  const t = n.get(`thread:${T}`)!;
  assert.deepEqual([t.pinned, t.snoozed_until, t.state], [true, 99_000, "archived"], "chained, each over the one before");
  // The settle refused: the others still drawn.
  const t2 = fold(c, waiting.filter((w) => w.name !== "thread.archive")).get(`thread:${T}`)!;
  assert.deepEqual([t2.pinned, t2.snoozed_until, t2.state], [true, 99_000, "running"]);
});

// ------------------------------------------------------------------ OPT-2: Settings drawn at once

const AUTO_SETTLE_DAYS_MS = 365 * 24 * 3_600_000;
const WS: Row = {
  name: "Acme", assistant_name: "", timezone: "UTC", asks_first: "nothing", drafts_window: 120_000, hub_state: "running",
  read_aloud: { rate: 1, listen_after: true },
  connection: { local: "http://127.0.0.1:7000", tailscale: { found: "https://hub.ts.net", on: true }, relay: { on: false, available: true, hub_id: "a".repeat(32), hub_key: "k" }, prefer_tailnet: true },
  rev: 40, created_rev: 1,
};
const settingsCopy = (): Record<string, Row> => ({
  "workspace:workspace": WS,
  [`member:${MEMBER}`]: { id: MEMBER, name: "Sam", role: "owner", rev: 7, created_rev: 1 },
  "role:rol_tester": { id: "rol_tester", scope: { kind: "project", project: "prj_a" }, name: "Tester", text: "Flaky tests.", at_once: 2, rev: 9, created_rev: 1 },
  "role:rol_hive_a": { id: "rol_hive_a", scope: { kind: "project", project: "prj_a" }, name: "hive", project_role: "hive", text: "", at_once: null, rev: 3, created_rev: 1 },
  "role:rol_naming": { id: "rol_naming", scope: { kind: "workspace" }, name: "naming", built_in: "naming", text: "", at_once: null, rev: 2, created_rev: 1 },
  "rule:rul_said": { id: "rul_said", scope: { kind: "project", project: "prj_a" }, text: "Ship on Fridays.", origin: { member: MEMBER, words: "Ship on Fridays.", at: 100, said_in: null }, state: "active", kind: { kind: "way" }, private: false, rev: 11, created_rev: 2 },
  "rule:rul_thread": { id: "rul_thread", scope: { kind: "project", project: "prj_a" }, text: "Run lint first.", origin: { member: MEMBER, words: "Run lint first.", at: 100, said_in: null, thread: "thr_w" }, state: "active", kind: { kind: "way" }, private: false, rev: 12, created_rev: 3 },
});
const wsAs = (waiting: Cmd[], c = settingsCopy()) => seenAs(c, waiting, "workspace:workspace")!;
const noneDrawn = (c: Record<string, Row>, name: string, args: Json) => assert.equal(fold(c, [cmd(name, args)]).size, 0, `${name} ${J(args)}`);

test("Workspace settings: time zone (Auto or UTC), Auto-settle, Approvals, Merge drafts and the assistant's name drawn at once, rev kept", () => {
  assert.equal(wsAs([cmd("workspace.set_timezone", { timezone: " AUTO " })]).timezone, "auto");
  assert.equal(wsAs([cmd("workspace.set_timezone", { timezone: "" })]).timezone, "auto", "none is Auto");
  for (const timezone of ["Europe/Paris", "UTC", " UTC", "Nowhere/Else"] as Json[]) noneDrawn(settingsCopy(), "workspace.set_timezone", { timezone });
  assert.equal(wsAs([cmd("workspace.set_auto_settle", { after_ms: 3_600_000 })]).auto_settle_after_ms, 3_600_000);
  assert.equal(has(wsAs([cmd("workspace.set_auto_settle", { after_ms: 3_600_000 }), cmd("workspace.set_auto_settle", { after_ms: null })]), "auto_settle_after_ms"), false, "off is left out");
  for (const bad of [{}, { after_ms: 59_999 }, { after_ms: AUTO_SETTLE_DAYS_MS + 1 }, { after_ms: 90_000.5 }, { after_ms: "60000" }, { after_ms: null }] as Json[]) noneDrawn(settingsCopy(), "workspace.set_auto_settle", bad);
  assert.equal(wsAs([cmd("workspace.set_asks_first", { asks_first: "commands" })]).asks_first, "commands");
  for (const bad of [{ asks_first: "sometimes" }, { asks_first: "nothing" }, {}] as Json[]) noneDrawn(settingsCopy(), "workspace.set_asks_first", bad);
  assert.equal(wsAs([cmd("workspace.set_drafts_window", { window: 0 })]).drafts_window, 0);
  for (const bad of [{ window: -1 }, { window: 86_400_001 }, { window: 1.5 }, { window: 120_000 }, {}] as Json[]) noneDrawn(settingsCopy(), "workspace.set_drafts_window", bad);
  assert.equal(wsAs([cmd("workspace.name_assistant", { name: "  Juno  " })]).assistant_name, "Juno");
  assert.equal(wsAs([cmd("workspace.name_assistant", { name: "Juno" }), cmd("workspace.name_assistant", { name: " " })]).assistant_name, "Pill-E", "none is Pill-E");
  const PIC = `sha256:${"ab".repeat(32)}`;
  assert.equal(wsAs([cmd("workspace.set_assistant_picture", { picture: PIC })]).assistant_picture, PIC);
  assert.equal(has(wsAs([cmd("workspace.set_assistant_picture", { picture: PIC }), cmd("workspace.set_assistant_picture", {})]), "assistant_picture"), false, "cleared: left out, as the record writes it");
  assert.equal(has(wsAs([cmd("workspace.set_assistant_picture", { picture: PIC }), cmd("workspace.set_assistant_picture", { picture: null })]), "assistant_picture"), false, "null clears too");
  noneDrawn(settingsCopy(), "workspace.set_assistant_picture", {} as Json);
  for (const bad of [{ picture: "sha256:00" }, { picture: `sha256:${"AB".repeat(32)}` }, { picture: 7 }, { picture: `md5:${"ab".repeat(32)}` }] as Json[]) noneDrawn(settingsCopy(), "workspace.set_assistant_picture", bad);
  const all = wsAs([cmd("workspace.set_timezone", { timezone: "auto" }), cmd("workspace.set_asks_first", { asks_first: "everything" }), cmd("workspace.set_drafts_window", { window: 0 })]);
  assert.deepEqual([all.timezone, all.asks_first, all.drafts_window, all.rev, all.created_rev], ["auto", "everything", 0, 40, 1], "chained, the row's revision kept");
  assert.equal(fold(settingsCopy(), [cmd("workspace.set_asks_first", { asks_first: "commands" })], "").size, 0, "no member");
});

test("Read aloud: the voice trimmed (blank lets it go, null keeps it), its speed and listening drawn at once", () => {
  assert.deepEqual(wsAs([cmd("workspace.set_read_aloud", { voice: "  Ava ", rate: 1.25, listen_after: false })]).read_aloud, { voice: "Ava", rate: 1.25, listen_after: false });
  assert.deepEqual(wsAs([cmd("workspace.set_read_aloud", { voice: "Ava" }), cmd("workspace.set_read_aloud", { voice: null, rate: 2 })]).read_aloud, { voice: "Ava", rate: 2, listen_after: true }, "null keeps the voice, as the record reads it");
  assert.deepEqual(wsAs([cmd("workspace.set_read_aloud", { voice: "Ava" }), cmd("workspace.set_read_aloud", { voice: "  " })]).read_aloud, { rate: 1, listen_after: true });
  for (const bad of [{ rate: 0.4 }, { rate: 2.5 }, { rate: "1" }, { voice: "v".repeat(201) }, { listen_after: "yes" }, { rate: 1, listen_after: true }, {}] as Json[]) noneDrawn(settingsCopy(), "workspace.set_read_aloud", bad);
  assert.equal(wsAs([cmd("workspace.set_read_aloud", { rate: 1.5 })]).rev, 40);
});

test("Hub: paused and resumed at once; the connection's switches drawn as the record writes them", () => {
  assert.equal(wsAs([cmd("workspace.pause_hub", {})]).hub_state, "paused");
  assert.equal(wsAs([cmd("workspace.pause_hub", {}), cmd("workspace.resume_hub", {})]).hub_state, "running");
  noneDrawn(settingsCopy(), "workspace.resume_hub", {});
  noneDrawn({ ...settingsCopy(), "workspace:workspace": { ...WS, hub_state: "off" } }, "workspace.pause_hub", {});
  noneDrawn({ ...settingsCopy(), "workspace:workspace": { ...WS, hub_move: { to: "https://new.example.com" } } }, "workspace.pause_hub", {});
  const ts = wsAs([cmd("workspace.set_connection", { tailscale: false })]);
  assert.deepEqual(obj(ts.connection).tailscale, { found: "https://hub.ts.net", on: false });
  assert.equal(ts.rev, 40);
  assert.deepEqual(obj(wsAs([cmd("workspace.set_connection", { lan: false })]).connection).lan, { on: false });
  assert.equal(has(obj(wsAs([cmd("workspace.set_connection", { lan: false }), cmd("workspace.set_connection", { lan: true })]).connection), "lan"), false, "back at its default, left out");
  const relay = obj(obj(wsAs([cmd("workspace.set_connection", { relay: true })]).connection).relay);
  assert.deepEqual([relay.on, relay.turns_on], [true, 1]);
  const unkeyed = { ...settingsCopy(), "workspace:workspace": { ...WS, connection: { ...obj(WS.connection), relay: { on: false, available: false } } } };
  noneDrawn(unkeyed, "workspace.set_connection", { relay: true });
  for (const bad of [{ custom: "https://hub.example.com" }, { relay_url: "https://r.example.com" }, { tailscale: "off" }, { tailscale: true }, { prefer_tailnet: true }, {}] as Json[]) noneDrawn(settingsCopy(), "workspace.set_connection", bad);
});

test("Where new runs start and your name: drawn at once; the same again, or a blank name, draws nothing", () => {
  assert.equal(wsAs([cmd("workspace.set_target", { target: "sandbox:sbx_1" })]).default_target, "sandbox:sbx_1");
  assert.equal(has(wsAs([cmd("workspace.set_target", { target: "sandbox:sbx_1" }), cmd("workspace.set_target", { target: null })]), "default_target"), false);
  for (const bad of [{ target: "" }, { target: 3 }, { target: null }] as Json[]) noneDrawn(settingsCopy(), "workspace.set_target", bad);
  const me = seenAs(settingsCopy(), [cmd("member.rename", { member: MEMBER, name: " Sam Lee" })], `member:${MEMBER}`)!;
  assert.deepEqual([me.name, me.rev], [" Sam Lee", 7], "kept as sent, as the record keeps it");
  for (const bad of [{ member: MEMBER, name: " \u3000" }, { member: MEMBER, name: "Sam" }, { member: "mem_gone", name: "X" }, { member: MEMBER }] as Json[]) noneDrawn(settingsCopy(), "member.rename", bad);
});

test("A role's name, when to use it, auto-dispatch and read-only drawn at once; what the hub checks elsewhere waits", () => {
  const at = (args: Row) => seenAs(settingsCopy(), [cmd("role.update", { role: "rol_tester", ...args })], "role:rol_tester")!;
  assert.deepEqual([at({ name: "QA" }).name, at({ name: "QA" }).rev], ["QA", 9]);
  assert.equal(at({ text: "Every flaky test." }).text, "Every flaky test.");
  assert.equal(at({ clear: ["text"] }).text, "");
  assert.equal(at({ auto_dispatch: false }).auto_dispatch, false);
  assert.equal(at({ reads_only: true }).reads_only, true);
  const both = at({ name: "QA", text: "Tests.", at_once: 4 });
  assert.deepEqual([both.name, both.text, both.at_once], ["QA", "Tests.", 4]);
  const c = settingsCopy();
  // Checked against what the copy does not hold (models, harnesses, efforts, places): the hub's to draw.
  for (const args of [{ model: "Opus 5.5" }, { harness: "codex" }, { effort: "high" }, { fallbacks: [] }, { target: "sandbox:auto" }, { clear: ["model"] }, { when_to_use: "Tests." }, { name: "QA", model: "Opus 5.5" }] as Row[]) noneDrawn(c, "role.update", { role: "rol_tester", ...args });
  // Refused by the hub, or so already (auto-dispatch is on unless off).
  for (const args of [{ name: "  " }, { name: 3 }, { text: 5 }, { text: "x", clear: ["text"] }, { auto_dispatch: "no" }, { name: "hive" }, { name: "Tester" }, { text: "Flaky tests." }, { auto_dispatch: true }] as Row[]) noneDrawn(c, "role.update", { role: "rol_tester", ...args });
  // A project's Hive and a built-in role keep their names; a built-in role's words still change.
  noneDrawn(c, "role.update", { role: "rol_hive_a", name: "Lead" });
  noneDrawn(c, "role.update", { role: "rol_naming", name: "Titles" });
  assert.equal(seenAs(c, [cmd("role.update", { role: "rol_naming", text: "Short titles." })], "role:rol_naming")!.text, "Short titles.");
});

test("Rules: words and privacy changed and removed at once; a thread's way of working becomes the member's words", () => {
  const said = seenAs(settingsCopy(), [cmd("rule.edit", { rule: "rul_said", text: "Ship on Thursdays.", private: true }, 9_000)], "rule:rul_said")!;
  assert.deepEqual([said.text, said.private, said.rev], ["Ship on Thursdays.", true, 11]);
  assert.deepEqual(said.origin, settingsCopy()["rule:rul_said"]!.origin, "a member's own rule keeps where he said it");
  const way = seenAs(settingsCopy(), [cmd("rule.edit", { rule: "rul_thread", text: "Run lint and tests first." }, 9_000)], "rule:rul_thread")!;
  assert.deepEqual(way.origin, { member: MEMBER, words: "Run lint and tests first.", at: 9_000, said_in: null });
  const c = settingsCopy();
  for (const args of [{ rule: "rul_said", text: " " }, { rule: "rul_said", text: "Ship on Fridays." }, { rule: "rul_said", standing: {} }, { rule: "rul_said", origin: { member: MEMBER, words: "x", at: 1 } }, { rule: "rul_said", private: "yes" }, { rule: "rul_gone", text: "x" }] as Json[]) noneDrawn(c, "rule.edit", args);
  const gone = seenAs(c, [cmd("rule.remove", { rule: "rul_said" }, 9_000)], "rule:rul_said")!;
  assert.deepEqual([gone.state, gone.removed, gone.replaced_by, gone.rev], ["removed", { by: { kind: "member", member: MEMBER }, at: 9_000 }, null, 11]);
  assert.equal(fold(c, [cmd("rule.remove", { rule: "rul_said" }), cmd("rule.edit", { rule: "rul_said", text: "Again." })]).get("rule:rul_said")!.text, "Ship on Fridays.", "a removed rule is not edited");
  noneDrawn({ ...c, "rule:rul_said": { ...c["rule:rul_said"]!, state: "removed" } }, "rule.remove", { rule: "rul_said" });
});

test("not drawn ahead in OPT-2: what the hub acts on first or finishes, removed commands, catalogs, secrets and cascades", () => {
  for (const name of [
    "workspace.set_default_model", "workspace.set_assistant_model", "workspace.set_release_channel", "workspace.set_auto_update", "workspace.set_routing", "workspace.set_api_routing",
    "role.remove", "place.remove", "node.rename", "node.enable_on_hub", "device.rename", "device.set_node", "device.revoke", "harness.set_model", "harness.set_auth",
    "harness.remove", "account.set_cap", "account.set_order", "account.set_model", "account.remove_model", "account.remove", "channel.update",
    "channel.remove", "dictation.set_transcription", "skill.set_access", "skill.delete", "connection.update", "connection.remove",
    "sandbox_provider.update", "sandbox_provider.remove", "git_account.update", "git_account.remove", "integration.update", "integration.disconnect",
    "integration.profile_update", "integration.profile_remove", "integration.set_access", "integration.set_routing", "integration.revoke_once",
    "integration.plugin_remove", "pill_router.set_model",
  ]) assert.equal(PREDICT[name], undefined, name);
});

// ------------------------------------------------------------------ OPT-2: places, nodes, harnesses, accounts, channels, contacts

const PL = "plc_work";
const placeRow = (more: Row = {}): Row => ({ id: PL, provider: "", name: "Studio", kind: "node", where: "away", at_once: 2, when_full: { then: "queue" }, state: "on", keeps_idle: null, updates: "ask_first", region: "fra1", rev: 9, created_rev: 1, ...more });
const placeCopy = (more: Row = {}): Record<string, Row> => ({ [`place:${PL}`]: placeRow(more) });

test("place.update: each field drawn as the hub writes it, its rev kept for the next write against it", () => {
  const r = seenAs(placeCopy(), [cmd("place.update", { place: PL, name: "Studio 2", at_once: 4, when_full: { then: "queue_then_next", minutes: 15, extra: 1 }, state: "off", keeps_idle: 600_000, updates: "never", region: "  " })], `place:${PL}`)!;
  assert.equal(r.name, "Studio 2");
  assert.equal(r.at_once, 4);
  assert.deepEqual(r.when_full, { then: "queue_then_next", minutes: 15 });
  assert.equal(r.state, "off");
  assert.equal(r.keeps_idle, 600_000);
  assert.equal(r.updates, "never");
  assert.equal("region" in r, false, "an empty region is none, left out");
  assert.deepEqual([r.rev, r.created_rev], [9, 1]);
  const c = seenAs(placeCopy({ keeps_idle: 60_000 }), [cmd("place.update", { place: PL, clear_keeps_idle: true, region: " ams3 " })], `place:${PL}`)!;
  assert.equal(c.keeps_idle, null);
  assert.equal(c.region, "ams3");
  // Stepped faster than the echo: each over the last, the rev the copy's.
  const two = seenAs(placeCopy(), [cmd("place.update", { place: PL, at_once: 3 }), cmd("place.update", { place: PL, at_once: 5 })], `place:${PL}`)!;
  assert.deepEqual([two.at_once, two.rev], [5, 9]);
});

test("place.update: what the hub refuses, weighs itself, or skips draws nothing", () => {
  for (const args of [
    { place: PL, name: " \u0085 " }, { place: PL, at_once: 0 }, { place: PL, at_once: 1.5 }, { place: PL, keeps_idle: 0 },
    { place: PL, keeps_idle: 5, clear_keeps_idle: true }, { place: PL, when_full: { then: "later" } }, { place: PL, when_full: { then: "queue_then_next" } },
    { place: PL, state: "paused" }, { place: PL, updates: "sometimes" }, { place: PL, kind: "hub" }, { place: "plc_gone", at_once: 3 }, { place: PL, at_once: 2 },
  ] as Json[]) assert.equal(fold(placeCopy(), [cmd("place.update", args)]).size, 0, J(args));
  assert.equal(fold(placeCopy(), [cmd("place.update", { place: PL, at_once: 3 })], "").size, 0, "no member");
});

const N = "nod_mac";
const nodes = (more: Record<string, Row> = {}): Record<string, Row> => ({
  "workspace:workspace": { local_node: "nod_hub" },
  [`node:${N}`]: { id: N, name: "Mac", state: "running", revoked: false, rev: 3, created_rev: 1 },
  "node:nod_hub": { id: "nod_hub", name: "Hub box", state: "running", revoked: false, rev: 4, created_rev: 1 },
  "place:plc_here": { id: "plc_here", kind: "node", where: "here", state: "on", rev: 6, created_rev: 1 },
  ...more,
});

test("node.pause / node.resume / node.turn_off: the node's state at once; the hub's own machine's place follows it", () => {
  assert.equal(seenAs(nodes(), [cmd("node.pause", { node: N })], `node:${N}`)!.state, "paused");
  assert.equal(seenAs(nodes(), [cmd("node.turn_off", { node: N })], `node:${N}`)!.state, "off");
  assert.equal(seenAs(nodes(), [cmd("node.pause", { node: N }), cmd("node.resume", { node: N })], `node:${N}`)!.state, "running");
  assert.equal(seenAs(nodes(), [cmd("node.pause", { node: N })], `node:${N}`)!.rev, 3);
  assert.equal(fold(nodes(), [cmd("node.pause", { node: N })]).has("place:plc_here"), false, "another machine's: the hub's place stays");
  const off = fold(nodes(), [cmd("node.turn_off", { node: "nod_hub" })]);
  assert.deepEqual([off.get("place:plc_here")!.state, off.get("place:plc_here")!.rev, off.get("node:nod_hub")!.rev], ["off", 6, 4]);
  assert.equal(fold(nodes(), [cmd("node.pause", { node: "nod_hub" }), cmd("node.resume", { node: "nod_hub" })]).get("place:plc_here")!.state, "on");
});

test("node state: one revoked, missing, so already, with no workspace, or sent by no member draws nothing", () => {
  assert.equal(fold(nodes(), [cmd("node.resume", { node: N })]).size, 0);
  assert.equal(fold(nodes({ [`node:${N}`]: { id: N, state: "running", revoked: true } }), [cmd("node.pause", { node: N })]).size, 0);
  assert.equal(fold(nodes(), [cmd("node.pause", { node: "nod_gone" })]).size, 0);
  assert.equal(fold({ [`node:${N}`]: nodes()[`node:${N}`]! }, [cmd("node.pause", { node: N })]).size, 0);
  assert.equal(fold(nodes(), [cmd("node.pause", { node: N })], "").size, 0);
});

test("node.disable_on_hub: the hub's own node paused or off, with its place; unpaired, its place alone", () => {
  const p = fold(nodes(), [cmd("node.disable_on_hub", { mode: "pause" })]);
  assert.deepEqual([p.get("node:nod_hub")!.state, p.get("place:plc_here")!.state], ["paused", "off"]);
  const unpaired: Record<string, Row> = { ...nodes(), "workspace:workspace": {} };
  const o = fold(unpaired, [cmd("node.disable_on_hub", { mode: "off" })]);
  assert.deepEqual([o.get("place:plc_here")!.state, o.has("node:nod_hub")], ["off", false]);
  assert.equal(fold({ ...unpaired, "place:plc_here": { ...unpaired["place:plc_here"]!, state: "off" } }, [cmd("node.disable_on_hub", { mode: "off" })]).size, 0);
  assert.equal(fold(nodes(), [cmd("node.disable_on_hub", { mode: "stop" })]).size, 0);
  assert.equal(fold({ "place:plc_here": nodes()["place:plc_here"]! }, [cmd("node.disable_on_hub", { mode: "off" })]).size, 0, "no workspace row: refused");
});

test("harness.set: settings merged in, an empty value taking one away; nothing changed or a bad name draws nothing", () => {
  const copy = { "harness:claude-code": { name: "claude-code", settings: { background_compaction: "false", "models.default": "opus" }, rev: 2, created_rev: 1 } };
  const r = seenAs(copy, [cmd("harness.set", { harness: "claude-code", settings: { background_compaction: "true", "models.default": "" } })], "harness:claude-code")!;
  assert.deepEqual(r.settings, { background_compaction: "true" });
  assert.equal(r.rev, 2);
  for (const settings of [{ background_compaction: "false" }, { gone: "" }, { " ": "x" }, { flag: true }, JSON.parse('{"__proto__":"x"}'), "x"] as Json[])
    assert.equal(fold(copy, [cmd("harness.set", { harness: "claude-code", settings })]).size, 0, J(settings));
  assert.equal(fold(copy, [cmd("harness.set", { harness: "codex", settings: { a: "b" } })]).size, 0);
});

const ACC = "Claude";
const account = (more: Row = {}): Row => ({ name: ACC, kind: "sign_in", credential: "claude-oauth", state: "ok", cause: null, until: null, saved_resets: [], rev: 7, created_rev: 1, ...more });

test("account.turn_off / turn_on: off at once, its cause and end let go; on again as the hub works it out", () => {
  const off = seenAs({ [`account:${ACC}`]: account({ state: "limited", cause: "weekly", until: 9_000 }) }, [cmd("account.turn_off", { account: ACC })], `account:${ACC}`)!;
  assert.deepEqual([off.state, off.cause, off.until, off.rev], ["off", null, null, 7]);
  const on = (more: Row) => seenAs({ [`account:${ACC}`]: account({ state: "off", ...more }) }, [cmd("account.turn_on", { account: ACC })], `account:${ACC}`)!.state;
  assert.equal(on({}), "ok");
  assert.equal(on({ credential: " " }), "sign_in");
  assert.equal(on({ credential: "", leased: true }), "ok");
  assert.equal(on({ credential: "", kind: "key" }), "ok");
  assert.equal(fold({ [`account:${ACC}`]: account() }, [cmd("account.turn_on", { account: ACC })]).size, 0);
  assert.equal(fold({ [`account:${ACC}`]: account({ state: "off" }) }, [cmd("account.turn_off", { account: ACC })]).size, 0);
  assert.equal(fold({}, [cmd("account.turn_off", { account: ACC })]).size, 0);
});

test("account.spend_when_best: the saved reset named armed or let go at once; one gone, expired or so already draws nothing", () => {
  const resets: Row[] = [{ id: "rst_1", clears: "weekly", left: 1, expires_at: 9_000, when_best: false }, { id: "", clears: "5h", left: 0, when_best: true }];
  const copy = { [`account:${ACC}`]: account({ saved_resets: resets }) };
  const armed = seenAs(copy, [cmd("account.spend_when_best", { account: ACC, reset_id: "rst_1", on: true })], `account:${ACC}`)!;
  assert.deepEqual((armed.saved_resets as Row[]).map((r) => r.when_best), [true, true]);
  assert.equal(armed.rev, 7);
  assert.equal((seenAs(copy, [cmd("account.spend_when_best", { account: ACC, reset_id: "rst_1" })], `account:${ACC}`)!.saved_resets as Row[])[0]!.when_best, true, "`on` left out is on");
  assert.equal((seenAs(copy, [cmd("account.spend_when_best", { account: ACC, clears: "5h", on: false })], `account:${ACC}`)!.saved_resets as Row[])[1]!.when_best, false);
  for (const args of [
    { account: ACC, clears: "5h", on: true },
    { account: ACC, reset_id: "rst_1", on: false },
    { account: ACC, clears: " ", on: true },
    { account: ACC, reset_id: "rst_9", on: true },
    { account: ACC, reset_id: "rst_1", on: "yes" },
  ] as Json[]) assert.equal(fold(copy, [cmd("account.spend_when_best", args)]).size, 0, J(args));
  assert.equal(fold(copy, [cmd("account.spend_when_best", { account: ACC, reset_id: "rst_1", on: true }, 9_000)]).size, 0, "lapsed by now");
});

test("channel.style_set: the style at once, its instructions trimmed; none is texting, custom only with words", () => {
  const ch: Row = { name: "Telegram", plugin: "dev.pill.telegram", rev: 3, created_rev: 1 };
  const copy = { "channel:Telegram": ch };
  const r = seenAs(copy, [cmd("channel.style_set", { channel: "Telegram", style: { preset: "custom", instructions: "  Short and kind.  " } })], "channel:Telegram")!;
  assert.deepEqual(r.style, { preset: "custom", instructions: "Short and kind." });
  assert.equal(r.rev, 3);
  assert.deepEqual(seenAs(copy, [cmd("channel.style_set", { channel: "Telegram", style: { preset: "direct", instructions: " " } })], "channel:Telegram")!.style, { preset: "direct" });
  const set = { "channel:Telegram": { ...ch, style: { preset: "casual" } } };
  assert.equal("style" in seenAs(set, [cmd("channel.style_set", { channel: "Telegram" })], "channel:Telegram")!, false);
  for (const args of [
    { channel: "Telegram", style: { preset: "custom", instructions: " \u3000 " } },
    { channel: "Telegram", style: { preset: "loud" } },
    { channel: "Telegram", style: { instructions: "x" } },
    { channel: "Telegram" },
    { channel: "Signal", style: { preset: "direct" } },
  ] as Json[]) assert.equal(fold(copy, [cmd("channel.style_set", args)]).size, 0, J(args));
  assert.equal(fold(set, [cmd("channel.style_set", { channel: "Telegram", style: { preset: "casual", instructions: "" } })]).size, 0, "written so already");
});

test("contact.remove: the contact leaves the copy at once; one not there, or no member, draws nothing", () => {
  const copy = { "contact:ctc_1": { id: "ctc_1", name: "Sam" } };
  assert.equal(seenAs(copy, [cmd("contact.remove", { contact: "ctc_1" })], "contact:ctc_1"), null);
  assert.equal(fold(copy, [cmd("contact.remove", { contact: "ctc_9" })]).size, 0);
  assert.equal(fold(copy, [cmd("contact.remove", { contact: "ctc_1" })], "").size, 0);
});

// ------------------------------------------------------------------ OPT-2: dictation and sources

test("Dictation: terms added, changed and removed as the record keeps them; cleanup turned off at once, the rest waits", () => {
  const D = "dictation:dictation";
  const c: Record<string, Row> = {
    [D]: {
      transcription: { mode: "off" },
      cleanup: { enabled: true, harness: "claude-code", model: "Opus 5.5", effort: "high", prompt: "" },
      vocab: [{ term: "Pill", aliases: ["pil"] }, { term: "Hive", note: "the coordinator" }],
      rev: 41,
      created_rev: 3,
    },
    "model:Opus 5.5": { name: "Opus 5.5", efforts: ["low", "high"] },
    "model:Fable 5.2": { name: "Fable 5.2", efforts: [] },
  };
  const vocab = (w: Cmd[]) => obj(seenAs(c, w, D)).vocab as Json[];
  // Added: trimmed, its spoken forms cleaned (blank, the term itself and repeats passed over), a blank note left out.
  assert.deepEqual(vocab([cmd("dictation.vocab_add", { term: "  Boat ", aliases: [" bote ", "", "boat", "BOTE"], note: "  " })]), [
    { term: "Pill", aliases: ["pil"] },
    { term: "Hive", note: "the coordinator" },
    { term: "Boat", aliases: ["bote"] },
  ]);
  // Named again whatever its case: changed in place, its spelling as given, what is not given kept, a note on one line.
  assert.deepEqual(vocab([cmd("dictation.vocab_add", { term: "hive", note: "the\nlead" })]), [{ term: "Pill", aliases: ["pil"] }, { term: "hive", note: "the lead" }]);
  // A note of any length, on one line.
  assert.deepEqual(vocab([cmd("dictation.vocab_add", { term: "Boat", note: "n".repeat(30_000) })]).at(-1), { term: "Boat", note: "n".repeat(30_000) });
  // Renamed by `was`: its spoken forms kept.
  assert.deepEqual(vocab([cmd("dictation.vocab_add", { term: "Pill.dev", was: " PILL " })])[0], { term: "Pill.dev", aliases: ["pil"] });
  assert.equal(obj(seenAs(c, [cmd("dictation.vocab_add", { term: "Boat" })], D)).rev, 41, "never a revision of its own");
  // Refused or nothing new: nothing drawn.
  for (const args of [
    { term: "Ship", was: "Nope" },
    { term: "Hive", was: "Pill" },
    { term: "   " },
    { term: "two\nlines" },
    { term: "x".repeat(121) },
    { term: "Pill" },
    { term: "Pill", aliases: ["pil"] },
    { term: "Boat", aliases: "bote" },
    { term: 7 },
  ] as Json[])
    assert.equal(fold(c, [cmd("dictation.vocab_add", args)]).size, 0, J(args));
  // Removed whatever its case.
  assert.deepEqual(vocab([cmd("dictation.vocab_remove", { term: " PILL " })]), [{ term: "Hive", note: "the coordinator" }]);
  assert.equal(obj(seenAs(c, [cmd("dictation.vocab_remove", { term: "pill" })], D)).rev, 41);
  assert.equal(fold(c, [cmd("dictation.vocab_remove", { term: "Ship" })]).size, 0, "not there");
  // Chained: added, then removed, each over the one before.
  assert.deepEqual(vocab([cmd("dictation.vocab_add", { term: "Boat" }), cmd("dictation.vocab_remove", { term: "boat" })]), c[D]!.vocab as Json);

  // Cleanup off at once: harness, model and effort as given (the effort in the model's own spelling).
  const off = obj(seenAs(c, [cmd("dictation.set_cleanup", { enabled: false, harness: " claude-code ", model: "Opus 5.5", effort: "HIGH" })], D));
  assert.deepEqual(off.cleanup, { enabled: false, harness: "claude-code", model: "Opus 5.5", effort: "high", prompt: "" });
  assert.equal(off.rev, 41);
  assert.deepEqual(obj(obj(seenAs(c, [cmd("dictation.set_cleanup", { enabled: false, effort: "", reset_prompt: true })], D)).cleanup), { enabled: false, harness: "claude-code", model: "Opus 5.5", prompt: "" });
  // Short dictations: the switch and the threshold at once while cleanup is off, kept through a change of the rest.
  const short = obj(obj(seenAs(c, [cmd("dictation.set_cleanup", { enabled: false, skip_short: false, short_max_words: 12 })], D)).cleanup);
  assert.deepEqual([short.skip_short, short.short_max_words, short.enabled], [false, 12, false]);
  // Only the field given is said on a row from before the setting (an older hub's never has either drawn ahead).
  const justSkip = obj(obj(seenAs(c, [cmd("dictation.set_cleanup", { enabled: false, skip_short: false })], D)).cleanup);
  assert.deepEqual([justSkip.skip_short, "short_max_words" in justSkip], [false, false]);
  const kept = { ...c, [D]: { ...c[D]!, cleanup: { enabled: false, harness: "claude-code", model: "Opus 5.5", prompt: "", skip_short: false, short_max_words: 7 } } };
  const keptOff = obj(obj(seenAs(kept, [cmd("dictation.set_cleanup", { enabled: false, effort: "HIGH" })], D)).cleanup);
  assert.deepEqual([keptOff.skip_short, keptOff.short_max_words, keptOff.effort], [false, 7, "high"]);
  // Waits for the hub.
  for (const args of [
    { enabled: true },
    { harness: "codex" },
    { enabled: false, prompt: "tidy it" },
    { enabled: false, model: "Fable 5.2" },
    { enabled: false, effort: "max" },
    { enabled: false, model: "Fable 5.2", effort: "high" },
    { enabled: "no" },
    { enabled: false, reset_prompt: null },
    { skip_short: true },
    { enabled: false, skip_short: "no" },
    { enabled: false, short_max_words: 0 },
    { enabled: false, short_max_words: 501 },
    { enabled: false, short_max_words: 2.5 },
    { enabled: false, short_max_words: "40" },
  ] as Json[])
    assert.equal(fold(c, [cmd("dictation.set_cleanup", args)]).size, 0, J(args));
  // Off already: the same again draws nothing.
  const offCopy = { ...c, [D]: { ...c[D]!, cleanup: { enabled: false, harness: "claude-code", model: "Opus 5.5", prompt: "" } } };
  assert.equal(fold(offCopy, [cmd("dictation.set_cleanup", { enabled: false })]).size, 0);
  // No row in the copy yet: the hub makes it.
  assert.equal(fold({}, [cmd("dictation.vocab_add", { term: "Boat" })]).size, 0);
});

test("Sources: a folder of past sessions removed leaves the copy at once", () => {
  const c: Record<string, Row> = { "source:nod_a:/Users/me/.claude": { node: "nod_a", path: "/Users/me/.claude", rev: 7 } };
  assert.equal(seenAs(c, [cmd("source.remove", { node: "nod_a", path: "/Users/me/.claude" })], "source:nod_a:/Users/me/.claude"), null);
  assert.equal(fold(c, [cmd("source.remove", { node: "nod_a", path: "/Users/me/.codex" })]).size, 0, "not there");
  assert.equal(fold(c, [cmd("source.remove", { node: "nod_a" })]).size, 0, "no path");
  assert.equal(fold(c, [cmd("source.remove", { node: "nod_a", path: "/Users/me/.claude" })], "").size, 0, "no member");
});

test("a message sent with what it carries keeps the target it was queued for (NH-4)", () => {
  const target = { harness: "pi", model: "pi-1", effort: "high" };
  const r = drawn(row([]), [attached("cmd_att_target", { execution_target: target })]);
  const q = (r!.queued as Row[])[0]!;
  assert.deepEqual([q.id, q.local, q.carries, q.execution_target], ["cmd_att_target", true, true, target]);
});

// VP-2: with a Vault password on, a plain yes to a purchase on a vault card is refused by the hub (it takes the password
// with it), so it is never drawn ahead; a no is, and so is a yes with none on, or to one with no vault card.
test("ask.answer, ask.answer_many: a yes to a purchase on a locked vault card is never drawn ahead", () => {
  const spend = (id: string, card?: string): Row => ({ id, state: "open", parts: [{ id: "s", spec: { kind: "spend", vendor: "Example Hosting", item: "Hosting", amount: 1250, currency: "USD", ...(card ? { card } : {}) } }] });
  const at = (enabled: boolean): Record<string, Row> => ({ ...base(), "workspace:workspace": { id: "workspace", vault_lock: { enabled } }, "ask:ask_card": spend("ask_card", "TRAVEL_CARD"), "ask:ask_link": spend("ask_link") });
  const one = (c: Record<string, Row>, ask: string, kind: string) => fold(c, [cmd("ask.answer", { ask, part: "s", value: { kind }, through: "web" })]).has(`ask:${ask}`);
  const many = (c: Record<string, Row>, ask: string, kind: string) => fold(c, [cmd("ask.answer_many", { answers: [{ ask, part: "s", value: { kind } }], through: "web" })]).has(`ask:${ask}`);
  for (const drawn of [one, many]) {
    assert.equal(drawn(at(true), "ask_card", "yes"), false, "waits for the hub");
    assert.equal(drawn(at(true), "ask_card", "no"), true);
    assert.equal(drawn(at(true), "ask_link", "yes"), true);
    assert.equal(drawn(at(false), "ask_card", "yes"), true);
  }
});

test("ask.answer, ask.answer_many: a card saved on file is never drawn as answered before the hub says so, locked or not", () => {
  const ask: Row = { id: "ask_save", state: "open", parts: [{ id: "s", spec: { kind: "card_save", card: "TRAVEL_CARD", vendor: "Example Cloud", purpose: "Later bills" } }] };
  for (const enabled of [true, false]) {
    const c: Record<string, Row> = { ...base(), "workspace:workspace": { id: "workspace", vault_lock: { enabled } }, "ask:ask_save": ask };
    for (const kind of ["yes", "no"]) {
      const one = { ask: "ask_save", part: "s", value: { kind } };
      assert.equal(fold(c, [cmd("ask.answer", { ...one, through: "web" })]).has("ask:ask_save"), false, `${kind}, ${enabled}`);
      assert.equal(fold(c, [cmd("ask.answer_many", { answers: [one], through: "web" })]).has("ask:ask_save"), false, `${kind} among several, ${enabled}`);
    }
  }
});
