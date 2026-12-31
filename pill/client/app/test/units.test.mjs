// The board's pure parts, with no page: the refresh that steady traffic
// cannot put off, and the stream's window (an older copy never over a newer
// one, nothing kept for rows let go).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "typescript";
import { SYNC_FRAMES, load } from "./ts.mjs";
import { asEnglish, englishWords } from "./i18n-english.mjs";

const { soon } = await load("board/soon");
const { Feed, newer } = await load("board/feed");
const { AGAIN_FIRST, AGAIN_MOST, gaps, joinGap } = await load("board/gaps");

/** A clock the test moves by hand. */
function fakeClock() {
  let now = 0;
  let next = 1;
  const due = new Map();
  return {
    set: (fn, ms) => {
      const id = next++;
      due.set(id, { at: now + ms, fn });
      return id;
    },
    clear: (id) => due.delete(id),
    get now() {
      return now;
    },
    /** Moves time on by `ms`, firing what falls due on the way, in order. */
    advance(ms) {
      const end = now + ms;
      for (;;) {
        const [id, t] = [...due].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0] ?? [];
        if (id === undefined) break;
        due.delete(id);
        now = t.at;
        t.fn();
      }
      now = end;
    },
  };
}

test("a refresh under steady calls still fires once a window, never put off", () => {
  const clock = fakeClock();
  const fired = [];
  const refresh = soon(() => fired.push(clock.now), 1000, clock);
  // A frame every 100 ms for ten seconds: each one asks for the refresh.
  for (let t = 0; t < 10_000; t += 100) {
    refresh();
    clock.advance(100);
  }
  assert.deepEqual(fired, [1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000, 10_000]);
  // Quiet: nothing more, and nothing armed.
  clock.advance(5000);
  assert.equal(fired.length, 10);
  assert.equal(refresh.armed, false);
});

test("a refresh fires its window after the first call, and a cancel stops it", () => {
  const clock = fakeClock();
  let n = 0;
  const refresh = soon(() => n++, 400, clock);
  refresh();
  clock.advance(399);
  refresh();
  clock.advance(1);
  assert.equal(n, 1, "the second call did not put it off");
  refresh();
  refresh.cancel();
  clock.advance(1000);
  assert.equal(n, 1);
});

test("two gaps are one: the widest range, and read afresh when either was", () => {
  assert.deepEqual(joinGap(null, { from: 4, to: 9, rev: 2 }), { from: 4, to: 9, rev: 2 });
  assert.deepEqual(joinGap({ from: 4, to: 9, rev: 2 }, { from: 10, to: 12, rev: 5 }), { from: 4, to: 12, rev: 5 });
  for (const [a, b] of [[{ from: 10, to: 9, rev: 2 }, { from: 10, to: 12, rev: 5 }], [{ from: 4, to: 12, rev: 5 }, { from: 10, to: 9, rev: 2 }]]) {
    assert.deepEqual(joinGap(a, b), { from: 13, to: 12, rev: 5 });
  }
});

/** The board's gaps over reads the test settles by hand, each `{ gap, ok, fail }`. */
function heldGaps() {
  const clock = fakeClock();
  const reads = [];
  const owed = gaps((gap) => new Promise((ok, fail) => reads.push({ gap, ok, fail: () => fail(new Error("the line dropped")) })), clock);
  const settle = async (how) => {
    reads.at(-1)[how]();
    await new Promise((go) => setImmediate(go));
  };
  return { clock, reads, owed, settle };
}

test("a gap whose read the line dropped is read again, afresh still when it was, with what came since", async () => {
  // `from` past `to`: what is held is of a record rolled back. The watch is past it, so the hub never says it again.
  const { clock, reads, owed, settle } = heldGaps();
  owed.add({ from: 10, to: 9, rev: 5 });
  await settle("fail");
  assert.equal(reads.length, 1, "not at once: the line has just gone");
  clock.advance(AGAIN_FIRST);
  assert.deepEqual(reads.map((r) => r.gap), [{ from: 10, to: 9, rev: 5 }, { from: 10, to: 9, rev: 5 }]);
  // One that comes while it is read again waits for it; when that fails too, both are one, still afresh.
  owed.add({ from: 10, to: 12, rev: 7 });
  assert.equal(reads.length, 2, "one read at a time");
  await settle("fail");
  clock.advance(AGAIN_FIRST * 2);
  assert.deepEqual(reads.at(-1).gap, { from: 13, to: 12, rev: 7 });
  await settle("ok");
  clock.advance(AGAIN_MOST * 2);
  assert.equal(reads.length, 3, "read once it lands, and no more");
});

test("a gap that comes after a failed read brings the one owed with it, at once", async () => {
  const { clock, reads, owed, settle } = heldGaps();
  owed.add({ from: 4, to: 9, rev: 2 });
  await settle("fail");
  owed.add({ from: 10, to: 12, rev: 5 });
  assert.deepEqual(reads.at(-1).gap, { from: 4, to: 12, rev: 5 });
  await settle("ok");
  clock.advance(AGAIN_MOST * 2);
  assert.equal(reads.length, 2, "the wait armed for the first is off");
});

test("a gap that cannot be read is tried ever more rarely, and as at first once one lands", async () => {
  const { clock, reads, owed, settle } = heldGaps();
  owed.add({ from: 4, to: 9, rev: 2 });
  for (const wait of [1, 2, 4, 8, 16, 30, 30]) {
    const was = reads.length;
    await settle("fail");
    clock.advance(wait * 1_000 - 1);
    assert.equal(reads.length, was, `not before ${wait} s`);
    clock.advance(1);
    assert.equal(reads.length, was + 1, `after ${wait} s`);
  }
  await settle("ok");
  owed.add({ from: 10, to: 12, rev: 5 });
  await settle("fail");
  clock.advance(AGAIN_FIRST);
  assert.deepEqual(reads.at(-1).gap, { from: 10, to: 12, rev: 5 });
});

test("everything read afresh leaves no gap owed, and one that comes after it is not lost to an older read", async () => {
  const { clock, reads, owed, settle } = heldGaps();
  owed.add({ from: 10, to: 9, rev: 5 });
  await settle("fail");
  owed.clear();
  clock.advance(AGAIN_MOST * 2);
  assert.equal(reads.length, 1, "none is made again");
  // Cleared with a read under way: its failure is nobody's, and the gap after it is read as it ends.
  owed.add({ from: 10, to: 9, rev: 5 });
  owed.clear();
  owed.add({ from: 20, to: 22, rev: 8 });
  assert.equal(reads.length, 2);
  await settle("fail");
  assert.deepEqual(reads.at(-1).gap, { from: 20, to: 22, rev: 8 });
  assert.equal(reads.length, 3);
});

const msg = (seq, more = {}) => ({ seq, body: `m${seq}`, revision: 0, ...more });

test("the feed never takes an older copy of a message over a newer one", () => {
  const feed = new Feed(28);
  feed.reset([msg(1), msg(2, { revision: 2, body: "edited twice" }), msg(3)], 50);
  // An older edit, from a frame queued before the read: left out.
  assert.equal(feed.upsert(msg(2, { revision: 1, body: "edited once" }), 60), "stale");
  assert.equal(feed.items[1].body, "edited twice");
  // The same edit read at an older revision of the hub (its reply count then): left out.
  assert.equal(feed.upsert(msg(3, { replies: 0 }), 40), "stale");
  assert.equal(feed.stale(msg(3), 40), true);
  // Newer: taken.
  assert.equal(feed.upsert(msg(3, { replies: 2 }), 70), "changed");
  assert.equal(feed.items[2].replies, 2);
  assert.equal(feed.revOf(3), 70);
  // Removed is for good: a copy that is not removed never puts it back, whatever its revision.
  assert.equal(feed.upsert(msg(1, { deleted: true, body: "" }), 80), "changed");
  assert.equal(feed.upsert(msg(1, { revision: 5, body: "back" }), 90), "stale");
  assert.equal(feed.items[0].deleted, true);
  // Not known (0): the edit decides.
  assert.equal(newer(msg(4, { revision: 1 }), 0, msg(4, { revision: 1 }), 99), true);
  assert.equal(newer(msg(4, { revision: 0 }), 0, msg(4, { revision: 1 }), 0), false);
});

test("the feed keeps the heights of rows it lets go, up to its bound, and nothing else of them", () => {
  const feed = new Feed(28, 150);
  const rows = Array.from({ length: 100 }, (_, i) => msg(i + 1));
  feed.reset(rows, 1);
  for (const m of rows) feed.measure(m.seq, 40);
  assert.equal(feed.measuredSize, 100);
  assert.equal(feed.estimate(), 40);
  // A reload of the same rows keeps them.
  feed.clear();
  feed.reset(rows, 2);
  assert.equal(feed.measuredSize, 100);
  assert.equal(feed.total(), 4000);
  // Trimmed either side: the rows and their revisions go, their heights stay
  // so they come back where they were drawn.
  assert.equal(feed.trim(80), 800);
  assert.equal(feed.trimNewest(60), 20);
  assert.equal([feed.first(), feed.last()].join(), "21,80");
  assert.equal(feed.revOf(10), 0);
  assert.equal(feed.measuredSize, 100);
  feed.reset(rows, 3);
  assert.equal(feed.total(), 4000, "a scope that comes back is drawn as it was measured");
  // A message removed from the board takes its height with it.
  feed.remove(21);
  assert.equal(feed.measuredSize, 99);
  assert.equal(feed.revOf(21), 0);
  // Past the bound, the heights of rows not held go first; the held stay.
  const more = Array.from({ length: 100 }, (_, i) => msg(i + 201));
  feed.reset(more, 4);
  for (const m of more) feed.measure(m.seq, 50);
  feed.reset(more, 5);
  assert.ok(feed.measuredSize <= 150, `${feed.measuredSize}`);
  assert.equal(feed.total(), 5000, "every held row keeps its height");
  // A message in the middle goes in its place.
  feed.reset([msg(1), msg(5)], 3);
  assert.equal(feed.upsert(msg(3), 4), "added");
  assert.deepEqual(feed.items.map((m) => m.seq), [1, 3, 5]);
});

// The wiki's pure parts: freshness by the record's rule, the cadence words, slugs, and refusals said without the
// record's names.
const wiki = await load("wiki/words");

test("the wiki: freshness, cadences, slugs, refusals in plain words", () => {
  const DAY = 86_400_000;
  const now = 100 * DAY;
  const at = (days, more = {}) => ({ verified_at: now - days * DAY, ...more });
  assert.equal(wiki.freshness(at(0), now), "fresh");
  assert.equal(wiki.freshness(at(7), now), "fresh", "a week to the millisecond is still fresh");
  assert.equal(wiki.freshness(at(8), now), "aging");
  assert.equal(wiki.freshness(at(15), now), "stale");
  assert.equal(wiki.freshness(at(0, { stale_reason: "moved" }), now), "stale");
  assert.equal(wiki.freshness(at(0, { stale_reason: "" }), now), "fresh");
  assert.equal(wiki.freshness(at(20, { needs_review: true, stale_reason: "x" }), now), "needs_review", "a touched path wins");
  assert.deepEqual(Object.values(wiki.FRESHNESS_WORDS), ["Fresh", "Aging", "Stale", "Needs review"]);
  assert.ok(wiki.wantsLook("stale") && wiki.wantsLook("needs_review") && !wiki.wantsLook("aging") && !wiki.wantsLook("fresh"));

  assert.deepEqual(wiki.CADENCES().map(([, w]) => w), ["Off", "Every 15 minutes", "Every hour", "Every 6 hours", "Every day", "Every week"]);
  assert.equal(wiki.cadenceOf(undefined), "off");
  assert.equal(wiki.cadenceOf("every_hour"), "off", "a cadence the record does not know is off");
  assert.equal(wiki.cadenceWords("every_6h"), "Every 6 hours");

  assert.equal(wiki.slugFrom("Testing and Offbox!"), "testing-and-offbox");
  assert.equal(wiki.slugFrom("  Café notes  "), "cafe-notes");
  assert.equal(wiki.slugFrom("x".repeat(80)).length, 64);
  assert.equal(wiki.slugFrom("v1.2 Spec."), "v1.2-spec");
  assert.equal(wiki.slugFrom("..Pill...link"), "pill.link");
  for (const ok of ["architecture", "a", "0-day", "testing-and-offbox", "pill.link", "v1.2", "pill.link/spec/relay-protocol", "a/b/c/d/e/f", "x".repeat(160)])
    assert.equal(wiki.slugProblem(ok), "", ok);
  for (const bad of ["", "-lead", "Upper", "with space", "under_score", "dot.", ".dot", "a..b", "trail-", "a/b/c/d/e/f/g", "x".repeat(161)])
    assert.notEqual(wiki.slugProblem(bad), "", bad);
  assert.equal(wiki.slugProblem("a/b/c/d/e/f/g"), "At most 5 folders deep");
  assert.equal(wiki.slugProblem("g", "a/b/c/d/e/f"), "At most 5 folders deep");

  assert.ok(wiki.matches({ title: "Environments", summary: "Dev and staging", body: "Deploys go out from main" }, "staging deploys"));
  assert.ok(!wiki.matches({ title: "Environments" }, "prod"));

  // A reason that names a command, a field or an id is said as the fallback.
  for (const r of ["`wiki.write` refused", "set expected_version", "page wk_01 is gone", "a \u00B7 b", "", null])
    assert.equal(wiki.plain(r, "Try again"), "Try again", String(r));
  assert.equal(wiki.plain("summary is longer than 120 characters", "Try again"), "Summary is longer than 120 characters");

  const names = { member: (id) => (id === "mem_1" ? "Sam" : ""), thread: (id) => (id === "thr_1" ? "Hive" : ""), routine: () => "" };
  assert.equal(wiki.whoWrote({ kind: "member", member: "mem_1" }, names), "Sam");
  assert.equal(wiki.whoWrote({ kind: "thread", thread: "thr_9" }, names), "An agent");
  assert.equal(wiki.whoWrote({ kind: "hub" }, names), "Hive");
  assert.equal(wiki.when("now"), "just now");
  assert.equal(wiki.when("2 d"), "2 d ago");
});

// Who may approve a waiting screen: only the member who made its pairing link (`device.approve_pairing`).
const { makerOf } = await load("settings/pairing");
test("only the member who made a pairing link may approve the screen that showed it", () => {
  const enrollments = [{ id: "enr_a", by: "mem_me" }, { id: "enr_b", by: "mem_sara" }, { id: "enr_old" }];
  const members = [{ id: "mem_me", name: "Rowan" }, { id: "mem_sara", name: "Sara" }];
  assert.deepEqual(makerOf({ enrollment: "enr_a" }, enrollments, "mem_me", members), { mine: true, name: "" });
  assert.deepEqual(makerOf({ enrollment: "enr_b" }, enrollments, "mem_me", members), { mine: false, name: "Sara" });
  assert.deepEqual(makerOf({ enrollment: "enr_b" }, enrollments, "mem_me", []), { mine: false, name: "" });
  // A link that names no maker, or a screen not welcomed yet: the hub decides.
  assert.deepEqual(makerOf({ enrollment: "enr_old" }, enrollments, "mem_me", members), { mine: true, name: "" });
  assert.deepEqual(makerOf({ enrollment: "enr_b" }, enrollments, "", members), { mine: true, name: "" });
});

// A hub refusal as a form says it (`useAct`): the hub's own words when they are plain, a fallback when they carry
// ids, command or field names, code or JSON; never the raw text.
test("hub refusals in plain words", async () => {
  const { plainWords } = await load("shell/refusals");
  assert.equal(plainWords("that name is taken.", "Not added"), "That name is taken");
  assert.equal(plainWords("", "Not added"), "Not added");
  assert.equal(plainWords("the host `gitlab.example` is not the address's", "Not saved"), "Not saved");
  assert.equal(plainWords("role.update: unknown field `at_once`", "Not saved"), "Not saved");
  assert.equal(plainWords("no thread thr_01JQ4ZK3G5M8N2P6R9S7T1V3W5", "Not sent"), "Not sent");
  assert.equal(plainWords('{"error":"bad"}', "Not sent"), "Not sent");
  assert.equal(plainWords("no answer from the hub: timed out", "Not sent"), "Couldn't reach your hub. Try again.");
  assert.equal(plainWords("x".repeat(300), "Not sent"), "Not sent");
});

test("a brief's hidden context goes after the instruction on Start, and nowhere when there is none", async () => {
  const { withBrief, splitBrief } = await load("thread/brief");
  const b = { kind: "New cloud sandbox plugin", subject: "", instruction: "Build a plugin for my provider.", facts: [] };
  const sent = withBrief("Go", { ...b, context: "The spec:\nRun pill-hub plugin test." });
  assert.ok(sent.endsWith("Build a plugin for my provider.\n\n<!-- pill:brief-context -->\nThe spec:\nRun pill-hub plugin test."), sent);
  const split = splitBrief(sent);
  assert.equal(split?.words, "Go");
  // The agent gets the context; the thread's folded brief never draws it.
  assert.equal(split?.head, "New cloud sandbox plugin");
  assert.equal(split?.body, "Build a plugin for my provider.");
  assert.doesNotMatch(split?.body ?? "", /spec|pill-hub|brief-context/);
  assert.equal(withBrief("Go", b), "Go\n\nBrief: New cloud sandbox plugin\nBuild a plugin for my provider.");
});

test("stripBriefContext: what may be drawn, and the unseen rest as it was sent", async () => {
  const { withBrief, stripBriefContext, CONTEXT_MARK } = await load("thread/brief");
  const b = { kind: "Deliverable", subject: "Plan", instruction: "Read it.", facts: [] };
  const full = withBrief("Go", { ...b, context: "- Deliverable: del_1" });
  const cut = stripBriefContext(full);
  assert.equal(cut.shown, "Go\n\nBrief: Deliverable, Plan\nRead it.");
  assert.equal(cut.tail, `\n\n${CONTEXT_MARK}\n- Deliverable: del_1`);
  assert.equal(cut.shown + cut.tail, full, "nothing lost");
  // No mark: all of it is shown, nothing kept back.
  assert.deepEqual(stripBriefContext("Just words."), { shown: "Just words.", tail: "" });
  const plain = withBrief("Go", b);
  assert.deepEqual(stripBriefContext(plain), { shown: plain, tail: "" });
});

// A briefed first message as the hub keeps it when it also carried files or references: the hub lists them after the
// whole text it was sent (`render_with`), so the list and block come after the brief's unseen context.
const ATT_ID = "att_01JD000000000000000000000A";
const ATTACHED = `Attached:\n- The picture \u201Ca.png\u201D (${ATT_ID}), image/png, goes with this message.\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, attachments: [{ id: ATT_ID, name: "a.png", mime: "image/png" }] })}\n\`\`\``;

test("splitAttached: the hub's list and block at the very end, as written; anything short of it is the words", async () => {
  const { splitAttached } = await load("attach/format");
  assert.deepEqual(splitAttached(`Go\n\n${ATTACHED}`), { text: "Go", block: ATTACHED });
  assert.deepEqual(splitAttached(ATTACHED), { text: "", block: ATTACHED }, "a message of files alone");
  assert.deepEqual(splitAttached("Just words."), { text: "Just words.", block: "" });
  // A block someone typed in the middle is their words.
  const typed = `${ATTACHED}\n\nmore`;
  assert.deepEqual(splitAttached(typed), { text: typed, block: "" });
});

test("stripBriefContext: what the hub listed after a brief's context stays drawn, the context alone kept back", async () => {
  const { withBrief, stripBriefContext, splitBrief, CONTEXT_MARK } = await load("thread/brief");
  const { readAttached } = await load("attach/format");
  const b = { kind: "Deliverable", subject: "Plan", instruction: "Read it.", facts: [], context: "- Deliverable: del_1" };
  const full = `${withBrief("Go", b)}\n\n${ATTACHED}`;
  const cut = stripBriefContext(full);
  assert.equal(cut.shown, `Go\n\nBrief: Deliverable, Plan\nRead it.\n\n${ATTACHED}`);
  assert.equal(cut.tail, `\n\n${CONTEXT_MARK}\n- Deliverable: del_1`, "the context alone, never the list");
  assert.doesNotMatch(cut.shown, /brief-context|del_1/);
  // The chips are read from what is drawn.
  assert.equal(readAttached(cut.shown)?.attachments[0]?.id, ATT_ID);
  // Folded: the chips go with the member's words, never into the brief, and nothing unseen anywhere.
  const split = splitBrief(full);
  assert.equal(split?.words, `Go\n\n${ATTACHED}`);
  assert.equal(readAttached(split?.words ?? "")?.words, "Go");
  assert.equal(readAttached(split?.words ?? "")?.attachments[0]?.id, ATT_ID);
  assert.equal(split?.head, "Deliverable, Plan");
  assert.equal(split?.body, "Read it.");
  // No words of the member's: the chips alone.
  assert.equal(splitBrief(`${withBrief("", b)}\n\n${ATTACHED}`)?.words, ATTACHED);
  // A brief with no context and files: the same fold.
  const bare = splitBrief(`${withBrief("Go", { ...b, context: "" })}\n\n${ATTACHED}`);
  assert.deepEqual([bare?.words, bare?.body], [`Go\n\n${ATTACHED}`, "Read it."]);
  // None listed: as before, the whole message is `shown + tail`.
  const plain = withBrief("Go", b);
  assert.equal(stripBriefContext(plain).shown + stripBriefContext(plain).tail, plain);
});

test("recallable: a briefed first message brought back from the queue never carries its brief or what goes unseen", async () => {
  const { recallable } = await load("thread/composerHistory");
  const { withBrief } = await load("thread/brief");
  const b = { kind: "Deliverable", subject: "Plan", instruction: "Read it.", facts: [], context: "- Deliverable: del_1" };
  // Queued or drawn as sent, no `brief` flag: the mark tells it.
  assert.equal(recallable(withBrief("Go", b)), "Go");
  assert.equal(recallable(`${withBrief("Go", b)}\n\n${ATTACHED}`), "Go");
  // A message of the member's that merely begins a paragraph "Brief: " stays theirs.
  assert.equal(recallable("Hi\n\nBrief: mine\nwords"), "Hi\n\nBrief: mine\nwords");
});

test("Set up Pill offers each installed harness once, never one the workspace has, and never the engine's test harness", async () => {
  const { installedHarnesses } = await load("home/installedHarnesses");
  const machines = [
    { name: "laptop", harnesses: [{ harness: "claude-code", installed: true }, { harness: "mock", installed: true }, { harness: "codex", installed: false }, { harness: "opencode", installed: true }] },
    { name: "studio", harnesses: [{ harness: "Claude Code", installed: true, signed_in: true }, { harness: "MOCK", installed: true }] },
    { name: "fresh" },
  ];
  assert.deepEqual(installedHarnesses(machines, () => false), [
    { harness: "Claude Code", signedIn: true },
    { harness: "opencode", signedIn: false },
  ]);
  assert.deepEqual(installedHarnesses(machines, (name) => name === "opencode"), [{ harness: "Claude Code", signedIn: true }]);
  assert.deepEqual(installedHarnesses([{ harnesses: [{ harness: "mock", installed: true, signed_in: true }] }], () => false), []);
  assert.deepEqual(installedHarnesses([], () => false), []);
});

test("Set up Pill offers only harnesses Pill supports: never one it does not ship, nor a tool read for its usage alone", async () => {
  const { installedHarnesses, known } = await load("home/installedHarnesses");
  // An older machine names every harness its engine knows, Hermes among them.
  const older = [
    {
      name: "laptop",
      harnesses: [
        { harness: "claude-code", installed: true },
        { harness: "devin", installed: true, signed_in: true },
        { harness: "hermes", installed: true },
        { harness: "cursor", installed: true },
        { harness: "grok", installed: true },
        { harness: "fx", installed: true },
        { harness: "antigravity", installed: true },
        { harness: "a-harness", installed: true },
        { harness: "hermes", installed: true, usage_only: true },
        { harness: "pi", installed: true, usage_only: true },
      ],
    },
  ];
  // By default, the harnesses Pill ships.
  assert.deepEqual(installedHarnesses(older, () => false), [
    { harness: "claude-code", signedIn: false },
    { harness: "antigravity", signedIn: false },
  ]);
  // The workspace's own (a member added `a-harness`), as the callers allow them: its rows by name as written anywhere,
  // and every harness Pill ships even before the workspace has a row for it.
  const rows = [{ name: "Claude Code", state: "available" }, { name: "A Harness", state: "added" }];
  const allowed = known(rows);
  assert.equal(allowed("a-harness"), true);
  assert.equal(allowed("claudecode"), true);
  assert.equal(allowed("antigravity"), true, "shipped, with no row yet");
  for (const name of ["devin", "hermes", "cursor", "grok", "fx", "b-harness", ""]) assert.equal(allowed(name), false, name);
  assert.equal(known([])("a-harness"), false, "a harness Pill does not ship needs the workspace's row");
  assert.equal(known([{ name: null }, {}])("opencode"), true);
  assert.deepEqual(installedHarnesses(older, () => false, allowed), [
    { harness: "claude-code", signedIn: false },
    { harness: "antigravity", signedIn: false },
    { harness: "a-harness", signedIn: false },
  ]);
  // Even allowed, the test harness and a tool read for its usage alone are never offered.
  assert.deepEqual(installedHarnesses([{ harnesses: [{ harness: "mock", installed: true }, { harness: "hermes", installed: true, usage_only: true }] }], () => false, () => true), []);
});

// The sprite is written by assets/brand/icon-system/tools/build.mjs: a rebuilt one must not drop the icons the
// screens use now (needs, plugins, More's Overview), or restore i-info, which nothing draws.
test("the sprite holds i-ask, i-wrench, i-overview and i-fault, and no i-info", () => {
  const svg = readFileSync(new URL("../src/design/sprite.svg", import.meta.url), "utf8");
  const symbol = (id) => svg.match(new RegExp(`<symbol id="${id}"[^>]*>([\\s\\S]*?)</symbol>`))?.[1] ?? null;
  for (const id of ["i-ask", "i-wrench", "i-overview", "i-fault"]) assert.ok(symbol(id), `${id} is in the sprite`);
  assert.equal(symbol("i-info"), null, "i-info is gone");
  const fault = symbol("i-fault");
  // A ring in the line, its body never filled at rest; only the mark's stem, the icon's one pill, is solid.
  assert.match(fault, /^<circle style="fill:var\(--ic-body,none\)"/, "i-fault's ring is a line");
  assert.equal((fault.match(/fill="currentColor"/g) ?? []).length, 1, "i-fault has one solid part");
});

// The Desk (thread/deskState.ts): where a thread's owner stands, and the one line beside it.
const { deskState, deskStatus } = await load("thread/deskState");
const { sandboxStatusIcon, sandboxStatusLine, sandboxStatusTitle } = await load("thread/sandboxStatus");

const work = (...items) => ({ kind: "work", key: "w1", items, from: 0, to: 0, open: true });
const turn = (live, ...blocks) => ({ live, blocks });
const BANNED = /[·—–]|\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,}\b|[{}[\]]|\bat \S+ \(/;

test("deskState: a new thread first, then the owner's clip, calm", () => {
  assert.equal(deskState("thinking", true), "new");
  assert.equal(deskState("approval", false), "needs");
  assert.equal(deskState("thinking", false), "thinking");
  assert.equal(deskState("tool", false), "tool");
  assert.equal(deskState("merged", false), "done");
  assert.equal(deskState("error", false), "error");
  for (const c of ["idle", "spawn", "post"]) assert.equal(deskState(c, false), "rest", c);
});

test("deskStatus: thinking shows the last line of the thought it is on, plainly", () => {
  const t = turn(true, work({ kind: "thought", text: "Reading the ledger.\n\n## **Next**: check the `bank file` — order\n" }));
  assert.equal(deskStatus("thinking", t), "Next: check the bank file, order");
  assert.equal(deskStatus("thinking", turn(true, work({ kind: "action", text: "Read x", state: "done" }))), "Thinking");
  assert.equal(deskStatus("thinking", turn(false, work({ kind: "thought", text: "old" }))), "Thinking");
  assert.equal(deskStatus("thinking", turn(true, work({ kind: "thought", text: "  \n - \n" }))), "Thinking");
  assert.equal(deskStatus("thinking", undefined), "Thinking");
});

test("deskStatus: a turn waiting on its cloud sandbox says what is done to it, after a lease wait and a live thought", () => {
  const on = (sandbox_status, more = {}) => ({ id: "thr_a", state: "running", sandbox_status, ...more });
  assert.equal(deskStatus("thinking", undefined, on("updating")), "Updating cloud sandbox");
  assert.equal(deskStatus("thinking", undefined, on("waking")), "Waking cloud sandbox");
  assert.equal(deskStatus("thinking", undefined, on("starting")), "Starting cloud sandbox");
  for (const odd of [undefined, null, "", "toString", { state: "waking" }]) assert.equal(deskStatus("thinking", undefined, on(odd)), "Thinking", JSON.stringify(odd));
  const lease_wait = { harness: "codex", kind: "quota", reason: "", since: 1, attempt: 1 };
  assert.equal(deskStatus("thinking", undefined, on("updating", { lease_wait })), "ChatGPT quota limit", "the lease wait first, as the live end");
  assert.equal(deskStatus("thinking", turn(true, work({ kind: "thought", text: "Reading the spec" })), on("updating")), "Reading the spec");
  assert.equal(deskStatus("tool", undefined, on("updating")), "Working");
});

test("a cloud sandbox being made ready: its words and its icon, one place for each", () => {
  assert.deepEqual(["starting", "waking", "updating", "odd", undefined].map((s) => [sandboxStatusTitle(s), sandboxStatusIcon(s)]), [
    ["Starting cloud sandbox", "i-cloud"],
    ["Waking cloud sandbox", "i-cloud"],
    ["Updating cloud sandbox", "i-dl"],
    ["", "i-cloud"],
    ["", "i-cloud"],
  ]);
  // The live end and the sidebar's tooltip say how long an update may take; the other two, and the Desk's line, do not.
  assert.deepEqual(["starting", "waking", "updating", "odd", undefined].map(sandboxStatusLine), ["Starting cloud sandbox", "Waking cloud sandbox", "Updating cloud sandbox. This may take a few minutes.", "", ""]);
  assert.doesNotMatch(sandboxStatusLine("updating"), BANNED);
});

test("deskStatus: a tool shows the action that runs, else Working", () => {
  assert.equal(deskStatus("tool", turn(true, work({ kind: "action", text: "Running go test ./payouts/...", state: "running" }))), "Running go test ./payouts/...");
  assert.equal(deskStatus("tool", turn(true, work({ kind: "action", text: "Read x", state: "done" }))), "Working");
  assert.equal(deskStatus("tool", undefined), "Working");
});

test("deskStatus: done, rest, needs and new", () => {
  assert.equal(deskStatus("done", undefined), "Done");
  for (const s of ["rest", "needs", "new"]) assert.equal(deskStatus(s, turn(true, work({ kind: "thought", text: "x" }))), "", s);
});

test("deskStatus: an error names what stopped in plain words, else Stopped", () => {
  const failed = (reason) => ({ last_turn: { how: "failed", reason } });
  assert.equal(deskStatus("error", undefined, failed("Second Laptop is offline.")), "Second Laptop is offline");
  assert.equal(deskStatus("error", undefined, { turn: "t1", quiet: { turn: "t1", nudged_at: 1, stuck_at: 2 } }), "Stuck");
  // Never raw JSON, ids or a stack: the plain fallback instead.
  for (const raw of ['{"code":500,"error":"boom"}', "turn thr_01JQ5ZK8M2N3P4Q5R6S7T8V9WX failed", "TypeError: x\n    at run (/app/a.js:1:2)", "serde_json::Error at line 1"]) {
    const said = deskStatus("error", undefined, failed(raw));
    assert.equal(said, "Stopped", raw);
  }
  // A timeout on its own machine is not the hub's reach.
  assert.equal(deskStatus("error", undefined, failed("The model timed out")), "Stopped");
  // No reason on the row: the action that failed last, if it ended the turn.
  assert.equal(deskStatus("error", turn(false, work({ kind: "action", text: "Ran the migration", state: "failed" })), { last_turn: { how: "failed" } }), "Ran the migration failed");
  assert.equal(deskStatus("error", turn(false, work({ kind: "action", text: "Read x", state: "done" })), { last_turn: { how: "failed" } }), "Stopped");
  assert.equal(deskStatus("error", undefined, failed("Couldn't run — the Isolated VM · is gone")), "Couldn't run, the Isolated VM, is gone");
  for (const r of ["Second Laptop is offline.", "x — y", "a · b"]) assert.doesNotMatch(deskStatus("error", undefined, failed(r)), BANNED, r);
  // A refusal quoting a name in backticks, as the hub words a switched-off sign-in or provider: said, the marks off.
  assert.equal(
    deskStatus("error", undefined, failed("Claude's sign-in `Claude Max` is switched off: turn it on in Settings → Harnesses, or choose an API provider")),
    "Claude's sign-in Claude Max is switched off: turn it on in Settings → Harnesses, or choose an API provider",
  );
  assert.equal(
    deskStatus("error", undefined, failed("Antigravity's broker account `pill-router-antigravity` is switched off: turn it on in Settings → Harnesses, or choose an API provider")),
    "Antigravity's broker account pill-router-antigravity is switched off: turn it on in Settings → Harnesses, or choose an API provider",
  );
  // What a span holds is read all the same: a command, a field or code in one is never shown.
  for (const raw of ["run `role.update` again", "set `at_once` first", "got `{\"a\":1}`"]) assert.equal(deskStatus("error", undefined, failed(raw)), "Stopped", raw);
});

// A note entry (thread/blocks.ts): pill.dev's own word at a turn's start, drawn as a note, never as the reply.
const { read: readBlocks } = await load("thread/blocks", SYNC_FRAMES);

test("blocks: a note opens the turn as a note, apart from the reply; an empty one is dropped", () => {
  const pieces = [
    { seq: 1, at: 1, block: 0, turn: { mark: "started", harness: "antigravity" } },
    { seq: 2, at: 2, block: 2, entry: { kind: "note", text: "The earlier session kept stalling, so this reply starts a new one" } },
    { seq: 3, at: 3, block: 3, entry: { kind: "note", text: "  " } },
    { seq: 4, at: 4, block: 4, entry: { kind: "text", text: "Here is the answer." } },
    { seq: 5, at: 5, block: 0, turn: { mark: "ended", outcome: "completed" } },
  ];
  const [turn] = readBlocks(pieces);
  assert.deepEqual(
    turn.blocks.map((b) => [b.kind, b.text]),
    [
      ["note", "The earlier session kept stalling, so this reply starts a new one"],
      ["text", "Here is the answer."],
    ],
  );
});

// A schedule's row in the board's Schedules tab (board/words.ts): where it posts, or nothing for a
// wake that posts nowhere (no lone `#`).
const { scheduleWhere, pathProblem, PATH_RULE } = await load("board/words", { "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));' });

test("schedules: a post names its channel; a wake that posts nowhere names none", () => {
  assert.equal(scheduleWhere({ path: "dev/hub", body: "standup" }), "#dev/hub");
  assert.equal(scheduleWhere({ path: "dev/hub", thread_seq: 12, wake_only: true }), "#dev/hub");
  assert.equal(scheduleWhere({ path: "", wake_only: true, body: "check CI" }), null);
  assert.equal(scheduleWhere({ wake_only: true }), null);
});

// B124: the New channel dialog says a level is too long, not that the path breaks the character rule,
// in the order the hub checks (board_path).
test("channel paths: a level over 32 characters is refused by its length", () => {
  const at = (n, c = "a") => c.repeat(n);
  assert.equal(pathProblem("dev/hub"), "");
  assert.equal(pathProblem(at(32)), "");
  assert.equal(pathProblem(`waves/b124-${at(27, "x")}`), "");
  assert.equal(pathProblem(`waves/b124-${at(29, "x")}`), "Each level is at most 32 characters, not 34");
  assert.equal(pathProblem(`dev/hub/ops/${at(33)}`), "Each level is at most 32 characters, not 33");
  for (const bad of ["Dev Billing!", "dev//hub", "-dev", "a/b/c/d/e", `dev hub ${at(30)}`, `waves/${at(20, "é")}`]) {
    assert.equal(pathProblem(bad), PATH_RULE(), bad);
  }
  assert.equal(pathProblem([at(32), at(32), at(32), at(32)].join("/")), "A path is at most 128 characters");
  // The whole length, then the levels, come before any level's length.
  assert.equal(pathProblem(`a/b/c/d/${at(33)}`), PATH_RULE());
  assert.equal(pathProblem(`${at(100)}/${at(30)}`), "A path is at most 128 characters");
  // Every level's characters come before any level's length: a long level ahead of a bad one is refused by the rule.
  assert.equal(pathProblem(`${at(33)}/dev hub`), PATH_RULE());
  assert.equal(pathProblem(`dev hub/${at(33)}`), PATH_RULE());
});

// Health's one fault in words (shell/Sidebar.tsx `fault`, waves/active #79272): a machine restarting into its update, or
// not back yet just after the hub started, is never the one it names. The function alone, off its source: the module
// draws the whole sidebar.
const { lineFault } = await load("shell/link");
const { lagWords } = await load("shell/lag");
const { placeState } = await load("settings/placesWords");
const { fault, faultEnd } = (() => {
  const side = readFileSync(new URL("../src/shell/Sidebar.tsx", import.meta.url), "utf8");
  const from = side.indexOf("/** What is wrong, in a few words beside the mark"), to = side.indexOf("/** The rollout of Pill to its machines under way now");
  assert.ok(from > 0 && to > from, "fault and what it reads stand together");
  const js = ts.transpileModule(asEnglish(side.slice(from, to)), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText.replace(/^export function /gm, "function ");
  const str = (v) => (typeof v === "string" ? v : "");
  return new Function("lineFault", "lagWords", "harnessName", "str", "placeState", "t", `${js}\nreturn { fault, faultEnd };`)(lineFault, lagWords, (n) => n, str, placeState, (key, given = {}) => englishWords().get(key).replace(/\{(\w+)\}/g, (_, k) => given[k]));
})();

test("health's fault names a machine that is offline, never one updating or reconnecting", () => {
  const hub = { kind: "hub", name: "hub", up: true };
  const updating = { kind: "node", name: "Laptop", up: false, updating: true, away_since: 5 };
  const reconnecting = { kind: "node", name: "Desk", up: false, reconnecting: true };
  const offline = { kind: "node", name: "Home server", up: false, away_since: 5 };
  const health = (well, places, more = {}) => ({ well, places: [hub, ...places], harnesses: [], recall: { known: true, state: "ok" }, ...more });
  const memory = { recall: { known: true, state: "error", answering: false } };

  assert.equal(fault(health(true, [updating])), "", "updating alone");
  assert.equal(fault(health(true, [reconnecting])), "", "reconnecting alone");
  for (const calm of [updating, reconnecting]) {
    assert.equal(fault(health(false, [calm], memory)), "Memory not answering", `${calm.name} beside Memory`);
    assert.equal(fault(health(false, [calm, offline])), "Home server offline", `${calm.name} beside one offline`);
    assert.equal(fault(health(false, [calm], { harnesses: [{ name: "codex", working: false }] })), "codex not working", `${calm.name} beside a harness`);
  }
  // An older hub says neither: a machine that is not up is offline, as before.
  assert.equal(fault(health(false, [{ kind: "node", name: "Laptop", up: false }])), "Laptop offline");
  // The line down says so before any row.
  assert.equal(fault(health(false, [offline]), "Offline"), "Hub offline");
  // What the phone's More never cuts: the words after a name, whatever the name itself says.
  assert.equal(faultEnd(fault(health(false, [offline]))), " offline");
  assert.equal(faultEnd(fault(health(false, [], { harnesses: [{ name: "codex", working: false }] }))), " not working");
  assert.equal(faultEnd("Goes offline often offline"), " offline");
  for (const whole of [fault(health(false, [], memory)), "Hub key changed", "Needs attention", ""]) assert.equal(faultEnd(whole), "", `${whole}: no name in it`);
});
