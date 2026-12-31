// In-thread Find (wiki engineering/in-thread-search, Wave F). The pure parts are compiled and run: matching as the hub
// matches (case and accents aside), the snippet's marks in Unicode scalar values, stepping newest first with the count
// from the thread's top, the linked threads grouped by how they are linked, a hit's turn and fold, the side region's
// `search` and where it stands. The wiring that needs a page is read from its source: every thread-like screen finds,
// the old loaded-only `.includes()` search is gone, `useThread` gives the jump, and the guardrails hold.

import { after, describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

const [m, side] = await loadMany(["thread/search/model", "thread/sidePanel"]);
const desk = await load("thread/deskState", { "../shell/refusals": "const plainWords = (r, f) => String(r || f);" });

const O = "thr_origin";
const hit = (over = {}) => ({
  thread_id: O,
  thread_title: "Origin",
  relation: "origin",
  seq: 10,
  last_seq: 10,
  block: 0,
  at: 1_000,
  speaker: "You",
  message_kind: "message",
  snippet: "the [thread_search] module",
  snippet_matches: [[5, 18]],
  match_count: 1,
  ...over,
});

describe("matching, as the hub matches", () => {
  test("case and accents aside, offsets in the drawn words", () => {
    assert.deepEqual(m.matchesIn("Café CAFE cafe", "cafe"), [
      [0, 4],
      [5, 9],
      [10, 14],
    ]);
    assert.deepEqual(m.matchesIn("Crème brûlée", "brulee"), [[6, 12]]);
    // A decomposed accent (e + combining acute) is one letter folded, and the match spans both code units.
    assert.deepEqual(m.matchesIn("café ok", "café"), [[0, 5]]);
  });
  test("code symbols and paths match as written", () => {
    assert.deepEqual(m.matchesIn("see src/thread/Thread.tsx and 0x4a2f", "4a2f"), [[32, 36]]);
    assert.deepEqual(m.matchesIn("thread_search(thread_search)", "thread_search"), [
      [0, 13],
      [14, 27],
    ]);
  });
  test("nothing for a blank query", () => {
    assert.deepEqual(m.matchesIn("anything", "   "), []);
    assert.equal(m.askable("  "), false);
    assert.equal(m.askable(" x "), true);
  });
  test("emoji and other astral letters keep the offsets in UTF-16", () => {
    const text = "🚀 launch 🚀 Launch";
    const got = m.matchesIn(text, "launch");
    assert.deepEqual(
      got.map(([a, b]) => text.slice(a, b)),
      ["launch", "Launch"],
    );
  });
});

describe("the snippet's marks are in Unicode scalar values, never UTF-16", () => {
  test("a plain snippet", () => {
    assert.deepEqual(m.snippetParts("the [thread_search] module", [[5, 18]]), [
      { text: "the ", mark: false },
      { text: "thread_search", mark: true },
      { text: " module", mark: false },
    ]);
  });
  test("emoji before a match do not shift it", () => {
    // `🚀` is one scalar value and two UTF-16 units: `[` is scalar 2, the match 3..9.
    const s = "🚀 [launch] now";
    assert.deepEqual(m.snippetParts(s, [[3, 9]]), [
      { text: "🚀 ", mark: false },
      { text: "launch", mark: true },
      { text: " now", mark: false },
    ]);
  });
  test("brackets the text holds itself stay text", () => {
    const s = "a[0] = [x]";
    assert.deepEqual(m.snippetParts(s, [[8, 9]]), [
      { text: "a[0] = ", mark: false },
      { text: "x", mark: true },
    ]);
  });
  test("no marks: the words as they are", () => {
    assert.deepEqual(m.snippetParts("plain", []), [{ text: "plain", mark: false }]);
  });
});

describe("stepping newest first, counted from the top", () => {
  const hits = [hit({ seq: 30, match_count: 2 }), hit({ seq: 20 }), hit({ seq: 5, thread_id: "thr_child", relation: "child" })];
  test("the origin's matches, each hit's last match first going up", () => {
    const occ = m.occurrencesOf(hits, O);
    assert.deepEqual(
      occ.map((o) => [o.hit.seq, o.k]),
      [
        [30, 1],
        [30, 0],
        [20, 0],
      ],
    );
  });
  test("↑ is older, ↓ newer, round the ends", () => {
    assert.equal(m.stepIndex(0, 3, true), 1);
    assert.equal(m.stepIndex(2, 3, true), 0);
    assert.equal(m.stepIndex(0, 3, false), 2);
    assert.equal(m.stepIndex(0, 0, true), 0);
  });
  test("3 / 18: counted from the newest, the way Find first steps", () => {
    assert.equal(m.countLabel({ at: 0, loaded: 18, total: 18, query: "x" }), "1 / 18");
    assert.equal(m.countLabel({ at: 2, loaded: 18, total: 18, query: "x" }), "3 / 18");
    assert.equal(m.countLabel({ at: null, loaded: 0, total: 0, query: "x" }), "0 / 0");
    assert.equal(m.countLabel({ at: null, loaded: 4, total: 4, query: "" }), "");
  });
  test("a whole not known says +, and the place never flips once it is known (Review 1 Minor)", () => {
    assert.equal(m.countLabel({ at: 2, loaded: 200, total: null, query: "x" }), "3 / 200+");
    assert.equal(m.countLabel({ at: null, loaded: 200, total: null, query: "x" }), "200+");
    assert.equal(m.countLabel({ at: 199, loaded: 200, total: null, query: "x" }), "200 / 200+");
    assert.equal(m.countLabel({ at: 199, loaded: 250, total: 250, query: "x" }), "200 / 250");
  });
  test("an entry said again is stepped where it is drawn now, by its last piece (Review 1 P2-2)", () => {
    // The hub walks entries by id: an ask shown again keeps its first seq (5) but stands at its last (40).
    const walked = [hit({ seq: 30, last_seq: 30 }), hit({ seq: 20, last_seq: 20 }), hit({ seq: 5, last_seq: 40 })];
    assert.deepEqual(
      m.occurrencesOf(walked, O).map((o) => o.hit.seq),
      [5, 30, 20],
    );
  });
  test("the origin's total: the hub's when exact, else what was read", () => {
    const page = (over = {}) => ({ hits, total_matches: 500, total_exact: true, has_more: true, scanned: false, ...over });
    assert.equal(m.originTotal(page(), O, false, 3), 500);
    assert.equal(m.originTotal(page({ total_exact: false }), O, false, 3), null);
    assert.equal(m.originTotal(page({ scanned: true }), O, false, 3), null);
    assert.equal(m.originTotal(page({ scanned: true, has_more: false }), O, false, 3), 3);
    // With linked threads the hub's total is every thread's: the origin's own once the page went past them.
    assert.equal(m.originTotal(page(), O, true, 3), 3);
    assert.equal(m.originTotal(page({ hits: hits.slice(0, 2) }), O, true, 3), null);
    assert.equal(m.originTotal(null, O, false, 0), null);
  });
  test("pages read on: a scanned page's counts add up, an indexed page's whole-query counts do not", () => {
    const pg = (over = {}) => ({ query: "q", origin: O, hits: [], total_matches: 0, other_versions_hits: 0, linked_thread_count: 0, has_more: true, ...over });
    // Scanned: the hub counts each page by itself, matches and earlier-edit hits alike (transcripts.rs scan).
    const scanned = m.mergePages(
      pg({ hits: hits.slice(0, 1), total_matches: 4, other_versions_hits: 2, scanned: true }),
      pg({ hits: hits.slice(1, 3), total_matches: 3, other_versions_hits: 5, scanned: true, has_more: false }),
    );
    assert.equal(scanned.total_matches, 7);
    assert.equal(scanned.other_versions_hits, 7);
    assert.equal(scanned.hits.length, 3);
    assert.equal(scanned.has_more, false, "the newer page's state stands");
    // Three scanned pages add up across every one.
    const third = m.mergePages(scanned, pg({ total_matches: 1, other_versions_hits: 1, scanned: true }));
    assert.equal(third.other_versions_hits, 8);
    assert.equal(third.total_matches, 8);
    // Indexed: every page carries the whole query's counts, so the larger stands and nothing doubles.
    const indexed = m.mergePages(pg({ hits: hits.slice(0, 1), total_matches: 9, other_versions_hits: 4 }), pg({ hits: hits.slice(1, 2), total_matches: 9, other_versions_hits: 4 }));
    assert.equal(indexed.total_matches, 9);
    assert.equal(indexed.other_versions_hits, 4);
    assert.equal(indexed.hits.length, 2);
  });
  test("an empty indexed page, then the scan it fell back to (`:unfound`): the scanned pages' counts add from zero (Step 3 Minor-1)", () => {
    const pg = (over = {}) => ({ query: "q", origin: O, hits: [], total_matches: 0, other_versions_hits: 0, linked_thread_count: 0, has_more: true, ...over });
    // The index's budget ended with nothing found yet: no counts, and `scanned` absent or false.
    for (const empty of [pg(), pg({ scanned: false })]) {
      const first = m.mergePages(empty, pg({ hits: hits.slice(0, 1), total_matches: 2, other_versions_hits: 1, scanned: true }));
      assert.equal(first.scanned, true, "the scan's state stands");
      assert.equal(first.total_matches, 2);
      assert.equal(first.other_versions_hits, 1);
      assert.equal(first.hits.length, 1);
      assert.equal(first.has_more, true);
      const last = m.mergePages(first, pg({ hits: hits.slice(1, 3), total_matches: 3, other_versions_hits: 2, scanned: true, has_more: false }));
      assert.equal(last.total_matches, 5);
      assert.equal(last.other_versions_hits, 3);
      assert.equal(last.hits.length, 3);
      assert.equal(last.has_more, false);
    }
  });
});

describe("an empty page with more to read is read on, and `Search more` offered (itm_01MACJ800R94CDE1BWEP7G51NC)", () => {
  const pg = (over = {}) => ({ hits: [], has_more: true, next_cursor: "c1", linked_thread_count: 0, ...over });
  const other = hit({ thread_id: "thr_other", relation: "child" });
  test("an index walk cut before any hit (`unfound`, `scanned` false or absent), as a scanned one", () => {
    for (const empty of [pg(), pg({ scanned: false }), pg({ scanned: undefined }), pg({ scanned: true })]) {
      for (const linked of [false, true]) {
        assert.equal(m.readsOn(empty, O, linked), true, `read on by itself: ${JSON.stringify(empty)} linked=${linked}`);
        assert.equal(m.searchesMore(empty, O, linked), true, `Search more: ${JSON.stringify(empty)} linked=${linked}`);
      }
    }
  });
  test("nothing more to read: neither", () => {
    for (const done of [pg({ has_more: false }), pg({ next_cursor: null }), pg({ next_cursor: undefined, scanned: true })]) {
      assert.equal(m.readsOn(done, O, true), false);
      assert.equal(m.searchesMore(done, O, true, true), false);
    }
    assert.equal(m.searchesMore(null, O, true, true), false);
  });
  test("an indexed page with hits is stepped past (its next page as Older passes its last), never read on nor `Search more`", () => {
    for (const hits of [[hit()], [hit(), other]]) {
      const p = pg({ hits, scanned: false, linked_thread_count: 1 });
      assert.equal(m.readsOn(p, O, false), false);
      assert.equal(m.searchesMore(p, O, false), false);
    }
  });
  test("a scanned page with hits is not read on, its `Search more` stays", () => {
    const p = pg({ hits: [hit()], scanned: true });
    assert.equal(m.readsOn(p, O, false), false);
    assert.equal(m.searchesMore(p, O, false), true);
  });
  test("linked threads behind a busy origin's own hits: read on and `Search more`, only with linked threads to read", () => {
    assert.equal(m.readsOn(pg({ hits: [hit()], linked_thread_count: 2 }), O, true), true);
    assert.equal(m.searchesMore(pg({ hits: [hit()] }), O, true), true);
    assert.equal(m.readsOn(pg({ hits: [hit()], linked_thread_count: 0 }), O, true), false, "no linked threads: no pages read for them");
    assert.equal(m.readsOn(pg({ hits: [hit(), other], linked_thread_count: 2 }), O, true), false, "a linked hit already in");
    assert.equal(m.searchesMore(pg({ hits: [hit(), other] }), O, true), false);
    assert.equal(m.readsOn(pg({ hits: [hit()], linked_thread_count: 2 }), O, false), false, "linked off");
  });
  test("a chat's own threads are its own, never linked threads: their hits leave linked ones still behind (#49262 Minor 4)", () => {
    const B = "thr_b";
    const own = new Set([O, B]);
    const mine = pg({ hits: [hit(), hit({ thread_id: B, relation: "stitched" })], linked_thread_count: 1 });
    assert.equal(m.readsOn(mine, own, true), true, "the chat's other thread's hit is no linked thread's");
    assert.equal(m.searchesMore(mine, own, true), true);
    assert.equal(m.readsOn(mine, O, true), false, "with the origin alone, the other thread reads as linked");
    const found = pg({ hits: [hit(), other], linked_thread_count: 1 });
    assert.equal(m.readsOn(found, own, true), false, "a linked hit already in");
    assert.equal(m.searchesMore(found, own, true), false);
  });
});

describe("a contact's chat: what it draws, its sends among them (Review 1 P1-2)", () => {
  const msg = (over) => hit({ thread_id: "thr_a", message_kind: "message", ...over });
  test("only the hits the chat draws, the client's own sends among them, newest first", () => {
    const hits = [msg({ seq: 9, at: 900 }), msg({ seq: 8, at: 800, message_kind: "text" }), msg({ seq: 7, at: 700, thread_id: "thr_elsewhere" })];
    const sends = [{ ...msg({ seq: 850, at: 850, message_kind: "sent" }), local: true }];
    const occ = m.chatOccurrences(hits, new Set(["thr_a"]), (h) => h.message_kind === "message", sends);
    assert.deepEqual(
      occ.map((o) => [o.hit.message_kind, o.hit.at]),
      [
        ["message", 900],
        ["sent", 850],
      ],
    );
  });
  test("stepping onto a send: its own line, by its time", () => {
    const sends = [{ ...msg({ seq: 1, at: 100, message_kind: "sent", match_count: 2 }), local: true }];
    const occ = m.chatOccurrences([], new Set(["thr_a"]), () => true, sends);
    assert.equal(occ.length, 2);
    assert.ok(occ.every((o) => o.hit.local && o.hit.at === 100));
  });
});

describe("a far step after a failed one waits for its own jump (Review 1 P2-5)", () => {
  test("an earlier jump's failure left on the window ends nothing", () => {
    // Asked, not yet seen: the window still says the last jump failed.
    assert.equal(m.jumpSettled({ jumpFailed: "no piece 2 in the thread" }, false, false), "waiting");
    // Seen asked: still on its way.
    assert.equal(m.jumpSettled({ jumping: 7, jumpFailed: "no piece 2 in the thread" }, false, true), "waiting");
    // This one ended without the pieces: failed. With them: held.
    assert.equal(m.jumpSettled({ jumpFailed: "offline" }, false, true), "failed");
    assert.equal(m.jumpSettled({ jumped: 7 }, true, true), "held");
    assert.equal(m.jumpSettled(undefined, false, true), "waiting");
  });
  test("a jump that fails at once (offline, an older hub) says so from the window drawn since, not after a wait (Review 2 Minor 2)", () => {
    // Never seen asked: the engine failed it before it began. The window drawn since carries its failure.
    assert.equal(m.jumpSettled({ jumpFailed: "offline" }, false, false, true), "failed");
    assert.equal(m.jumpSettled({ jumping: 5, jumpFailed: "offline" }, false, false, true), "waiting");
  });
});

describe("a run's steps open their drawers for words Find found in them (Review 2 P2-1r)", () => {
  const rows = [
    { key: "s1", kind: "thinking", text: "Short line first.\nThen a long thought that names the frobnicator twice." },
    { key: "s2", kind: "call", label: "Ran a command", input: { cmd: "ls" }, result: { text: "build/frobnicate.log\nok" } },
    { key: "s3", kind: "call", label: "Read a file", input: { path: "a.txt" }, result: { text: "nothing here" } },
  ];
  test("a word only in a closed step's tool output, or deep in a thought, opens that step", () => {
    assert.deepEqual([...m.foundSteps(rows, "frobnicat")].sort(), ["s1", "s2"]);
    assert.deepEqual([...m.foundSteps(rows, "FROBNICATE.LOG")], ["s2"]);
    assert.deepEqual([...m.foundSteps(rows, "a.txt")], ["s3"]);
  });
  test("nothing for no words", () => {
    assert.equal(m.foundSteps(rows, "  ").size, 0);
    assert.equal(m.foundSteps(rows, "absent").size, 0);
  });
  test("only the words a step draws: never its key, its kind or an id (Review 2b P2-new)", () => {
    const row = { key: "call-7f3a", kind: "call", callId: "toolu_01abc", subagentId: "sub_9", label: "Ran a command", input: { cmd: "make", id: "inp_1", nested: { deep: "deeper" } }, result: { text: "built", isError: false } };
    const w = m.stepWords(row);
    for (const shown of ["Ran a command", "make", "deeper", "built"]) assert.ok(w.includes(shown), shown);
    for (const hidden of ["call-7f3a", "toolu_01abc", "sub_9", "inp_1"]) assert.ok(!w.includes(hidden), hidden);
    assert.ok(!/\bcall\b/.test(w), "the kind is never words");
    // So no step matches its kind or its key.
    const steps = [row, { key: "think-1", kind: "thinking", text: "Weighing it." }];
    assert.equal(m.foundSteps(steps, "call").size, 0);
    assert.equal(m.foundSteps(steps, "thinking").size, 0);
    assert.equal(m.foundSteps(steps, "think-1").size, 0);
    assert.equal(m.foundSteps(steps, "toolu").size, 0);
    assert.deepEqual([...m.foundSteps(steps, "weighing")], ["think-1"]);
  });
  test("a window drawn since the ask is news only when the one asked from carried no failure (Review 2b M-a)", () => {
    const asked = { jumpFailed: "offline" };
    assert.equal(m.freshSince(asked, { jumpFailed: "offline" }), false);
    const clean = {};
    assert.equal(m.freshSince(clean, { jumpFailed: "offline" }), true);
    assert.equal(m.freshSince(clean, clean), false);
    assert.equal(m.freshSince(undefined, {}), true);
  });
});

describe("a hidden check-in the hub opened with Hive is never searched (Step 4d)", () => {
  test("only a hub thread marked hidden is left out, as the hub's is_hidden_hub", () => {
    assert.equal(m.searchableThread({ id: "thr_a", origin: { kind: "hub", hidden: true, why: "Hive check-in" } }), false);
    assert.equal(m.searchableThread({ id: "thr_b", origin: { kind: "hub", hidden: false } }), true);
    assert.equal(m.searchableThread({ id: "thr_c", origin: { kind: "hub" } }), true);
    assert.equal(m.searchableThread({ id: "thr_d", origin: { kind: "member", hidden: true } }), true);
    assert.equal(m.searchableThread({ id: "thr_e" }), true);
    assert.equal(m.searchableThread(undefined), true);
  });
  test("a task, a chat and a thread name only threads the hub lets the member search", () => {
    const task = code(read("outcome/Task.tsx"));
    assert.match(task, /claimRows\(\)\.filter\(searchableThread\)/, "a task's claim and past claims");
    const chat = code(read("chat/ChannelChat.tsx"));
    assert.match(chat, /threads\(\)\.filter\(searchableThread\)/, "a chat's stitched threads");
    assert.match(chat, /origin: \(\) => ids\(\)\[ids\(\)\.length - 1\] \?\? null/, "a chat's origin is the newest searchable");
    assert.match(code(read("thread/Thread.tsx")), /origin: \(\) => \(!parked\(\) && searchableThread\(row\(\)\) \? props\.id : null\)/, "a thread asks nothing of a hidden check-in");
  });
});

describe("the request", () => {
  test("only the switches on, the origin never in extra_threads, at most 50 more", () => {
    assert.deepEqual(m.findArgs(O, "q", m.NO_SWITCHES), { thread: O, query: "q", limit: 200 });
    const many = Array.from({ length: 60 }, (_, i) => `thr_${i}`);
    const a = m.findArgs(O, "q", { linked: true, tools: true, earlier: true }, [O, ...many, "thr_1"], "c1");
    assert.equal(a.include_linked, true);
    assert.equal(a.include_tools, true);
    assert.equal(a.include_earlier_versions, true);
    assert.equal(a.cursor, "c1");
    assert.equal(a.extra_threads.length, 50);
    assert.ok(!a.extra_threads.includes(O));
    assert.equal(m.findArgs(O, "x".repeat(600), m.NO_SWITCHES).query.length, 500);
  });
});

describe("linked threads, grouped as the Side Panel lists them", () => {
  const hits = [
    hit({ seq: 30 }),
    hit({ thread_id: "thr_p", thread_title: "Parent", relation: "parent" }),
    hit({ thread_id: "thr_c", thread_title: "Helper", relation: "child", match_count: 3 }),
    hit({ thread_id: "thr_s", thread_title: "Sibling", relation: "sibling" }),
    hit({ thread_id: "thr_h", thread_title: "Handoff", relation: "handoff" }),
    hit({ thread_id: "thr_old", thread_title: "Before", relation: "past_claim" }),
    hit({ thread_id: "thr_chat", thread_title: "Chat", relation: "stitched" }),
  ];
  test("This thread, Parent, Child / Helper, Handoff, Past thread, in that order", () => {
    const g = m.groupHits(hits, O);
    assert.deepEqual(
      g.map((x) => x.label),
      ["This thread", "Parent", "Child / Helper", "Handoff", "Past thread"],
    );
    assert.deepEqual(
      g.find((x) => x.id === "child").threads.map((t) => t.thread),
      ["thr_c", "thr_s"],
    );
    assert.equal(g.find((x) => x.id === "child").matches, 4);
    assert.deepEqual(
      g.find((x) => x.id === "past").threads.map((t) => t.thread),
      ["thr_old", "thr_chat"],
    );
  });
  test("Prev thread / Next thread step through the origin then each listed, round the ends", () => {
    const order = m.threadOrder(m.groupHits(hits, O), O);
    assert.equal(order[0], O);
    assert.equal(m.stepThread(order, O, true), "thr_p");
    assert.equal(m.stepThread(order, O, false), "thr_chat");
    assert.equal(m.stepThread([O], O, true), null);
  });
});

describe("the turn a hit is in, and the fold it hides in", () => {
  const turns = [
    { kind: "me", key: "m3", at: 100 },
    { kind: "ag", key: "t4", at: 110, end: 200, blocks: [{ kind: "text", key: "b77" }, { kind: "work", key: "w80", items: [{ key: "b81", seq: 9 }] }] },
    { kind: "bg", key: "bg1", at: 150 },
    { kind: "sys", key: "y12", at: 300 },
    { kind: "agent", key: "t14", at: 400 },
  ];
  test("a message by its own seq", () => {
    assert.equal(m.turnFor(turns, { seq: 3, last_seq: 3, block: 0, at: 100 }), 0);
    assert.equal(m.turnFor(turns, { seq: 12, last_seq: 12, block: 0, at: 300 }), 3);
    assert.equal(m.turnFor(turns, { seq: 14, last_seq: 14, block: 0, at: 400 }), 4);
  });
  test("words and work in an agent's turn by their block or seq", () => {
    assert.equal(m.turnFor(turns, { seq: 6, last_seq: 7, block: 77, at: 120 }), 1);
    assert.equal(m.turnFor(turns, { seq: 9, last_seq: 9, block: 0, at: 130 }), 1);
    assert.equal(m.turnFor(turns, { seq: 9, last_seq: 9, block: 81, at: 130 }), 1);
  });
  test("else by time, never a background line", () => {
    assert.equal(m.turnFor(turns, { seq: 50, last_seq: 50, block: 999, at: 160 }), 1);
    assert.equal(m.turnFor(turns, { seq: 50, last_seq: 50, block: 999, at: 350 }), 3);
    assert.equal(m.turnFor(turns, { seq: 1, last_seq: 1, block: 999, at: 5 }), -1);
  });
  test("a hub line opens; a run of work opens by its item", () => {
    assert.deepEqual(m.foldFor(turns[3], { seq: 12, last_seq: 12, block: 0 }), { kind: "sys", key: "y12" });
    assert.deepEqual(m.foldFor(turns[1], { seq: 9, last_seq: 9, block: 81 }), { kind: "work", key: "w80" });
    assert.equal(m.foldFor(turns[1], { seq: 6, last_seq: 7, block: 77 }), null);
    assert.equal(m.foldFor(turns[0], { seq: 3, last_seq: 3, block: 0 }), null);
  });
  test("the block of an agent's turn a hit is in, words or work: none for one found by its time, or in no agent's turn", () => {
    assert.equal(m.blockFor(turns[1], { seq: 9, last_seq: 9, block: 81 }).key, "w80");
    assert.equal(m.blockFor(turns[1], { seq: 9, last_seq: 9, block: 0 }).key, "w80");
    assert.equal(m.blockFor(turns[1], { seq: 6, last_seq: 7, block: 77 }).kind, "text");
    assert.equal(m.blockFor(turns[1], { seq: 50, last_seq: 50, block: 999 }), null);
    assert.equal(m.blockFor(turns[0], { seq: 3, last_seq: 3, block: 0 }), null);
    assert.equal(m.blockFor(undefined, { seq: 3, last_seq: 3, block: 0 }), null);
  });
  test("a sub-agent's card, which keeps its call's block under a key of its own: its turn, its block and its node", () => {
    const asked = { kind: "ag", key: "t60", at: 500, end: 600, blocks: [{ kind: "agent", key: "g90" }, { kind: "text", key: "b91" }] };
    const hit = { seq: 70, last_seq: 70, block: 90, at: 9_000 };
    assert.equal(m.turnFor([...turns, asked, { kind: "me", key: "m95", at: 8_000 }], hit), 5, "by its block, never the last turn before it in time");
    assert.deepEqual(m.blockFor(asked, hit), { kind: "agent", key: "g90" });
    assert.ok(m.hitSelectors(hit).includes('[data-mc-key="g90"]'));
    assert.equal(m.blockFor(asked, { ...hit, block: 9 }), null, "a whole key, never the start of one");
  });
  test("held pieces: by seq span (a joined piece's first) or block", () => {
    const pieces = [
      { seq: 20, first: 15, block: 5 },
      { seq: 30, block: 9 },
    ];
    assert.equal(m.loaded(pieces, { seq: 16, last_seq: 16, block: 0 }), true);
    assert.equal(m.loaded(pieces, { seq: 25, last_seq: 26, block: 9 }), true);
    assert.equal(m.loaded(pieces, { seq: 40, last_seq: 41, block: 0 }), false);
    assert.equal(m.loaded(pieces, { seq: 1, last_seq: 14, block: 0 }), false);
  });
  test("the narrowest node first", () => {
    assert.deepEqual(m.hitSelectors({ block: 7, seq: 3 }).slice(0, 1), ['[data-b="b7"]']);
    assert.deepEqual(m.hitSelectors({ block: 0, seq: 3 }), ['[data-seq="3"]']);
  });
});

describe("the key and the date", () => {
  test("⌘F on a Mac, Ctrl+F elsewhere: a Mac's Ctrl+F stays the field's own key (Review 1 Minor)", () => {
    const k = (over) => ({ key: "f", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...over });
    assert.equal(m.isFindKey(k({ metaKey: true }), true), true);
    assert.equal(m.isFindKey(k({ ctrlKey: true }), true), false);
    assert.equal(m.isFindKey(k({ ctrlKey: true, key: "F" }), false), true);
    assert.equal(m.isFindKey(k({ metaKey: true }), false), false);
    assert.equal(m.isFindKey(k({ metaKey: true, shiftKey: true }), true), false);
    assert.equal(m.isFindKey(k({ metaKey: true, key: "g" }), true), false);
    assert.equal(m.findKeyLabel(true), "⌘F");
    assert.equal(m.findKeyLabel(false), "Ctrl+F");
  });
  test("Viewing <date>: the year only when it is not this one", () => {
    const now = new Date(2026, 11, 17).getTime();
    assert.ok(!m.viewingDate(new Date(2026, 5, 3).getTime(), now).includes("2026"));
    assert.ok(m.viewingDate(new Date(2025, 5, 3).getTime(), now).includes("2025"));
    assert.equal(m.viewingDate(0, now), "");
  });
});

describe("Find in the thread's More menu (IMG_0658: the key ran into the word, and a phone showed it)", () => {
  const { isMobileViewport } = desk;
  test("the key is shown unless the screen is a phone's: `!mobile()`, never a bare `!coarse()` (an iPad keeps it)", () => {
    const src = code(read("thread/Thread.tsx"));
    const at = src.indexOf('<MenuItem class="mi" value="find">');
    assert.ok(at > 0, "Find's row in More");
    const row = src.slice(at, src.indexOf("</MenuItem>", at));
    assert.match(row, /<span>\{t\("thread\.menu\.find"\)\}<\/span>/);
    assert.match(row, /<Show when=\{!mobile\(\)\}>\s*<span class="mt num">\{findKeyLabel\(\)\}<\/span>\s*<\/Show>/);
    assert.doesNotMatch(row, /coarse\(\)|finger\(\)/);
    assert.match(src, /const mobile = \(\) => isMobileViewport\(\{ phone: phone\(\), coarse: finger\(\), screenW: screenAt\(\)\.w, screenH: screenAt\(\)\.h \}\)/);
    // The one place the label is drawn.
    assert.equal(src.split("findKeyLabel()").length - 1, 1);
  });
  test("a phone upright or on its side is mobile; an iPad (mini or not, either way up) and a desktop are not", () => {
    const v = (w, h, coarse, phone = false) => isMobileViewport({ phone, coarse, screenW: w, screenH: h });
    assert.equal(v(390, 844, true), true, "phone portrait");
    assert.equal(v(844, 390, true), true, "phone landscape");
    assert.equal(v(390, 844, true, true), true, "phone by width");
    assert.equal(v(744, 1133, true), false, "iPad mini portrait");
    assert.equal(v(834, 1194, true), false, "iPad portrait");
    assert.equal(v(1194, 834, true), false, "iPad landscape");
    assert.equal(v(1440, 900, false), false, "desktop");
  });
  test("an iPad's Safari (it says Macintosh) and an iPhone read as a Mac: ⌘F", () => {
    const was = Object.getOwnPropertyDescriptor(globalThis, "navigator");
    const as = (userAgent) => {
      Object.defineProperty(globalThis, "navigator", { value: { userAgent }, configurable: true });
      return m.onMac();
    };
    try {
      assert.equal(as("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15"), true);
      assert.equal(as("Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15"), true);
      assert.equal(as("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0 Safari/537.36"), false);
    } finally {
      if (was) Object.defineProperty(globalThis, "navigator", was);
      else delete globalThis.navigator;
    }
  });
  test("any menu row's trailing meta stands apart and quiet, as Snooze's times do; a file row keeps its own", () => {
    const css = read("design/app.css");
    const rule = (sel) => {
      const r = css.split("}").find((b) => b.split("{")[0].split(",").map((x) => x.trim()).includes(sel));
      assert.ok(r, `a rule for ${sel}`);
      return r.slice(r.indexOf("{") + 1);
    };
    assert.match(rule(".mi:not(.dlmi):has(>.mt)"), /justify-content:space-between/);
    assert.match(rule(".mi:not(.dlmi):has(>.mt)"), /gap:24px/);
    assert.match(rule(".mi.snzi"), /justify-content:space-between;gap:24px/);
    assert.match(rule(".mi:not(.dlmi)>.mt"), /color:var\(--text-2\)/);
    assert.match(rule(".mi:not(.dlmi)>.mt"), /flex:none/);
    assert.match(rule(".snzi .mt"), /color:var\(--text-2\)/);
  });
});

describe("the one side region", () => {
  test("a file first, then Find's linked results, then the lineage", () => {
    assert.equal(side.sideShows({ fileOpen: true, search: true, lineage: "beside" }), "file");
    assert.equal(side.sideShows({ fileOpen: false, search: true, lineage: "beside" }), "search");
    assert.equal(side.sideShows({ fileOpen: false, search: false, lineage: "over" }), "lineage");
    assert.equal(side.sideShows({ fileOpen: false, lineage: "closed" }), "none");
  });
  test("beside from 900px, over under it, a sheet on a phone", () => {
    assert.equal(side.searchMode(1200, false), "beside");
    assert.equal(side.searchMode(900, false), "beside");
    assert.equal(side.searchMode(899, false), "over");
    assert.equal(side.searchMode(1200, true), "sheet");
  });
});

describe("the wiring, read from source", () => {
  test("useThread gives the jump, its old callers untouched", () => {
    const s = code(read("sync.ts"));
    assert.match(s, /jumpTo: \(seq, n\) => watch\?\.jumpTo\(seq, n\)/);
    assert.match(s, /moreNewer: \(\) => watch\?\.moreNewer\(\)/);
    assert.match(s, /jumpToLatest: \(\) => watch\?\.jumpToLatest\(\)/);
    assert.match(s, /more: \(\) => watch\?\.more\(200\)/);
  });
  test("the hub is asked as `thread.find`", () => {
    assert.match(code(read("thread/search/useThreadSearch.ts")), /read<FindPage>\("thread\.find", args\)/);
  });
  test("every thread-like screen finds", () => {
    const thread = code(read("thread/Thread.tsx"));
    assert.equal((thread.match(/useThreadSearch\(/g) ?? []).length, 2, "ThreadPane and RunView");
    assert.match(thread, /<FindBar find=\{find\} \/>/);
    assert.match(thread, /<FindBar find=\{find\} what="run" linked=\{false\} tools=\{false\} \/>/);
    assert.match(thread, /<HistoricalJumpBanner detached=\{detached\(\)\}/);
    assert.match(thread, /<OriginReturnStrip find=\{find\} \/>/);
    assert.match(thread, /<SearchFrame host=\{layout\.host\}/);
    assert.match(thread, /class="txb" data-b=\{b\(\)\.key\}/);
    for (const f of ["outcome/Task.tsx", "chat/ChannelChat.tsx", "assistant/Approved.tsx"]) assert.match(code(read(f)), /useThreadSearch\(\{/, f);
    const task = code(read("outcome/Task.tsx"));
    assert.match(task, /extra: \(\) => pastClaimsOf\(i\(\)\)\.map\(\(c\) => c\.thread\)\.filter\(seen\)/, "only threads the device sees (P2-10)");
    assert.match(task, /scroller: \(\) => undefined/, "the task's own title is never painted (V-P1-3)");
    assert.match(task, /<Show when=\{claimThread\(\) && !find\.open\(\)\}>/, "no stray Find control under an open bar");
  });
  test("Step 4b: drawers, cover, overlay pick, same-thread leave, bars counted, linked reads gated", () => {
    const thread = code(read("thread/Thread.tsx"));
    assert.match(thread, /found=\{foundRows\(\)\.has\(r\(\)\.key\) \? foundFor\(\) : ""\}/, "each RunStep is told the words Find found in it, if any");
    assert.match(thread, /if \(on && !untrack\(open\)\) \{\s*byFind = true;\s*setOpen\(true\);\s*\} else if \(!on && byFind\) \{\s*byFind = false;\s*setOpen\(false\);/, "a found step opens its own drawer, and folds again once its words no longer match (Review 2b P2-new)");
    assert.match(thread, /const next = !open\(\);\s*byFind = false;/, "the reader's own press makes the drawer theirs");
    assert.match(thread, /m === "over" && layout\.host\(\) < COVER_UNDER \? "cover" : m/, "no room beside: the bar is covered, not crushed");
    assert.match(thread, /untrack\(status\)\?\.line !== "open"/, "no line: the jump fails at once");
    const css = read("thread/search/search.css");
    assert.match(css, /\.th\[data-tf-panel="cover"\]>\.tf-dock\{z-index:38\}/);
    const h = code(read("thread/search/useThreadSearch.ts"));
    assert.match(h, /if \(overlay\) host\.onLinked\?\.\(false\);/, "a pick puts an overlay away");
    assert.match(h, /untrack\(switches\)\.linked && host\.panelOpen && !host\.panelOpen\(\)\) return host\.onLinked\?\.\(true\)/, "Include linked brings put-away results back");
    assert.match(h, /next\.screen\.kind === "thread" && next\.screen\.id === s\.viewing\) return;/, "a move on the same thread keeps the session");
    assert.match(h, /if \(untrack\(\(\) => readsOn\(shown\(next, withLinked\), own\(o\), withLinked\)\) && scans\+\+ < AUTO_SCANS\) return ask\(next\.next_cursor!\);/, "pages read on by themselves, `AUTO_SCANS` at most, judged by what the screen draws");
    assert.match(h, /if \(p\.scanned && !scannedLast\) scans = 0;/, "the scan after an index walk has its own `AUTO_SCANS`");
    assert.match(code(read("thread/search/model.ts")), /return linked && page\.linked_thread_count > 0 && /, "no linked threads: no pages read for them");
    assert.match(code(read("thread/search/FindBar.tsx")), /const openBars = new WeakMap/, "bars sharing a screen are counted");
    assert.match(code(read("thread/search/FindBar.tsx")), /classList\.contains\("tf-run"\) \? "run" : "thread"/, "each bar says whose screen it is");
    assert.match(css, /\[data-tf-open~="thread"\]>\.msgs:not\(\.th-run-flow\)/, "the thread's bar pads the thread only (Review 2b M-b)");
    assert.match(css, /\[data-tf-open~="run"\]>\.msgs\.th-run-flow/, "the run's bar pads the run only");
    assert.match(h, /queried = setTimeout\(\(\) => alive && host\.onQuery\?\.\(q\), DEBOUNCE_MS\)/, "folds open once typing rests (Review 2b P2-new)");
  });
  test("a window jumped to never follows its foot", () => {
    const thread = code(read("thread/Thread.tsx"));
    assert.match(code(read("thread/follow.ts")), /const follows = \(\) => stuck && !pressed && !goingUp\(\) && !detached\(\) && !held\(\) && !gliding;/);
    assert.match(thread, /detached: \(\) => !!\(untrack\(window\) as Window \| undefined\)\?\.detached,/);
    assert.match(thread, /away=\{away\(\) && !detached\(\)\}/);
  });
  test("a list in place is grouped without `Include linked`, and pages past its first (Review 1 P1-1)", () => {
    const h = code(read("thread/search/useThreadSearch.ts"));
    assert.match(h, /host\.countAll \|\| \(switches\(\)\.linked && pageLinked\(\)\)/);
    assert.match(h, /const l = pageLinked\(\);\s*return searchesMore\(p && shown\(p, l\), own\(originId\(\)\), l, !!host\.countAll\);/, "judged as the page on screen was asked (#49262 Minor 4)");
    assert.equal(m.searchesMore({ hits: [hit()], has_more: true, next_cursor: "c", scanned: false }, O, false, true), true, "a task's list past its first page");
  });
  test("the chats find what they draw, on its own line, never the container (Review 1 P1-2, V-P1-2)", () => {
    const chat = code(read("chat/ChannelChat.tsx"));
    assert.match(chat, /keep: \(h\) => h\.message_kind === "message"/);
    assert.match(chat, /drawn: sends/);
    assert.match(chat, /locate: async \(h\) => lineOf\(h\)/);
    assert.match(chat, /<FindBar find=\{find\} what="chat" linked=\{false\} tools=\{false\} \/>/);
    assert.ok(chat.indexOf('<div class="cctr">') < chat.indexOf('<div class="tf-dock">'), "the bar floats over the transcript column");
    const a = code(read("assistant/Approved.tsx"));
    assert.match(a, /keep: \(h\) => h\.message_kind === "message"/);
    assert.match(a, /revealIn: scrolling/);
    assert.doesNotMatch(a, /return list \?\? null;/);
  });
  test("the contact's thread no longer filters only what it read", () => {
    const a = code(read("assistant/Approved.tsx"));
    assert.doesNotMatch(a, /\.toLowerCase\(\)\.includes\(needle\(\)\)/);
    assert.doesNotMatch(a, /class="afind"/);
  });
  test("guardrails: no mid-dot, no hue, no border with a shadow, no focus ring, scoped classes", () => {
    const css = read("thread/search/search.css").replace(/\/\*[\s\S]*?\*\//g, "");
    const tsx = ["FindBar", "HistoricalJumpBanner", "OriginReturnStrip", "SearchSidePanel"].map((n) => read(`thread/search/${n}.tsx`)).join("\n");
    assert.ok(!/·/.test(css + tsx), "no mid-dots");
    assert.ok(!/#[0-9a-f]{3,8}\b|rgb\(|hsl\(|orange/i.test(css), "tokens only, no hue");
    assert.ok(!/outline:\s*[1-9]|outline:\s*(solid|auto)|:focus-visible/.test(css), "no focus ring");
    for (const rule of css.split("}")) if (/box-shadow:var\(--u-shadow/.test(rule)) assert.ok(!/border:\s*1px|border-(top|bottom|left|right):\s*1px/.test(rule), `border and shadow: ${rule}`);
    for (const sel of css.match(/(^|\})\s*([^{}@]+)\{/g) ?? []) {
      const s = sel.replace(/^\}?\s*/, "").replace(/\{$/, "");
      if (s.startsWith("from") || s.startsWith("to")) continue;
      // Rules that only set Find's own custom property (`--tf-top`) on the root are scoped by their name.
      const body = css.slice(css.indexOf(s) + s.length).split("}")[0];
      if (/^\{\s*--tf-[a-z-]+:[^;]+;?\s*$/.test(body)) continue;
      assert.match(s, /tf-|pill-find|\.lnp\[data-mode="sheet"\]/, `unscoped: ${s}`);
    }
  });
});

// ------------------------------------------------------------------------------------------ the hook itself, run

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const HOOK_STUBS = {
  "solid-js": `import { createContext, createEffect, createMemo, createSignal, onCleanup, untrack, useContext } from ${JSON.stringify(SOLID)};`,
  "../../sync": "const read = (method, args) => globalThis.__findRead(method, args);",
  "./highlight": "const paint = () => {}, rangesIn = () => [], revealRange = () => {}, unpaint = () => {};",
  "../../shell/Announcer": "const announce = (text) => void globalThis.__announced.push(text);",
  "../../route": "const onLeave = () => () => {};",
};
const HOOK = await load("thread/search/useThreadSearch", HOOK_STUBS);
// The hook and the session every pane shares, compiled together: one `linked` signal seen by both.
const [PANE_HOOK, SESSION] = await loadMany(["thread/search/useThreadSearch", "thread/search/session"], HOOK_STUBS);

// No page here: frames are run by hand, and the bar's focus is never asked for (`show(false)`). What is set on
// `globalThis` for the hook is put back once its tests are done.
const frames = [];
const PATCHED = ["requestAnimationFrame", "cancelAnimationFrame", "HTMLElement", "__announced", "__findRead"];
const globalsBefore = new Map(PATCHED.map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
globalThis.requestAnimationFrame = (cb) => frames.push(cb);
globalThis.cancelAnimationFrame = () => {};
globalThis.HTMLElement ??= class {};
const restoreGlobals = () => {
  for (const [k, d] of globalsBefore) {
    if (d) Object.defineProperty(globalThis, k, d);
    else delete globalThis[k];
  }
};
// Once every test of the file is done: each suite that runs the hook below shares these.
after(restoreGlobals);
const frame = () => {
  for (const cb of frames.splice(0)) cb(0);
};
const later = () => new Promise((r) => setTimeout(r, 5));
const deferred = () => {
  let resolve;
  const promise = new Promise((r) => (resolve = r));
  return { promise, resolve };
};
const findPage = (hits, over = {}) => ({ query: "needle", origin: O, hits, total_matches: hits.length, total_exact: true, other_versions_hits: 0, linked_thread_count: 0, scanned: false, has_more: false, next_cursor: null, ...over });

/**
 * A thread's Find, run: the hub answers each `thread.find` with `answer(args)` (a page, or a promise of one), and every
 * `host.locate` waits on a promise the test settles. Each locate is kept with the `live` it was given.
 */
function mount(answer = () => findPage([hit({ seq: 30 })]), { hook = HOOK, thread = () => O, isLoaded = () => true, ...host } = {}) {
  frames.length = 0;
  globalThis.__announced = [];
  const asks = [];
  globalThis.__findRead = (method, args) => {
    asks.push(args);
    return Promise.resolve(answer(args));
  };
  const locates = [];
  let find;
  let dispose;
  solid.createRoot((d) => {
    dispose = d;
    find = hook.useThreadSearch({
      ...host,
      key: "t",
      thread,
      scroller: () => undefined,
      root: () => undefined,
      isLoaded,
      locate: (h, live) => {
        const d = deferred();
        locates.push({ hit: h, live, settle: d.resolve });
        return d.promise;
      },
    });
  });
  solid.flush();
  const peek = (f) => (solid.flush(), solid.untrack(f));
  /** Waits (the debounce, the hub's answer, the first step) until `cond` holds. */
  const until = async (cond, what) => {
    for (let i = 0; i < 400; i++) {
      solid.flush();
      if (cond()) return;
      await later();
    }
    assert.fail(`never: ${what}`);
  };
  /** Settles a locate and lets its step finish. */
  const settle = async (l, el) => {
    l.settle(el);
    await later();
    solid.flush();
  };
  return { find, asks, locates, peek, until, settle, announced: () => globalThis.__announced, dispose: () => (dispose(), solid.flush()) };
}

/** Find open on "needle", its first match being put on screen. */
async function locating(answer) {
  const f = mount(answer);
  f.find.show(false);
  f.find.setQuery("needle");
  await f.until(() => f.locates.length === 1, "the first match is put on screen");
  assert.equal(f.locates[0].live(), true, "the step is live while its match is put on screen");
  return f;
}

const STALE = (f) => {
  assert.notEqual(f.peek(f.find.count), "Can't open", "no stale Can't open");
  assert.ok(!f.announced().includes("Can't open this match"), "nothing said aloud for a step let go");
};

describe("a match still being put on screen is let go at once (find cancel in-flight locate)", () => {
  test("close() ends it: no Can't open after the bar is gone", async () => {
    const f = await locating();
    try {
      const l = f.locates[0];
      f.find.close();
      assert.equal(l.live(), false, "closing ends the step at once, before its locate settles");
      await f.settle(l, null);
      STALE(f);
      assert.equal(f.peek(f.find.at), null);
      assert.equal(f.peek(f.find.open), false);
    } finally {
      f.dispose();
    }
  });
  test("close() ends it even when its element turns up after", async () => {
    const f = await locating();
    try {
      const l = f.locates[0];
      f.find.close();
      assert.equal(l.live(), false);
      await f.settle(l, { isConnected: true });
      STALE(f);
      assert.equal(f.peek(f.find.at), null, "nothing stepped onto once closed");
    } finally {
      f.dispose();
    }
  });
  test("setQuery() ends it: the new words never inherit the old match's failure", async () => {
    const f = await locating();
    try {
      const l = f.locates[0];
      f.find.setQuery("other");
      assert.equal(l.live(), false, "typing again ends the step at once");
      await f.settle(l, null);
      STALE(f);
      f.find.setQuery("");
      assert.equal(f.locates.length, 1, "no locate for the stale step afterwards");
    } finally {
      f.dispose();
    }
  });
  for (const which of ["tools", "earlier"]) {
    test(`toggle("${which}") ends it: what is matched changed`, async () => {
      const f = await locating();
      try {
        const l = f.locates[0];
        f.find.toggle(which);
        assert.equal(l.live(), false, `${which} ends the step at once`);
        await f.settle(l, null);
        STALE(f);
      } finally {
        f.dispose();
      }
    });
  }
  test(`toggle("linked") keeps it: the page is the same, and its match still lands`, async () => {
    const f = await locating();
    try {
      const l = f.locates[0];
      f.find.toggle("linked");
      assert.equal(l.live(), true, "Include linked keeps the step");
      await f.settle(l, null);
      // A live step that could not be shown says so, as it always did: the cancel is not a blanket mute.
      assert.equal(f.peek(f.find.count), "Can't open");
      assert.ok(f.announced().includes("Can't open this match"));
    } finally {
      f.dispose();
    }
  });
  test("a step older past the page read waits for the next page, and another step meanwhile takes its place", async () => {
    const next = deferred();
    const f = await locating((args) => (args.cursor ? next.promise : findPage([hit({ seq: 30 })], { has_more: true, next_cursor: "c1", total_exact: false })));
    try {
      await f.settle(f.locates[0], { isConnected: true });
      assert.equal(f.peek(f.find.at), 0);
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1", "the next page is asked for");
      // Stepped again (newer) while it is read: that step is the reader's, the wait's is not taken.
      f.find.step(false);
      assert.equal(f.locates.length, 2);
      await f.settle(f.locates[1], { isConnected: true });
      next.resolve(findPage([hit({ seq: 10 })], { total_exact: false }));
      await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === 2, "the next page lands");
      for (let i = 0; i < 3; i++) frame();
      assert.equal(f.locates.length, 2, "no stale goTo(before) once the page is in");
      assert.equal(f.peek(f.find.at), 0, "still on the match the reader stepped onto");
    } finally {
      f.dispose();
    }
  });
  test("a step older past the page read is not taken once Find is closed and opened again on new words", async () => {
    const next = deferred();
    const f = await locating((args) => {
      if (args.cursor) return next.promise;
      if (args.query === "other") return findPage([hit({ seq: 40, last_seq: 40 }), hit({ seq: 35, last_seq: 35 })], { query: "other" });
      return findPage([hit({ seq: 30, last_seq: 30 })], { has_more: true, next_cursor: "c1", total_exact: false });
    });
    try {
      await f.settle(f.locates[0], { isConnected: true });
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1", "the next page is asked for, its wait queued for a frame");
      // Closed and opened again on new words while that page is read; the new words land with more matches than the
      // old page held, so a stale wait would step onto the new page's second match.
      f.find.close();
      // Reads lag writes until the flush: the bar is seen closed before it is opened again, as a press after a press is.
      solid.flush();
      f.find.show(false);
      f.find.setQuery("other");
      await f.until(() => f.locates.length === 2, "the new words step onto their first match");
      assert.equal(f.locates[1].hit.seq, 40);
      await f.settle(f.locates[1], { isConnected: true });
      assert.equal(f.peek(f.find.occurrences).length, 2);
      for (let i = 0; i < 3; i++) frame();
      next.resolve(findPage([hit({ seq: 10, last_seq: 10 })], { total_exact: false }));
      await later();
      for (let i = 0; i < 3; i++) frame();
      assert.equal(f.locates.length, 2, "no stale goTo(before) onto the new words' page");
      assert.equal(f.peek(f.find.at), 0, "still on the new words' first match");
      assert.equal(f.peek(f.find.page).hits.length, 2, "the old words' next page never lands on the new words");
    } finally {
      f.dispose();
    }
  });
  test("Older pressed again while the next page is read joins it: no wrap round to the newest (P2-1)", async () => {
    const next = deferred();
    const three = [hit({ seq: 30, last_seq: 30 }), hit({ seq: 20, last_seq: 20 }), hit({ seq: 15, last_seq: 15 })];
    const f = await locating((args) => (args.cursor ? next.promise : findPage(three, { has_more: true, next_cursor: "c1", total_exact: false })));
    try {
      await f.settle(f.locates[0], { isConnected: true });
      f.find.step(true);
      await f.settle(f.locates[1], { isConnected: true });
      f.find.step(true);
      await f.settle(f.locates[2], { isConnected: true });
      assert.equal(f.peek(f.find.at), 2, "on the oldest read");
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1");
      assert.ok(f.peek(f.find.busy), "the next page is on its way");
      await later();
      f.find.step(true);
      assert.equal(f.locates.length, 3, "the second press starts no step of its own");
      assert.equal(f.peek(f.find.at), 2, "never wrapped round to the newest");
      next.resolve(findPage([hit({ seq: 5, last_seq: 5 })], { total_exact: false }));
      await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === 4, "the next page lands");
      for (let i = 0; i < 3; i++) frame();
      assert.equal(f.locates.length, 4, "the wait steps onto the next page's first match");
      assert.equal(f.locates[3].hit.seq, 5);
      assert.equal(f.peek(f.find.at), 3);
    } finally {
      f.dispose();
    }
  });
  test("an answer still out for the old words never lands on the new ones (m1)", async () => {
    const needle = deferred();
    const f = mount((args) => (args.query === "needle" ? needle.promise : findPage([hit({ seq: 30, last_seq: 30 }), hit({ seq: 20, last_seq: 20 })], { query: "other" })));
    try {
      f.find.show(false);
      f.find.setQuery("needle");
      await f.until(() => f.asks.length === 1, "the hub is asked for the first words");
      f.find.setQuery("other");
      // Within the new words' debounce: the old words' answer comes in.
      needle.resolve(findPage([hit({ seq: 50, last_seq: 50 })]));
      await later();
      assert.equal(f.asks.length, 1, "still inside the debounce");
      assert.equal(f.peek(f.find.page), null, "the old words' page is not taken");
      assert.equal(f.locates.length, 0, "nor stepped onto");
      assert.equal(f.peek(f.find.busy), false);
      STALE(f);
      await f.until(() => f.locates.length === 1, "the new words are answered and stepped onto");
      assert.equal(f.asks[1].query, "other");
      assert.equal(f.locates[0].hit.seq, 30);
      await f.settle(f.locates[0], { isConnected: true });
      assert.equal(f.peek(f.find.page).hits.length, 2);
      assert.equal(f.peek(f.find.at), 0);
      assert.equal(f.peek(f.find.count), "1 / 2");
      STALE(f);
    } finally {
      f.dispose();
    }
  });
});

// ------------------------------------------------------------------------------------------ a session taken on a pane

const L = "thr_linked";
const linkedHit = (over) => hit({ thread_id: L, thread_title: "Linked", relation: "child", ...over });
/** The origin's page with `Include linked`'s hits: one match of its own, two in the linked thread. */
const mixed = () => findPage([hit({ seq: 30, last_seq: 30 }), linkedHit({ seq: 20, last_seq: 20 }), linkedHit({ seq: 12, last_seq: 12 })], { linked_thread_count: 1 });

/**
 * One pane, as the main canvas is: a linked match picked opens its thread in the same pane (the hook carries over as
 * its thread changes), and Return to origin opens the origin there again.
 */
function pane(answer, isLoaded) {
  const [thread, setThread] = solid.createSignal(O);
  return mount(answer, { hook: PANE_HOOK, thread, isLoaded, openThread: (id) => setThread(id), here: () => () => setThread(O) });
}

describe("a session's search taken on a pane replaces what it was stepping (m2, n2) and its Can't open (n3)", () => {
  after(() => SESSION.endLinked());
  test("a take lets go of a live locate at once, and its frame is skipped once a newer step comes", async () => {
    const f = pane(() => mixed());
    try {
      f.find.show(false);
      f.find.setQuery("needle");
      await f.until(() => f.locates.length === 1, "the origin's match is put on screen");
      const origin = f.locates[0];
      assert.equal(origin.hit.thread_id, O);
      assert.equal(origin.live(), true);
      // A linked match picked while the origin's is still being put on screen: the pane opens the linked thread, and
      // the session's search is taken there.
      f.find.openHit(f.peek(f.find.page).hits.find((h) => h.seq === 20));
      solid.flush();
      assert.equal(f.peek(f.find.preview), true, "the pane shows the linked thread, the search still the origin's");
      assert.equal(origin.live(), false, "the take ends the origin's step at once, before its locate settles");
      await f.settle(origin, null);
      STALE(f);
      // A step pressed before the take's frame runs: that step is the reader's, the take's queued step is not.
      f.find.step(true);
      assert.equal(f.locates.length, 2);
      const mine = f.locates[1];
      assert.equal(mine.hit.thread_id, L);
      assert.equal(mine.hit.seq, 12, "the older of the linked thread's matches");
      for (let i = 0; i < 3; i++) frame();
      assert.equal(f.locates.length, 2, "the take's frame starts no step of its own over the newer one");
      assert.equal(mine.live(), true, "the newer step stays live");
      await f.settle(mine, { isConnected: true });
      assert.equal(f.peek(f.find.at), 1, "still on the match the reader stepped onto, not the picked one");
      assert.equal(f.peek(f.find.count), "2 / 2");
    } finally {
      SESSION.endLinked();
      f.dispose();
    }
  });
  test("with no newer step, the take's frame steps onto the picked match", async () => {
    const f = pane(() => mixed());
    try {
      f.find.show(false);
      f.find.setQuery("needle");
      await f.until(() => f.locates.length === 1, "the origin's match is put on screen");
      await f.settle(f.locates[0], { isConnected: true });
      f.find.openHit(f.peek(f.find.page).hits.find((h) => h.seq === 12));
      solid.flush();
      assert.equal(f.locates.length, 1, "nothing stepped onto until the linked thread is drawn");
      frame();
      assert.equal(f.locates.length, 2, "the take's frame is not skipped when nothing came after it");
      assert.equal(f.locates[1].hit.seq, 12);
      assert.equal(f.locates[1].live(), true);
    } finally {
      SESSION.endLinked();
      f.dispose();
    }
  });
  test("a take from the origin's third match onto a linked thread's second: the picked match, never a fresh first step (#51343 M1)", async () => {
    // Three of the origin's own, then the linked thread's two: the origin's third match is a place the linked thread's
    // matches do not reach, so a match stood on still carried over from the origin would step the linked thread afresh.
    const three = () => findPage([hit({ seq: 50, last_seq: 50 }), hit({ seq: 40, last_seq: 40 }), hit({ seq: 30, last_seq: 30 }), linkedHit({ seq: 20, last_seq: 20 }), linkedHit({ seq: 12, last_seq: 12 })], { linked_thread_count: 1 });
    const f = pane(() => three());
    try {
      f.find.show(false);
      f.find.setQuery("needle");
      await f.until(() => f.locates.length === 1, "the origin's newest match is put on screen");
      await f.settle(f.locates[0], { isConnected: true });
      f.find.step(true);
      await f.settle(f.locates[1], { isConnected: true });
      f.find.step(true);
      await f.settle(f.locates[2], { isConnected: true });
      assert.equal(f.locates[2].hit.seq, 30, "on the origin's third match");
      // Its place only: the page holds the linked thread's hits with `Include linked` off, which the hub never answers,
      // so no count is read off it (#51794 Minor 3).
      assert.equal(f.peek(f.find.at), 2);
      f.find.openHit(f.peek(f.find.page).hits.find((h) => h.seq === 12));
      solid.flush();
      assert.equal(f.peek(f.find.preview), true, "the linked thread is looked at");
      assert.equal(f.locates.length, 3, "nothing stepped onto before the take's frame");
      frame();
      assert.equal(f.locates.length, 4, "the take's frame steps once");
      assert.equal(f.locates.at(-1).hit.seq, 12, "onto the picked match");
      assert.equal(f.locates.at(-1).live(), true);
      await f.settle(f.locates.at(-1), { isConnected: true });
      assert.equal(f.peek(f.find.at), 1);
      assert.equal(f.peek(f.find.count), "2 / 2");
      for (let i = 0; i < 3; i++) frame();
      assert.equal(f.locates.length, 4, "no step after it");
    } finally {
      SESSION.endLinked();
      f.dispose();
    }
  });
  test("Return to origin before its matches are drawn: no Can't open carried over from the linked thread's step (n3)", async () => {
    // The origin's own match is not drawn yet (far up an unread history): its first step steps onto nothing.
    const f = pane(() => mixed(), (h) => h.thread_id !== O);
    try {
      f.find.show(false);
      f.find.setQuery("needle");
      await f.until(() => f.peek(f.find.page) !== null, "the origin's page is in");
      await later();
      assert.equal(f.locates.length, 0, "nothing of the origin's drawn: nothing stepped onto");
      assert.equal(f.peek(f.find.at), null);
      f.find.openHit(f.peek(f.find.page).hits.find((h) => h.seq === 20));
      solid.flush();
      frame();
      assert.equal(f.locates.length, 1, "the picked linked match is put on screen");
      await f.settle(f.locates[0], null);
      assert.equal(f.peek(f.find.count), "Can't open", "the linked thread's match could not be shown");
      f.find.returnToOrigin();
      solid.flush();
      assert.equal(f.peek(f.find.preview), false, "back on the origin, the session ended");
      assert.equal(SESSION.linked(), null);
      assert.notEqual(f.peek(f.find.count), "Can't open", "the origin is never told a match of its own could not open");
      for (let i = 0; i < 3; i++) frame();
      assert.equal(f.locates.length, 1, "nothing of the origin's drawn yet: still nothing stepped onto");
      assert.equal(f.peek(f.find.at), null);
      assert.notEqual(f.peek(f.find.count), "Can't open", "nor once its first step has looked");
    } finally {
      SESSION.endLinked();
      f.dispose();
    }
  });
});

describe("plain Find on an index walk cut before any hit reads on to the scan (itm_01MACJ800R94CDE1BWEP7G51NC)", () => {
  /** Find open on "needle", once the hub has been asked `n` times and the last answer is in. */
  const searched = async (answer, n) => {
    const f = mount(answer);
    f.find.show(false);
    f.find.setQuery("needle");
    await f.until(() => f.asks.length >= n && !f.peek(f.find.busy) && !!f.peek(f.find.page), `${n} pages read`);
    // Nothing more asked once the last page is in.
    for (let i = 0; i < 4; i++) await later();
    return f;
  };
  for (const scanned of [false, undefined]) {
    test(`an empty \`unfound\` page (scanned: ${scanned}) is read on by itself, onto the scan's hit`, async () => {
      const f = await searched((args) => (args.cursor ? findPage([hit({ seq: 30 })], { scanned: true }) : findPage([], { scanned, has_more: true, next_cursor: "s0:99:unfound", total_exact: false })), 2);
      try {
        assert.deepEqual(
          f.asks.map((a) => a.cursor ?? null),
          [null, "s0:99:unfound"],
        );
        assert.equal(f.peek(f.find.page).scanned, true);
        assert.equal(f.peek(f.find.occurrences).length, 1, "the scan's hit is stepped through");
        assert.equal(f.peek(f.find.canSearchMore), false, "nothing more to read");
      } finally {
        f.dispose();
      }
    });
  }
  test("read on `AUTO_SCANS` pages at most, then `Search more` reads the next", async () => {
    let n = 0;
    const f = await searched(() => findPage([], { has_more: true, next_cursor: `c${++n}:unfound`, total_exact: false }), 5);
    try {
      assert.equal(f.asks.length, 5, "the first page and four more, never on and on");
      assert.equal(f.peek(f.find.canSearchMore), true, "`Search more` is left to the reader");
      f.find.searchMore();
      await f.until(() => f.asks.length === 6 && !f.peek(f.find.busy), "Search more reads one more page");
      assert.equal(f.asks.at(-1).cursor, "c5:unfound");
      for (let i = 0; i < 4; i++) await later();
      assert.equal(f.asks.length, 6, "a page asked for by the reader is not read on by itself");
      assert.equal(f.peek(f.find.canSearchMore), true);
    } finally {
      f.dispose();
    }
  });
  test("an indexed page with a hit is neither read on nor offers `Search more` (Older past it reads the next: above)", async () => {
    const f = await searched((args) => (args.cursor ? findPage([hit({ seq: 10 })]) : findPage([hit({ seq: 30 })], { has_more: true, next_cursor: "c1", total_exact: false })), 1);
    try {
      assert.equal(f.asks.length, 1);
      assert.equal(f.peek(f.find.canSearchMore), false);
    } finally {
      f.dispose();
    }
  });
});

describe("the index walk and the scan it falls back to each read on `AUTO_SCANS` pages (#47697 N-2)", () => {
  test("the first scanned page after index pages starts its own count: a long thread is scanned as far as a short one", async () => {
    // Three index pages cut before any hit, then the scan, never finding anything.
    const f = mount((args) => {
      const c = args.cursor ?? "";
      if (!c) return findPage([], { has_more: true, next_cursor: "i1", total_exact: false });
      if (c === "i1") return findPage([], { has_more: true, next_cursor: "i2", total_exact: false });
      if (c === "i2") return findPage([], { has_more: true, next_cursor: "i3:unfound", total_exact: false });
      const n = c === "i3:unfound" ? 0 : Number(c.slice(1));
      return findPage([], { scanned: true, has_more: true, next_cursor: `s${n + 1}`, total_exact: false });
    });
    try {
      f.find.show(false);
      f.find.setQuery("needle");
      await f.until(() => f.asks.length >= 8 && !f.peek(f.find.busy), "the index pages and the scan's own budget read");
      for (let i = 0; i < 4; i++) await later();
      assert.deepEqual(
        f.asks.map((a) => a.cursor ?? null),
        [null, "i1", "i2", "i3:unfound", "s1", "s2", "s3", "s4"],
        "three index pages, then the scan's first page and four more: never on and on",
      );
      assert.equal(f.peek(f.find.canSearchMore), true, "`Search more` is left to the reader");
      f.find.searchMore();
      await f.until(() => f.asks.length === 9 && !f.peek(f.find.busy), "Search more reads one more page");
      for (let i = 0; i < 4; i++) await later();
      assert.equal(f.asks.length, 9, "a scanned page after a scanned one starts no new count");
    } finally {
      f.dispose();
    }
  });
  test("a fresh query counts from the start again, the scan's count with it", async () => {
    let n = 0;
    const f = mount(() => findPage([], { scanned: true, has_more: true, next_cursor: `s${++n}`, total_exact: false }));
    try {
      f.find.show(false);
      f.find.setQuery("needle");
      await f.until(() => f.asks.length >= 5 && !f.peek(f.find.busy), "the first query's pages read");
      for (let i = 0; i < 4; i++) await later();
      assert.equal(f.asks.length, 5);
      f.find.setQuery("needles");
      await f.until(() => f.asks.length >= 10 && !f.peek(f.find.busy), "the new words' pages read");
      for (let i = 0; i < 4; i++) await later();
      assert.equal(f.asks.length, 10, "the new words read their first page and four more");
    } finally {
      f.dispose();
    }
  });
});

describe("a chat's Find counts what it draws: a page of hits it does not draw is nothing found yet (#47697 N-3)", () => {
  const said = (seq, over = {}) => hit({ seq, last_seq: seq, at: seq * 1_000, ...over });
  const event = (seq) => said(seq, { message_kind: "event" });
  /** The contact's chat (ChannelChat, Approved): its one thread stepped as a chat, only messages said on the channel. */
  const CHAT = { threads: () => [O], keep: (h) => h.message_kind === "message" };
  const opened = async (answer, host, n) => {
    const f = mount(answer, host);
    f.find.show(false);
    f.find.setQuery("needle");
    await f.until(() => f.asks.length >= n && !f.peek(f.find.busy) && !!f.peek(f.find.page), `${n} pages read`);
    for (let i = 0; i < 4; i++) await later();
    return f;
  };

  test("chatHits: only the hits the chat draws, of its own threads", () => {
    const keep = CHAT.keep;
    assert.deepEqual(
      m.chatHits([event(40), said(30), said(20, { thread_id: "thr_elsewhere" })], new Set([O]), keep).map((h) => h.seq),
      [30],
    );
    assert.deepEqual(m.chatHits([event(40)], new Set([O]), keep), []);
  });

  test("a page of only events with more to read is read on by itself, onto a later message", async () => {
    const answer = (args) => (args.cursor ? findPage([said(10)]) : findPage([event(40), event(35)], { has_more: true, next_cursor: "c1", total_exact: false }));
    const f = await opened(answer, CHAT, 2);
    try {
      assert.deepEqual(
        f.asks.map((a) => a.cursor ?? null),
        [null, "c1"],
      );
      assert.equal(f.peek(f.find.occurrences).length, 1, "the message is stepped through, never the events");
      assert.equal(f.peek(f.find.at), 0, "stepped onto it as the query is typed");
      assert.equal(f.locates[0].hit.seq, 10);
      assert.equal(f.peek(f.find.count), "1 / 1", "never `0+`");
      assert.equal(f.peek(f.find.canSearchMore), false, "nothing more to read");
    } finally {
      f.dispose();
    }
    // A thread's own Find draws every hit: the same first page is stepped through as it is, never read on.
    const t = await opened(answer, {}, 1);
    try {
      assert.equal(t.asks.length, 1, "a thread's Find is unchanged");
      assert.equal(t.peek(t.find.occurrences).length, 2);
      assert.equal(t.peek(t.find.canSearchMore), false);
    } finally {
      t.dispose();
    }
  });

  test("events page after page: read on `AUTO_SCANS` pages at most, then `Search more` (not stuck at `0+`)", async () => {
    let n = 0;
    const f = await opened(() => findPage([event(100 - n)], { has_more: true, next_cursor: `c${++n}`, total_exact: false }), CHAT, 5);
    try {
      assert.equal(f.asks.length, 5, "the first page and four more, never on and on");
      assert.equal(f.peek(f.find.occurrences).length, 0);
      assert.equal(f.peek(f.find.at), null);
      assert.equal(f.peek(f.find.canSearchMore), true, "`Search more` is left to the reader");
      f.find.searchMore();
      await f.until(() => f.asks.length === 6 && !f.peek(f.find.busy), "Search more reads one more page");
      assert.equal(f.asks.at(-1).cursor, "c5");
      for (let i = 0; i < 4; i++) await later();
      assert.equal(f.asks.length, 6, "a page asked for by the reader is not read on by itself");
      assert.equal(f.peek(f.find.canSearchMore), true);
    } finally {
      f.dispose();
    }
  });

  test("events before and among messages: the count and steps are the messages', Older reads on past the last", async () => {
    const next = deferred();
    const f = await opened((args) => (args.cursor ? next.promise : findPage([event(40), said(30), event(20)], { has_more: true, next_cursor: "c1", total_exact: false })), CHAT, 1);
    try {
      assert.equal(f.asks.length, 1, "a page with a message in it is not read on");
      assert.equal(f.peek(f.find.canSearchMore), false, "an indexed page with a message steps past it instead");
      assert.equal(f.peek(f.find.occurrences).length, 1);
      assert.equal(f.locates[0].hit.seq, 30, "the first step is the message, never the newer event");
      await f.settle(f.locates[0], { isConnected: true });
      assert.equal(f.peek(f.find.count), "1 / 1+");
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1", "Older past the last message reads the next page");
      next.resolve(findPage([event(15), said(10, { match_count: 2 })]));
      await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === 3, "the next page lands");
      for (let i = 0; i < 3; i++) frame();
      assert.equal(f.locates.length, 2);
      assert.equal(f.locates[1].hit.seq, 10, "on to the next message, past the event before it");
      await f.settle(f.locates[1], { isConnected: true });
      assert.equal(f.peek(f.find.count), "2 / 3", "its matches counted, never the events'");
      f.find.step(true);
      await f.settle(f.locates[2], { isConnected: true });
      assert.equal(f.peek(f.find.count), "3 / 3");
      f.find.step(true);
      await f.settle(f.locates[3], { isConnected: true });
      assert.equal(f.peek(f.find.count), "1 / 3", "round the end onto the newest message");
      assert.equal(f.locates[3].hit.seq, 30);
    } finally {
      f.dispose();
    }
  });

  // itm_01MAEAD1FKRKC60GJXY3E9TRCT (#48986 Note 3): the page an Older press reads may hold only events; merged with the
  // messages drawn before it, it is never read on by itself, so the press reads on until it draws something new.
  test("Older past the last message onto a page of only events reads on, onto the next message", async () => {
    const answer = (args) =>
      args.cursor === "c2"
        ? findPage([said(10)])
        : args.cursor === "c1"
          ? findPage([event(20), event(15)], { has_more: true, next_cursor: "c2", total_exact: false })
          : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false });
    const f = await opened(answer, CHAT, 1);
    try {
      await f.settle(f.locates[0], { isConnected: true });
      f.find.step(true);
      await f.until(() => {
        frame();
        return f.locates.length === 2;
      }, "one press steps onto the next message");
      assert.deepEqual(
        f.asks.map((a) => a.cursor ?? null),
        [null, "c1", "c2"],
        "the page of events is read on by the press itself",
      );
      assert.equal(f.locates[1].hit.seq, 10, "past the events, onto the message");
      await f.settle(f.locates[1], { isConnected: true });
      assert.equal(f.peek(f.find.count), "2 / 2");
    } finally {
      f.dispose();
    }
  });

  test("Older onto events page after page: `AUTO_SCANS` pages more at most, then the press rests on its match", async () => {
    let n = 0;
    const answer = (args) => (args.cursor ? findPage([event(90 - n)], { has_more: true, next_cursor: `c${++n + 1}`, total_exact: false }) : findPage([said(100)], { has_more: true, next_cursor: "c1", total_exact: false }));
    const f = await opened(answer, CHAT, 1);
    try {
      await f.settle(f.locates[0], { isConnected: true });
      f.find.step(true);
      for (let i = 0; i < 40; i++) {
        solid.flush();
        frame();
        await later();
      }
      assert.equal(f.asks.length, 6, "the first page, the press's own, and four more: never on and on");
      assert.equal(f.locates.length, 1, "nothing new drawn: no step taken");
      assert.equal(f.peek(f.find.at), 0, "still on the message");
      assert.equal(f.peek(f.find.busy), false);
    } finally {
      f.dispose();
    }
  });

  test("Older's page that fails is not read on", async () => {
    const answer = (args) => (args.cursor ? Promise.reject(new Error("offline")) : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false }));
    const f = await opened(answer, CHAT, 1);
    try {
      await f.settle(f.locates[0], { isConnected: true });
      f.find.step(true);
      for (let i = 0; i < 10; i++) {
        solid.flush();
        frame();
        await later();
      }
      assert.equal(f.asks.length, 2, "the failed page is asked once, never again by itself");
      assert.equal(f.peek(f.find.failed), "offline");
      assert.equal(f.locates.length, 1);
    } finally {
      f.dispose();
    }
  });

  // #48986 Note 1: were a chat to offer `Include linked`, a linked thread's hit is found, not hidden behind the origin's events.
  test("asked with linked threads, a chat's page of the origin's events and a linked hit is not read on", async () => {
    const linkedHit = said(25, { thread_id: "thr_linked", relation: "child", message_kind: "event" });
    const answer = (args) =>
      args.include_linked
        ? findPage([event(40), linkedHit], { has_more: true, next_cursor: "l1", total_exact: false, linked_thread_count: 1 })
        : findPage([said(50)], { has_more: false });
    const f = await opened(answer, CHAT, 1);
    try {
      f.find.toggle("linked");
      await f.until(() => f.asks.some((a) => a.include_linked) && !f.peek(f.find.busy), "asked with linked threads");
      for (let i = 0; i < 4; i++) await later();
      assert.equal(f.asks.filter((a) => a.include_linked).length, 1, "the linked hit is found: not read on");
      assert.equal(f.peek(f.find.canSearchMore), false, "nor `Search more` for linked threads already found");
    } finally {
      f.dispose();
    }
  });
});

// ------------------------------------------------------------------------------------------ #49262 residuals

describe("an Older press reads on alone: its own pages, outside a chat too, and a chat's sends never landed back on (#49262)", () => {
  const said = (seq, over = {}) => hit({ seq, last_seq: seq, at: seq * 1_000, ...over });
  /** Runs frames and lets pages land until `cond` holds, or `n` rounds pass. */
  const run = async (f, n = 40, cond = () => false) => {
    for (let i = 0; i < n && !cond(); i++) {
      solid.flush();
      frame();
      await later();
    }
  };
  const opened = async (answer, host = {}) => {
    const f = mount(answer, host);
    f.find.show(false);
    f.find.setQuery("needle");
    await f.until(() => f.locates.length === 1, "the first match is put on screen");
    await f.settle(f.locates[0], { isConnected: true });
    return f;
  };

  test("a thread's own Find with `Include linked`: Older onto a page of only linked hits reads on to the origin's next (Minor 2)", async () => {
    const answer = (args) =>
      args.cursor === "c2"
        ? findPage([said(10)])
        : args.cursor === "c1"
          ? findPage([linkedHit({ seq: 22, last_seq: 22 }), linkedHit({ seq: 18, last_seq: 18 })], { has_more: true, next_cursor: "c2", total_exact: false, linked_thread_count: 1 })
          : findPage([said(30), linkedHit({ seq: 25, last_seq: 25 })], { has_more: true, next_cursor: "c1", total_exact: false, linked_thread_count: 1 });
    const f = mount(answer);
    try {
      f.find.show(false);
      f.find.toggle("linked");
      f.find.setQuery("needle");
      await f.until(() => f.locates.length === 1, "the first match is put on screen");
      await f.settle(f.locates[0], { isConnected: true });
      assert.equal(f.asks.length, 1, "a page with a linked hit in it is not read on by itself");
      assert.ok(f.asks.every((a) => a.include_linked), "asked with linked threads");
      f.find.step(true);
      await run(f, 40, () => f.locates.length === 2);
      assert.deepEqual(
        f.asks.map((a) => a.cursor ?? null),
        [null, "c1", "c2"],
        "the page of only linked hits is read on by the press itself",
      );
      assert.equal(f.locates[1].hit.seq, 10, "onto the origin's next match");
      assert.equal(f.locates[1].hit.thread_id, O);
    } finally {
      f.dispose();
    }
  });

  test("a page of only earlier edits' hits, `N in earlier edits` off, is read on by the press too (Minor 2)", async () => {
    const answer = (args) =>
      args.cursor === "c2"
        ? findPage([said(10)])
        : args.cursor === "c1"
          ? findPage([said(20, { superseded: true })], { has_more: true, next_cursor: "c2", total_exact: false })
          : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false });
    const f = await opened(answer);
    try {
      f.find.step(true);
      await run(f, 40, () => f.locates.length === 2);
      assert.deepEqual(
        f.asks.map((a) => a.cursor ?? null),
        [null, "c1", "c2"],
      );
      assert.equal(f.locates[1].hit.seq, 10);
    } finally {
      f.dispose();
    }
  });

  test("Older pressed again after its page lands, before the press reads on: one press reads on, one step taken (Minor 1)", async () => {
    const answer = (args) =>
      args.cursor === "c3"
        ? findPage([said(5)])
        : args.cursor === "c2"
          ? findPage([said(15, { superseded: true })], { has_more: true, next_cursor: "c3", total_exact: false })
          : args.cursor === "c1"
            ? findPage([said(20, { superseded: true })], { has_more: true, next_cursor: "c2", total_exact: false })
            : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false });
    const f = await opened(answer);
    try {
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1");
      // The page lands (nothing older in it) before the press's next frame: a key held down presses again.
      await later();
      solid.flush();
      assert.equal(f.peek(f.find.busy), false, "the first press's page is in");
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c2", "the second press reads the next page itself");
      await run(f, 40, () => f.locates.length > 2);
      await run(f, 6);
      assert.deepEqual(
        f.asks.map((a) => a.cursor ?? null),
        [null, "c1", "c2", "c3"],
        "each page read once",
      );
      assert.equal(f.locates.length, 2, "one step onto the next match: the first press's loop ended with the second press");
      assert.equal(f.locates[1].hit.seq, 5);
      assert.equal(f.peek(f.find.at), 1);
    } finally {
      f.dispose();
    }
  });

  test("`Include linked` turned while an Older press reads on ends it: never read on from the fresh first page (Minor 3)", async () => {
    const pending = deferred();
    const answer = (args) =>
      args.include_linked
        ? args.cursor
          ? findPage([said(10)])
          : findPage([said(30), linkedHit({ seq: 25, last_seq: 25 })], { has_more: true, next_cursor: "l1", total_exact: false, linked_thread_count: 1 })
        : args.cursor
          ? pending.promise
          : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false });
    const f = await opened(answer);
    try {
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1", "the press asks the next page");
      f.find.toggle("linked");
      await run(f, 80, () => f.asks.some((a) => a.include_linked) && !f.peek(f.find.busy));
      await run(f, 10);
      assert.equal(f.asks.filter((a) => a.include_linked).length, 1, "the fresh first page only: the old press never reads on from it");
      assert.ok(!f.asks.some((a) => a.cursor === "l1"));
      assert.equal(f.locates.length, 1, "no step taken by the old press");
      assert.equal(f.peek(f.find.at), 0);
    } finally {
      f.dispose();
    }
  });

  describe("a contact's chat with its own sends drawn among the hub's hits (pre-existing)", () => {
    // A send the client found itself, older than the first page's message: the last match read until the hub's next.
    const send = { thread_id: "", thread_title: "", relation: "stitched", seq: 25_000, last_seq: 25_000, block: 0, at: 25_000, speaker: "", message_kind: "sent", snippet: "a needle", match_count: 1, local: true };
    const CHAT = { threads: () => [O], keep: (h) => h.message_kind === "message", drawn: () => [send] };
    const onSend = async (next) => {
      const f = await opened((args) => (args.cursor ? next : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false })), CHAT);
      f.find.step(true);
      await f.settle(f.locates[1], { isConnected: true });
      assert.equal(f.locates[1].hit.local, true, "on the send, the last match read");
      assert.equal(f.peek(f.find.at), 1);
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1");
      return f;
    };

    test("a hub hit newer than the send pressed on sorts before it: the press goes on past the send, never back onto it", async () => {
      const f = await onSend(findPage([said(27), said(10)]));
      try {
        await run(f, 40, () => f.locates.length === 3);
        assert.equal(f.locates.length, 3);
        assert.equal(f.locates[2].hit.seq, 10, "the next match older than the send");
        assert.equal(f.peek(f.find.at), 3);
        await f.settle(f.locates[2], { isConnected: true });
        assert.equal(f.peek(f.find.count), "4 / 4");
        // The hit newer than the send is the next Newer, in order.
        f.find.step(false);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.local, true, "Newer: back onto the send");
        f.find.step(false);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 27, "then the hub hit newer than it");
      } finally {
        f.dispose();
      }
    });

    test("nothing older read: the press rests on the send, counted at its place now", async () => {
      const f = await onSend(findPage([said(27)]));
      try {
        await run(f, 20);
        assert.equal(f.locates.length, 2, "no step back onto the send");
        assert.equal(f.peek(f.find.at), 2, "the send's place now, the newer hit before it");
        assert.equal(f.peek(f.find.count), "3 / 3");
      } finally {
        f.dispose();
      }
    });
  });

  // itm_01MAEVDXCD6PCGX76SEH1X19E1 (#50398 M1): `at` is a place among the matches, and the matches can be set anew
  // before it; it is found again by the match it stands on each time they change, not only inside an Older press.
  describe("`at` stays on its match as the matches change around it (#50398 M1)", () => {
    const sent = (at) => ({ thread_id: "", thread_title: "", relation: "stitched", seq: at, last_seq: at, block: 0, at, speaker: "", message_kind: "sent", snippet: "a needle", match_count: 1, local: true });
    const keep = (h) => h.message_kind === "message";
    /** On the chat's own send (`25_000`), the last match read, with the hub's next page `next` still to read. */
    const onSend = async (next) => {
      const f = await opened((args) => (args.cursor ? next : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false })), { threads: () => [O], keep, drawn: () => [sent(25_000)] });
      f.find.step(true);
      await f.settle(f.locates[1], { isConnected: true });
      assert.equal(f.locates[1].hit.local, true, "on the send");
      assert.equal(f.peek(f.find.at), 1);
      return f;
    };

    test("the place of a match among them is `indexOfOccurrence`, never another `placeOf` (#50398 M3)", () => {
      assert.equal(typeof m.indexOfOccurrence, "function");
      assert.equal(m.placeOf, undefined);
      const occ = m.occurrencesOf([hit({ seq: 30, last_seq: 30, match_count: 2 }), hit({ seq: 20, last_seq: 20 })], O);
      assert.equal(m.indexOfOccurrence(occ, { hit: hit({ seq: 30, last_seq: 30 }), k: 0 }), 1, "the same hit and match, by who it is");
      assert.equal(m.indexOfOccurrence(occ, { hit: hit({ seq: 20, last_seq: 20, local: true }), k: 0 }), -1, "a client's own send is not the hub's hit");
    });

    test("(a) `Search more` reads in a hub hit newer than the send stood on: `at` moves with the send", async () => {
      const f = await onSend(findPage([said(27), said(10)]));
      try {
        f.find.searchMore();
        assert.equal(f.asks.at(-1).cursor, "c1");
        await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === 4, "the page lands");
        assert.equal(f.peek(f.find.at), 2, "still the send, now behind the hit newer than it");
        assert.equal(f.peek(f.find.count), "3 / 4");
        assert.equal(f.locates.length, 2, "nothing stepped onto by the page itself");
        f.find.step(true);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 10, "Older: the match older than the send");
        f.find.step(false);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.local, true, "Newer: back onto the send");
        f.find.step(false);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 27, "then the hit newer than it");
      } finally {
        f.dispose();
      }
    });

    test("(b) a matching send drawn live sorts first: `at` stays on the hub's match stood on", async () => {
      const [sends, setSends] = solid.createSignal([]);
      const f = await opened(() => findPage([said(30), said(20)]), { threads: () => [O], keep, drawn: () => sends() });
      try {
        f.find.step(true);
        await f.settle(f.locates[1], { isConnected: true });
        assert.equal(f.locates[1].hit.seq, 20);
        assert.equal(f.peek(f.find.count), "2 / 2");
        setSends([sent(35_000)]);
        assert.equal(f.peek(f.find.occurrences).length, 3, "the send is drawn among the matches");
        assert.equal(f.peek(f.find.occurrences)[0].hit.local, true, "newest first");
        assert.equal(f.peek(f.find.at), 2, "still on the match stood on");
        assert.equal(f.peek(f.find.count), "3 / 3");
        f.find.step(false);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 30, "Newer: the next newer match, never the one stood on again");
      } finally {
        f.dispose();
      }
    });

    test("(c) Older pressed again after its page lands, before the press's frame: on past the send, never back onto it", async () => {
      const f = await onSend(findPage([said(27), said(10)]));
      try {
        f.find.step(true);
        assert.equal(f.asks.at(-1).cursor, "c1");
        // The page lands; a key held down presses again before the first press's frame reads it.
        await later();
        solid.flush();
        assert.equal(f.peek(f.find.busy), false, "the page is in");
        assert.equal(f.peek(f.find.at), 2, "`at` found the send again as the page landed");
        f.find.step(true);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 10, "the second press goes on past the send");
        await run(f, 10);
        assert.equal(f.locates.length, 3, "one step: the first press's frame takes none of its own");
        assert.equal(f.peek(f.find.at), 3);
        assert.equal(f.peek(f.find.count), "4 / 4");
      } finally {
        f.dispose();
      }
    });

    // itm_01MAF2GT7292CS0KVZDGHD86C6 (#51076 M1, M2): the match stood on gone from the matches as they change.
    /** On the oldest of three matches, the last of them read in by an Older press on the hub's second page. */
    const onLater = async (answer, host) => {
      const f = await opened(answer, host);
      f.find.step(true);
      assert.equal(f.asks.at(-1).cursor, "c1");
      await run(f, 40, () => f.locates.length === 2);
      await f.settle(f.locates[1], { isConnected: true });
      f.find.step(true);
      solid.flush();
      await f.settle(f.locates[2], { isConnected: true });
      assert.equal(f.locates[2].hit.seq, 10, "on the oldest match, read on the second page");
      assert.equal(f.peek(f.find.at), 2);
      return f;
    };
    /** The origin's first page, then its second: three matches in all. */
    const twoPages = (args) => (args.cursor === "c1" ? findPage([said(20), said(10)]) : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false }));

    test("(d) `Include linked` asks the first page again without the later page's match stood on: Find steps afresh, never `3 / 1+` (#51076 M1)", async () => {
      const answer = (args) =>
        args.include_linked ? findPage([said(30), linkedHit({ seq: 25, last_seq: 25 })], { has_more: true, next_cursor: "l1", total_exact: false, linked_thread_count: 1 }) : twoPages(args);
      const f = await onLater(answer);
      try {
        f.find.toggle("linked");
        await run(f, 80, () => f.asks.some((a) => a.include_linked) && !f.peek(f.find.busy));
        await run(f, 10);
        assert.equal(f.peek(f.find.occurrences).length, 1, "the fresh first page holds the origin's newest match only");
        assert.equal(f.peek(f.find.at), 0, "never past the matches there are");
        assert.match(f.peek(f.find.count), /^1 \//);
        assert.equal(f.locates.length, 4, "stepped afresh onto the newest, as a new answer is");
        assert.equal(f.locates[3].hit.seq, 30);
        assert.equal(f.locates[2].live(), false, "the match gone is let go");
        // Older from there reads the next page, never wraps round from a place that is not there.
        f.find.step(true);
        assert.equal(f.asks.at(-1).cursor, "l1");
      } finally {
        f.dispose();
      }
    });

    test("(e) the threads asked of change and their first page holds nothing: no place is left standing (#51076 M1)", async () => {
      const [extra, setExtra] = solid.createSignal([]);
      const f = await onLater((args) => (args.extra_threads ? findPage([]) : twoPages(args)), { extra });
      try {
        setExtra(["thr_newer"]);
        await run(f, 80, () => f.asks.some((a) => a.extra_threads) && !f.peek(f.find.busy));
        await run(f, 10);
        assert.equal(f.peek(f.find.occurrences).length, 0);
        assert.equal(f.peek(f.find.at), null, "nothing stood on");
        assert.equal(f.peek(f.find.count), "0 / 0");
        assert.equal(f.locates.length, 3, "nothing stepped onto");
      } finally {
        f.dispose();
      }
    });

    test("(e2) the same with the oldest match's jump still out: it is let go, never `Can't open` over `0 / 0` (#51343 M2)", async () => {
      const [extra, setExtra] = solid.createSignal([]);
      const f = await opened((args) => (args.extra_threads ? findPage([]) : twoPages(args)), { extra });
      try {
        f.find.step(true);
        assert.equal(f.asks.at(-1).cursor, "c1");
        await run(f, 40, () => f.locates.length === 2);
        await f.settle(f.locates[1], { isConnected: true });
        f.find.step(true);
        solid.flush();
        const out = f.locates[2];
        assert.equal(out.hit.seq, 10, "the oldest match, its jump not settled");
        assert.equal(out.live(), true);
        setExtra(["thr_newer"]);
        await run(f, 80, () => f.asks.some((a) => a.extra_threads) && !f.peek(f.find.busy));
        await run(f, 10);
        assert.equal(f.peek(f.find.occurrences).length, 0, "the empty first page landed");
        assert.equal(out.live(), false, "the jump still out is let go with its match");
        await f.settle(out, null);
        await run(f, 5);
        assert.equal(f.peek(f.find.at), null, "nothing stood on");
        assert.equal(f.peek(f.find.count), "0 / 0", "never `Can't open`");
        STALE(f);
        assert.equal(f.locates.length, 3, "nothing stepped onto");
      } finally {
        f.dispose();
      }
    });

    test("(f) a send stood on, the last match, no longer drawn: Find steps afresh, never `2 / 1` (#51076 M1)", async () => {
      const [sends, setSends] = solid.createSignal([sent(25_000)]);
      const f = await opened(() => findPage([said(30)]), { threads: () => [O], keep, drawn: () => sends() });
      try {
        f.find.step(true);
        await f.settle(f.locates[1], { isConnected: true });
        assert.equal(f.locates[1].hit.local, true, "on the send, the oldest");
        assert.equal(f.peek(f.find.at), 1);
        setSends([]);
        assert.equal(f.peek(f.find.at), 0);
        assert.equal(f.peek(f.find.count), "1 / 1");
        assert.equal(f.locates.at(-1).hit.seq, 30, "stepped onto the newest");
      } finally {
        f.dispose();
      }
    });

    test("(g) the match stood on gone with others still at and past its place: `at` keeps its place, no step taken, Older steps onto the match moved up into it (#51076 M2, #51343 M3)", async () => {
      const [sends, setSends] = solid.createSignal([sent(35_000)]);
      const f = await opened(() => findPage([said(30), said(20)]), { threads: () => [O], keep, drawn: () => sends() });
      try {
        assert.equal(f.locates[0].hit.local, true, "on the send, the newest");
        assert.equal(f.peek(f.find.at), 0);
        setSends([]);
        assert.equal(f.peek(f.find.occurrences).length, 2);
        assert.equal(f.peek(f.find.at), 0, "its place kept");
        assert.equal(f.peek(f.find.count), "1 / 2");
        assert.equal(f.locates.length, 1, "nothing stepped onto by itself");
        f.find.step(true);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 30, "Older: the match older than the send gone, moved up into its place, never stepped past");
        await f.settle(f.locates.at(-1), { isConnected: true });
        assert.equal(f.peek(f.find.count), "1 / 2");
        f.find.step(true);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 20, "then on as ever");
        await f.settle(f.locates.at(-1), { isConnected: true });
        assert.equal(f.peek(f.find.count), "2 / 2");
      } finally {
        f.dispose();
      }
    });

    test("(h) the match stood on gone between two: Newer steps onto the one before its place, as ever (#51343 M3)", async () => {
      const [sends, setSends] = solid.createSignal([sent(25_000)]);
      const f = await opened(() => findPage([said(30), said(20), said(10)]), { threads: () => [O], keep, drawn: () => sends() });
      try {
        f.find.step(true);
        await f.settle(f.locates[1], { isConnected: true });
        assert.equal(f.locates[1].hit.local, true, "on the send, between 30 and 20");
        setSends([]);
        assert.equal(f.peek(f.find.at), 1, "its place kept");
        assert.equal(f.peek(f.find.count), "2 / 3");
        f.find.step(false);
        solid.flush();
        assert.equal(f.locates.at(-1).hit.seq, 30, "Newer: the match newer than the send gone");
        await f.settle(f.locates.at(-1), { isConnected: true });
        assert.equal(f.peek(f.find.count), "1 / 3");
      } finally {
        f.dispose();
      }
    });

    test("(i) gone with its place now the last read and more to read: Older steps onto the match there, nothing read on first (#51343 M3)", async () => {
      const [sends, setSends] = solid.createSignal([sent(25_000)]);
      const f = await opened((args) => (args.cursor ? findPage([said(10)]) : findPage([said(30), said(20)], { has_more: true, next_cursor: "c1", total_exact: false })), {
        threads: () => [O],
        keep,
        drawn: () => sends(),
      });
      try {
        f.find.step(true);
        await f.settle(f.locates[1], { isConnected: true });
        assert.equal(f.locates[1].hit.local, true, "on the send, between 30 and 20");
        setSends([]);
        assert.equal(f.peek(f.find.at), 1, "its place kept: now the last read");
        f.find.step(true);
        solid.flush();
        assert.ok(!f.asks.some((a) => a.cursor === "c1"), "nothing read on: a match older than the send is read already");
        assert.equal(f.locates.at(-1).hit.seq, 20, "Older: the match moved up into the send's place");
        await f.settle(f.locates.at(-1), { isConnected: true });
        assert.equal(f.peek(f.find.count), "2 / 2+");
        // From a match still there, past the last read: the next page, as ever.
        f.find.step(true);
        assert.equal(f.asks.at(-1).cursor, "c1");
        await run(f, 40, () => f.locates.at(-1).hit.seq === 10);
        assert.equal(f.locates.at(-1).hit.seq, 10);
      } finally {
        f.dispose();
      }
    });

    test("(j) gone as an Older press's page lands, before its frame: the press steps onto the match moved up into its place (#51343 M3)", async () => {
      const [sends, setSends] = solid.createSignal([sent(25_000)]);
      const f = await opened((args) => (args.cursor ? findPage([said(20), said(10)]) : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false })), {
        threads: () => [O],
        keep,
        drawn: () => sends(),
      });
      try {
        f.find.step(true);
        await f.settle(f.locates[1], { isConnected: true });
        assert.equal(f.locates[1].hit.local, true, "on the send, the last match read");
        f.find.step(true);
        assert.equal(f.asks.at(-1).cursor, "c1");
        await later();
        solid.flush();
        assert.equal(f.peek(f.find.busy), false, "the page is in");
        assert.equal(f.peek(f.find.at), 1, "still the send");
        setSends([]);
        assert.equal(f.peek(f.find.at), 1, "its place kept, the page's matches past it");
        await run(f, 10);
        assert.equal(f.locates.length, 3, "the press steps once");
        assert.equal(f.locates.at(-1).hit.seq, 20, "onto the match moved up into the send's place, never past it");
      } finally {
        f.dispose();
      }
    });

    // itm_01MAF9MM559RV8G5KG3YYD3PKT (#51794 M1, M2): the match stood on gone, and a match newer than it set before its
    // place. A chat's sends are read off the screen as the matches are worked out (`ChannelChat`'s `drawn` reads what is
    // drawn, no signal), so a send gone and a page landed come in one change, never one after the other as in (j).
    describe("gone with a newer match set before its place: it stands where it would be now (#51794 M1)", () => {
      test("its place among them, by the order they are stepped in: the newest's 0, the oldest's past the last (#51794 M2)", () => {
        const many = (seq, over = {}) => hit({ seq, last_seq: seq, at: seq * 1_000, ...over });
        // A thread's own Find: by where each is drawn (`last_seq`), each hit's last match first.
        const own = m.occurrencesOf([many(50), many(40, { match_count: 3 }), many(30, { last_seq: 45 }), many(20, { match_count: 2 }), many(10)], O);
        // A chat: by when said, its own sends among the hub's, one at the very time and seq of a hub hit.
        const tie = { ...sent(30_000), seq: 30 };
        const chat = m.chatOccurrences([many(50), many(40, { match_count: 2 }), many(30), many(20, { thread_id: "thr_b" }), many(20)], new Set([O, "thr_b"]), () => true, [sent(45_000), tie, sent(5_000)]);
        for (const [occ, isChat] of [
          [own, false],
          [chat, true],
        ]) {
          const order = m.occurrenceOrder(isChat);
          for (let i = 1; i < occ.length; i++) assert.ok(order(occ[i - 1], occ[i]) < 0, `stepped in their own order (${isChat ? "chat" : "thread"}, ${i})`);
          for (let i = 0; i < occ.length; i++) {
            const rest = occ.filter((_, x) => x !== i);
            assert.equal(m.insertionPoint(rest, occ[i], isChat), i, `gone from ${i}, it would stand at ${i} (${isChat ? "chat" : "thread"})`);
          }
          assert.equal(m.insertionPoint(occ.slice(1), occ[0], isChat), 0, "the newest gone: before them all");
          assert.equal(m.insertionPoint(occ.slice(0, -1), occ.at(-1), isChat), occ.length - 1, "the oldest gone: past the last");
          assert.equal(m.insertionPoint([], occ[0], isChat), 0);
        }
        assert.equal(own.findIndex((o) => o.hit.seq === 30), 1, "an entry said again stands at its last piece");
        assert.deepEqual(
          own.filter((o) => o.hit.seq === 40).map((o) => o.k),
          [2, 1, 0],
          "inside a hit, its last match first",
        );
        const at30 = chat.filter((o) => o.hit.seq === 30).map((o) => !!o.hit.local);
        assert.deepEqual(at30, [false, true], "at the same time and seq, the hub's hit before the client's own send");
        assert.deepEqual(
          chat.filter((o) => o.hit.seq === 20).map((o) => o.hit.thread_id),
          ["thr_b", O],
          "then by thread, never by the order the hits came in",
        );
        // A match from the middle of a hit's: between its own neighbours.
        const mid = own.findIndex((o) => o.hit.seq === 40 && o.k === 1);
        assert.equal(m.insertionPoint(own.filter((_, x) => x !== mid), own[mid], false), mid);
      });

      /**
       * On the chat's own send (said at `when`), stepped `first` times older onto it, read off the screen with no signal
       * (`ChannelChat`'s `drawn`): `gone()` takes it away, and the next change of the matches finds it gone.
       */
      const onUnsignalled = async (answer, first = 1, when = 25_000) => {
        let sends = [sent(when)];
        const f = await opened(answer, { threads: () => [O], keep, drawn: () => sends });
        for (let i = 0; i < first; i++) {
          f.find.step(true);
          await f.settle(f.locates.at(-1), { isConnected: true });
        }
        assert.equal(f.locates.at(-1).hit.local, true, "on the send");
        return Object.assign(f, { gone: () => (sends = []) });
      };
      /** `[30, send, 20]`, then `Search more` reads in `next`. */
      const between = (next) => (args) => (args.cursor ? next : findPage([said(30), said(20)], { has_more: true, next_cursor: "c1", total_exact: false }));
      /** The send gone in the same change as the page `Search more` reads in. */
      const goneAsMoreLands = async (f, n) => {
        f.gone();
        f.find.searchMore();
        assert.equal(f.asks.at(-1).cursor, "c1");
        await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === n, "the page lands");
      };

      test("(k) `[30, send, 20]` to `[30, 27, 20, 10]` in one change: Older steps onto 20, never onto 27 newer than the send", async () => {
        const f = await onUnsignalled(between(findPage([said(27), said(10)])));
        try {
          assert.equal(f.peek(f.find.at), 1);
          await goneAsMoreLands(f, 4);
          assert.equal(f.peek(f.find.at), 2, "where the send would stand: after 27, newer than it");
          assert.equal(f.peek(f.find.count), "3 / 4");
          assert.equal(f.locates.length, 2, "nothing stepped onto by itself");
          f.find.step(true);
          solid.flush();
          assert.equal(f.locates.at(-1).hit.seq, 20, "Older: the first match older than the send gone");
          await f.settle(f.locates.at(-1), { isConnected: true });
          assert.equal(f.peek(f.find.count), "3 / 4");
          f.find.step(false);
          solid.flush();
          assert.equal(f.locates.at(-1).hit.seq, 27, "then Newer: the hit newer than the send, in order");
        } finally {
          f.dispose();
        }
      });

      test("(l) the same change, then Newer: the match just newer than the send gone (27), never one past it (30)", async () => {
        const f = await onUnsignalled(between(findPage([said(27), said(10)])));
        try {
          await goneAsMoreLands(f, 4);
          f.find.step(false);
          solid.flush();
          assert.equal(f.locates.at(-1).hit.seq, 27);
          await f.settle(f.locates.at(-1), { isConnected: true });
          assert.equal(f.peek(f.find.count), "2 / 4");
        } finally {
          f.dispose();
        }
      });

      test("(m) gone first, then a later `Search more` reads in a hub hit newer than it: Older steps onto 20, never 27", async () => {
        const [sends, setSends] = solid.createSignal([sent(25_000)]);
        const f = await opened(between(findPage([said(27), said(10)])), { threads: () => [O], keep, drawn: () => sends() });
        try {
          f.find.step(true);
          await f.settle(f.locates[1], { isConnected: true });
          assert.equal(f.locates[1].hit.local, true, "on the send");
          setSends([]);
          assert.equal(f.peek(f.find.at), 1, "its place kept");
          assert.equal(f.peek(f.find.count), "2 / 2+");
          f.find.searchMore();
          await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === 4, "the page lands");
          assert.equal(f.peek(f.find.at), 2, "moved on past 27, set before its place");
          assert.equal(f.peek(f.find.count), "3 / 4");
          f.find.step(true);
          solid.flush();
          assert.equal(f.locates.at(-1).hit.seq, 20);
        } finally {
          f.dispose();
        }
      });

      test("(n) gone in the same change as an Older press's page, a hub hit newer than it among the page's: the press steps onto 10", async () => {
        const f = await onUnsignalled((args) => (args.cursor ? findPage([said(27), said(10)]) : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false })));
        try {
          assert.equal(f.peek(f.find.at), 1, "on the send, the last match read");
          f.find.step(true);
          assert.equal(f.asks.at(-1).cursor, "c1", "past the last read: the next page");
          f.gone();
          await run(f, 40, () => f.locates.length === 3);
          assert.equal(f.locates.length, 3, "the press steps once");
          assert.equal(f.locates.at(-1).hit.seq, 10, "onto the first match older than the send, never 27");
          await f.settle(f.locates.at(-1), { isConnected: true });
          assert.equal(f.peek(f.find.count), "3 / 3");
        } finally {
          f.dispose();
        }
      });

      test("(o) gone at place 0 (the newest), a page read in with nothing newer: Newer goes round to the oldest, Older onto the newest there", async () => {
        const f = await onUnsignalled((args) => (args.cursor ? findPage([said(10)]) : findPage([said(30), said(20)], { has_more: true, next_cursor: "c1", total_exact: false })), 0, 35_000);
        try {
          f.gone();
          f.find.searchMore();
          await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === 3, "the page lands");
          assert.equal(f.peek(f.find.at), 0, "before them all");
          assert.equal(f.peek(f.find.count), "1 / 3");
          f.find.step(false);
          solid.flush();
          assert.equal(f.locates.at(-1).hit.seq, 10, "Newer, nothing newer: round to the oldest, all read");
        } finally {
          f.dispose();
        }
        const g = await onUnsignalled((args) => (args.cursor ? findPage([said(10)], { has_more: true, next_cursor: "c2", total_exact: false }) : findPage([said(30), said(20)], { has_more: true, next_cursor: "c1", total_exact: false })), 0, 35_000);
        try {
          g.gone();
          g.find.searchMore();
          await g.until(() => !g.peek(g.find.busy) && g.peek(g.find.occurrences).length === 3, "the page lands");
          assert.equal(g.peek(g.find.count), "1 / 3+");
          g.find.step(true);
          solid.flush();
          assert.ok(!g.asks.some((a) => a.cursor === "c2"), "nothing read on: the match older than the send is read already");
          assert.equal(g.locates.at(-1).hit.seq, 30, "Older: the newest there, never stepped past");
        } finally {
          g.dispose();
        }
      });

      test("(p) gone at the last place, only newer matches read in: Find steps afresh, never `3 / 2`; with more to read, Older reads on from there", async () => {
        const last = (more) => (args) =>
          args.cursor === "c2" ? findPage([said(10)]) : args.cursor ? findPage([said(27)], more ? { has_more: true, next_cursor: "c2", total_exact: false } : {}) : findPage([said(30)], { has_more: true, next_cursor: "c1", total_exact: false });
        const f = await onUnsignalled(last(false));
        try {
          f.gone();
          f.find.searchMore();
          await f.until(() => !f.peek(f.find.busy) && f.peek(f.find.occurrences).length === 2, "the page lands");
          await run(f, 5);
          assert.equal(f.peek(f.find.at), 0, "stepped afresh: none older than the send read, all read");
          assert.equal(f.peek(f.find.count), "1 / 2");
          assert.equal(f.locates.at(-1).hit.seq, 30, "onto the newest, as a new answer is");
          assert.equal(f.locates[1].live(), false);
        } finally {
          f.dispose();
        }
        const g = await onUnsignalled(last(true));
        try {
          g.gone();
          g.find.searchMore();
          await g.until(() => !g.peek(g.find.busy) && g.peek(g.find.occurrences).length === 2, "the page lands");
          await run(g, 5);
          assert.equal(g.peek(g.find.at), 0, "stepped afresh, never past the matches there are");
          assert.equal(g.peek(g.find.count), "1 / 2+");
          await g.settle(g.locates.at(-1), { isConnected: true });
          g.find.step(true);
          solid.flush();
          assert.equal(g.locates.at(-1).hit.seq, 27);
          await g.settle(g.locates.at(-1), { isConnected: true });
          g.find.step(true);
          assert.equal(g.asks.at(-1).cursor, "c2", "past the last read: the next page");
          await run(g, 40, () => g.locates.at(-1).hit.seq === 10);
          assert.equal(g.locates.at(-1).hit.seq, 10);
        } finally {
          g.dispose();
        }
      });
    });
  });
});
