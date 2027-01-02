// A question between sessions (board peer/v7, every state) and a quick second opinion from another model (the
// compact Consult card): the transcript entries read into blocks, then the cards drawn as a person meets them, in a
// headless Chrome, Dark and Light, at a desktop's, an iPad's and a phone's width. The cards stand on their own page
// (the app's stylesheets, in the app's order, and the cards' own), so no hub is needed: the other session's thread
// row is stood in for, as `resolvePeer` lets a caller do.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { mkdtemp, rm, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { appSheetImports } from "./app-sheets.mjs";
import { evalInSession, exceptionSaid } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const B = await load("thread/peerConsultBlocks");

// ------------------------------------------------------------------------------------------------ the entries

const T0 = Date.UTC(2026, 11, 9, 10, 47, 0);
const ask = (more = {}) => ({ kind: "peer_ask", ask_id: "pask_1", direction: "outgoing", peer_thread: "thr_01M9DF68C0KN5V8R26FZKNZVJ9", peer_label: "Gateway work", question: "Does the gateway send network_tag on every withdrawal now, and since when?", blocking: true, wait_ms: 300_000, woke: false, state: "waiting", ...more });
const consult = (more = {}) => ({ kind: "consult", consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJ9", model: "gpt-6.1-sol", harness: "codex", effort: "high", role: "rol_01M97F0HQDXDRZVGH1J6FCRH5N", role_name: "reviewer", question: "Is retrying the settle step safe when the ledger write already landed?", read_only: false, blocking: true, state: "running", ...more });

test("a peer_ask entry reads into its block: the wire's names, the hand's, and what a missing field means", () => {
  const b = B.parsePeerAsk(ask({ state: "answered", answer: "  Yes, since yesterday 14:02.  ", answered_at: T0 + 72_000 }), "k1", T0);
  assert.deepEqual(b, {
    kind: "peer_ask",
    key: "k1",
    at: T0,
    askId: "pask_1",
    direction: "outgoing",
    peerThread: "thr_01M9DF68C0KN5V8R26FZKNZVJ9",
    peerLabel: "Gateway work",
    peerRole: null,
    question: "Does the gateway send network_tag on every withdrawal now, and since when?",
    blocking: true,
    waitMs: 300_000,
    woke: false,
    state: "answered",
    answer: "Yes, since yesterday 14:02.",
    answeredAt: T0 + 72_000,
  });
  // camelCase, as written by hand.
  const c = B.parsePeerAsk({ kind: "peer_ask", askId: "a2", direction: "incoming", peerThread: "thr_x", peerLabel: "Backoffice", peerRole: "workhorse", question: "Why?", blocking: false, waitMs: null, state: "waiting" }, "k2", T0);
  assert.equal(c.direction, "incoming");
  assert.equal(c.peerRole, "workhorse");
  assert.equal(c.waitMs, null);
  assert.equal(c.state, "waiting");
  // When it was asked: the record's own stamp (asked_at) first, then a time in the entry, then the piece's.
  assert.equal(B.parsePeerAsk(ask({ asked_at: T0 - 9, at: T0 + 5 }), "k", T0).at, T0 - 9);
  assert.equal(B.parsePeerAsk(ask({ askedAt: T0 - 9 }), "k", T0).at, T0 - 9);
  assert.equal(B.parsePeerAsk(ask({ at: T0 + 5 }), "k", T0).at, T0 + 5);
  assert.equal(B.parsePeerAsk(ask({ asked_at: 0 }), "k", T0).at, T0, "no stamp: the piece's time");
  // The wire as it is: no time in the body; the ask re-said as answered, its piece stamped with the answer's time.
  // Its block keeps the ask's time, so the card heads with it and says it waited 1 min 12 s, never 0 s.
  const resaid = B.parsePeerAsk(ask({ asked_at: T0, state: "answered", answer: "Yes.", answered_at: T0 + 72_000 }), "k", T0 + 72_000);
  assert.equal(resaid.at, T0);
  assert.equal(B.formatElapsed(resaid.answeredAt - resaid.at), "1 min 12 s");
  // Without the stamp the piece's time is all there is (an older node): that is what asked_at is for.
  assert.equal(B.parsePeerAsk(ask({ state: "answered", answer: "Yes.", answered_at: T0 + 72_000 }), "k", T0 + 72_000).at, T0 + 72_000);
  // Only the entry's own names: never a bare id, thread or title (an entry's thread is its own, not the peer's).
  assert.equal(B.parsePeerAsk({ ...ask(), ask_id: undefined, id: "pask_9" }, "k", T0), null);
  const bare = B.parsePeerAsk({ ...ask(), peer_thread: undefined, peer_label: undefined, thread: "thr_01M9DF68C0KN5V8R26FZKNZVJ8", title: "Mine" }, "k", T0);
  assert.deepEqual([bare.peerThread, bare.peerLabel], ["", ""]);
  // Waiting is waited on, when the entry does not say; otherwise not.
  assert.equal(B.parsePeerAsk(ask({ blocking: undefined, state: "waiting" }), "k", T0).blocking, true);
  assert.equal(B.parsePeerAsk(ask({ blocking: undefined, state: "sent" }), "k", T0).blocking, false);
  assert.equal(B.parsePeerAsk(ask({ blocking: false, state: "waiting" }), "k", T0).blocking, false);
  // No state: what it shows. An answer is answered; a blocking question waits; one that does not, was sent.
  assert.equal(B.parsePeerAsk(ask({ state: undefined, answer: "Yes" }), "k", T0).state, "answered");
  assert.equal(B.parsePeerAsk(ask({ state: undefined }), "k", T0).state, "waiting");
  assert.equal(B.parsePeerAsk(ask({ state: undefined, blocking: false }), "k", T0).state, "sent");
  // An unknown state is read as if it named none; "answered" with no answer is no answer card.
  assert.equal(B.parsePeerAsk(ask({ state: "exploded" }), "k", T0).state, "waiting");
  assert.equal(B.parsePeerAsk(ask({ state: "answered", answer: "   " }), "k", T0).state, "waiting");
  assert.equal(B.parsePeerAsk(ask({ state: "answered", answer: null, blocking: false }), "k", T0).state, "sent");
  // An answer is kept only on an answered question.
  assert.equal(B.parsePeerAsk(ask({ state: "timed_out", answer: "late" }), "k", T0).answer, null);
  // Every state the record names.
  for (const s of ["waiting", "answered", "timed_out", "sent", "ended"]) assert.equal(B.parsePeerAsk(ask({ state: s, answer: "A" }), "k", T0).state, s);
  // Never an id for a name: a label or role that is one is dropped.
  const raw = B.parsePeerAsk(ask({ peer_label: "thr_01M9DF68C0KN5V8R26FZKNZVJ9", peer_role: "rol_01M97F0HQDXDRZVGH1J6FCRH5N" }), "k", T0);
  assert.equal(raw.peerLabel, "");
  assert.equal(raw.peerRole, null);
  // Direction: incoming only when it says so.
  assert.equal(B.parsePeerAsk(ask({ direction: "sideways" }), "k", T0).direction, "outgoing");
  // Wait and times: numbers at or above zero only.
  assert.equal(B.parsePeerAsk(ask({ wait_ms: -5 }), "k", T0).waitMs, null);
  assert.equal(B.parsePeerAsk(ask({ wait_ms: "300000" }), "k", T0).waitMs, null);
  assert.equal(B.parsePeerAsk(ask({ answered_at: Number.NaN }), "k", T0).answeredAt, null);
  assert.equal(B.parsePeerAsk(ask({ woke: "yes" }), "k", T0).woke, false);
});

test("malformed entries read as nothing, never as a broken card", () => {
  for (const bad of [null, undefined, {}, { kind: "helper" }, ask({ kind: "peer_answer" }), ask({ ask_id: "" }), ask({ ask_id: undefined }), ask({ question: "  " }), ask({ question: 42 })]) {
    assert.equal(B.parsePeerAsk(bad, "k", T0), null, J(bad));
  }
  const ans = { kind: "peer_answer", ask_id: "pask_1", peer_thread: "thr_a", peer_label: "Gateway work", arrival: "late", answer: "Yes." };
  for (const bad of [null, {}, { ...ans, kind: "peer_ask" }, { ...ans, ask_id: "" }, { ...ans, answer: "" }, { ...ans, answer: 7 }]) assert.equal(B.parsePeerAnswer(bad, "k", T0), null, J(bad));
  for (const bad of [null, {}, consult({ kind: "peer_ask" }), consult({ consult_id: "" }), consult({ model: "" }), consult({ question: "" }), consult({ question: ["x"] })]) assert.equal(B.parseConsult(bad, "k", T0), null, J(bad));
});

test("a peer_answer entry reads into its block, its arrival late when it names none it knows", () => {
  const ans = { kind: "peer_answer", ask_id: "pask_1", peer_thread: "thr_a", peer_label: "Gateway work", arrival: "async", answer: " Yes. " };
  assert.deepEqual(B.parsePeerAnswer(ans, "k", T0), { kind: "peer_answer", key: "k", at: T0, askId: "pask_1", peerThread: "thr_a", peerLabel: "Gateway work", arrival: "async", answer: "Yes." });
  assert.equal(B.parsePeerAnswer({ ...ans, arrival: "woke" }, "k", T0).arrival, "woke");
  assert.equal(B.parsePeerAnswer({ ...ans, arrival: "teleported" }, "k", T0).arrival, "late");
  assert.equal(B.parsePeerAnswer({ ...ans, arrival: undefined }, "k", T0).arrival, "late");
  assert.equal(B.parsePeerAnswer({ kind: "peer_answer", askId: "a", peerThread: "t", peerLabel: "L", answer: "x" }, "k", T0).peerThread, "t");
  assert.equal(B.parsePeerAnswer({ ...ans, ask_id: undefined, ask: "pask_1", id: "pask_1" }, "k", T0), null, "never a bare id");
  assert.equal(B.parsePeerAnswer({ ...ans, peer_thread: undefined, thread: "thr_x" }, "k", T0).peerThread, "", "never the entry's own thread");
});

test("a consult entry reads into its block: ids kept for the wiring, never for the screen", () => {
  const b = B.parseConsult(consult({ state: "done", answer: "Yes, the write is idempotent.", duration_ms: 2400 }), "k", T0);
  assert.deepEqual(b, {
    kind: "consult",
    key: "k",
    at: T0,
    consultId: "cns_01M9DF68C0KN5V8R26FZKNZVJ9",
    model: "gpt-6.1-sol",
    harness: "codex",
    effort: "high",
    role: "rol_01M97F0HQDXDRZVGH1J6FCRH5N",
    roleName: "reviewer",
    question: "Is retrying the settle step safe when the ledger write already landed?",
    readOnly: false,
    blocking: true,
    state: "done",
    answer: "Yes, the write is idempotent.",
    error: null,
    durationMs: 2400,
    turn: 1,
    settledAt: null,
  });
  assert.equal(B.parseConsult(consult({ read_only: true }), "k", T0).readOnly, true);
  assert.equal(B.parseConsult(consult({ readOnly: true, read_only: undefined }), "k", T0).readOnly, true);
  assert.equal(B.parseConsult(consult({ blocking: undefined }), "k", T0).blocking, true, "a consult waits unless it says not");
  assert.equal(B.parseConsult(consult({ role_name: "rol_01M97F0HQDXDRZVGH1J6FCRH5N" }), "k", T0).roleName, null);
  // No state: what it shows. Done with nothing said is a failure; an error kept only on a failure.
  assert.equal(B.parseConsult(consult({ state: undefined, answer: "A" }), "k", T0).state, "done");
  assert.equal(B.parseConsult(consult({ state: undefined, error: "Overloaded" }), "k", T0).state, "failed");
  assert.equal(B.parseConsult(consult({ state: undefined }), "k", T0).state, "running");
  assert.equal(B.parseConsult(consult({ state: "done", answer: "" }), "k", T0).state, "failed");
  assert.equal(B.parseConsult(consult({ state: "running", error: "x", answer: "y" }), "k", T0).error, null);
  assert.equal(B.parseConsult(consult({ state: "running", answer: "y" }), "k", T0).answer, null);
  assert.equal(B.parseConsult(consult({ state: "timed_out", error: "Took too long" }), "k", T0).error, "Took too long");
  assert.equal(B.parseConsult(consult({ duration_ms: -1 }), "k", T0).durationMs, null);
  // When it started: the record's stamp first, so a re-said consult's clock never starts again.
  assert.equal(B.parseConsult(consult({ started_at: T0 - 12_000 }), "k", T0 + 30_000).at, T0 - 12_000);
  assert.equal(B.parseConsult(consult({ startedAt: T0 - 12_000, at: T0 }), "k", T0 + 30_000).at, T0 - 12_000);
  assert.equal(B.parseConsult(consult({}), "k", T0 + 30_000).at, T0 + 30_000);
  assert.equal(B.parseConsult(consult({ consult_id: undefined, id: "cns_1" }), "k", T0), null, "never a bare id");
  assert.equal(B.parseConsult(consult({ blocking: false }), "k", T0).blocking, false);
});

test("Phase 3b: a paused consult keeps what it said, a follow-up names its turn, a settled one its stamp", () => {
  // Paused: what it had said so far is kept; paused with nothing said is still paused, never a failure.
  const p = B.parseConsult(consult({ state: "paused", answer: "  So far: the ledger read is first.  ", duration_ms: 4100 }), "k", T0);
  assert.equal(p.state, "paused");
  assert.equal(p.answer, "So far: the ledger read is first.");
  assert.equal(p.error, null);
  assert.equal(B.parseConsult(consult({ state: "paused", answer: null }), "k", T0).state, "paused");
  assert.equal(B.parseConsult(consult({ state: "paused", answer: "" }), "k", T0).state, "paused");
  assert.equal(B.parseConsult(consult({ state: "paused", answer: "Paused" }), "k", T0).answer, "Paused", "the hub's own word is kept in the block; the card leaves it out");
  assert.equal(B.parseConsult(consult({ state: "paused", error: "x" }), "k", T0).error, null);
  // The turn: a whole number from 1; left out (the wire leaves 1 out), or anything else, is 1.
  assert.equal(B.parseConsult(consult({}), "k", T0).turn, 1);
  assert.equal(B.parseConsult(consult({ turn: 3 }), "k", T0).turn, 3);
  for (const bad of [0, -2, 1.5, "2", null, Number.NaN]) assert.equal(B.parseConsult(consult({ turn: bad }), "k", T0).turn, 1, J(bad));
  // When it settled: its own stamp when it says one; never while it runs.
  assert.equal(B.parseConsult(consult({ state: "paused", settled_at: T0 + 9 }), "k", T0).settledAt, T0 + 9);
  assert.equal(B.parseConsult(consult({ state: "done", answer: "A", at: T0 + 7 }), "k", T0).settledAt, T0 + 7);
  assert.equal(B.parseConsult(consult({ state: "running", settled_at: T0 + 9 }), "k", T0).settledAt, null);
  assert.equal(B.parseConsult(consult({ state: "paused" }), "k", T0).settledAt, null, "nothing says: the thread's read falls back");
});

test("Phase 3b: a paused turn's partial answer and its warm session, as the card says them", () => {
  assert.equal(B.WARM_IDLE_TTL_MS, 20 * 60 * 1000, "the node's WARM_IDLE_TTL");
  // The hub's own word for a pause that said nothing is never echoed as an answer.
  for (const empty of [null, "", "  ", "Paused", "paused", " PAUSED "]) assert.equal(B.pausedPartial({ state: "paused", answer: empty }), null, J(empty));
  assert.equal(B.pausedPartial({ state: "paused", answer: "Paused at the ledger read." }), "Paused at the ledger read.");
  assert.equal(B.pausedPartial({ state: "done", answer: "Yes." }), null, "only a paused turn's");
  // Its base: the stamp, else its start and length, else its last word.
  assert.equal(B.settledBase({ settledAt: T0 + 5, at: T0, durationMs: 100 }), T0 + 5);
  assert.equal(B.settledBase({ settledAt: null, at: T0, durationMs: 4100 }), T0 + 4100);
  assert.equal(B.settledBase({ settledAt: null, at: T0, durationMs: null, end: T0 + 9 }), T0 + 9);
  assert.equal(B.settledBase({ settledAt: null, at: T0, durationMs: null }), T0);
  // Minutes left, rounded up; under one, <1; then expired. Never a sentence, never a mid-dot.
  assert.deepEqual(B.warmLeft(T0, T0), { expired: false, left: "20 min left", ms: 1_200_000 });
  assert.equal(B.warmLeft(T0, T0 + 2 * 60_000).left, "18 min left");
  assert.equal(B.warmLeft(T0, T0 + 2 * 60_000 + 1).left, "18 min left");
  assert.equal(B.warmLeft(T0, T0 + 19 * 60_000 + 1).left, "<1 min left");
  assert.equal(B.warmLeft(T0, T0 + 20 * 60_000).expired, true);
  assert.equal(B.warmLeft(T0, T0 + 99 * 60_000).left, "");
  assert.equal(B.warmLeft(T0 + 60_000, T0).left, "20 min left", "a clock behind the stamp never adds minutes");
});

test("times and lengths read as the boards write them: no mid-dots, no day words for today", () => {
  const at = new Date(2026, 11, 9, 14, 47, 30).getTime();
  assert.equal(B.formatClock(at, new Date(2026, 11, 9, 18, 0).getTime()), "14:47");
  assert.equal(B.formatClock(new Date(2026, 11, 9, 9, 5).getTime(), at), "09:05");
  assert.equal(B.formatClock(at, new Date(2026, 11, 10, 8, 0).getTime()), "9 Dec 14:47");
  assert.equal(B.formatClock(at, new Date(2027, 0, 2, 8, 0).getTime()), "9 Dec 2026 14:47");
  assert.equal(B.formatClock(0), "");
  assert.equal(B.formatClock(null), "");
  assert.equal(B.formatClock(Number.NaN), "");

  assert.equal(B.formatElapsed(0), "0 s");
  assert.equal(B.formatElapsed(999), "0 s");
  assert.equal(B.formatElapsed(12_400), "12 s");
  assert.equal(B.formatElapsed(72_000), "1 min 12 s");
  assert.equal(B.formatElapsed(300_000), "5 min");
  assert.equal(B.formatElapsed(3_840_000), "1 h 4 min");
  assert.equal(B.formatElapsed(7_200_000), "2 h");
  assert.equal(B.formatElapsed(-5000), "0 s");
  assert.equal(B.formatElapsed(Number.NaN), "0 s");
  assert.equal(B.formatElapsed(null), "0 s");

  assert.equal(B.formatWait(300_000), "5 min");
  assert.equal(B.formatWait(90_000), "1 min 30 s");
  assert.equal(B.formatWait(30_000), "30 s");
  assert.equal(B.formatWait(29_999.6), "30 s");

  assert.equal(B.formatDuration(2400), "2.4 s");
  assert.equal(B.formatDuration(2449), "2.4 s");
  assert.equal(B.formatDuration(900), "0.9 s");
  assert.equal(B.formatDuration(9_949), "9.9 s");
  assert.equal(B.formatDuration(9_950), "10 s", "never 10.0 s");
  assert.equal(B.formatDuration(9_960), "10 s");
  assert.equal(B.formatDuration(10_000), "10 s");
  assert.equal(B.formatDuration(10_600), "11 s");
  assert.equal(B.formatDuration(42_000), "42 s");
  assert.equal(B.formatDuration(125_000), "2 min 5 s");
  assert.equal(B.formatDuration(null), "");
  assert.equal(B.formatDuration(-1), "");

  for (const s of [B.formatClock(at, at), B.formatElapsed(3_840_000), B.formatDuration(2400)]) assert.doesNotMatch(s, /[·—]/);
});

test("a model's name as a person reads it, and an error only when it is a sentence", () => {
  assert.equal(B.modelLabel("gpt-6.1-sol"), "GPT-6.1 Sol");
  assert.equal(B.modelLabel("gpt-6-1-terra"), "GPT-6.1 Terra");
  assert.equal(B.modelLabel("openai/gpt-6.1-sol"), "GPT-6.1 Sol");
  assert.equal(B.modelLabel("claude-opus-5-5"), "Opus 5.5");
  assert.equal(B.modelLabel("claude-fable-5-2"), "Fable 5.2");
  assert.equal(B.modelLabel("gemini-4-neon"), "Gemini 4 Neon");
  assert.equal(B.modelLabel("sonnet-5.5"), "Sonnet 5.5");
  assert.equal(B.modelLabel("claude-opus-5-5[1m]"), "Opus 5.5", "a variant is not its name");
  assert.equal(B.modelLabel("claude-sonnet-5-5 [1m]"), "Sonnet 5.5");
  assert.equal(B.modelLabel(""), "");
  assert.equal(B.modelLabel(null), "");

  // Known causes, in the app's words, whatever the machine wrapped them in.
  assert.equal(B.plainError("model overloaded, try again soon."), "The model is busy right now");
  assert.equal(B.plainError("529 overloaded_error: Overloaded"), "The model is busy right now");
  assert.equal(B.plainError("HTTP 503 from upstream"), "The model is busy right now");
  assert.equal(B.plainError('{"error":"rate_limited"}'), "Usage limit reached");
  assert.equal(B.plainError("429 Too Many Requests"), "Usage limit reached");
  assert.equal(B.plainError("Deadline exceeded"), "Timed out before answering");
  // Review 1's probes (#3072 P2-2): none reaches the screen as written.
  assert.equal(B.plainError("Error sending request for url (https://api.openai.com/v1/responses): operation timed out"), "Timed out before answering");
  assert.equal(B.plainError("/Users/rowan/.pill/node/threads/thr_01M9DF68C0KN5V8R26FZKNZVJ9/out.json: permission denied"), null);
  assert.equal(B.plainError("Connection refused (os error 61)"), null);
  assert.equal(B.plainError("Invalid_api_key"), null);
  assert.equal(B.plainError("5-hour limit reached \u00b7 resets 3pm"), "Usage limit reached");
  assert.equal(B.plainError("Spawn codex ENOENT"), null);
  assert.equal(B.plainError("You've hit your usage limit. Upgrade to Pro (https://chatgpt.com/pricing) or try again in 2 days 1 hour 12 minutes."), "Usage limit reached");
  // The rest of the machine's words.
  assert.equal(B.plainError("thr_01M9B4MHH1STZQ13ARPZQXGEZ7 not found: Error at reduce/run.rs:781"), null);
  assert.equal(B.plainError("TypeError: cannot read properties of undefined"), null);
  assert.equal(B.plainError("thread 'main' panicked at src/lib.rs:4"), null);
  assert.equal(B.plainError("spawn failed ECONNREFUSED"), null);
  assert.equal(B.plainError("broken pipe \u2219 retrying"), null);
  assert.equal(B.plainError("see C:\\pill\\log"), null);
  // A short sentence a person reads is kept, its end trimmed.
  assert.equal(B.plainError("the answer was too long to keep."), "The answer was too long to keep");
  // The hub's words for a read-only consult it could not run (consult.rs CODEX_OWN_SIGN_IN, FOLDER_UNREADABLE,
  // READ_ONLY_HARNESS): long, with a backtick and `read_only`, so the card says them in short.
  assert.equal(B.plainError("A ChatGPT read-only consult cannot use this machine's own ChatGPT sign-in: use the hub's ChatGPT sign-in or the gateway, an API key, or a model on Claude, or rerun with `read_only: false`"), "ChatGPT can't use this machine's own sign-in to read the folder");
  assert.equal(B.plainError("This thread's folder cannot be read on its machine for a read-only consult: rerun with `read_only: false` and pass the relevant excerpts in `context`"), "This thread's folder can't be read on its machine");
  assert.equal(B.plainError("Read-only workspace inspection is supported on Claude and ChatGPT only: name a model that runs on one of them, or rerun with `read_only: false`."), "Only Claude and ChatGPT can read the folder");
  // An older hub's words, from when they were Claude Code and Codex: said by the names they have now.
  assert.equal(B.plainError("A Codex read-only consult cannot use this machine's own Codex sign-in: use the hub's Codex sign-in or the gateway, an API key, or a model on Claude Code, or rerun with `read_only: false`"), "ChatGPT can't use this machine's own sign-in to read the folder");
  assert.equal(B.plainError("Read-only workspace inspection is supported on Claude Code and Codex only: name a model that runs on one of them, or rerun with `read_only: false`."), "Only Claude and ChatGPT can read the folder");
  assert.equal(B.plainError("API key missing"), "API key missing");
  assert.equal(B.plainError("x".repeat(200)), null);
  assert.equal(B.plainError(""), null);
  assert.equal(B.isRawId("thr_01M9DF68C0KN5V8R26FZKNZVJ9"), true);
  assert.equal(B.isRawId("Gateway work"), false);
});

test("pauseRefusal: each of the hub's consult.pause refusals in the app's words; anything else, the press's own", () => {
  // The hub's words (consult.rs PAUSE_*), as it sends them.
  const HUB = {
    "Not paused: its turn has not started on its machine yet, so there is nothing to stop there. It keeps running: pause it again once it has started.": "Still starting. Try pausing again in a moment.",
    "Not paused: it keeps no session to go on from (asked not to, or its machine runs a pill too old). It keeps running: stop it instead, or let it finish.": "Can't pause this second opinion. Stop it instead.",
    "Pausing: its machine has not stopped its turn yet. Its card says when it has.": "Still pausing on its machine.",
    "Not paused: its machine is away right now. Try again once it reconnects.": "Machine is offline. Try again once it reconnects.",
    "Not paused: it finished before its machine could pause it.": "Already finished.",
    "Not paused: another turn of it runs now. Pause that turn from its own card.": "Another turn is running. Pause from its card.",
  };
  for (const [reason, said] of Object.entries(HUB)) assert.equal(B.pauseRefusal(reason), said, reason);
  assert.equal(B.pauseRefusal("NOT PAUSED: ITS MACHINE IS AWAY RIGHT NOW."), "Machine is offline. Try again once it reconnects.", "matched whatever its case");
  // An older hub, one not running, an empty or missing reason, an error: the press's own words.
  for (const reason of ["consult.pause is not a command this hub knows", "this hub cannot pause consults yet", "Not paused: no consult of that id is running.", "", "   ", null, undefined, 42, { reason: "machine is away" }, new Error("machine is away")])
    assert.equal(B.pauseRefusal(reason), "Could not pause the second opinion", String(reason));
  assert.equal(B.pauseRefusal("late", "Not paused"), "Not paused", "a fallback of the caller's own");
});

/**
 * consult.rs's `PAUSE_*` constants: every name declared (any visibility), and the value of each string one, whatever its
 * layout — rustfmt's `=` then the string on the next line, `pub(crate)`, `&'static str`, escaped quotes, a `\` line
 * continuation. The names are read on their own, so a constant the value reader misses still fails the check below.
 */
function pauseConsts(rs) {
  const names = [...rs.matchAll(/^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?const[ \t]+(PAUSE_[A-Z0-9_]+)\b/gm)].map((m) => m[1]);
  const unescape = (s) =>
    s.replace(/\\\r?\n[ \t]*/g, "").replace(/\\(.)/g, (_, c) => ({ n: "\n", t: "\t", r: "\r", 0: "\0" })[c] ?? c);
  const values = Object.fromEntries(
    [...rs.matchAll(/^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?const[ \t]+(PAUSE_[A-Z0-9_]+)\s*:\s*&\s*(?:'static\s+)?str\s*=\s*"((?:[^"\\]|\\[\s\S])*)"\s*;/gm)].map((m) => [m[1], unescape(m[2])]),
  );
  return { names, values };
}

test("pauseConsts: reads consult.rs's PAUSE_* however rustfmt lays them out, and names the ones it cannot read", () => {
  const rs = [
    'pub const PAUSE_A: &str = "one";',
    "pub(crate) const PAUSE_B: &'static str =",
    '    "two, \\"quoted\\" and a \\\\ backslash";',
    "    pub(super) const PAUSE_C: &str = \"three \\",
    '        continued";',
    "const PAUSE_D: &str = concat!(\"not\", \" a literal\");",
    'pub const NOT_PAUSE: &str = "skipped";',
  ].join("\n");
  const { names, values } = pauseConsts(rs);
  assert.deepEqual(names, ["PAUSE_A", "PAUSE_B", "PAUSE_C", "PAUSE_D"]);
  assert.deepEqual(values, { PAUSE_A: "one", PAUSE_B: 'two, "quoted" and a \\ backslash', PAUSE_C: "three continued" });
});

test("consult.rs's PAUSE_* words, read from the hub's own source: each known, each said as the app says it", () => {
  // The hub's refusals as it writes them, so a reworded or a new one is a decision here, never a drift into the fallback.
  const rs = readFileSync(resolve(APP, "../../crates/hub/src/consult.rs"), "utf8");
  const { names, values: HUB } = pauseConsts(rs);
  // Every PAUSE_* declared is one whose words were read: none slips past in a layout the reader does not know.
  assert.deepEqual([...names].sort(), Object.keys(HUB).sort(), "every PAUSE_* in consult.rs read as a string");
  assert.equal(new Set(names).size, names.length, "each PAUSE_* declared once");
  // consult.pause's refusals, each in the app's own words.
  const SAID = {
    PAUSE_NOT_BEGUN: "Still starting. Try pausing again in a moment.",
    PAUSE_KEEPS_NO_SESSION: "Can't pause this second opinion. Stop it instead.",
    PAUSE_STILL_SETTLING: "Still pausing on its machine.",
    PAUSE_NODE_AWAY: "Machine is offline. Try again once it reconnects.",
    PAUSE_ENDED_FIRST: "Already finished.",
    PAUSE_OTHER_TURN: "Another turn is running. Pause from its card.",
  };
  // Refusals the press's own words say (an older hub's, one no longer running).
  const PLAIN = ["PAUSE_NOT_RUNNING", "PAUSE_NOT_READY"];
  // An agent's tool says these, never a consult.pause the app sends.
  const TOOL = ["PAUSE_NOT_BEGUN_NOTE", "PAUSE_KEEPS_NO_SESSION_TOOL"];
  assert.deepEqual(Object.keys(HUB).sort(), [...Object.keys(SAID), ...PLAIN, ...TOOL].sort(), "every PAUSE_* in consult.rs is one the app knows");
  for (const [name, said] of Object.entries(SAID)) assert.equal(B.pauseRefusal(HUB[name]), said, name);
  for (const name of PLAIN) assert.equal(B.pauseRefusal(HUB[name]), "Could not pause the second opinion", name);
  // Still settling: PAUSE_STILL_SETTLING alone, of consult.pause's refusals.
  for (const name of [...Object.keys(SAID), ...PLAIN]) assert.equal(B.isPauseStillSettling(HUB[name]), name === "PAUSE_STILL_SETTLING", name);
  assert.equal(B.isPauseStillSettling(HUB.PAUSE_STILL_SETTLING.toUpperCase()), true, "whatever its case");
  for (const reason of ["", "   ", null, undefined, 42, { reason: HUB.PAUSE_STILL_SETTLING }, new Error(HUB.PAUSE_STILL_SETTLING)])
    assert.equal(B.isPauseStillSettling(reason), false, String(reason));
});

// ------------------------------------------------------------------------------------------------ the page

/**
 * The app's own stylesheets, in their order (`app-sheets.mjs`), then the thread's own (Thread.tsx loads the cards' stylesheet and the
 * unified thread's itself), so the cards meet the cascade they do in the app.
 */
function stylesheets() {
  const main = appSheetImports();
  const css = [...main.matchAll(/^import "\.\/([^"]+\.css)";$/gm)].map((m) => m[1]);
  assert.ok(css.length > 20 && css.includes("design/board9a.css"), "main.tsx's stylesheets read");
  assert.ok(!css.includes("design/peer-consult.css"), "the cards' stylesheet is never wired into main.tsx");
  const thread = readFileSync(join(APP, "src/thread/Thread.tsx"), "utf8");
  const own = [...thread.matchAll(/^import "\.\.\/(design\/[^"]+\.css)";$/gm)].map((m) => m[1]);
  assert.equal(own.filter((c) => c === "design/peer-consult.css").length, 1, "Thread.tsx loads the cards' stylesheet, once");
  // A chip's own look (.ech) is the composer's stylesheet, which the thread loads with its composer (Thread.tsx imports
  // Composer, Composer imports RichEditor, RichEditor the sheet): the peer cards' chips meet it as they do in the app.
  assert.match(thread, /^import \{ Composer\b[^}]*\} from "\.\/Composer";$/m, "Thread.tsx loads the composer");
  assert.match(readFileSync(join(APP, "src/thread/Composer.tsx"), "utf8"), /^import \{[^}]*\} from "\.\/RichEditor";$/m, "the composer loads its editor");
  assert.match(readFileSync(join(APP, "src/thread/RichEditor.tsx"), "utf8"), /^import "\.\.\/design\/inline-composer\.css";$/m, "the editor loads the chips' stylesheet");
  const chips = "design/inline-composer.css";
  return [...css, ...own.filter((c) => !css.includes(c)), ...(css.includes(chips) || own.includes(chips) ? [] : [chips])];
}

const ENTRY = (css) => `
${css.map((c) => `import "../src/${c}";`).join("\n")}
import sprite from "../src/design/sprite.svg?raw";
import { For, Match, Switch, createMemo, createSignal } from "solid-js";
import { render } from "@solidjs/web";
import { PeerAnswerCard, PeerAskCard } from "../src/thread/PeerCard";
import { ConsultCard, ConsultControls } from "../src/thread/ConsultCard";
import { Reply } from "../src/md/Reply";
import { MindCard } from "../src/thread/MindCard";
import { consultMode } from "../src/thread/blocks";
import { parseConsult, parsePeerAnswer, parsePeerAsk } from "../src/thread/peerConsultBlocks";
import { Pg } from "../src/ui";
import { ModelContext } from "../src/model";

document.body.insertAdjacentHTML("afterbegin", sprite);
const rows = {
  thr_01M9DF68C0KN5V8R26FZKNZVJ9: { id: "thr_01M9DF68C0KN5V8R26FZKNZVJ9", title: "Gateway work", project: "prj_gw" },
  thr_01M9DF68C0KN5V8R26FZKNZVJA: { id: "thr_01M9DF68C0KN5V8R26FZKNZVJA", title: "Backoffice", project: "prj_bo" },
};
// What the words name, as the device's copy holds them: a thread at work and a task in progress, drawn as live chips. The
// engine's copy is stood in for (\`the()\`, sync-stand.ts); a read of the hub's is refused, so nothing is asked of one.
const entities = {
  thr_01M9DF68C0KN5V8R26FZKNZVJK: { id: "thr_01M9DF68C0KN5V8R26FZKNZVJK", title: "Peer reply chips", project: "prj_gw", state: "running" },
  itm_01M9DF68C0KN5V8R26FZKNZVJM: { id: "itm_01M9DF68C0KN5V8R26FZKNZVJM", title: "Native chips in peer replies", project: "prj_gw", state: "open", claim: { thread: "thr_01M9DF68C0KN5V8R26FZKNZVJK" } },
};
globalThis.__the = {
  row: (_kind, id) => entities[id] ?? rows[id] ?? null,
  watchRow: (_kind, id, fn) => (queueMicrotask(() => fn(entities[id] ?? null, false)), () => {}),
};
globalThis.__read = (name) => Promise.reject(new Error("no hub: " + name));
window.__opened = [];
const [cases, setCases] = createSignal([], { ownedWrite: true });
const [frame, setFrame] = createSignal({ mode: "ink", phone: false }, { ownedWrite: true });
// As the thread reads a piece: its entry, and the piece's own time (when it was last said), never one inside the entry.
const parse = (e, key, at) => parsePeerAsk(e, key, at) ?? parsePeerAnswer(e, key, at) ?? parseConsult(e, key, at);
// A follow-up's earlier turns and a superseded turn are the thread's read's (blocks.ts linkConsultTurns): stood in here.
const linked = (b, c) => (b && b.kind === "consult" && (c.history || c.superseded) ? { ...b, ...(c.history ? { history: c.history } : {}), ...(c.superseded ? { superseded: true } : {}) } : b);
const blocks = createMemo(() => cases().map((c) => ({ ...c, block: linked(parse(c.entry, c.name, c.at), c) })));
// What the consult's Pause and Stop sent, what the toast said, and how the hub answers the next press.
window.__sent = [];
window.__toasts = [];
window.__answer = "ok";
window.__pending = [];
const send = (name, args) => {
  window.__sent.push([name, args]);
  const how = window.__answer;
  if (how === "throw") throw new Error("offline");
  // Held: the test answers it later, by its place (window.__pending[i](answer)).
  if (how === "defer") return { answer: new Promise((r, j) => window.__pending.push((a) => (a instanceof Error ? j(a) : r(a)))) };
  // Refused: an older hub's words, unless the test names the hub's reason (window.__reason).
  return { answer: how === "hold" ? new Promise(() => {}) : Promise.resolve(how === "ok" ? { ok: true } : { ok: false, reason: window.__reason ?? "consult.pause is not a command this hub knows" }) };
};
/** As Thread.tsx's Consult: the shell, its mode, Pause and Stop in its foot only while it runs. */
function MindConsult(props) {
  const controls = <ConsultControls block={props.block} send={send} onRefused={(w) => window.__toasts.push(w)} />;
  return (
    <MindCard kind="consult" mode={consultMode(props.block, props.running)} label={\`Second opinion: \${props.block.question}\`} scope={props.block.key} actions={props.block.state === "running" ? controls : undefined}>
      <ConsultCard block={props.block} inMindCard />
    </MindCard>
  );
}
const resolvePeer = (id) => rows[id] ?? null;
// As Thread.tsx's PeerAsk and PeerAnswer: the question and answer drawn as the turn's words are, for the rich cases.
const words = (c, part) => (c.rich ? (text) => <Reply text={text} live={false} id={\`\${c.name}-\${part}\`} thread="" messageable={false} /> : undefined);
const onOpenPeer = (thread, project) => window.__opened.push([thread, project]);
function Page() {
  return (
    <div class="bd">
      <div class={{ scr: true, pd: true, phn: frame().phone }} data-mode={frame().mode}>
        <div class="th">
          <div class="msgs">
            <For each={blocks()} keyed={(c) => c.name}>
              {(c) => (
                <article class="ag" data-case={c().name}>
                  <h3 class="hd">
                    <Pg harness="claude-code" />
                    Workhorse <span class="role">Opus 5.5</span>
                  </h3>
                  <Switch>
                    <Match when={c().reply}>
                      <Reply text={c().reply} live={false} id={\`\${c().name}-r\`} thread="" messageable={false} />
                    </Match>
                    <Match when={c().block?.kind === "peer_ask"}>
                      <PeerAskCard block={c().block} resolvePeer={resolvePeer} onOpenPeer={onOpenPeer} renderQuestion={words(c(), "q")} renderAnswer={words(c(), "a")} />
                    </Match>
                    <Match when={c().block?.kind === "peer_answer"}>
                      <PeerAnswerCard block={c().block} resolvePeer={resolvePeer} onOpenPeer={onOpenPeer} renderAnswer={words(c(), "a")} />
                    </Match>
                    <Match when={c().block?.kind === "consult" && c().mind}>
                      <MindConsult block={c().block} running={true} />
                    </Match>
                    <Match when={c().block?.kind === "consult"}>
                      <ConsultCard block={c().block} renderAnswer={words(c(), "a")} />
                    </Match>
                  </Switch>
                  <p data-words="">The address book rejects network_tag, which the gateway has sent since yesterday.</p>
                </article>
              )}
            </For>
          </div>
        </div>
      </div>
    </div>
  );
}
const dispose = { now: null };
window.__mount = (list, f) => {
  setFrame(f);
  setCases(list);
  // A reply's shell block (Play) reads where its thread runs from the workspace's model: none here, so it runs nowhere.
  if (!dispose.now) dispose.now = render(() => <ModelContext value={{ projects: () => [], workspace: () => null }}><Page /></ModelContext>, document.getElementById("root"));
  return true;
};
// A thread's own reply said again (more words streaming in): its words drawn anew around its blocks.
window.__setReply = (name, reply) => (setCases((all) => all.map((c) => (c.name === name ? { ...c, reply } : c))), true);
window.__set = (name, entry, at) => (setCases((all) => all.map((c) => (c.name === name ? { ...c, entry, at: at ?? c.at } : c))), true);
window.__unmount = () => { dispose.now?.(); dispose.now = null; document.getElementById("root").replaceChildren(); return true; };
// How tall a box's words are, as the card measures them: its blocks to the last one's end (a clipped box is no scroller,
// so its scroll height is not theirs), from its own top however it is scrolled.
window.__fullOf = (e) => {
  const top = e.getBoundingClientRect().top;
  if (!e.children.length) { const r = document.createRange(); r.selectNodeContents(e); return r.getBoundingClientRect().bottom - top + e.scrollTop; }
  return Math.max(...[...e.children].map((k) => k.getBoundingClientRect().bottom - top)) + e.scrollTop;
};
window.__ready = true;
`;

// Every interval the page starts and stops, so a ticking clock that outlives its card is seen.
const TIMERS = `(() => {
  const live = new Set(), warm = new Set();
  const set = window.setInterval.bind(window), clear = window.clearInterval.bind(window);
  window.setInterval = (f, ms, ...a) => { const id = set(f, ms, ...a); if (ms === 1000) live.add(id); if (ms === 15000) warm.add(id); return id; };
  window.clearInterval = (id) => { live.delete(id); warm.delete(id); return clear(id); };
  window.__ticking = () => live.size;
  // A paused turn's warm session moves every 15 s: counted apart, so the clocks above stay the second's alone.
  window.__warmTicking = () => warm.size;
})();`;

/**
 * Builds the page: its root (index.html, entry.tsx) under node_modules/.cache, which git ignores, so a build that dies
 * leaves nothing the app's own build would take for a change; what it builds, into `out`, outside the checkout.
 */
async function buildPage(dir, out) {
  // The cards' page scrolls as a document. The app's frame holds the page itself still (app.css: `html, body` hidden,
  // `body` clip and fixed to the window; only its panes scroll), and this page has no pane: every card below the first
  // screen stood out of reach, so the finger's probe, which brings each link into view first, read nothing at all there
  // (834 and 390, the coarse passes). Weighed over app.css's `html`/`body` by `:root`, whatever order the sheets load in.
  const PAGE = "html:root,:root>body{height:auto;overflow:visible}:root>body{position:static}";
  writeFileSync(join(dir, "index.html"), `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>cards</title><style>${PAGE}</style><script>${TIMERS}</script></head><body><div id="root"></div><script type="module" src="./entry.tsx"></script></body></html>`);
  // The app's sources from wherever the root is: ENTRY names them as "../src/…".
  const src = relative(dir, join(APP, "src")).split("\\").join("/");
  writeFileSync(join(dir, "entry.tsx"), ENTRY(stylesheets()).replaceAll('"../src/', `"${src}/`));
  // The engine's copy, stood in for: every import of src/sync.ts takes the app's own module with the() and read
  // swapped for the page's (window.__the, window.__read), so the reply renderer's chips read the rows the page holds.
  // Only those two: an explicit export wins over the ones export-star passes on.
  const SYNC = join(APP, "src", "sync.ts");
  const STAND = join(dir, "sync-stand.ts");
  writeFileSync(
    STAND,
    `export * from ${J(SYNC)};\nexport function the() { const t = globalThis.__the; if (!t) throw new Error("not started"); return t; }\nexport function read(name, args = {}) { return globalThis.__read ? globalThis.__read(name, args) : Promise.reject(new Error("offline")); }\n`,
  );
  const stand = {
    name: "peer-consult-sync-stand",
    enforce: "pre",
    async resolveId(source, importer, opts) {
      if (!importer || importer === STAND || !/(^|\/)sync(\.ts)?$/.test(source)) return null;
      const r = await this.resolve(source, importer, { ...opts, skipSelf: true });
      return r && r.id === SYNC ? STAND : r;
    },
  };
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  await build({
    root: dir,
    configFile: false,
    logLevel: "warn",
    plugins: [stand, solid()],
    define: { __PILL_APP_VERSION__: J("") },
    resolve: { alias: SYNC_ALIAS },
    worker: { format: "es" },
    build: { outDir: out, emptyOutDir: true, target: "es2022", sourcemap: false },
    publicDir: join(APP, "public"),
  });
}

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".png": "image/png", ".json": "application/json" };
function serve(root) {
  const server = createServer(async (req, res) => {
    let path;
    try {
      path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    } catch {
      return res.writeHead(400).end(); // a malformed escape (`/%zz`)
    }
    const file = join(root, path === "/" ? "index.html" : path);
    if (!file.startsWith(root + sep)) return res.writeHead(403).end();
    try {
      const body = await readFile(file);
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  return new Promise((r) => server.listen(0, "127.0.0.1", () => r(server)));
}

/** A headless Chrome on the page, spoken to over its debugging protocol: run, until, and what the page said. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const browser = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  let ws = null;
  // Each step of the way down on its own: one that fails never keeps the next from running.
  const close = async () => {
    try {
      ws?.close();
    } catch {}
    try {
      browser.kill("SIGKILL");
    } catch {}
    await sleep(200);
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  try {
    return await drive(url, browser, (w) => (ws = w), close);
  } catch (e) {
    await close();
    throw e;
  }
}

async function drive(url, browser, setWs, close) {
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    browser.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    browser.on("exit", (c) => rej(new Error(`the browser stopped (${c}): ${text.slice(-1500)}`)));
  });
  const ws = new WebSocket(wsUrl);
  setWs(ws);
  await new Promise((r, j) => ((ws.onopen = r), (ws.onerror = () => j(new Error("the browser's socket did not open")))));
  let n = 0;
  const waiting = new Map();
  const said = [];
  const thrown = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.consoleAPICalled") said.push({ level: m.params.type, text: (m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" ") });
    else if (m.method === "Log.entryAdded") said.push({ level: m.params.entry.level, text: `[${m.params.entry.source}] ${m.params.entry.text}` });
    else exceptionSaid(said, thrown, m);
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((res, rej) => {
      const id = ++n;
      waiting.set(id, { resolve: res, reject: rej });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const s = (method, params) => send(method, params, sessionId);
  await s("Page.enable");
  await s("Runtime.enable");
  await s("Log.enable");
  await s("Page.navigate", { url });
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 10_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}`);
      await sleep(50);
    }
  };
  return {
    run,
    until,
    said,
    send: s,
    async viewport(width, height, coarse) {
      await s("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: width <= 600 });
      await s("Emulation.setTouchEmulationEnabled", coarse ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await s("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: coarse ? "coarse" : "fine" }, { name: "hover", value: coarse ? "none" : "hover" }] }).catch(() => null);
    },
    /** A Tab (Shift+Tab, back) as the keyboard presses it: the page's own focus order, never a script's focus(). */
    async tab(back = false) {
      await s("Emulation.setFocusEmulationEnabled", { enabled: true }).catch(() => null);
      for (const type of ["rawKeyDown", "keyUp"]) await s("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, nativeVirtualKeyCode: 9, modifiers: back ? 8 : 0 });
    },
    /** A picture of what the selectors match, top of the first to bottom of the last, at the page's full width. */
    async shotOf(selectors, path) {
      const box = await run(`(() => { const rs = ${JSON.stringify(selectors)}.map((q) => document.querySelector(q)?.getBoundingClientRect()).filter(Boolean); const top = Math.min(...rs.map((r) => r.top)) + scrollY, bottom = Math.max(...rs.map((r) => r.bottom)) + scrollY; return { y: Math.max(0, top - 12), h: bottom - top + 24, w: document.documentElement.clientWidth }; })()`);
      // A .webp is evidence to hand on (Step 3's review): at one device pixel to a CSS pixel, compressed; else a PNG as drawn.
      const webp = path.endsWith(".webp");
      const g = await s("Page.captureScreenshot", { format: webp ? "webp" : "png", ...(webp ? { quality: 60 } : {}), captureBeyondViewport: true, clip: { x: 0, y: box.y, width: box.w, height: box.h, scale: webp ? 0.5 : 1 } });
      writeFileSync(path, Buffer.from(g.data, "base64"));
    },
    async shot(path) {
      const m = await s("Page.getLayoutMetrics");
      const size = m.cssContentSize ?? m.contentSize;
      const g = await s("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: size.width, height: size.height, scale: 1 } });
      writeFileSync(path, Buffer.from(g.data, "base64"));
    },
    close,
  };
}

/** layout-lint's own checks (spacing, overflow, inner scrollers, status dots, orange, contrast, phone targets), read out of it. */
function lintChecks() {
  const src = readFileSync(join(here, "layout-lint.mjs"), "utf8");
  const body = (start, end = "})()`;") => {
    const i = src.indexOf(start);
    assert.ok(i >= 0, `layout-lint.mjs has ${start}`);
    const from = i + start.length;
    const to = src.indexOf(end, from);
    assert.ok(to > from, `layout-lint.mjs ends ${start}`);
    return src.slice(from, to + end.length - 2);
  };
  const audit = new Function(`return \`${body("const AUDIT_EXPR = `")}\`;`)();
  const floors = new Function("phone", `return \`${body("const FLOORS_EXPR = (phone) => `")}\`;`);
  return { audit, floors };
}

// The fixtures: every state of board peer/v7, the answers that come later, and the compact Consult card's states. As
// the wire carries them (pill-proto): an entry holds no `at` of its own; a question holds when it was asked
// (`asked_at`) and a consult when it started (`started_at`), and each piece is stamped with when it was last said, which
// for a question re-said as answered is the answer's time. So every re-said card here has its piece at `now`.
function fixtures(now) {
  const asked = now - 72_000;
  const long = Array.from({ length: 10 }, (_, i) => `Point ${i + 1}: the settle step reads the ledger before it writes, so a retry after a landed write finds the row and returns it instead of writing a second one.`).join("\n\n");
  const backoffice = "thr_01M9DF68C0KN5V8R26FZKNZVJA";
  const yes = "Yes, on every withdrawal, since yesterday 14:02.";
  const answer = (more) => ({ kind: "peer_answer", ask_id: "pask_1", peer_thread: "thr_01M9DF68C0KN5V8R26FZKNZVJ9", peer_label: "Gateway work", answer: yes, ...more });
  return [
    { name: "waiting", at: now, entry: ask({ asked_at: asked }) },
    // Re-said as answered: the piece is the answer's, the head is still the ask's, and it waited 1 min 12 s.
    { name: "answered", at: asked + 72_000, entry: ask({ asked_at: asked, state: "answered", answer: yes, answered_at: asked + 72_000 }) },
    { name: "timed-out", at: asked + 300_000, entry: ask({ asked_at: asked, state: "timed_out" }) },
    { name: "late", at: asked + 660_000, entry: answer({ arrival: "late" }) },
    { name: "not-waiting", at: now, entry: ask({ asked_at: asked, blocking: false, wait_ms: null, state: "sent" }) },
    { name: "async-answer", at: asked + 240_000, entry: answer({ arrival: "async" }) },
    { name: "woke-answer", at: asked + 240_000, entry: answer({ ask_id: "pask_2", arrival: "woke", answer: "It does, since yesterday." }) },
    { name: "ended", at: now, entry: ask({ asked_at: asked, state: "ended", answered_at: asked - 1_020_000 }) },
    { name: "woke", at: asked + 72_000, entry: ask({ asked_at: asked, woke: true, state: "answered", answer: yes, answered_at: asked + 72_000 }) },
    { name: "incoming-answered", at: asked + 60_000, entry: ask({ asked_at: asked, direction: "incoming", peer_thread: backoffice, peer_label: "Backoffice", peer_role: "workhorse", state: "answered", answer: yes, answered_at: asked + 60_000 }) },
    { name: "incoming-waiting", at: now, entry: ask({ asked_at: asked, direction: "incoming", peer_thread: backoffice, peer_label: "Backoffice", peer_role: "workhorse", state: "waiting" }) },
    { name: "incoming-ended", at: now, entry: ask({ asked_at: asked, direction: "incoming", peer_thread: backoffice, peer_label: "Backoffice", peer_role: "workhorse", state: "ended", answered_at: asked + 30_000 }) },
    { name: "unknown-peer", at: now, entry: ask({ asked_at: asked, peer_thread: "thr_01M9DF68C0KN5V8R26FZKNZVJB", peer_label: "thr_01M9DF68C0KN5V8R26FZKNZVJB", state: "sent", blocking: false }) },
    { name: "consult-running", at: now, entry: consult({ started_at: now - 12_000 }) },
    { name: "consult-done", at: now, entry: consult({ started_at: asked, state: "done", answer: "Yes. The settle step reads the ledger first, so a retry finds the landed write and returns it.", duration_ms: 2400 }) },
    { name: "consult-long", at: now, entry: consult({ started_at: asked, harness: null, effort: null, role_name: null, model: "claude-opus-5-5[1m]", read_only: true, state: "done", answer: long, duration_ms: 41_000, question: `Read the settle step and the ledger writer and say whether a retry can double-write. ${"Consider every path through the retry loop, the timeout handler and the cancellation branch. ".repeat(10)}` }) },
    { name: "consult-failed", at: now, entry: consult({ started_at: asked, state: "failed", error: "thr_01M9B4MHH1STZQ13ARPZQXGEZ7 not found: Error at reduce/run.rs:781" }) },
    { name: "consult-busy", at: now, entry: consult({ started_at: asked, state: "failed", error: "529 overloaded_error: Overloaded" }) },
    { name: "consult-timed-out", at: now, entry: consult({ started_at: asked, model: "gemini-4-neon", harness: "antigravity", state: "timed_out", duration_ms: 60_000 }) },
    { name: "consult-async-timed-out", at: now, entry: consult({ started_at: asked, blocking: false, state: "timed_out", duration_ms: 60_000 }) },
    // Peer replies drawn as the thread's words: code as code, ids as live chips, bold as bold, six lines until opened.
    ...RICH.map((r) => ({ ...r, rich: true, at: r.at(asked), entry: r.entry(asked) })),
    // A second opinion's answer drawn as the thread's words: a table (the renderer's own block, beside its words) first.
    { name: "consult-rich", rich: true, at: now, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJN", started_at: asked, state: "done", answer: CONSULT_TABLE, duration_ms: 3100 }) },
    // The thread's own words, no card: a shell block (Play) and a fenced block, each with a line too long for the column.
    { name: "thread-reply", at: now, entry: { kind: "reply" }, reply: THREAD_REPLY },
    // Detachable Ops Phase 3b: in the background, paused (with what it said, with nothing, long ago), a follow-up, and
    // the shell's foot with Pause and Stop, waited on and in the background. Last, so one picture holds them.
    { name: "consult-background", at: now, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJB", started_at: now - 34_000, blocking: false }) },
    { name: "consult-paused", at: now - 120_000, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJC", started_at: now - 124_100, state: "paused", answer: "So far: the settle step reads the ledger before it writes, so a retry would find the landed row.", duration_ms: 4100, settled_at: now - 120_000 }) },
    { name: "consult-paused-empty", at: now - 60_000, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJD", started_at: now - 61_000, state: "paused", answer: "Paused", duration_ms: 1000, settled_at: now - 60_000 }) },
    { name: "consult-paused-expired", at: now - 25 * 60_000, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJE", started_at: now - 25 * 60_000 - 3000, state: "paused", answer: "So far: the ledger read is first.", duration_ms: 3000, settled_at: now - 25 * 60_000 }) },
    { name: "consult-paused-superseded", at: now - 90_000, superseded: true, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJF", started_at: now - 94_000, state: "paused", answer: "So far: the ledger read is first.", duration_ms: 4000, settled_at: now - 90_000 }) },
    {
      name: "consult-turn-n",
      at: now,
      entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJF", turn: 2, started_at: now - 9_000, state: "done", question: "Go on from where you paused: does the timeout handler retry too?", answer: "It does not: the handler only logs and returns, so the one retry is the settle loop's.", duration_ms: 8_200 }),
      history: [{ turn: 1, at: now - 94_000, end: now - 90_000, question: "Is retrying the settle step safe when the ledger write already landed?", state: "paused", answer: "So far: the ledger read is first.", error: null, durationMs: 4000, blocking: true }],
    },
    {
      name: "consult-turn-3",
      at: now,
      entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJG", turn: 3, started_at: now - 2_000, state: "paused", answer: "Paused", question: "And the cancellation branch?", duration_ms: 2_000, settled_at: now - 1_000 }),
      history: [
        { turn: 1, at: now - 300_000, end: now - 290_000, question: "Is retrying the settle step safe?", state: "done", answer: "Yes, the write is idempotent.", error: null, durationMs: 10_000, blocking: true },
        { turn: 2, at: now - 200_000, end: now - 140_000, question: "And under load?", state: "timed_out", answer: null, error: "deadline exceeded", durationMs: 60_000, blocking: false },
      ],
    },
    { name: "mind-holds", mind: true, at: now, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJH", started_at: now - 8_000 }) },
    { name: "mind-background", mind: true, at: now, entry: consult({ consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJJ", started_at: now - 41_000, blocking: false }) },
  ];
}

/** The ids the rich cases name, and the titles their chips say. */
const THR = "thr_01M9DF68C0KN5V8R26FZKNZVJK";
const ITM = "itm_01M9DF68C0KN5V8R26FZKNZVJM";
const RICH_LONG_Q = `Before the wave merges, read \`PeerCard.tsx\` and \`peer-consult.css\` and say whether the clamp holds. ${"Check the question and the answer, Dark and Light, at a desktop's, an iPad's and a phone's width, with the code in `.xq` and `.xa-b` kept whole. ".repeat(5)}`;
const RICH_LONG_A = [
  "Yes, with **two** notes:",
  "- `useClamp` measures again when the words are drawn anew, so the renderer arriving late never leaves a stale fade.",
  "- `.peer .xa` reads at `--t-ui`, so the answer's own **bold** stands out.",
  ...Array.from({ length: 6 }, (_, i) => `Check ${i + 1}: the toggle stays on the card's start edge, \`.peer-more\` takes 44px under a finger, and nothing runs sideways.`),
].join("\n\n");
/** A second opinion's answer that opens on a table, then its words. */
const CONSULT_TABLE = [
  "```table",
  J({ title: "Settle paths", columns: [{ key: "path", label: "Path" }, { key: "safe", label: "Safe" }], rows: [{ path: "retry", safe: "Yes" }, { path: "timeout", safe: "Yes" }] }),
  "```",
  "",
  "Both read the ledger first.",
].join("\n");
/** A thread's reply: a command (Play) and a fenced block, each with a line too long for any column, so Wrap has work. */
const LONG_CMD = `curl -fsSL https://releases.pill.dev/redpill/${"a1b2c3d4".repeat(16)}/pill-node.tar.gz`;
const TS_CODE = [`const release = { channel: "redpill", url: "https://releases.pill.dev/redpill/${"e5f6a7b8".repeat(16)}" };`, "export default release;", "console.log(release.channel);"].join("\n");
const THREAD_REPLY = ["Fetch the build:", "", "```sh", LONG_CMD, "```", "", "Then check its config:", "", "```ts", TS_CODE, "```"].join("\n");
/** A reply that opens on a shell block (Play), its words, and another shell block below the six lines. */
const RICH_PLAY_Q = "```sh\ngit diff --stat\n```\n\nIs that the whole change?";
const RICH_PLAY_A = [
  "```sh\nnpm test\n```",
  ...Array.from({ length: 6 }, (_, i) => `Step ${i + 1}: run it from the app's folder, then read the summary at its end before the wave merges.`),
  "```sh\nnpm run build\n```",
].join("\n\n");
/**
 * Peer cards drawn through the reply renderer: a short answered one, one from another session, a long one, a late one,
 * and one whose question and answer open on a shell block.
 */
const RICH = [
  {
    name: "rich-answered",
    at: (asked) => asked + 72_000,
    entry: (asked) => ask({ ask_id: "pask_r1", asked_at: asked, state: "answered", question: `Does \`Thread.tsx\` still draw the \`.me\` bubble for \`${THR}\`?`, answer: "Yes. **`Reply`** draws it now, and `peer-consult.css` keeps its words at `--t-ui`.", answered_at: asked + 72_000 }),
  },
  {
    name: "rich-incoming",
    at: (asked) => asked + 60_000,
    entry: (asked) => ask({ ask_id: "pask_r2", asked_at: asked, direction: "incoming", peer_thread: "thr_01M9DF68C0KN5V8R26FZKNZVJA", peer_label: "Backoffice", peer_role: "workhorse", state: "answered", question: "Which task holds the chip work?", answer: `It is ${ITM}, in review now.`, answered_at: asked + 60_000 }),
  },
  {
    name: "rich-long",
    at: (asked) => asked + 72_000,
    entry: (asked) => ask({ ask_id: "pask_r3", asked_at: asked, state: "answered", question: RICH_LONG_Q, answer: RICH_LONG_A, answered_at: asked + 72_000 }),
  },
  {
    name: "rich-late",
    at: (asked) => asked + 660_000,
    entry: () => ({ kind: "peer_answer", ask_id: "pask_r4", peer_thread: "thr_01M9DF68C0KN5V8R26FZKNZVJ9", peer_label: "Gateway work", arrival: "late", answer: RICH_LONG_A }),
  },
  {
    name: "rich-code",
    at: (asked) => asked + 72_000,
    entry: (asked) => ask({ ask_id: "pask_r6", asked_at: asked, state: "answered", question: "Which channel and soak does the release use?", answer: "Both, as set:\n\n```ts\nexport const channel = \"redpill\";\nexport const soakHours = 24;\n```", answered_at: asked + 72_000 }),
  },
  {
    name: "rich-play",
    at: (asked) => asked + 72_000,
    entry: (asked) => ask({ ask_id: "pask_r5", asked_at: asked, state: "answered", question: RICH_PLAY_Q, answer: RICH_PLAY_A, answered_at: asked + 72_000 }),
  },
];
const RICH_NAMES = RICH.map((r) => r.name);

/** The Phase 3b cases, last in the list: one picture holds them. */
const PHASE3B = ["consult-background", "consult-paused", "consult-paused-empty", "consult-paused-expired", "consult-paused-superseded", "consult-turn-n", "consult-turn-3", "mind-holds", "mind-background"];
/** The clocks a list starts: one for each card that waits or runs. */
const clocks = (list) => list.filter((c) => (c.entry.kind === "consult" && (c.entry.state ?? "running") === "running") || (c.entry.kind === "peer_ask" && c.entry.state === "waiting" && c.entry.direction !== "incoming")).length;

const VIEWPORTS = [
  [1440, 900, false],
  [834, 1194, true],
  [390, 844, true],
];

const SHOTS = process.env.PEER_CONSULT_SHOTS || process.env.SHOTS || null;

// The page, built and served once for the browser tests, and everything it made taken down after them, each step on
// its own so one that fails never keeps the rest from running: no temp folder, server or browser outlives the file.
const page$ = { root: null, out: null, server: null, url: null, browsers: new Set() };
before(async () => {
  if (!process.env.CHROME) return;
  const cache = join(APP, "node_modules", ".cache");
  mkdirSync(cache, { recursive: true });
  page$.root = mkdtempSync(join(cache, "peer-consult-"));
  page$.out = mkdtempSync(join(tmpdir(), "pill-peer-consult-"));
  await buildPage(page$.root, page$.out);
  page$.server = await serve(page$.out);
  page$.url = `http://127.0.0.1:${page$.server.address().port}/`;
});
after(async () => {
  for (const b of page$.browsers) await b.close().catch(() => {});
  if (page$.server) await new Promise((r) => page$.server.close(() => r())).catch(() => {});
  for (const dir of [page$.root, page$.out]) {
    try {
      if (dir) rmSync(dir, { recursive: true, force: true });
    } catch {}
  }
});

/** A browser on the built page, closed with the test (and by `after`, whatever happens). */
async function browse(t) {
  assert.ok(page$.url, "the page was built and served");
  const page = await openChrome(page$.url);
  page$.browsers.add(page);
  t.after(async () => {
    page$.browsers.delete(page);
    await page.close().catch(() => {});
  });
  return page;
}

test("every peer and consult card, Dark and Light, at 1440, 834 and 390: words, edges, targets, overflow, the floors", { skip: !process.env.CHROME && "CHROME is not set: the path to a headless Chrome" }, async (t) => {
  const lint = lintChecks();
  const page = await browse(t);
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  {
    await page.until("window.__ready === true", 20_000);
    let list = fixtures(Date.now());
    let checked = 0;
    for (const mode of ["ink", "paper"]) {
      for (const [w, h, coarse] of VIEWPORTS) {
        const at = `${w}x${h} ${mode === "ink" ? "Dark" : "Light"}`;
        const phone = w <= 600;
        await page.viewport(w, h, coarse);
        list = fixtures(Date.now());
        await page.run(`window.__mount(${J(list)}, ${J({ mode, phone })})`);
        await page.until(`document.querySelectorAll('.msgs > .ag').length === ${list.length} && document.fonts.status === 'loaded'`);
        await sleep(250);
        if (coarse) assert.equal(await page.run("matchMedia('(pointer: coarse)').matches"), true, `${at}: a coarse pointer`);
        // The rich cases' words drawn by the reply renderer (its WebAssembly here), their ids made chips: seven, the
        // shell-block case's question and answer words, each a slot of its own beside its Play blocks, and the fenced
        // block case's question and answer.
        await page.until(`(() => { const w = [...document.querySelectorAll(${J(RICH_NAMES.map((n) => `[data-case=${n}] .peer .pz-w`).join(", "))})]; return w.length === 11 && w.every((e) => !e.classList.contains('plain')) && document.querySelectorAll('.peer .ech').length === 2; })()`, 20_000);
        await sleep(150);

        // The words of each state, as board peer/v7 writes them.
        const seen = await page.run(`(() => {
          const out = {};
          // The words as read: a flex row's parts apart, running text as it runs.
          const words = (n) => n.nodeType !== 1 ? n.textContent : [...n.childNodes].map(words).join(/flex|grid/.test(getComputedStyle(n).display) ? ' ' : '');
          const said = (el) => words(el).replace(/\\s+/g, ' ').replace(/ ,/g, ',').trim();
          for (const a of document.querySelectorAll('.msgs > .ag')) {
            const c = a.querySelector('.peer, .cns');
            if (!c) { out[a.dataset.case] = null; continue; }
            const t = (sel) => [...c.querySelectorAll(sel)].map(said);
            out[a.dataset.case] = { cls: c.className, label: c.getAttribute('aria-label'), head: t(':scope > .xh .pw, :scope > .cns-h .cns-w')[0], time: t(':scope > .xh > .q, :scope > .cns-h > .cns-t')[0] ?? null, tag: t(':scope > .xt'), q: t(':scope > .xq, :scope > .cns-q')[0], a: t(':scope > .xa, :scope > .cns-a, :scope > .cns-e'), status: c.querySelector('[role=status]') ? said(c.querySelector('[role=status]')) : null, more: t(':scope > .cns-more') };
          }
          return out;
        })()`);
        const q = "Does the gateway send network_tag on every withdrawal now, and since when?";
        const yes = "Yes, on every withdrawal, since yesterday 14:02.";
        const S = (name) => {
          assert.ok(seen[name], `${at}: ${name} drew a card: ${J(seen)}`);
          return seen[name];
        };
        assert.equal(S("waiting").cls, "peer");
        assert.equal(S("waiting").label, "A question to another session");
        assert.equal(S("waiting").head, "Asked Gateway work");
        assert.match(S("waiting").time, /^\d\d:\d\d$/);
        assert.equal(S("waiting").q, q);
        assert.match(S("waiting").status, /^Waiting for Gateway work 1 min (1\d|[2-5]\d) s$/, J(S("waiting")));
        assert.deepEqual(S("answered").a, [`${yes} after 1 min 12 s`], "re-said at its answer, it still says how long it waited");
        // Every question heads with when it was asked, never when its piece was last said.
        const askedClock = await page.run(`(() => { const d = new Date(${list.find((c) => c.name === "answered").entry.asked_at}); return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0'); })()`);
        for (const name of ["waiting", "answered", "timed-out", "not-waiting", "ended", "woke", "incoming-answered", "incoming-waiting", "incoming-ended"]) assert.equal(S(name).time, askedClock, `${at}: ${name} heads with the time it was asked`);
        assert.deepEqual(S("answered").tag, []);
        assert.deepEqual(S("timed-out").a, ["No answer in 5 min. Went on without it"]);
        assert.equal(S("late").cls, "peer lt");
        assert.equal(S("late").label, "A late answer");
        assert.equal(S("late").head, "Answer from Gateway work");
        assert.deepEqual(S("late").tag, ["Arrived later"]);
        assert.deepEqual(S("late").a, [yes]);
        assert.deepEqual(S("not-waiting").tag, ["Not waiting"]);
        assert.deepEqual(S("not-waiting").a, []);
        assert.equal(S("not-waiting").status, null);
        assert.deepEqual(S("async-answer").tag, ["Arrived later, at its next step"]);
        assert.deepEqual(S("woke-answer").tag, ["Arrived later, woke this session"]);
        assert.match(S("ended").a[0], /^Came back: Gateway work ended at \d\d:\d\d$/);
        assert.equal(S("woke").head, "Woke Gateway work to ask");
        assert.deepEqual(S("woke").a, [`${yes} after 1 min 12 s`]);
        assert.equal(S("incoming-answered").cls, "peer in");
        assert.equal(S("incoming-answered").label, "A question from another session");
        assert.equal(S("incoming-answered").head, "Workhorse, Backoffice asked");
        assert.match(S("incoming-answered").a[0], new RegExp(`^${yes.replace(/\./g, "\\.")} \\d\\d:\\d\\d$`));
        assert.equal(S("incoming-waiting").status, "Answers after the step it is on");
        assert.match(S("incoming-ended").a[0], /^Session ended at \d\d:\d\d$/, "the asked side's own session ended, never said as the asker's");
        assert.equal(S("unknown-peer").head, "Asked another session", "a session with no row and an id for a label is never named by the id");
        // The compact Consult card: who, how long, the question, the answer; never a pal, an Open or a helper list.
        assert.equal(S("consult-running").cls, "cns");
        assert.equal(S("consult-running").label, "A second opinion from GPT-6.1 Sol");
        assert.equal(S("consult-running").head, "Consulting GPT-6.1 Sol, high effort, as Reviewer");
        assert.match(S("consult-running").time, /^(1\d|[2-5]\d) s$/);
        assert.equal(S("consult-done").head, "Consulted GPT-6.1 Sol, high effort, as Reviewer");
        assert.equal(S("consult-done").time, "Took 2.4 s");
        assert.deepEqual(S("consult-done").a, ["Yes. The settle step reads the ledger first, so a retry finds the landed write and returns it."]);
        assert.deepEqual(S("consult-done").more, []);
        assert.equal(S("consult-long").head, "Consulted Opus 5.5, Read-only");
        assert.equal(S("consult-long").time, "Took 41 s");
        assert.deepEqual(S("consult-long").more, ["Show full question", "Show full answer"]);
        assert.equal(S("consult-failed").time, "Failed");
        assert.deepEqual(S("consult-failed").a, ["GPT-6.1 Sol could not answer this time"], "the machine's error never reaches the screen");
        assert.equal(S("consult-timed-out").time, "Timed out");
        assert.deepEqual(S("consult-timed-out").a, ["No answer in 1 min. Went on without it"]);
        assert.deepEqual(S("consult-busy").a, ["GPT-6.1 Sol could not answer. The model is busy right now"], "a known cause, in the app's words");
        assert.deepEqual(S("consult-async-timed-out").a, ["No answer in 1 min"], "a consult not waited on was not gone on without");
        // The marks: a failure's is the fault mark; the ended line's the info mark (v7's i-info is the app's i-help).
        const marks = await page.run(`({ failed: document.querySelector('[data-case=consult-failed] .cns-t use')?.getAttribute('href'), ended: document.querySelector('[data-case=ended] .xe use')?.getAttribute('href'), incoming: document.querySelector('[data-case=incoming-ended] .xe use')?.getAttribute('href') })`);
        assert.deepEqual(marks, { failed: "#i-fault", ended: "#i-help", incoming: "#i-help" });
        // A harness's mark beside the model is the bubble's size, 14px (board9a's scoped .pd .pg is 16).
        assert.deepEqual(await page.run(`(() => { const r = document.querySelector('[data-case=consult-done] .cns-h > .pg').getBoundingClientRect(); return [r.width, r.height]; })()`), [14, 14]);
        // Icons stand where v7 puts them: the head's 2px down, an answer line's 1px.
        assert.deepEqual(await page.run(`[getComputedStyle(document.querySelector('[data-case=answered] .xh > .ic')).marginTop, getComputedStyle(document.querySelector('[data-case=answered] .xa > .ic')).marginTop]`), ["2px", "1px"]);
        // Only an answer that is cut is faded: a short one is shown whole and plain; a long one, folded, fades.
        const masks = await page.run(`[...document.querySelectorAll('.cns-a')].map((a) => [a.closest('[data-case]').dataset.case, getComputedStyle(a).maskImage, getComputedStyle(a).webkitMaskImage, a.hasAttribute('data-long')])`);
        for (const [name, mask, webkit, long] of masks) {
          // consult-rich: a table and its line, past six lines by fewer than three with a mouse, so drawn whole (useClamp.ts
          // `WORTH`), and by more with a finger's taller rows, so cut and faded: whichever it says it is (`data-long`).
          if (name === "consult-long" || (name === "consult-rich" && long)) assert.notEqual(mask === "none" && webkit === "none", true, `${at}: ${name}, folded, fades`);
          else assert.deepEqual([mask, webkit], ["none", "none"], `${at}: ${name}, a short answer, is not faded`);
        }
        assert.equal(await page.run("document.querySelectorAll('.cns .hb-pal, .cns .hb-a, .cns .hb-n, .cns canvas, .cns .btn').length"), 0, "a consult is no helper card");

        // Detachable Ops Phase 3b: in the background, paused, followed up; tokens only, never a sentence of status.
        assert.equal(S("consult-background").head, "Consulting GPT-6.1 Sol, high effort, as Reviewer, Background");
        assert.match(S("consult-background").time, /^(3\d|[4-5]\d) s$/);
        assert.equal(S("consult-paused").head, "Paused GPT-6.1 Sol, high effort, as Reviewer");
        assert.equal(S("consult-paused").time, "Ran 4.1 s", "the head says Paused once; its end only how long it ran");
        assert.deepEqual(S("consult-paused").a, ["So far: the settle step reads the ledger before it writes, so a retry would find the landed row."]);
        assert.deepEqual(S("consult-paused-empty").a, [], "a pause that said nothing never echoes Paused as its answer");
        const p3 = await page.run(`(() => {
          const words = (n) => n.nodeType !== 1 ? n.textContent : [...n.childNodes].map(words).join(/flex|grid/.test(getComputedStyle(n).display) ? ' ' : '');
          const said = (el) => el ? words(el).replace(/\\s+/g, ' ').replace(/ ,/g, ',').trim() : null;
          const q = (name, sel) => document.querySelector('[data-case=' + name + '] ' + sel);
          const out = {};
          for (const name of ${J(PHASE3B)}) out[name] = { warm: said(q(name, '.cns > .cns-warm')), hm: said(q(name, '.cns > .cns-hm')), hist: q(name, '.cns-hist') ? !q(name, '.cns-hist').hidden && getComputedStyle(q(name, '.cns-hist')).display !== 'none' : null, head: said(q(name, '.cns-w')), foot: [...document.querySelectorAll('[data-case=' + name + '] .mc-f > .mc-a > .btn')].map((b) => [b.textContent.trim(), b.getAttribute('aria-label'), b.disabled]), mode: q(name, '.mc-m') ? said(q(name, '.mc-m')) : null, dataMode: q(name, '.mc')?.dataset.mode ?? null, saysIt: (document.querySelector('[data-case=' + name + ']')?.innerText ?? '').includes('Waiting on it'), saysBg: (document.querySelector('[data-case=' + name + ']')?.innerText ?? '').includes('In the background'), saysYou: (document.querySelector('[data-case=' + name + ']')?.innerText ?? '').includes('Waiting on you') };
          return out;
        })()`);
        assert.equal(p3["consult-paused"].warm, "Warm session, 18 min left");
        assert.equal(p3["consult-paused-empty"].warm, "Warm session, 19 min left");
        assert.equal(p3["consult-paused-expired"].warm, "Session expired");
        assert.equal(p3["consult-paused-superseded"].warm, null, "a turn a follow-up took over says no warm session");
        for (const name of ["consult-background", "consult-turn-n", "mind-holds", "mind-background"]) assert.equal(p3[name].warm, null, `${at}: ${name} has no warm session`);
        assert.equal(p3["consult-turn-n"].head, "Consulted GPT-6.1 Sol, high effort, as Reviewer, Turn 2");
        assert.equal(p3["consult-turn-n"].hm, "1 earlier turn");
        assert.equal(p3["consult-turn-n"].hist, false, "folded until opened");
        assert.equal(p3["consult-turn-3"].hm, "2 earlier turns");
        assert.equal(p3["consult-turn-3"].head, "Paused GPT-6.1 Sol, high effort, as Reviewer, Turn 3");
        assert.equal(p3["consult-turn-3"].warm, "Warm session, 20 min left");
        assert.equal(p3["consult-paused"].hm, null, "a first turn has nothing earlier");
        // The shell's foot: Pause and Stop; the card's head never says Background. The shell says no mode word at all
        // ("Waiting on it" is the tray's, #31596; owner, 20 Dec 2026: nor "In the background", nor "Waiting on you"): its
        // mode kept on the shell's data-mode only, no `.mc-m` anywhere on it.
        assert.equal(p3["mind-holds"].mode, null);
        assert.equal(p3["mind-holds"].saysIt, false, `${at}: no "Waiting on it" on the card`);
        assert.equal(p3["mind-holds"].dataMode, "holds");
        assert.equal(p3["mind-background"].mode, null, `${at}: no "In the background" in the foot`);
        assert.equal(p3["mind-background"].saysBg, false, `${at}: no "In the background" on the card`);
        assert.equal(p3["mind-background"].dataMode, "background", `${at}: its mode kept on the shell`);
        assert.equal(p3["mind-background"].head, "Consulting GPT-6.1 Sol, high effort, as Reviewer", "inside the shell the head never says Background");
        for (const name of ["mind-holds", "mind-background"]) assert.equal(p3[name].saysYou, false, `${at}: ${name} says no Waiting on you`);
        for (const name of ["mind-holds", "mind-background"]) assert.deepEqual(p3[name].foot, [["Pause", "Pause second opinion from GPT-6.1 Sol", false], ["Stop", "Stop second opinion from GPT-6.1 Sol", false]], `${at}: ${name}`);
        // Nothing in a card or its shell is a live region: the column holds none (live-regions.test.mjs).
        assert.deepEqual(await page.run(`[...document.querySelectorAll('.cns, .mc')].flatMap((c) => [...c.querySelectorAll('[role=status],[role=alert],[role=log],output,[aria-live]:not([aria-live="off"])')]).map((e) => e.outerHTML.slice(0, 80))`), [], `${at}: no live region in a consult`);

        // Peer replies drawn as the thread's words (Direction A): code as code, ids as live chips titled by what they
        // name, bold as bold on answer words at the interface's weight, never a backtick or an id on the screen.
        const rich = await page.run(`(() => {
          const q = (name, sel) => [...document.querySelectorAll('[data-case=' + name + '] ' + sel)];
          const text = (els) => els.map((e) => e.textContent.replace(/\\s+/g, ' ').trim());
          const out = {};
          for (const name of ${J(RICH_NAMES)}) {
            const c = document.querySelector('[data-case=' + name + '] .peer');
            const box = (sel) => { const e = c.querySelector(sel); return e ? { long: e.hasAttribute('data-long'), h: e.clientHeight, full: window.__fullOf(e), clip: getComputedStyle(e).overflowY, mask: getComputedStyle(e).maskImage !== 'none' || getComputedStyle(e).webkitMaskImage !== 'none' } : null; };
            out[name] = {
              qCode: text(q(name, '.xq [data-markdown=code]')),
              aCode: text(q(name, '.xa-b [data-markdown=code]')),
              qChips: text(q(name, '.xq .ech .echt')),
              aChips: text(q(name, '.xa-b .ech .echt')),
              strong: text(q(name, '.xa-b [data-markdown=strong]')),
              ticks: c.innerText.includes('\u0060'),
              weight: getComputedStyle(c.querySelector('.xa-b')).fontWeight,
              strongWeight: c.querySelector('.xa-b [data-markdown=strong]') ? getComputedStyle(c.querySelector('.xa-b [data-markdown=strong]')).fontWeight : null,
              size: getComputedStyle(c.querySelector('.xa-b .pz-w')).fontSize,
              line: getComputedStyle(c.querySelector('.xa-b .pz-w')).lineHeight,
              q: box('.xq'),
              a: box('.xa-b'),
              more: text(q(name, '.peer > .peer-more')),
              qChipInk: c.querySelector('.xq .ech') ? [getComputedStyle(c.querySelector('.xq .ech')).color, getComputedStyle(c.querySelector('.xq')).color, getComputedStyle(c).color] : null,
            };
          }
          return out;
        })()`);
        const R = rich;
        assert.deepEqual(R["rich-answered"].qCode, ["Thread.tsx", ".me"], `${at}: the question's code as code`);
        assert.deepEqual(R["rich-answered"].qChips, ["Peer reply chips"], `${at}: a thread named by id is a live chip, titled`);
        assert.deepEqual(R["rich-answered"].aCode, ["Reply", "peer-consult.css", "--t-ui"]);
        assert.deepEqual(R["rich-answered"].strong, ["Reply"]);
        assert.deepEqual(R["rich-incoming"].aChips, ["Native chips in peer replies"], `${at}: a task named by id in the answer is a chip`);
        for (const name of RICH_NAMES) {
          const r = R[name];
          assert.equal(r.ticks, false, `${at}: ${name} shows no backtick`);
          assert.equal(r.weight, "500", `${at}: ${name}'s answer at the interface's weight, not bold`);
          if (r.strongWeight) assert.equal(r.strongWeight, "600", `${at}: ${name}'s own bold stands out`);
          assert.deepEqual([r.size, r.line], ["13px", "20px"], `${at}: ${name}'s words at the card's size, not a message's`);
        }
        // A chip in the question reads at the words' full strength, not the question's grey.
        const [chipInk, qInk, cardInk] = R["rich-answered"].qChipInk;
        assert.notEqual(chipInk, qInk, `${at}: the question's chip is not its grey`);
        assert.equal(chipInk, cardInk, `${at}: the question's chip is the text's own colour`);
        // Six lines, faded only where cut; short words whole and plain, with no toggle.
        for (const name of ["rich-answered", "rich-incoming"]) {
          for (const part of ["q", "a"]) assert.deepEqual([R[name][part].long, R[name][part].mask], [false, false], `${at}: ${name}'s ${part}, short, is not cut`);
          assert.deepEqual(R[name].more, [], `${at}: ${name} has no toggle`);
        }
        for (const [name, parts, more] of [["rich-long", ["q", "a"], ["Show full question", "Show full answer"]], ["rich-late", ["a"], ["Show full answer"]]]) {
          for (const part of parts) {
            const b = R[name][part];
            assert.ok(b.long && b.mask && b.h <= 121 && b.full > b.h + 20, `${at}: ${name}'s ${part} is cut at six lines and fades: ${J(b)}`);
            assert.equal(b.clip, "clip", `${at}: ${name}'s ${part} is clipped, never a scroller`);
          }
          assert.deepEqual(R[name].more, more, `${at}: ${name}'s toggles`);
        }
        // A reply that opens on a shell block: the reply renderer puts Play (and a chart, a table, a page) beside its
        // words, a child of the question or the answer, never inside .pz-w. On the card's step, so it reads as a block
        // on the panel in Dark and Light, and flush with the box's top and bottom (no 10px of .cbk's own margin).
        const play = await page.run(`(() => {
          const c = document.querySelector('[data-case=rich-play] .peer');
          const probe = document.createElement('span');
          probe.style.background = 'var(--step)';
          c.appendChild(probe);
          const step = getComputedStyle(probe).backgroundColor;
          probe.remove();
          const part = (sel) => {
            const box = c.querySelector(sel), k = box.firstElementChild, last = box.lastElementChild;
            return { first: k.className, bg: getComputedStyle(k).backgroundColor, mt: getComputedStyle(k).marginTop, top: Math.round((k.getBoundingClientRect().top - box.getBoundingClientRect().top) * 10) / 10, last: last.className, mb: getComputedStyle(last).marginBottom, blocks: box.querySelectorAll(':scope > .cbk').length, inWords: box.querySelectorAll('.pz-w .cbk').length };
          };
          return { step, card: getComputedStyle(c).backgroundColor, q: part('.xq'), a: part('.xa-b') };
        })()`);
        assert.notEqual(play.step, play.card, `${at}: the step is not the card's panel`);
        for (const [part, blocks, last] of [["q", 1, "pz-w"], ["a", 2, "cbk"]]) {
          const b = play[part];
          assert.deepEqual([b.first, b.blocks, b.inWords, b.last.split(" ")[0]], ["cbk", blocks, 0, last], `${at}: rich-play's ${part} opens on its shell block, beside its words: ${J(b)}`);
          assert.equal(b.bg, play.step, `${at}: rich-play's ${part} shell block on the card's step`);
          assert.deepEqual([b.mt, b.top, b.mb], ["0px", 0, "0px"], `${at}: rich-play's ${part} flush with its box's top and bottom`);
        }
        // Play's Run: its mark and its word on one row (never 9a/9c's inline-grid stacking them), its pill a
        // step forward from the block it stands on (lighter in Dark, darker in Light), so it reads as a button in both.
        const runs = await page.run(`[...document.querySelectorAll('[data-case=rich-play] .peer .cbk')].map((k) => {
          const b = k.querySelector('.cbp'), ic = b.querySelector('.ic, svg'), w = b.querySelector('span');
          const r = b.getBoundingClientRect(), ri = ic.getBoundingClientRect(), rw = w.getBoundingClientRect();
          return { display: getComputedStyle(b).display, h: Math.round(r.height), row: ri.right <= rw.left + 0.5 && Math.abs((ri.top + ri.bottom) / 2 - (rw.top + rw.bottom) / 2) < 2, bg: getComputedStyle(b).backgroundColor, block: getComputedStyle(k).backgroundColor };
        })`);
        assert.equal(runs.length, 3, `${at}: rich-play's three shell blocks`);
        for (const r of runs) {
          // A flex item of the head (.cbhd is flex), so its inline-flex is computed blockified, as flex: never the grid.
          assert.deepEqual([/^(inline-)?flex$/.test(r.display), r.row], [true, true], `${at}: Run's mark and word on one row: ${J(r)}`);
          assert.ok(r.h <= 44, `${at}: Run is one row high: ${J(r)}`);
          assert.notEqual(r.bg, r.block, `${at}: Run's pill shows against its block: ${J(r)}`);
        }
        // Every command (Play) and every fenced block, in a card and in the thread's own words: Wrap and Copy in the head
        // beside the language (and Run), the code right under it (no blank band), every control inside the block's edge,
        // 44px to a finger, and none of them a live region (the column holds none: Copy says "Copied" by the announcer).
        const ctl = await page.run(`(() => {
          const btn = (b, edge) => { const r = b.getBoundingClientRect(), st = getComputedStyle(b); return { kind: b.classList.contains('u-wrap') ? 'wrap' : b.classList.contains('u-copy') ? 'copy' : 'run', w: Math.round(r.width), h: Math.round(r.height), painted: Math.round(r.height - parseFloat(st.borderTopWidth) - parseFloat(st.borderBottomWidth)), clip: st.backgroundClip, inside: Math.round((edge - r.right) * 10) / 10, live: !!b.querySelector('[role=status],[aria-live]:not([aria-live=off])') }; };
          const top = (el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getClientRects()[0]?.top ?? NaN; };
          const plays = [...document.querySelectorAll('[data-case=rich-play] .cbk, [data-case=thread-reply] .cbk')].map((k) => {
            const hd = k.querySelector('.cbhd'), edge = k.getBoundingClientRect().right;
            const cbl = k.querySelector('.cbl');
            return { at: k.closest('[data-case]').dataset.case, cut: cbl.scrollWidth > cbl.clientWidth + 1, block: getComputedStyle(k).backgroundColor, run: getComputedStyle(k.querySelector('.cbp')).backgroundColor, head: Math.round(hd.getBoundingClientRect().height), gap: Math.round(top(k.querySelector('.cbc code')) - k.querySelector('.cbl').getBoundingClientRect().bottom), btns: [...hd.querySelectorAll('.u-wrap, .u-copy, .cbp')].map((b) => btn(b, edge)) };
          });
          const blocks = [...document.querySelectorAll('[data-case=rich-code] [data-markdown=code-block], [data-case=thread-reply] [data-markdown=code-block]')].map((b) => {
            const h = b.querySelector(':scope > [data-markdown=code-header]'), edge = b.getBoundingClientRect().right;
            return { at: b.closest('[data-case]').dataset.case, head: Math.round(h.getBoundingClientRect().height), gap: Math.round(top(b.querySelector('pre code')) - h.firstElementChild.getBoundingClientRect().bottom), wraps: h.querySelectorAll('button.u-wrap').length, copies: h.querySelectorAll('button.u-copy').length, renderers: b.querySelectorAll('button[data-code-action]').length, btns: [...h.querySelectorAll('button')].map((x) => btn(x, edge)) };
          });
          // A card's answer holding a block: as wide as the card's own words allow (on a phone, its own row under the time).
          const fills = ['rich-play', 'rich-code'].map((n) => { const c = document.querySelector('[data-case=' + n + '] .peer'), a = c.querySelector('.xa-b'), cs = getComputedStyle(c); return { at: n, w: Math.round(a.getBoundingClientRect().width), room: Math.round(c.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight)) }; });
          // An answer's row, its words short, long or cut: the words reach the time, and the time the card's end.
          const rows = ['rich-answered', 'rich-incoming', 'rich-long', 'rich-code'].map((n) => { const c = document.querySelector('[data-case=' + n + '] .peer'), x = (e) => e.getBoundingClientRect(), a = x(c.querySelector('.xa-b')), t = x(c.querySelector('.xa .xn')), r = x(c.querySelector('.xa')); return { at: n, gap: Math.round(t.left - a.right), end: Math.round(r.right - t.right), top: Math.round(t.top - r.top), row: t.top < a.bottom && a.top < t.bottom, over: Math.max(0, c.scrollWidth - c.clientWidth) }; });
          return { plays, blocks, fills, rows };
        })()`);
        assert.deepEqual(ctl.plays.map((p) => p.at), ["rich-play", "rich-play", "rich-play", "thread-reply"], `${at}: every command block`);
        assert.deepEqual(ctl.blocks.map((b) => b.at), ["rich-code", "thread-reply"], `${at}: every fenced block`);
        const finger = coarse || phone;
        for (const p of ctl.plays) {
          assert.deepEqual(p.btns.map((b) => b.kind), ["wrap", "copy", "run"], `${at}: ${p.at}'s head: Wrap, Copy, Run`);
          assert.ok(p.head <= (finger ? 45 : 37), `${at}: ${p.at}'s head is its controls' height: ${J(p)}`);
          assert.ok(p.gap >= 4 && p.gap <= 16, `${at}: ${p.at}'s code right under its language, no blank band: ${J(p)}`);
          assert.notEqual(p.run, p.block, `${at}: ${p.at}'s Run pill reads against its block: ${J(p)}`);
          assert.equal(p.cut, false, `${at}: ${p.at}'s language is never cut: ${J(p)}`);
        }
        for (const b of ctl.blocks) {
          assert.deepEqual([b.wraps, b.copies, b.renderers], [1, 1, 0], `${at}: ${b.at}'s fenced block: the kit's Wrap and Copy, never the renderer's`);
          assert.ok(b.head <= (finger ? 45 : 37) && b.gap >= 4 && b.gap <= 18, `${at}: ${b.at}'s code right under its header: ${J(b)}`);
        }
        for (const x of [...ctl.plays, ...ctl.blocks]) {
          for (const b of x.btns) {
            assert.ok(b.inside >= 0, `${at}: ${x.at}'s ${b.kind} inside the block's edge: ${J(b)}`);
            assert.equal(b.live, false, `${at}: ${x.at}'s ${b.kind} is no live region`);
            if (finger) assert.ok(b.h >= 44 && (b.kind === "run" || b.w >= 44), `${at}: ${x.at}'s ${b.kind} 44px to a finger: ${J(b)}`);
            // Under a finger every control paints 32 (Run's pill and the icons' disc alike) inside its 44px target.
            if (finger) assert.deepEqual([b.painted, b.clip], [32, "padding-box"], `${at}: ${x.at}'s ${b.kind} paints 32 inside its target: ${J(b)}`);
            else if (b.kind !== "run") assert.deepEqual([b.w, b.h], [32, 32], `${at}: ${x.at}'s ${b.kind} at the pointer's 32px`);
          }
        }
        if (phone) for (const f of ctl.fills) assert.ok(f.w >= f.room - 1, `${at}: ${f.at}'s answer with a block takes the card's width on a phone: ${J(f)}`);
        for (const r of ctl.rows) assert.deepEqual([r.end, r.top, r.over, r.row ? r.gap : 8], [0, 0, 0, 8], `${at}: ${r.at}'s time at the card's end, on the answer's first line, the words beside it: ${J(r)}`);
        // A second opinion's answer opening on a table: on the card's step, flush with its top, its code on the panel.
        const cr = await page.run(`(() => {
          const c = document.querySelector('[data-case=consult-rich] .cns'), a = c.querySelector('.cns-a'), v = a.firstElementChild;
          const probe = document.createElement('span');
          probe.style.background = 'var(--step)';
          c.appendChild(probe);
          const step = getComputedStyle(probe).backgroundColor;
          probe.remove();
          // A cell draws code only beside an entity it names (Table.tsx's named()): a code probe in a real cell reads the rule.
          const td = v.querySelector('.vtbl td');
          const code = document.createElement('code');
          code.textContent = 'retry';
          td?.appendChild(code);
          const codeBg = td ? getComputedStyle(code).backgroundColor : null;
          code.remove();
          return { first: v.tagName + '.' + v.className, step, card: getComputedStyle(c).backgroundColor, bg: getComputedStyle(v).backgroundColor, mt: getComputedStyle(v).marginTop, top: Math.round((v.getBoundingClientRect().top - a.getBoundingClientRect().top) * 10) / 10, cells: [...v.querySelectorAll('.vtbl td')].map((e) => e.textContent.trim()), codeBg };
        })()`);
        assert.match(cr.first, /^FIGURE\.viz\b/, `${at}: consult-rich's answer opens on its table: ${J(cr)}`);
        assert.notEqual(cr.step, cr.card, `${at}: a consult's step is not its panel`);
        assert.deepEqual([cr.bg, cr.mt, cr.top], [cr.step, "0px", 0], `${at}: consult-rich's table on the step, flush with the answer's top: ${J(cr)}`);
        assert.deepEqual(cr.cells, ["retry", "Yes", "timeout", "Yes"], `${at}: the table's cells`);
        assert.deepEqual([cr.codeBg !== cr.bg, cr.codeBg], [true, cr.card], `${at}: a cell's code on the panel, never lost on the table's step: ${J(cr)}`);
        assert.ok(R["rich-play"].a.long && R["rich-play"].a.mask && R["rich-play"].a.clip === "clip", `${at}: rich-play's answer is cut at six lines: ${J(R["rich-play"].a)}`);
        // Its question, a block and a line: whole where it fits; on a phone, where Play's head takes 44px to a finger, cut
        // and given its toggle like any other. Measured as it is drawn, never said by the fixture.
        const pq = R["rich-play"].q;
        assert.deepEqual([pq.long, pq.mask], [pq.full > pq.h + 1, pq.full > pq.h + 1], `${at}: rich-play's question cut only when it overflows: ${J(pq)}`);
        if (!coarse) assert.equal(pq.long, false, `${at}: rich-play's question, short on a desktop, is not cut`);
        assert.deepEqual(R["rich-play"].more, [...(pq.long ? ["Show full question"] : []), "Show full answer"], `${at}: rich-play's toggles`);

        // The floors: no mid-dot, no raw id, no orange, no solid status dot; a card on the message's start edge; nothing
        // sideways; every link and toggle 44px to a finger on a phone and a coarse pointer.
        const floor = await page.run(`(() => {
          const out = { dots: [], ids: [], edges: [], wide: [], taps: [], panel: [] };
          const text = document.querySelector('.msgs').innerText;
          if (/\\u00b7/.test(text)) out.dots.push(text.match(/.{0,30}\\u00b7.{0,30}/)[0]);
          for (const m of text.matchAll(/\\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,32}\\b/gi)) out.ids.push(m[0]);
          for (const el of document.querySelectorAll('.msgs [aria-label], .msgs [title]')) for (const v of [el.getAttribute('aria-label'), el.getAttribute('title')]) if (v && /\\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,32}\\b/i.test(v)) out.ids.push(v);
          const vw = document.documentElement.clientWidth;
          if (document.documentElement.scrollWidth > vw + 1) out.wide.push('document by ' + (document.documentElement.scrollWidth - vw));
          for (const a of document.querySelectorAll('.msgs > .ag')) {
            const c = a.querySelector('.peer, .cns');
            // The thread's own reply has no card: its blocks are measured on their own (below).
            if (!c) continue;
            const hd = a.querySelector('.hd').getBoundingClientRect();
            const p = a.querySelector('[data-words]').getBoundingClientRect();
            const r = c.getBoundingClientRect();
            if (Math.abs(r.left - hd.left) > 0.5 || Math.abs(r.left - p.left) > 0.5) out.edges.push(a.dataset.case + ': card ' + r.left + ', head ' + hd.left + ', words ' + p.left);
            if (r.right > vw + 0.5 || c.scrollWidth > c.clientWidth + 1) out.wide.push(a.dataset.case + ' ' + r.right + '/' + vw);
            for (const k of c.querySelectorAll('*')) { const b = k.getBoundingClientRect(); if (b.width && b.right > r.right + 0.5) out.wide.push(a.dataset.case + ' ' + k.className + ' ends ' + (b.right - r.right) + 'px past its card'); }
            const bg = getComputedStyle(c).backgroundColor;
            const panel = getComputedStyle(document.querySelector('.pd')).getPropertyValue('--panel').trim();
            out.panel.push([a.dataset.case, bg, panel]);
          }
          // A session's name reads as a link in its words: underlined, never a filled button.
          out.links = [];
          for (const l of document.querySelectorAll('.msgs .peer .ln')) {
            const st = getComputedStyle(l);
            if (st.backgroundColor !== 'rgba(0, 0, 0, 0)' || !/underline/.test(st.textDecorationLine) || parseFloat(st.borderTopWidth) > 0) out.links.push(l.textContent + ' ' + st.backgroundColor + ' ' + st.textDecorationLine);
          }
          const PHONE = ${phone || coarse};
          if (PHONE) for (const b of document.querySelectorAll('.msgs .peer .ln, .msgs .peer .peer-more, .msgs .cns .cns-more, .msgs .mc[data-kind=consult] .mc-a > .btn')) {
            const r = b.getBoundingClientRect();
            const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
            b.scrollIntoView({ block: 'center' });
            const r2 = b.getBoundingClientRect();
            const x = r2.left + r2.width / 2, y = r2.top + r2.height / 2;
            const hit = (px, py) => { const h = document.elementFromPoint(px, py); return !!h && (h === b || b.contains(h)); };
            // Measured by what takes the tap, 21px each way from its centre: never by its box alone (a layer over it takes taps).
            const okH = hit(x, y - 21) && hit(x, y + 21);
            const okW = hit(x - 21, y) && hit(x + 21, y);
            if (!okH || !okW) out.taps.push(b.textContent.trim() + ' ' + Math.round(r2.width) + 'x' + Math.round(r2.height));
          }
          window.scrollTo(0, 0);
          return out;
        })()`);
        assert.deepEqual(floor.dots, [], `${at}: no mid-dots`);
        assert.deepEqual(floor.ids, [], `${at}: no raw ids`);
        assert.deepEqual(floor.edges, [], `${at}: every card on its message's start edge`);
        assert.deepEqual(floor.wide, [], `${at}: nothing sideways`);
        assert.deepEqual(floor.taps, [], `${at}: 44px targets`);
        assert.deepEqual(floor.links, [], `${at}: a session's name is an underlined link, not a filled button`);
        for (const [name, bg] of floor.panel) {
          const lt = list.find((c) => c.name === name).entry.kind === "peer_answer";
          if (lt) assert.equal(bg, "rgba(0, 0, 0, 0)", `${at}: ${name}, a late answer, is unpainted`);
          else assert.notEqual(bg, "rgba(0, 0, 0, 0)", `${at}: ${name} sits on the panel`);
        }

        // layout-lint's own checks on the page, scrolled through.
        const issues = [];
        // Each target whose tap area an edge cut at some step, less those another step measured whole.
        const cut = new Map(), whole = new Set();
        const height = await page.run("document.documentElement.scrollHeight");
        for (let y = 0; y < height; y += Math.floor(h * 0.8)) {
          await page.run(`(window.scrollTo(0, ${y}), true)`);
          await sleep(60);
          for (const i of await page.run(lint.audit)) issues.push(i);
          const f = await page.run(lint.floors(phone));
          for (const i of f.issues) issues.push(i);
          for (const k of f.taps.measured) whole.add(k);
          for (const c of f.taps.cut) cut.set(c.key, c.detail);
        }
        // One is known, and held to exactly this: a chip reaches 11px over and under its line for a finger's 44, and a
        // question not opened clips at its own box however short it is (peer-consult.css, [data-clamp]), so a chip on its
        // last line loses the 11px under it. A tablet's chips are cut too, but finger targets are read on the phone alone.
        const cutSaid = [...cut].filter(([k]) => !whole.has(k)).map(([, detail]) => detail);
        assert.deepEqual(cutSaid, phone ? ['button.ech ("Peer reply chips, thread, running") has its tap area cut to 44x33px at every scroll step (needs 44x44 on screen)'] : [], `${at}: tap areas an edge cuts at every step`);
        await page.run("(window.scrollTo(0, 0), true)");
        const unique = [...new Map(issues.map((i) => [i.rule + i.detail.replace(/ at -?\d+,-?\d+/, ""), i])).values()];
        assert.deepEqual(unique, [], `${at}: layout-lint`);

        if (SHOTS) {
          const theme = mode === "ink" ? "dark" : "light";
          await page.shot(join(SHOTS, `${theme}-${w}.png`));
          // The peer replies drawn as the thread's words: folded at six lines, then every toggle opened.
          const RS = [...RICH_NAMES, "consult-rich"].map((n) => `[data-case=${n}]`);
          await page.shotOf(RS, join(SHOTS, `peer-rich-${theme}-${w}.webp`));
          await page.run(`([...document.querySelectorAll('.peer .peer-more')].forEach((b) => b.click()), true)`);
          await page.until(`[...document.querySelectorAll('.peer .peer-more')].every((b) => b.getAttribute('aria-expanded') === 'true')`);
          await sleep(80);
          await page.shotOf(RS, join(SHOTS, `peer-rich-${theme}-${w}-open.webp`));
          await page.run(`([...document.querySelectorAll('.peer .peer-more')].forEach((b) => b.click()), true)`);
          await page.until(`[...document.querySelectorAll('.peer .peer-more')].every((b) => b.getAttribute('aria-expanded') === 'false')`);
          // The thread's own words: a command and a fenced block, as they come, then both wrapped.
          await page.shotOf(["[data-case=thread-reply]"], join(SHOTS, `thread-code-${theme}-${w}.webp`));
          await page.run(`([...document.querySelectorAll('[data-case=thread-reply] .u-wrap')].forEach((b) => b.click()), true)`);
          await page.until(`[...document.querySelectorAll('[data-case=thread-reply] .u-wrap')].every((b) => b.getAttribute('aria-pressed') === 'true')`);
          await sleep(80);
          await page.shotOf(["[data-case=thread-reply]"], join(SHOTS, `thread-code-${theme}-${w}-wrapped.webp`));
          await page.run(`([...document.querySelectorAll('[data-case=thread-reply] .u-wrap')].forEach((b) => b.click()), true)`);
          await page.until(`[...document.querySelectorAll('[data-case=thread-reply] .u-wrap')].every((b) => b.getAttribute('aria-pressed') === 'false')`);
          // Phase 3b's states in one picture, the follow-ups' earlier turns folded, then opened.
          await page.shotOf(PHASE3B.map((n) => `[data-case=${n}]`), join(SHOTS, `phase3b-${theme}-${w}.webp`));
          await page.run(`([...document.querySelectorAll('.cns-hm')].forEach((b) => b.click()), true)`);
          await page.until(`[...document.querySelectorAll('.cns-hm')].every((b) => b.getAttribute('aria-expanded') === 'true')`);
          await sleep(80);
          // Opened: the follow-ups alone, their earlier turns shown.
          await page.shotOf(["[data-case=consult-turn-n]", "[data-case=consult-turn-3]"], join(SHOTS, `phase3b-${theme}-${w}-open.webp`));
          await page.run(`([...document.querySelectorAll('.cns-hm')].forEach((b) => b.click()), true)`);
        }
        checked++;
      }
    }
    assert.equal(checked, 6);

    // The two themes paint from their own tokens: the panel differs, the words keep contrast (layout-lint above).
    const paint = async (mode) => {
      await page.run(`window.__mount(${J(list)}, ${J({ mode, phone: false })})`);
      await sleep(80);
      return page.run(`(() => { const c = document.querySelector('[data-case=waiting] .peer'); return [getComputedStyle(c).backgroundColor, getComputedStyle(c.querySelector('.xq')).color, getComputedStyle(document.querySelector('[data-case=consult-done] .cns')).backgroundColor]; })()`);
    };
    await page.viewport(1440, 900, false);
    const dark = await paint("ink");
    const light = await paint("paper");
    assert.notEqual(dark[0], light[0], "the panel is the theme's");
    assert.notEqual(dark[1], light[1], "the words are the theme's");
    assert.equal(dark[0], dark[2], "a consult sits on the same panel as a question between sessions");
    assert.equal(light[0], light[2]);

    // Nothing the page said was an error.
    const bad = page.said.filter((m) => m.level === "error" || /error|uncaught/i.test(m.level));
    assert.deepEqual(bad, [], "no console errors");
  }
});

test("the cards at work: a link opens its session, a long answer opens and closes, a clock ticks and stops with its card", { skip: !process.env.CHROME && "CHROME is not set: the path to a headless Chrome" }, async (t) => {
  const page = await browse(t);
  {
    await page.until("window.__ready === true", 20_000);
    await page.viewport(1440, 900, false);
    const now = Date.now();
    const list = fixtures(now);
    const base = await page.run("window.__ticking()");
    const warmBase = await page.run("window.__warmTicking()");
    await page.run(`window.__mount(${J(list)}, ${J({ mode: "ink", phone: false })})`);
    await page.until(`document.querySelectorAll('.msgs > .ag').length === ${list.length}`);

    // The live clocks: one for the question that waits, one for each consult that runs; none for anything else (a
    // paused turn's warm session moves every 15 s, never every second).
    const live = clocks(list);
    assert.equal(live, 5, "the waiting question, and four consults running: waited on, in the background, and two in the shell");
    assert.equal((await page.run("window.__ticking()")) - base, live, "a clock for each card that waits");
    const read = `document.querySelector('[data-case=waiting] .xw .xn').textContent`;
    const first = await page.run(read);
    await page.until(`${read} !== ${J(first)}`, 3_500);
    const consultRead = `document.querySelector('[data-case=consult-running] .cns-t').textContent`;
    const c1 = await page.run(consultRead);
    await page.until(`${consultRead} !== ${J(c1)}`, 3_500);
    // A warm session ticks every 15 s on each paused turn that holds one: paused, paused with nothing said, Turn 3. Never
    // on the expired one, nor the turn a follow-up superseded.
    assert.equal((await page.run("window.__warmTicking()")) - warmBase, 3, "a 15 s tick for each paused turn still warm");
    // Expired (its base moved past 20 min): it says so at once and stops ticking.
    await page.run(`window.__set("consult-paused", ${J({ ...list.find((c) => c.name === "consult-paused").entry, settled_at: Date.now() - 21 * 60_000 })})`);
    await page.until(`document.querySelector('[data-case=consult-paused] .cns-warm')?.textContent === 'Session expired' && window.__warmTicking() - ${warmBase} === 2`);
    // The timer is not news to a screen reader every second.
    assert.deepEqual(await page.run(`[...document.querySelectorAll('[role=timer]')].map((t) => t.getAttribute('aria-live'))`), Array(live).fill("off"));

    // The question is answered: its clock stops, and the answer reads where the wait was.
    const answered = { ...list.find((c) => c.name === "waiting").entry, state: "answered", answer: "Yes, since yesterday.", answered_at: now };
    await page.run(`window.__set("waiting", ${J(answered)})`);
    await page.until(`document.querySelector('[data-case=waiting] .xa')?.textContent.includes('Yes, since yesterday.')`);
    assert.equal(await page.run("!!document.querySelector('[data-case=waiting] .xw')"), false);
    assert.equal((await page.run("window.__ticking()")) - base, live - 1, "the answered question's clock stopped");
    // The consult is done: its clock stops too, and the time it took shows.
    await page.run(`window.__set("consult-running", ${J({ ...list.find((c) => c.name === "consult-running").entry, state: "done", answer: "Safe.", duration_ms: 1200 })})`);
    await page.until(`document.querySelector('[data-case=consult-running] .cns-t')?.textContent.includes('1.2 s')`);
    assert.equal((await page.run("window.__ticking()")) - base, live - 2, "the done consult's clock stopped");
    // And none outlives its card.
    await page.run(`window.__set("consult-running", ${J(list.find((c) => c.name === "consult-running").entry)})`);
    await page.until(`!!document.querySelector('[data-case=consult-running] .run')`);
    assert.equal((await page.run("window.__ticking()")) - base, live - 1);
    await page.run("window.__unmount()");
    assert.equal((await page.run("window.__ticking()")) - base, 0, "unmounted, nothing ticks");
    assert.equal((await page.run("window.__warmTicking()")) - warmBase, 0, "unmounted, no warm session ticks");

    // A link opens its session, in its own project, by its thread, never by its words.
    await page.run(`window.__mount(${J(list)}, ${J({ mode: "ink", phone: false })})`);
    await page.until(`document.querySelectorAll('.msgs > .ag').length === ${list.length}`);
    await page.run(`(document.querySelector('[data-case=answered] .ln').click(), document.querySelector('[data-case=incoming-answered] .ln').click(), document.querySelector('[data-case=late] .ln').click(), true)`);
    assert.deepEqual(await page.run("window.__opened"), [
      ["thr_01M9DF68C0KN5V8R26FZKNZVJ9", "prj_gw"],
      ["thr_01M9DF68C0KN5V8R26FZKNZVJA", "prj_bo"],
      ["thr_01M9DF68C0KN5V8R26FZKNZVJ9", "prj_gw"],
    ]);
    assert.equal(await page.run(`document.querySelector('[data-case=answered] .ln').tagName + document.querySelector('[data-case=answered] .ln').type`), "BUTTONbutton");

    // Detachable Ops Phase 3b: Pause and Stop in the shell's foot. Pause asks consult.pause, never a cancel, and rests
    // as Pausing, both buttons with it; a refusal says so in a toast and gives both back.
    const foot = (name) => `[...document.querySelectorAll('[data-case=${name}] .mc-f > .mc-a > .btn')]`;
    const footSays = (name) => page.run(`${foot(name)}.map((b) => [b.textContent.trim(), b.disabled, b.getAttribute('aria-busy'), b.getAttribute('aria-label')])`);
    const id = (name) => list.find((c) => c.name === name).entry.consult_id;
    await page.run(`(window.__answer = "hold", window.__sent = [], window.__toasts = [], true)`);
    await page.run(`(${foot("mind-background")}[0].click(), true)`);
    await page.until(`${foot("mind-background")}[0].textContent.trim() === "Pausing"`);
    assert.deepEqual(await footSays("mind-background"), [
      ["Pausing", true, "true", "Pausing second opinion from GPT-6.1 Sol"],
      ["Stop", true, null, "Stop second opinion from GPT-6.1 Sol"],
    ]);
    assert.deepEqual(await page.run("window.__sent"), [["consult.pause", { consult_id: id("mind-background"), turn: 1 }]]);
    // A second press while one is on its way asks nothing again.
    await page.run(`(${foot("mind-background")}[1].click(), ${foot("mind-background")}[0].click(), true)`);
    assert.equal(await page.run("window.__sent.length"), 1);
    // The card moves (paused): the foot's buttons go, and the warm session says its minutes.
    const pausedEntry = { ...list.find((c) => c.name === "mind-background").entry, state: "paused", answer: "So far: yes.", duration_ms: 41_000, settled_at: Date.now() };
    await page.run(`window.__set("mind-background", ${J(pausedEntry)})`);
    await page.until(`${foot("mind-background")}.length === 0 && !document.querySelector('[data-case=mind-background] .mc-f')`);
    assert.equal(await page.run(`document.querySelector('[data-case=mind-background] .cns-warm')?.textContent`), "Warm session, 20 min left");
    // Refused (an older hub, or one that cannot pause it now): a toast in the app's words, never a cancel, both back.
    await page.run(`(window.__answer = "refuse", window.__sent = [], true)`);
    await page.run(`(${foot("mind-holds")}[0].click(), true)`);
    await page.until(`window.__toasts.length === 1 && ${foot("mind-holds")}[0].textContent.trim() === "Pause"`);
    assert.deepEqual(await page.run("[window.__sent, window.__toasts]"), [[["consult.pause", { consult_id: id("mind-holds"), turn: 1 }]], ["Could not pause the second opinion"]]);
    assert.deepEqual((await footSays("mind-holds")).map(([w, d]) => [w, d]), [["Pause", false], ["Stop", false]]);
    // Refused because its turn has not begun on its machine yet: said why, in the app's words, still never a cancel,
    // and both back at once (Stop stays usable), with nothing asked again on its own.
    await page.run(`(window.__reason = ${J("Not paused: its turn has not started on its machine yet, so there is nothing to stop there. It keeps running: pause it again once it has started.")}, window.__sent = [], window.__toasts = [], true)`);
    await page.run(`(${foot("mind-holds")}[0].click(), true)`);
    await page.until(`window.__toasts.length === 1 && ${foot("mind-holds")}[0].textContent.trim() === "Pause"`);
    assert.deepEqual(await page.run("[window.__sent, window.__toasts]"), [[["consult.pause", { consult_id: id("mind-holds"), turn: 1 }]], ["Still starting. Try pausing again in a moment."]]);
    assert.deepEqual((await footSays("mind-holds")).map(([w, d, b]) => [w, d, b]), [["Pause", false, null], ["Stop", false, null]]);
    await sleep(150);
    assert.equal(await page.run("window.__sent.length"), 1, "no retry, and no cancel in a pause's place");
    // Refused because its machine has not stopped its turn yet (PAUSE_STILL_SETTLING): the pause is on its way, so said
    // so, and the press keeps resting as Pausing, Stop with it, until the card moves; nothing asked again, no cancel.
    const settling = "Pausing: its machine has not stopped its turn yet. Its card says when it has.";
    await page.run(`(window.__answer = "refuse", window.__reason = ${J(settling)}, window.__sent = [], window.__toasts = [], true)`);
    await page.run(`(${foot("mind-holds")}[0].click(), true)`);
    await page.until(`window.__toasts.length === 1`);
    assert.deepEqual(await page.run("[window.__sent, window.__toasts]"), [[["consult.pause", { consult_id: id("mind-holds"), turn: 1 }]], ["Still pausing on its machine."]]);
    assert.deepEqual(await footSays("mind-holds"), [
      ["Pausing", true, "true", "Pausing second opinion from GPT-6.1 Sol"],
      ["Stop", true, null, "Stop second opinion from GPT-6.1 Sol"],
    ]);
    await page.run(`(${foot("mind-holds")}[0].click(), ${foot("mind-holds")}[1].click(), true)`);
    await sleep(150);
    assert.equal(await page.run("window.__sent.length"), 1, "a press while it settles asks nothing again: no retry, no cancel");
    assert.deepEqual((await footSays("mind-holds")).map(([w, d, b]) => [w, d, b]), [["Pausing", true, "true"], ["Stop", true, null]], "still resting");
    // The card moves (paused): the press is answered and the foot goes; back to running, both are there again.
    const settled = list.find((c) => c.name === "mind-holds").entry;
    await page.run(`window.__set("mind-holds", ${J({ ...settled, state: "paused", answer: "So far.", duration_ms: 9_000, settled_at: Date.now() })})`);
    await page.until(`${foot("mind-holds")}.length === 0`);
    await page.run(`window.__set("mind-holds", ${J(settled)})`);
    await page.until(`${foot("mind-holds")}.length === 2`);
    assert.deepEqual((await footSays("mind-holds")).map(([w, d, b]) => [w, d, b]), [["Pause", false, null], ["Stop", false, null]]);
    // A stop refused in the same words is a stop's refusal: said in its own words, both back at once.
    await page.run(`(window.__sent = [], window.__toasts = [], true)`);
    await page.run(`(${foot("mind-holds")}[1].click(), true)`);
    await page.until(`window.__toasts.length === 1 && ${foot("mind-holds")}[1].textContent.trim() === "Stop"`);
    assert.deepEqual(await page.run("[window.__sent, window.__toasts]"), [[["consult.cancel", { consult_id: id("mind-holds") }]], ["Could not stop the second opinion"]]);
    assert.deepEqual((await footSays("mind-holds")).map(([w, d, b]) => [w, d, b]), [["Pause", false, null], ["Stop", false, null]]);
    await page.run(`(delete window.__reason, true)`);
    // Could not even send: the same.
    await page.run(`(window.__answer = "throw", window.__sent = [], window.__toasts = [], true)`);
    await page.run(`(${foot("mind-holds")}[1].click(), true)`);
    await page.until(`window.__toasts.length === 1`);
    assert.deepEqual(await page.run("[window.__sent, window.__toasts]"), [[["consult.cancel", { consult_id: id("mind-holds") }]], ["Could not stop the second opinion"]]);
    // Stop asks consult.cancel, and rests as Stopping until the card moves.
    await page.run(`(window.__answer = "ok", window.__sent = [], window.__toasts = [], true)`);
    await page.run(`(${foot("mind-holds")}[1].click(), true)`);
    await page.until(`${foot("mind-holds")}[1].textContent.trim() === "Stopping"`);
    assert.deepEqual(await footSays("mind-holds"), [
      ["Pause", true, null, "Pause second opinion from GPT-6.1 Sol"],
      ["Stopping", true, "true", "Stopping second opinion from GPT-6.1 Sol"],
    ]);
    assert.deepEqual(await page.run("[window.__sent, window.__toasts]"), [[["consult.cancel", { consult_id: id("mind-holds") }]], []]);
    // A late answer to an earlier press never ends a newer one's rest, nor says its refusal: Pause is pressed and held,
    // the card moves away and back (its press answered), Stop is pressed and held; then Pause's refusal and error come.
    const holds = list.find((c) => c.name === "mind-holds").entry;
    await page.run(`window.__set("mind-holds", ${J({ ...holds, state: "paused", answer: "So far.", duration_ms: 9_000, settled_at: Date.now() })})`);
    await page.until(`${foot("mind-holds")}.length === 0`);
    await page.run(`window.__set("mind-holds", ${J(holds)})`);
    await page.until(`${foot("mind-holds")}.length === 2 && !${foot("mind-holds")}[0].disabled`);
    await page.run(`(window.__answer = "defer", window.__pending = [], window.__sent = [], window.__toasts = [], true)`);
    await page.run(`(${foot("mind-holds")}[0].click(), true)`);
    await page.until(`${foot("mind-holds")}[0].textContent.trim() === "Pausing"`);
    await page.run(`window.__set("mind-holds", ${J({ ...holds, state: "paused", answer: "So far.", duration_ms: 9_000, settled_at: Date.now() })})`);
    await page.until(`${foot("mind-holds")}.length === 0`);
    await page.run(`window.__set("mind-holds", ${J(holds)})`);
    await page.until(`${foot("mind-holds")}.length === 2 && !${foot("mind-holds")}[1].disabled`);
    await page.run(`(${foot("mind-holds")}[1].click(), true)`);
    await page.until(`${foot("mind-holds")}[1].textContent.trim() === "Stopping"`);
    await page.run(`(window.__pending[0]({ ok: false, reason: "late" }), true)`);
    await sleep(150);
    assert.deepEqual((await footSays("mind-holds")).map(([w, d, b]) => [w, d, b]), [["Pause", true, null], ["Stopping", true, "true"]], "the earlier press's late refusal leaves the newer press resting");
    assert.deepEqual(await page.run("window.__toasts"), [], "and says nothing");
    // The newer press's own refusal is said, and gives both back.
    await page.run(`(window.__pending[1](new Error("offline")), true)`);
    await page.until(`window.__toasts.length === 1 && ${foot("mind-holds")}[1].textContent.trim() === "Stop"`);
    assert.deepEqual(await page.run("[window.__sent.map(([n]) => n), window.__toasts]"), [["consult.pause", "consult.cancel"], ["Could not stop the second opinion"]]);
    await page.run(`(window.__answer = "ok", true)`);
    await page.run(`window.__set("mind-holds", ${J({ ...holds, state: "failed", error: "Cancelled", duration_ms: 9_000 })})`);
    await page.until(`${foot("mind-holds")}.length === 0`);

    // A follow-up's earlier turns: folded behind one toggle, opened in order, folded again.
    const hm = `document.querySelector('[data-case=consult-turn-3] .cns-hm')`;
    const hist = `document.getElementById(${hm}.getAttribute('aria-controls'))`;
    assert.deepEqual(await page.run(`[${hm}.textContent, ${hm}.getAttribute('aria-expanded'), ${hist}.hidden]`), ["2 earlier turns", "false", true]);
    await page.run(`(${hm}.click(), true)`);
    await page.until(`${hm}.getAttribute('aria-expanded') === 'true' && !${hist}.hidden`);
    assert.equal(await page.run(`${hm}.textContent`), "Hide earlier turns");
    assert.deepEqual(await page.run(`[...${hist}.querySelectorAll('.cns-ht')].map((li) => [li.querySelector('.cns-hh').textContent.replace(/\\s+/g, ' ').replace(/ ,/g, ',').trim(), li.querySelector('.cns-hq').textContent, li.querySelector('.cns-ha, .cns-he')?.textContent ?? null])`), [
      ["Turn 1, Done 10 s", "Is retrying the settle step safe?", "Yes, the write is idempotent."],
      ["Turn 2, Timed out", "And under load?", "No answer in time"],
    ]);
    assert.ok((await page.run(`${hist}.getBoundingClientRect().height`)) > 40, "opened, the turns take their room");
    await page.run(`(${hm}.click(), true)`);
    await page.until(`${hm}.getAttribute('aria-expanded') === 'false' && ${hist}.hidden && ${hist}.getBoundingClientRect().height === 0`);

    // A long answer: six lines until opened, every word once opened, six again once collapsed. The toggle says which.
    const box = `document.querySelector('[data-case=consult-long] .cns-a')`;
    const btn = `[...document.querySelectorAll('[data-case=consult-long] .cns-more')].find((b) => b.getAttribute('aria-controls') === ${box}.id)`;
    const shut = await page.run(`({ h: ${box}.clientHeight, full: ${box}.scrollHeight, exp: ${btn}.getAttribute('aria-expanded'), words: ${btn}.textContent })`);
    assert.ok(shut.h <= 121 && shut.full > shut.h + 40, J(shut));
    assert.deepEqual([shut.exp, shut.words], ["false", "Show full answer"]);
    await page.run(`(${btn}.click(), true)`);
    await page.until(`${btn}.getAttribute('aria-expanded') === 'true'`);
    const open = await page.run(`({ h: ${box}.clientHeight, full: ${box}.scrollHeight, words: ${btn}.textContent })`);
    assert.ok(open.h >= open.full - 1 && open.h > shut.h + 40, J(open));
    assert.equal(open.words, "Show less");
    await page.run(`(${btn}.click(), true)`);
    await page.until(`${btn}.getAttribute('aria-expanded') === 'false' && ${box}.clientHeight <= 121`);
    assert.equal(await page.run(`${btn}.textContent`), "Show full answer");
    // The long question: two lines, then whole.
    const qbox = `document.querySelector('[data-case=consult-long] .cns-q')`;
    const qbtn = `[...document.querySelectorAll('[data-case=consult-long] .cns-more')].find((b) => b.getAttribute('aria-controls') === ${qbox}.id)`;
    assert.ok((await page.run(`${qbox}.clientHeight`)) <= 41);
    await page.run(`(${qbtn}.click(), true)`);
    await page.until(`${qbtn}.getAttribute('aria-expanded') === 'true' && ${qbox}.clientHeight > 41`);
    assert.equal(await page.run(`${qbtn}.textContent`), "Show less");
    // A short answer, and a short question, have no toggle.
    assert.equal(await page.run("document.querySelectorAll('[data-case=consult-done] .cns-more').length"), 0);

    // A peer reply: its long answer and question six lines until opened, whole once opened, six again once collapsed;
    // the late answer's the same. The toggle says which, and names the box it opens.
    for (const [name, sel, words] of [["rich-long", ".xa-b", "answer"], ["rich-long", ".xq", "question"], ["rich-late", ".xa-b", "answer"]]) {
      const pbox = `document.querySelector('[data-case=${name}] .peer ${sel}')`;
      const pbtn = `[...document.querySelectorAll('[data-case=${name}] .peer-more')].find((b) => b.getAttribute('aria-controls') === ${pbox}.id)`;
      await page.until(`!!${pbtn}`);
      const shutP = await page.run(`({ h: ${pbox}.clientHeight, full: window.__fullOf(${pbox}), exp: ${pbtn}.getAttribute('aria-expanded'), words: ${pbtn}.textContent, long: ${pbox}.hasAttribute('data-long') })`);
      assert.ok(shutP.h <= 121 && shutP.full > shutP.h + 20 && shutP.long, `${name} ${sel}: ${J(shutP)}`);
      assert.deepEqual([shutP.exp, shutP.words], ["false", `Show full ${words}`]);
      await page.run(`(${pbtn}.click(), true)`);
      await page.until(`${pbtn}.getAttribute('aria-expanded') === 'true'`);
      const openP = await page.run(`({ h: ${pbox}.clientHeight, full: window.__fullOf(${pbox}), words: ${pbtn}.textContent, long: ${pbox}.hasAttribute('data-long'), mask: getComputedStyle(${pbox}).maskImage })`);
      assert.ok(openP.h >= openP.full - 1 && openP.h > shutP.h + 20, `${name} ${sel} opened: ${J(openP)}`);
      assert.deepEqual([openP.words, openP.long, openP.mask], ["Show less", false, "none"], "opened: whole, unfaded");
      await page.run(`(${pbtn}.click(), true)`);
      await page.until(`${pbtn}.getAttribute('aria-expanded') === 'false' && ${pbox}.clientHeight <= 121 && ${pbox}.hasAttribute('data-long')`);
      assert.equal(await page.run(`${pbtn}.textContent`), `Show full ${words}`);
    }
    // A short reply that grows long (its words said again, drawn anew by the renderer): measured again, cut and given its
    // toggle; and short again, whole with none.
    const grow = list.find((c) => c.name === "rich-answered").entry;
    const growBox = `document.querySelector('[data-case=rich-answered] .xa-b')`;
    assert.equal(await page.run(`document.querySelectorAll('[data-case=rich-answered] .peer-more').length`), 0);
    await page.run(`window.__set("rich-answered", ${J({ ...grow, answer: RICH_LONG_A })})`);
    await page.until(`${growBox}?.hasAttribute('data-long') && [...document.querySelectorAll('[data-case=rich-answered] .peer-more')].map((b) => b.textContent).join() === 'Show full answer'`);
    await page.run(`window.__set("rich-answered", ${J(grow)})`);
    await page.until(`!${growBox}?.hasAttribute('data-long') && document.querySelectorAll('[data-case=rich-answered] .peer-more').length === 0 && !!document.querySelector('[data-case=rich-answered] .xa-b .ech, [data-case=rich-answered] .xa-b [data-markdown=strong]')`);

    // Opened long, its words shrink to fit while open, then Show less: measured again on closing, so it is shown whole
    // with no fade and no toggle (never a stale "Show full answer" on words that fit).
    const growMore = `[...document.querySelectorAll('[data-case=rich-answered] .peer-more')]`;
    await page.run(`window.__set("rich-answered", ${J({ ...grow, answer: RICH_LONG_A })})`);
    await page.until(`${growMore}.length === 1 && ${growBox}?.hasAttribute('data-long')`);
    await page.run(`(${growMore}[0].click(), true)`);
    await page.until(`${growMore}[0]?.getAttribute('aria-expanded') === 'true'`);
    await page.run(`window.__set("rich-answered", ${J(grow)})`);
    await page.until(`!!document.querySelector('[data-case=rich-answered] .xa-b [data-markdown=strong]') && window.__fullOf(${growBox}) < 100`);
    assert.equal(await page.run(`${growMore}.map((b) => b.textContent).join()`), "Show less", "still open: its toggle closes it");
    await page.run(`(${growMore}[0].click(), true)`);
    await page.until(`!${growBox}.hasAttribute('data-long') && ${growMore}.length === 0`);
    assert.equal(await page.run(`getComputedStyle(${growBox}).maskImage`), "none", "closed and short: no fade");

    // A cut box never scrolls (overflow: clip); and were it a scroller (an older engine, overflow: hidden) scrolled to its
    // end, it is measured from its own top: still cut, still faded, still with its toggle.
    const cut = `document.querySelector('[data-case=rich-long] .xa-b')`;
    const cutMore = `[...document.querySelectorAll('[data-case=rich-long] .peer-more')].find((b) => b.getAttribute('aria-controls') === ${cut}.id)`;
    await page.until(`${cut}?.hasAttribute('data-long') && !!${cutMore}`);
    assert.deepEqual(await page.run(`(() => { const e = ${cut}; e.scrollTop = e.scrollHeight; return [getComputedStyle(e).overflowY, e.scrollTop]; })()`), ["clip", 0], "clipped: nothing scrolls the cut words");
    const scrolled = await page.run(`(() => { const e = ${cut}; e.style.overflow = 'hidden'; e.scrollTop = e.scrollHeight; return e.scrollTop; })()`);
    assert.ok(scrolled > 20, `a scroller, scrolled to its end: ${scrolled}`);
    // Measured again (a change in its words, as a chip drawn late is), while scrolled.
    await page.run(`(() => { const e = ${cut}; e.firstElementChild.appendChild(Object.assign(document.createElement('span'), { className: 'peer-probe' })); return true; })()`);
    await sleep(120);
    assert.deepEqual(await page.run(`[${cut}.scrollTop > 20, ${cut}.hasAttribute('data-long'), ${cutMore}?.textContent ?? null]`), [true, true, "Show full answer"], "scrolled, it is still cut and keeps its toggle");
    await page.run(`(() => { const e = ${cut}; e.querySelector('.peer-probe')?.remove(); e.style.overflow = ''; e.scrollTop = 0; return true; })()`);
    await page.until(`${cut}.scrollTop === 0 && ${cut}.hasAttribute('data-long')`);

    // A keyboard never stands on a control it cannot see: Tab onto the first Run, in sight, and the box stays shut; Tab on
    // to the last Run, cut off below the sixth line, and the box opens around it. Shut again, it is cut again.
    const pb = `document.querySelector('[data-case=rich-play] .xa-b')`;
    const pMore = `[...document.querySelectorAll('[data-case=rich-play] .peer-more')].find((b) => b.getAttribute('aria-controls') === ${pb}.id)`;
    const runs = `[...${pb}.querySelectorAll(':scope > .cbk .cbp')]`;
    await page.until(`${pb}?.hasAttribute('data-long') && !!${pMore} && ${runs}.length === 2`);
    assert.ok(await page.run(`${runs}[1].getBoundingClientRect().top >= ${pb}.getBoundingClientRect().bottom`), "the last Run is below the clamped edge");
    await page.run(`(${runs}[0].focus(), true)`);
    await sleep(60);
    assert.deepEqual(await page.run(`[document.activeElement === ${runs}[0], ${pMore}.getAttribute('aria-expanded'), ${pb}.hasAttribute('data-clamp')]`), [true, "false", true], "the first Run, in sight: still six lines");
    const stops = [];
    for (let i = 0; i < 6 && !(await page.run(`document.activeElement === ${runs}[1]`)); i++) {
      await page.tab();
      await sleep(40);
      stops.push(await page.run(`(() => { const e = document.activeElement; return (e.className || e.tagName) + ':' + ${pMore}.getAttribute('aria-expanded'); })()`));
    }
    assert.equal(await page.run(`document.activeElement === ${runs}[1]`), true, `Tab reaches the last Run: ${J(stops)}`);
    await page.until(`${pMore}.getAttribute('aria-expanded') === 'true' && !${pb}.hasAttribute('data-clamp')`);
    const seen = await page.run(`(() => { const r = ${runs}[1].getBoundingClientRect(), b = ${pb}.getBoundingClientRect(); return { inside: r.bottom <= b.bottom + 0.5, top: ${pb}.scrollTop, words: ${pMore}.textContent, mask: getComputedStyle(${pb}).maskImage }; })()`);
    assert.deepEqual(seen, { inside: true, top: 0, words: "Show less", mask: "none" }, "opened around the focus: whole, unfaded, never scrolled");
    await page.run(`(${pMore}.click(), true)`);
    await page.until(`${pMore}.getAttribute('aria-expanded') === 'false' && ${pb}.hasAttribute('data-long') && ${pb}.clientHeight <= 121`);
    // Focus that moves backwards onto it (Shift+Tab from its own toggle), the same.
    await page.run(`(${pMore}.focus(), true)`);
    await page.tab(true);
    await page.until(`document.activeElement === ${runs}[1] && ${pMore}.getAttribute('aria-expanded') === 'true'`);
    await page.run(`(${pMore}.click(), true)`);
    await page.until(`${pMore}.getAttribute('aria-expanded') === 'false' && ${pb}.hasAttribute('data-long') && ${pb}.clientHeight <= 121`);
    // A script's focus, the same; and only while it is shut (open, nothing is cut).
    await page.run(`(document.activeElement?.blur(), ${runs}[1].focus(), true)`);
    await page.until(`${pMore}.getAttribute('aria-expanded') === 'true'`);
    await page.run(`(${pMore}.click(), true)`);
    await page.until(`${pMore}.getAttribute('aria-expanded') === 'false' && ${pb}.hasAttribute('data-long') && ${pb}.clientHeight <= 121`);
    // A probe set in the box (positioned, so nothing else moves), focused without a scroll: where it is, what the box says.
    const probeAt = async (top, scroll = 0, pointer = false) => {
      const r = await page.run(`(() => {
        const e = ${pb};
        document.activeElement?.blur();
        e.scrollIntoView({ block: 'center' });
        e.style.position = 'relative';
        if (${scroll}) { e.style.overflow = 'hidden'; e.scrollTop = ${scroll}; }
        const b = Object.assign(document.createElement('button'), { type: 'button', className: 'peer-probe' });
        b.style.cssText = 'position:absolute;left:0;top:' + (${top} + e.scrollTop) + 'px;width:10px;height:10px;padding:0;border:0';
        e.appendChild(b);
        const box = e.getBoundingClientRect(), p = b.getBoundingClientRect();
        const where = { h: e.clientHeight, bottom: Math.round(p.bottom - box.top), scrolled: e.scrollTop, x: p.left + p.width / 2, y: p.top + p.height / 2 };
        if (!${pointer}) { b.focus({ preventScroll: true, focusVisible: true }); where.fv = b.matches(':focus-visible'); }
        return where;
      })()`);
      // A pointer's press, as a mouse makes it: the button takes the focus, never a keyboard's (no focus-visible).
      if (pointer) {
        for (const type of ["mousePressed", "mouseReleased"]) await page.send("Input.dispatchMouseEvent", { type, x: r.x, y: r.y, button: "left", clickCount: 1 });
        r.focused = await page.run(`document.activeElement?.className === 'peer-probe'`);
        r.fv = await page.run(`!!document.activeElement?.matches(':focus-visible')`);
      }
      await sleep(60);
      r.open = await page.run(`${pMore}.getAttribute('aria-expanded') === 'true'`);
      r.after = await page.run(`${pb}.scrollTop`);
      await page.run(`(() => { const e = ${pb}; e.querySelector('.peer-probe')?.remove(); e.style.position = ''; e.style.overflow = ''; e.scrollTop = 0; return true; })()`);
      if (r.open) await page.run(`(${pMore}.click(), true)`);
      await page.until(`${pMore}.getAttribute('aria-expanded') === 'false' && ${pb}.hasAttribute('data-long') && ${pb}.clientHeight <= 121`);
      return r;
    };
    // Above the fade, wholly in sight: shut. In the fade (the mask's last 30%), still inside the edge: opened.
    const clear = await probeAt(20);
    assert.ok(!clear.open && clear.bottom < clear.h * 0.7, `above the fade: shut: ${J(clear)}`);
    const faded = await probeAt(96);
    assert.ok(faded.open && faded.bottom > faded.h * 0.7 && faded.bottom < faded.h, `in the fade, inside the edge: opened: ${J(faded)}`);
    // An older engine's box (overflow: hidden) already scrolled: a focus in sight opens it, back at its top.
    const old = await probeAt(20, 40);
    assert.ok(old.scrolled === 40 && old.bottom < old.h * 0.7 && old.open && old.after === 0, `scrolled: opened at its top: ${J(old)}`);
    assert.equal(faded.fv, true, `the fade's probe took a keyboard's focus: ${J(faded)}`);
    // A pointer pressing a control it can see in the fade means that control: the card stays shut under it.
    const pressed = await probeAt(96, 0, true);
    assert.ok(pressed.focused && !pressed.fv && !pressed.open, `a pointer's press in the fade: shut: ${J(pressed)}`);

    // A second opinion's answer is clamped by the same hook: clipped, never a scroller, and opened by a focus it cuts off.
    const ca = `document.querySelector('[data-case=consult-long] .cns-a')`;
    const caMore = `[...document.querySelectorAll('[data-case=consult-long] .cns-more')].find((b) => b.getAttribute('aria-controls') === ${ca}.id)`;
    await page.until(`${ca}?.hasAttribute('data-long') && ${caMore}?.getAttribute('aria-expanded') === 'false'`);
    assert.deepEqual(await page.run(`(() => { const e = ${ca}; e.scrollTop = e.scrollHeight; return [getComputedStyle(e).overflowY, e.scrollTop]; })()`), ["clip", 0], "a consult's answer is clipped, never a scroller");
    await page.run(`(() => { const p = ${ca}.lastElementChild; p.appendChild(Object.assign(document.createElement('button'), { className: 'cns-probe', textContent: 'probe' })); p.querySelector('.cns-probe').focus(); return true; })()`);
    await page.until(`${caMore}.getAttribute('aria-expanded') === 'true' && ${caMore}.textContent === 'Show less'`);
    await page.run(`(() => { ${ca}.querySelector('.cns-probe')?.remove(); ${caMore}.click(); return true; })()`);
    await page.until(`${caMore}.getAttribute('aria-expanded') === 'false' && ${ca}.hasAttribute('data-long')`);

    // Wrap and Copy, in the thread's own words and in a card. Copy's text is read where it lands (a stand-in clipboard).
    await page.run(`(Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: (t) => { window.__copied = t; return Promise.resolve(); } } }), true)`);
    const over = (el) => `(${el}.scrollWidth - ${el}.clientWidth)`;
    // A command: its long line scrolls sideways until wrapped, then is read whole; Wrap is pressed, on the step; again, off.
    const tk = `document.querySelector('[data-case=thread-reply] .cbk')`;
    const tkc = `${tk}.querySelector('.cbc')`;
    const tkw = `${tk}.querySelector('.u-wrap')`;
    await page.run(`(${tk}.scrollIntoView({ block: 'center' }), true)`);
    assert.ok((await page.run(over(tkc))) > 20, "a long command scrolls sideways, unwrapped");
    // Its pre: a named tab stop while it scrolls sideways (WebKit never focuses a scroller by itself); wrapped, or a
    // command that fits, out of the tab order, still a named group (#46432 N1).
    const tks = `[${tkc}.getAttribute('tabindex'), ${tkc}.getAttribute('role'), ${tkc}.getAttribute('aria-label')]`;
    await page.until(`${tkc}.getAttribute('tabindex') === '0'`);
    assert.deepEqual(await page.run(tks), ["0", "group", "Code, sh"], "a command that scrolls sideways: its pre is a tab stop");
    const fits = await page.run(`[...document.querySelectorAll('[data-case=rich-play] .cbc')].map((p) => ({ stop: p.getAttribute('tabindex'), wide: p.scrollWidth > p.clientWidth + 1, name: p.getAttribute('aria-label') }))`);
    assert.ok(fits.length >= 3 && fits.some((f) => !f.wide), `rich-play's short commands, one fitting at least: ${J(fits)}`);
    for (const f of fits) assert.equal(f.stop, f.wide ? "0" : null, `a command's pre is a stop only while it scrolls: ${J(f)}`);
    assert.ok(fits.every((f) => f.name === "Code, sh"), `each named for its language: ${J(fits)}`);
    await page.run(`(${tkw}.click(), true)`);
    await page.until(`${tk}.hasAttribute('data-wrap') && ${tkw}.getAttribute('aria-pressed') === 'true'`);
    await page.until(`${tkc}.getAttribute('tabindex') === null`);
    assert.deepEqual(await page.run(tks), [null, "group", "Code, sh"], "wrapped: no dead tab stop, still a named group");
    const tkOn = await page.run(`({ over: ${over(tkc)}, on: getComputedStyle(${tkw}).backgroundColor, block: getComputedStyle(${tk}).backgroundColor, title: ${tkw}.title })`);
    assert.ok(tkOn.over <= 1 && tkOn.on !== tkOn.block && tkOn.title === "Unwrap lines", `wrapped: whole, Wrap on the step: ${J(tkOn)}`);
    await page.run(`(${tkw}.click(), true)`);
    await page.until(`!${tk}.hasAttribute('data-wrap') && ${tkw}.getAttribute('aria-pressed') === 'false' && ${over(tkc)} > 20`);
    await page.until(`${tkc}.getAttribute('tabindex') === '0'`);
    assert.deepEqual(await page.run(tks), ["0", "group", "Code, sh"], "unwrapped again: a tab stop again");
    // Its Copy: the command itself, answered in place (a check), and no live region of its own.
    await page.run(`(window.__copied = null, ${tk}.querySelector('.u-copy').click(), true)`);
    await page.until(`window.__copied !== null && ${tk}.querySelector('.u-copy').hasAttribute('data-done')`);
    assert.equal(await page.run("window.__copied"), LONG_CMD, "Copy puts the command on the clipboard");
    // A fenced block: long lines scroll beside their numbers; wrapped, whole and unnumbered; kept through a repaint.
    const fb = `document.querySelector('[data-case=thread-reply] [data-markdown=code-block]')`;
    const fbp = `${fb}.querySelector('pre')`;
    const fbw = `${fb}.querySelector('button.u-wrap')`;
    const fbn = `getComputedStyle(${fb}.querySelector('[data-markdown=line-numbers]')).display`;
    await page.run(`(${fb}.scrollIntoView({ block: 'center' }), true)`);
    assert.ok((await page.run(over(fbp))) > 20 && (await page.run(fbn)) !== "none", "a long fenced line scrolls beside its numbers, unwrapped");
    // Its pre: a named tab stop while it scrolls sideways; wrapped (nothing to scroll) out of the tab order, still named (#39198 n1).
    const fbs = `[${fbp}.getAttribute('tabindex'), ${fbp}.getAttribute('role'), ${fbp}.getAttribute('aria-label')]`;
    const fbName = (await page.run(fbs))[2];
    assert.deepEqual(await page.run(fbs), ["0", "group", fbName], "unwrapped: the pre is a tab stop");
    assert.match(fbName, /^Code(, .+)?$/);
    await page.run(`(${fbw}.click(), true)`);
    await page.until(`${fb}.hasAttribute('data-wrap') && ${fbw}.getAttribute('aria-pressed') === 'true'`);
    assert.deepEqual(await page.run(`[${over(fbp)} <= 1, ${fbn}]`), [true, "none"], "wrapped: whole, its numbers stepped aside");
    assert.deepEqual(await page.run(fbs), [null, "group", fbName], "wrapped: no dead tab stop, still a named group");
    await page.run(`window.__setReply("thread-reply", ${J(THREAD_REPLY + "\n\nBoth are on the release.")})`);
    await page.until(`document.querySelector('[data-case=thread-reply]').textContent.includes('Both are on the release.')`);
    await sleep(120);
    assert.deepEqual(await page.run(`[${fb}.hasAttribute('data-wrap'), ${fbw}.getAttribute('aria-pressed'), ${over(fbp)} <= 1, ${fbn}, ${fb}.querySelectorAll('button.u-wrap').length]`), [true, "true", true, "none", 1], "the words drawn again: still wrapped, one Wrap");
    assert.deepEqual(await page.run(fbs), [null, "group", fbName], "the words drawn again: still out of the tab order");
    await page.run(`(${fbw}.click(), true)`);
    await page.until(`!${fb}.hasAttribute('data-wrap') && ${fbw}.getAttribute('aria-pressed') === 'false' && ${over(fbp)} > 20 && ${fbn} !== 'none'`);
    assert.deepEqual(await page.run(fbs), ["0", "group", fbName], "unwrapped again: a tab stop again");
    // Its Copy: the code, never its line numbers.
    await page.run(`(window.__copied = null, ${fb}.querySelector('button.u-copy').click(), true)`);
    await page.until(`window.__copied !== null && ${fb}.querySelector('button.u-copy').hasAttribute('data-done')`);
    const copied = await page.run("window.__copied");
    assert.ok(copied.includes("export default release;") && copied.includes("console.log(release.channel);") && !/^\s*1\b/.test(copied), `Copy puts the code on the clipboard: ${J(copied.slice(0, 80))}`);
    // In a card: the fenced block's Wrap, on, stands out of the block's step; off again.
    const cb = `document.querySelector('[data-case=rich-code] [data-markdown=code-block]')`;
    const cbw = `${cb}.querySelector('button.u-wrap')`;
    await page.run(`(${cbw}.click(), true)`);
    await page.until(`${cb}.hasAttribute('data-wrap') && ${cbw}.getAttribute('aria-pressed') === 'true'`);
    const cbOn = await page.run(`[getComputedStyle(${cbw}).backgroundColor, getComputedStyle(${cb}).backgroundColor]`);
    assert.notEqual(cbOn[0], cbOn[1], `a card's fenced block: Wrap, on, reads against the block: ${J(cbOn)}`);
    await page.run(`(${cbw}.click(), true)`);
    await page.until(`!${cb}.hasAttribute('data-wrap')`);

    // Narrower, the same long answer still holds six lines and still has its toggle (measured again as the width changes).
    await page.viewport(390, 844, true);
    await page.run(`window.__mount(${J(list)}, ${J({ mode: "paper", phone: true })})`);
    await sleep(200);
    assert.equal(await page.run(`!!${btn}`), true);
    await page.until(`[...document.querySelectorAll('[data-case=rich-long] .peer-more, [data-case=rich-late] .peer-more')].length === 3`);
    const bad = page.said.filter((m) => m.level === "error");
    assert.deepEqual(bad, [], "no console errors");
  }
});
