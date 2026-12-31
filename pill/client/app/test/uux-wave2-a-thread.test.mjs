// Unified Web UX Wave U2-A, the thread half (UNIFIED_SPEC 7.2; slices T1 to T5, T11 and S6's thread half): the one
// vocabulary, the second opinion and the question between threads mounted as blocks, every kind placed by its mode, the
// live end's one sentence and the head's one word, the background lines and group, the discussion line, "Move to"'s
// rows and the line of a thread nobody has kept. The rules are pure (thread/blocks.ts) and read here as they are; the
// parts that draw them are held to their words and their wiring by their source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_FRAMES, load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
/** `say`: `t` by another name, where a source has a `t` of its own. */
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"), { say: "" });

const B = await load("thread/blocks", SYNC_FRAMES);
const { sysHeading } = await load("thread/systemSaid");

const ME = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const PEER = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const start = (seq) => ({ seq, at: seq, block: 0, turn: { mark: "started" } });
const end = (seq, outcome = "completed") => ({ seq, at: seq, block: 0, turn: { mark: "ended", outcome } });
const words = (seq, block, text) => ({ seq, at: seq, block, entry: { kind: "text", text } });
const act = (seq, block, label, state = "done") => ({ seq, at: seq, block, entry: { kind: "action", label, state } });
const entry = (seq, block, e) => ({ seq, at: seq, block, entry: e });
const consult = (more = {}) => ({ kind: "consult", consult_id: "cns_01M9DF68C0KN5V8R26FZKNZVJ9", model: "gpt-6.1-sol", question: "Is the retry safe?", blocking: true, state: "running", ...more });
const peerAsk = (more = {}) => ({ kind: "peer_ask", ask_id: "pask_1", direction: "outgoing", peer_thread: PEER, peer_label: "Gateway work", question: "Since when?", blocking: true, state: "waiting", ...more });

// ── T1: one vocabulary ─────────────────────────────────────────────────────────────────────────────────────────────

test("T1: one vocabulary for state, mode and kind, as the lab's STATE, MODE and KIND", () => {
  assert.deepEqual({ ...B.MODE }, { holds: "Waiting on it", you: "Waiting on you", background: "In the background" });
  for (const [k, w] of Object.entries({ running: "Running", queued: "Queued", done: "Done", failed: "Failed", stuck: "Stuck", stopped: "Stopped", stopping: "Stopping", timed_out: "Timed out", waiting: "No reply yet", open: "Waiting on you", settled: "Settled", idle: "Idle" })) assert.equal(B.STATE[k], w, k);
  assert.equal(B.KIND.subagent.stop, "Stop sub-agent");
  assert.equal(B.KIND.helper.stop, "Stop thread");
  assert.equal(B.KIND.job.stop, "Stop job");
  assert.equal(B.KIND.consult.stop, "", "a second opinion has no shell Stop: its Pause and Stop are its own actions (Phase 3b)");
  for (const k of ["subagent", "helper", "made"]) assert.equal(B.KIND[k].icon, "i-fork");
  for (const k of ["consult", "peer"]) assert.equal(B.KIND[k].icon, "i-users");
  assert.equal(B.KIND.job.icon, "i-term");
  assert.equal(B.KIND.discussion.icon, "i-bubble");
});

test("T1: the sub-agent card and the ask card stand on one shell, with the shell's words, and a helper is a row of its crew's", () => {
  const card = source("thread/SubagentCard.tsx");
  assert.equal((card.match(/<MindCard\b/g) ?? []).length, 1, "the sub-agent card");
  const crew = source("thread/CrewCard.tsx");
  assert.doesNotMatch(crew, /<MindCard\b/, "one card for the helpers a turn started, never a card each");
  assert.match(crew, /aria-label=\{`Open thread: \$\{name\(\)\}/, "a row opens its thread, in the shell's words");
  assert.doesNotMatch(crew, /\bMODE\b|In the background|Waiting on you|Waiting on it/, "and says no mode word");
  assert.doesNotMatch(card, />\s*Open\s*</, "Open became Open thread (the shell's)");
  assert.doesNotMatch(card, /Show in lineage|>\s*Inspect\s*</);
  const shell = source("thread/MindCard.tsx");
  assert.match(shell, /`Open thread: \$\{/);
  assert.doesNotMatch(shell, /\bMODE\b/, "the shell says no mode word (owner, 20 Dec 2026)");
  // #11: since T8 the sub-agent's Open thread opens its run as a thread, no dialog: neither the shell nor a card (nor a
  // nested run's row) says one opens, and the inspector's keys are gone. Another popup (a menu) stays free to say so.
  for (const [name, src] of [["MindCard.tsx", shell], ["SubagentCard.tsx", card]]) {
    assert.doesNotMatch(src, /aria-haspopup=(?:"dialog"|\{[^}]*"dialog")|opensDialog/, `${name}: no dialog said`);
    assert.doesNotMatch(src, /data-si-(?:for|key)/, `${name}: no inspector keys`);
  }
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /<MindCard kind="ask"[^>]*>\s*<AskCard id=\{props\.id\} inThread \/>/);
  assert.equal((thread.match(/<AskCard\b/g) ?? []).length, 1, "every ask in the flow goes through the shell");
});

test("T1: a card opens from anywhere on its face, says no mode word, and has a foot only for what it holds (#31596)", () => {
  const shell = source("thread/MindCard.tsx");
  // "Waiting on it" is the tray's to say (Tray.tsx keeps MODE.holds); the card keeps its data-mode and its own Stop.
  // Owner (20 Dec 2026): no "In the background" on a card, then no "Waiting on you" either: a card says no mode word
  // (the thread's head and the tray say it); its `data-mode` still carries the mode.
  assert.doesNotMatch(shell, /\bMODE\b/, "the shell reads no mode word");
  assert.doesNotMatch(shell, /shownMode|modeWord\(\)|class="mc-m/, "no mode word, on the foot or the phone's link");
  assert.doesNotMatch(shell, /In the background"|Waiting on you"|Waiting on it"/, "the card says no mode word");
  assert.match(shell, /aria-label=\{props\.status && props\.state \? `\$\{props\.label\}, \$\{props\.state\}\. Open thread` : `\$\{props\.label\}\. Open thread`\}/, "the phone's link: its name, how it stands, then Open thread");
  assert.match(shell, /<Show when=\{props\.line \|\| \(props\.status \? "" : props\.state\)\}>\{\(line\) => <span class="mc-l one q">\{line\(\)\}<\/span>\}<\/Show>/, "how it stands is said once: at the end, else on the second line");
  assert.match(shell, /const stop = \(\) => \(props\.mode === "holds"/, "Stop thread still while it holds the turn");
  assert.match(shell, /data-mode=\{props\.mode \?\? undefined\}/);
  assert.match(source("thread/Tray.tsx"), /MODE\.holds|MODE\[/, "the tray still says it");
  // No "Open the thread" button in the foot: one stretched button over the face, a sibling before what the card shows.
  assert.doesNotMatch(shell, /mc-open/);
  assert.match(shell, /<div class="mc-b" data-openable=\{props\.onOpen \? "" : undefined\}>\s*<Show when=\{props\.onOpen\}>\s*<button\s+type="button"\s+class="mc-hit"/);
  assert.match(shell, /class="mc-hit"[\s\S]*?aria-label=\{`Open thread: \$\{props\.name \|\| props\.label\}`\}[\s\S]*?\/>\s*<\/Show>\s*\{props\.children\}\s*<\/div>/, "self-closing: it wraps nothing, so no button inside a button");
  assert.match(shell, /<Show when=\{stop\(\) \|\| props\.actions\}>\s*<div class="mc-f">/, "no empty foot");
  const css = readFileSync(resolve(SRC, "design/thread-unified.css"), "utf8");
  assert.doesNotMatch(css, /\.mc-m\b/, "no dead mode-word rule");
  assert.match(css, /\.th \.mc>\.mc-b\[data-openable\]\{position:relative\}/);
  assert.match(css, /\.th \.mc-hit\{position:absolute;inset:0;z-index:1;/);
  // No ring on the face or the phone's link (no-focus-outline.css strips it anyway): the keyboard tints them instead.
  assert.doesNotMatch(css, /\.th \.(?:mc-hit|mc-link):focus-visible\{outline/, "no dead ring rule");
  assert.match(css, /\.th \.mc-link:focus-visible\{background:var\(--control\)\}/, "the phone's link: the keyboard tints it, no media guard");
  assert.match(css, /\.th \.mc>\.mc-b\[data-openable\] :is\(\.hb-n,button:not\(\.mc-hit\),a,summary,\[role="button"\],\[tabindex\]:not\(\[tabindex="-1"\]\)\)\{position:relative;z-index:2\}/, "a child row, a fold, a link and anything focusable stay their own above the face");
  // A mouse's hover only: a finger never leaves a card lit (Back on an iPad, a PWA, the app), and it eases in only, so a
  // Dark or Light flip snaps with the rest of the thread (Step 3, #31596 Minors 1 and 2).
  assert.match(css, /@media \(hover:hover\)\{\.th \.mc>\.mc-b\[data-openable\]>\.mc-hit:hover~:is\(\.hb,\.run-kid\)\{background:var\(--control\);transition:background var\(--u-fast,120ms\) ease\}\}/);
  assert.match(css, /@media \(hover:hover\)\{\.th \.mc-link:hover\{background:var\(--control\);transition:background var\(--u-fast,120ms\) ease\}\}/);
  assert.doesNotMatch(css, /^\.th [^@{]*(mc-hit:hover|mc-link:hover)[^{]*\{/m, "no hover outside (hover:hover)");
  assert.doesNotMatch(css, /\.th \.mc>\.mc-b\[data-openable\]>:is\(\.hb,\.run-kid\)\{transition/, "no ease at rest");
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\.th \.mc>\.mc-b\[data-openable\]>\.mc-hit:hover~:is\(\.hb,\.run-kid\),\.th \.mc-link:hover\{transition:none\}\}/);
  assert.match(css, /\.th \.mc>\.mc-b\[data-openable\]>\.mc-hit:focus-visible~:is\(\.hb,\.run-kid\)\{background:var\(--control\)\}/, "the keyboard tints the face (no ring: no-focus-outline.css)");
  // P2-1: the face says its status's hover (when it started, how long it ran), as both cards pass it.
  assert.match(shell, /class="mc-hit"[\s\S]*?title=\{props\.title \|\| undefined\}/);
  assert.match(shell, /class=\{`mc mc-link[\s\S]*?title=\{props\.title \|\| undefined\}/);
  const cards = source("thread/SubagentCard.tsx");
  assert.equal((cards.match(/title=\{statusTitle\(/g) ?? []).length, 2, "the sub-agent's face and Status's own <time>");
  assert.match(source("thread/CrewCard.tsx"), /const title = \(\) => statusTitle\([\s\S]*?class="crw-hit"[\s\S]*?title=\{title\(\)\}/, "a helper's row");
  const lineage = readFileSync(resolve(SRC, "thread/thread-lineage.css"), "utf8");
  assert.match(lineage, /\.th \.run-kid\{display:flex;[^}]*min-height:44px;[^}]*background:var\(--panel\)\}/);
});

test("T1: a thread's card fills the thread column, and a card shown from the lineage keeps a link's place in the Tab order", () => {
  const css = readFileSync(resolve(SRC, "design/thread-unified.css"), "utf8");
  // Edge to edge with the head, the background group and the composer: no 640px cap on a helper, a made thread or a
  // sub-agent (a run's own sub-agents are sub-agent cards too), nor on the phone's link. A second opinion keeps its own.
  assert.match(css, /\.th \.mc:is\(\[data-kind="helper"\],\[data-kind="made"\],\[data-kind="subagent"\]\)\{width:100%;max-width:none;justify-self:stretch\}/);
  assert.match(css, /\.th \.mc-link\{[^}]*max-width:none;/);
  assert.doesNotMatch(css, /\.th \.mc-link\{[^}]*max-width:640px/);
  // The words' column never reaches into the status's: a long name ends in an ellipsis, a sub-agent's line takes two
  // lines at most and breaks a long unbroken token (a URL) inside it.
  assert.match(css, /\.th \.hb>\.hb-bd>\.hb-w>b\{max-width:100%\}/);
  assert.match(css, /\.th \.hb\.sab>\.hb-bd>\.hb-l\{display:-webkit-box;overflow:hidden;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow-wrap:anywhere;text-wrap:pretty\}/);
  // A helper's row keeps its line to one, cut at its end, and its state on a column of its own (CrewCard.tsx).
  assert.match(source("thread/discussions.css"), /\.th \.crw-t\{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;/);
  // showCard's reveal: a card that is itself a control (button.mc-link) is never taken out of the Tab order.
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /if \(!target\.matches\("button, a\[href\], summary, \[tabindex\]"\)\) target\.setAttribute\("tabindex", "-1"\);/);
  assert.doesNotMatch(thread, /target === el\) target\.setAttribute\("tabindex", "-1"\)/);
  assert.match(thread, /type Inspecting = \{ key: string; target: string \| null \};/, "no unused opener in Inspecting");
});

test("T1: the ask card in a thread has one row of buttons, Dismiss last and quiet, no More or Answer in words, and Add a comment (#17930)", () => {
  const ask = source("asks/AskCard.tsx");
  assert.match(ask, /aria-label="Dismiss this ask"/);
  assert.match(ask, /openDismiss\(\{/, "Dismiss opens N1's sheet");
  // #12: an ask with its own Deny (integration_request_access, a choice listing Deny or Decline) has no Dismiss beside it.
  assert.match(ask, /export function dismissable\(ask: Row \| null \| undefined\): boolean/);
  assert.match(ask, /new Set\(\["integration_request_access"\]\)/);
  assert.match(ask, /const canDismiss = \(\) => !!props\.inThread && dismissable\(ask\(\)\);/);
  assert.match(ask, /<Show when=\{!props\.inThread\}>\s*<AskMoreMenu/, "no More on the card in a thread");
  assert.match(ask, /words=\{props\.inThread \? false : wordsTaken\(a\(\), p\(\)\)\}/, "no Answer in words there: the composer is below");
  // #17930: a comment goes beside the answer in a thread too, apart from Answer in words, on a script approval as well.
  assert.match(ask, /words=\{props\.inThread \? false : wordsTaken\(a\(\), p\(\)\)\}\s*note=\{wordsTaken\(a\(\), p\(\)\)\}/, "Add a comment in a thread");
  assert.match(ask, /asker=\{askerName\(thread\(\), role\(\)\)\}\s*note=\{wordsTaken\(a\(\), p\(\)\)\}/, "and on its script approval");
  // The toggle is drawn before the trail, so Dismiss stays the row's last button.
  assert.match(ask, /<NoteToggle ask=\{props\.ask\} part=\{props\.part\}[^>]*\/>\s*<\/Show>\s*\{props\.trail\?\.\(\)\}/, "ScriptPart");
  assert.doesNotMatch(ask, /\{props\.trail(\?\.\(\))?\}\s*<Show when=\{[^}]*\}>\s*<NoteToggle/, "never after the trail");
  // Dismiss is the trail's last button, after Open, and drawn nowhere else: its row places the trail (`.ask-trail`), so it
  // is there for Dismiss alone too; with no Dismiss, Open stands bare.
  assert.match(ask, /<Show when=\{canDismiss\(\)\} fallback=\{openButton\(\)\}>\s*<span class="ask-trail">\s*\{openButton\(\)\}\s*\{dismissButton\(\)\}\s*<\/span>/);
  assert.equal((ask.match(/\{dismissButton\(\)\}/g) ?? []).length, 1, "Dismiss drawn nowhere else");
  assert.doesNotMatch(ask, /\{dismissButton\(\)\}\s*\{openButton\(\)\}/, "never before Open");
});

// ── T2: the second opinion and the question between threads, mounted ─────────────────────────────────────────────────

test("T2: a consult, a peer question and a late answer are blocks of their turn, said again in their place", () => {
  const turns = B.read([
    start(1),
    entry(2, 2, consult()),
    entry(3, 3, peerAsk()),
    entry(4, 4, { kind: "peer_ask", ask_id: "pask_2", direction: "incoming", peer_thread: PEER, question: "Why?", blocking: false, state: "waiting" }),
    // Said again, answered and done: in place, never a second card.
    entry(5, 2, consult({ state: "done", answer: "Yes, it is idempotent." })),
    entry(6, 3, peerAsk({ state: "answered", answer: "Since Monday." })),
    entry(7, 7, { kind: "peer_answer", ask_id: "pask_9", peer_thread: PEER, peer_label: "Gateway work", arrival: "late", answer: "Late." }),
    end(8),
  ], ME);
  const ag = turns.find((t) => t.kind === "ag");
  assert.deepEqual(ag.blocks.map((b) => b.kind), ["consult", "peer_ask", "peer_ask", "peer_answer"]);
  assert.equal(ag.blocks[0].state, "done");
  assert.equal(ag.blocks[0].answer, "Yes, it is idempotent.");
  assert.equal(ag.blocks[0].end, 5);
  assert.equal(ag.blocks[1].state, "answered");
  assert.equal(ag.blocks[2].direction, "incoming");
  // Malformed entries draw nothing.
  const none = B.read([start(1), entry(2, 2, { kind: "consult" }), entry(3, 3, { kind: "peer_ask" }), end(4)], ME);
  assert.deepEqual(none.find((t) => t.kind === "ag")?.blocks ?? [], []);
});

test("Phase 3b: each turn of a consult is a block of its own where it was asked, linked to its earlier turns", () => {
  const C = "cns_01M9DF68C0KN5V8R26FZKNZVJ9";
  const turns = B.read([
    start(1),
    entry(2, 2, consult({ started_at: 2 })),
    // Turn 1 paused, said again in place: what it said so far, its piece's time its settling.
    entry(5, 2, consult({ started_at: 2, state: "paused", answer: "So far: yes.", duration_ms: 2 })),
    end(6),
    start(10),
    words(11, 11, "Following it up."),
    // Turn 2, asked later in another turn of the thread: a card of its own there, never turn 1's overwritten.
    entry(12, 12, consult({ turn: 2, started_at: 12, question: "And the timeout handler?" })),
    entry(15, 12, consult({ turn: 2, started_at: 12, question: "And the timeout handler?", state: "paused", answer: "Paused" })),
    end(16),
  ], ME);
  const ags = turns.filter((t) => t.kind === "ag");
  const one = ags[0].blocks.find((b) => b.kind === "consult");
  const two = ags[1].blocks.find((b) => b.kind === "consult");
  assert.ok(one && two && one !== two, "two cards, each in the turn that asked it");
  assert.deepEqual([one.turn, one.state, one.answer, one.end], [1, "paused", "So far: yes.", 5]);
  assert.deepEqual([two.turn, two.state, two.question, two.end], [2, "paused", "And the timeout handler?", 15]);
  assert.notEqual(one.key, two.key);
  // Settled with no stamp of its own: its start and length, else its piece's time.
  assert.equal(one.settledAt, 4);
  assert.equal(two.settledAt, 15);
  // Linked: the follow-up holds turn 1 as it stands; turn 1 is superseded, so its warm session is never said there.
  assert.equal(one.superseded, true);
  assert.equal("history" in one, false);
  assert.equal("superseded" in two, false);
  assert.deepEqual(two.history, [{ turn: 1, at: 2, end: 5, question: "Is the retry safe?", state: "paused", answer: "So far: yes.", error: null, durationMs: 2, blocking: true }]);
  // Turns read out of order still link oldest first; another consult is never mixed in.
  const blocks = [
    { kind: "consult", consultId: "a", turn: 3, question: "q3", state: "running", at: 3, end: 3, answer: null, error: null, durationMs: null, blocking: true },
    { kind: "consult", consultId: "b", turn: 1, question: "b1", state: "done", at: 1, end: 1, answer: "B", error: null, durationMs: 1, blocking: true },
    { kind: "consult", consultId: "a", turn: 1, question: "q1", state: "done", at: 1, end: 1, answer: "A", error: null, durationMs: 1, blocking: true },
    { kind: "consult", consultId: "a", turn: 2, question: "q2", state: "paused", at: 2, end: 2, answer: null, error: null, durationMs: 1, blocking: false },
  ];
  B.linkConsultTurns(blocks);
  assert.deepEqual(blocks[0].history.map((t) => t.question), ["q1", "q2"]);
  assert.deepEqual(blocks.map((b) => !!b.superseded), [false, false, true, true]);
  assert.equal("history" in blocks[1], false);
  assert.deepEqual(blocks[3].history.map((t) => t.turn), [1]);
});

test("Phase 3b: a follow-up running in the background is its own row in the group, and leads to its own turn's card", () => {
  const turns = B.read([
    start(1),
    entry(2, 2, consult({ blocking: false, state: "paused", answer: "So far." })),
    entry(3, 3, consult({ blocking: false, turn: 2, question: "Go on" })),
    end(4),
  ], ME);
  const items = B.backgroundOf(turns, [], () => ({}), {}, true, false);
  const cards = turns.find((t) => t.kind === "ag").blocks.filter((b) => b.kind === "consult");
  assert.deepEqual(items.map((i) => [i.key, i.block]), [["cns:cns_01M9DF68C0KN5V8R26FZKNZVJ9:t2", cards[1].key]], "the paused turn is in no group; the running follow-up is, by its turn");
});

test("Phase 3b: the consult's Pause and Stop stand in the shell's foot, and ask consult.pause and consult.cancel", () => {
  const thread = source("thread/Thread.tsx");
  const fn = thread.slice(thread.indexOf("function Consult("), thread.indexOf("function PeerAsk("));
  assert.match(fn, /<ConsultControls block=\{props\.block\} modelName=\{props\.modelName\} send=\{send\} onRefused=\{\(words\) => toast\(\{ text: words, icon: "i-warn" \}\)\} \/>/, "a refusal is a neutral toast with a warning mark, never a check");
  assert.match(fn, /actions=\{props\.block\.state === "running" \? controls : undefined\}/, "only while it runs, waited on or in the background");
  assert.match(fn, /<ConsultCard block=\{props\.block\} modelName=\{props\.modelName\} renderAnswer=\{props\.renderAnswer\} inMindCard \/>/, "the head never says Background: inside the shell the card's mode lives on data-mode alone");
  const card = source("thread/ConsultCard.tsx");
  assert.match(card, /press\("consult\.pause", setPausing, "Could not pause the second opinion"\)/);
  assert.match(card, /press\("consult\.cancel", setStopping, "Could not stop the second opinion"\)/);
  assert.match(card, /import \{[^}]*\bpauseRefusal\b[^}]*\} from "\.\/peerConsultBlocks";/, "a refused pause says why in the app's words");
  assert.match(card, /props\.onRefused\(name === "consult\.pause" \? pauseRefusal\(reason, refused\) : refused\)/, "a stop says its own words; never a cancel in a pause's place");
  assert.match(card, /fail\(\(a as \{ reason\?: unknown \} \| null\)\?\.reason\)/, "the hub's reason reaches it");
  assert.match(card, /timer = setTimeout\(rest, RETRY_MS\)/, "a press rests 15 s at most, as a job's Stop");
  assert.match(card, /const id = \+\+seq;/, "each press its own: a late answer to an earlier one is let go");
  assert.match(card, /if \(id !== seq\) return;/);
  assert.match(card, /import \{[^}]*\bisPauseStillSettling\b[^}]*\} from "\.\/peerConsultBlocks";/, "a pause still settling is read as the hub says it");
  assert.match(card, /if \(id !== seq\) return;\s*const settling = name === "consult\.pause" && isPauseStillSettling\(reason\);\s*if \(!settling\) rest\(\);\s*props\.onRefused\(/, "a pause still settling keeps resting as Pausing; every other refusal gives both back");
  assert.match(source("thread/peerConsultBlocks.ts"), /\[PAUSE_STILL_SETTLING_RE, "thread\.consult\.refused\.settling"\]/, "one pattern for its words and its rest");
  assert.doesNotMatch(card, /role="status"/, "no live region in the card: the column holds none");
  assert.match(card, /role="timer" aria-live="off"/);
});

test("a refused stop of computer use says it plainly, as a warning, in the thread and in its mini pill", () => {
  const STOPPED = /toast\(\{ text: plainWords\(\(a as \{ reason\?: unknown \}\)\.reason, "Couldn't stop computer use\."\), icon: "i-warn" \}\);/;
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /import \{[^}]*\bplainWords\b[^}]*\} from "\.\.\/shell\/refusals";/);
  assert.match(thread, STOPPED, "thread.cua_stop's refusal: never the hub's ids or command names, never a check");
  assert.doesNotMatch(thread, /\brefusalOf\b/, "the hub's raw reason is no longer said anywhere");
  const mini = source("shell/MiniActivityPill.tsx");
  assert.match(mini, /import \{[^}]*\bplainWords\b[^}]*\} from "\.\/refusals";/);
  assert.match(mini, STOPPED, "the mini pill's Stop says the same");
});

test("T2: the thread draws the three kinds through the shell, and loads the cards' stylesheet itself", () => {
  const thread = source("thread/Thread.tsx");
  for (const k of ["consult", "peer_ask", "peer_answer"]) assert.match(thread, new RegExp(`<Match when=\\{b\\(\\)\\.kind === "${k}"\\}>`), k);
  assert.match(thread, /<MindCard kind="consult"/);
  assert.match(thread, /<MindCard kind="peer"/);
  assert.match(thread, /import "\.\.\/design\/peer-consult\.css";/);
  assert.match(thread, /import "\.\.\/design\/thread-unified\.css";/);
  assert.doesNotMatch(source("main.tsx"), /thread-unified\.css|peer-consult\.css/, "never from main.tsx");
});

test("T2: a question between threads and its late answer draw their words as the turn's are, as a consult's answer is", () => {
  const thread = source("thread/Thread.tsx");
  const peer = thread.slice(thread.indexOf("function PeerAsk("), thread.indexOf("/** How long after its turns"));
  assert.match(peer, /<PeerAskCard block=\{props\.block\} renderQuestion=\{props\.renderQuestion\} renderAnswer=\{props\.renderAnswer\} \/>/);
  assert.match(peer, /<PeerAnswerCard block=\{props\.block\} renderAnswer=\{props\.renderAnswer\} \/>/);
  // The turn hands each the thread's reply renderer, its ids made once and apart from the turn's own words'.
  const reply = (suffix) => new RegExp(`=\\{\\(text\\) => <Reply text=\\{text\\} live=\\{false\\} id=\\{untrack\\(\\(\\) => \`\\$\\{props\\.turn\\.key\\}-\\$\\{b\\(\\)\\.key\\}-${suffix}\`\\)\\} thread=\\{props\\.thread\\} messageable=\\{props\\.messageable\\} \\/>\\}`);
  const ask = thread.slice(thread.indexOf('<Match when={b().kind === "peer_ask"}>'), thread.indexOf('<Match when={b().kind === "peer_answer"}>'));
  assert.match(ask, new RegExp(`renderQuestion${reply("q").source}`));
  assert.match(ask, new RegExp(`renderAnswer${reply("a").source}`));
  const late = thread.slice(thread.indexOf('<Match when={b().kind === "peer_answer"}>'), thread.indexOf('<Match when={b().kind === "background"}>'));
  assert.match(late, new RegExp(`renderAnswer${reply("a").source}`));
  // The card keeps plain words when no renderer is handed it (a preview, a test), and draws them again only on a change.
  const card = source("thread/PeerCard.tsx");
  assert.match(card, /const question = createMemo\(\(\) => b\(\)\.question\);/);
  assert.match(card, /props\.renderQuestion \? props\.renderQuestion\(question\(\)\) : question\(\)/);
  assert.match(card, /props\.renderAnswer \? props\.renderAnswer\(answer\(\)\) : answer\(\)/);
});

// ── T3: modes, the live end, the head ───────────────────────────────────────────────────────────────────────────────

test("T3: every kind placed by its mode", () => {
  // A sub-agent holds the turn while its action runs; in the background once its action is done and the run runs on.
  assert.equal(B.subagentMode({ state: "running" }, {}, true), "holds");
  assert.equal(B.subagentMode({ state: "done" }, { state: "running" }, true), "background");
  assert.equal(B.subagentMode({ state: "done" }, { state: "done" }, true), null);
  assert.equal(B.subagentMode({ state: "running" }, {}, false), null);
  // A helper holds it when the thread waits on it (`waits_on_helpers`, or its running "Waited for another thread").
  assert.equal(B.helperMode("thr_h", "running", { waits_on_helpers: ["thr_h"] }, false), "holds");
  assert.equal(B.helperMode("thr_h", "running", { waits_on_helpers: [] }, true), "holds");
  assert.equal(B.helperMode("thr_h", "running", {}, false), "background");
  assert.equal(B.helperMode("thr_h", "done", { waits_on_helpers: ["thr_h"] }, false), null);
  // A second opinion: waited on, it holds the turn; not waited on, it is in the background; ended, neither.
  assert.equal(B.consultMode({ state: "running", blocking: true }, true), "holds");
  assert.equal(B.consultMode({ state: "running", blocking: false }, true), "background");
  assert.equal(B.consultMode({ state: "done", blocking: true }, true), null);
  // A question to another thread: the row's `waiting_on` says which one holds the turn.
  const q = { direction: "outgoing", state: "waiting", blocking: true, peerThread: PEER };
  assert.equal(B.peerMode(q, null, true), "holds");
  assert.equal(B.peerMode(q, { waiting_on: { thread: "thr_other", question: "x", until: 1 } }, true), "background");
  assert.equal(B.peerMode({ ...q, blocking: false, state: "sent" }, null, true), "background");
  assert.equal(B.peerMode({ ...q, direction: "incoming" }, null, true), "background", "a question from another thread never holds this turn");
  assert.equal(B.peerMode({ ...q, state: "answered" }, null, true), null);
  // A question for the member: "you" while it holds the turn (its `data-mode`; the thread's head says "Waiting on you"),
  // else "background". The card says no word either way.
  const row = { turn: "trn_1" };
  assert.equal(B.askMode({ state: "open", blocking: true, turn: "trn_1" }, row, true), "you");
  assert.equal(B.askMode({ state: "open", blocking: true, turn: "trn_0" }, row, true), "background", "raised in an earlier turn");
  assert.equal(B.askMode({ state: "open", blocking: false }, row, true), "background");
  assert.equal(B.askMode({ state: "answered", blocking: true }, row, true), null);
});

test("T3: the live end names exactly one thing, in 7.2's order", () => {
  const base = { stopping: false, askHolds: false, ended: null, stuck: false, peer: null, holding: {}, running: true, doing: "Running a command", background: 0 };
  const says = (more) => B.liveEndSays({ ...base, ...more });
  assert.deepEqual(says({ stopping: true, askHolds: true, stuck: true }), { kind: "stopping", text: "Stopping" });
  assert.deepEqual(says({ askHolds: true, stuck: true, peer: "Checkout API" }), { kind: "you", text: "Waiting for your answer" });
  assert.equal(says({ running: false, ended: "failed" }).kind, "ended");
  assert.equal(says({ running: false, ended: "queued" }).text, "Queued");
  assert.deepEqual(says({ stuck: true, peer: "Checkout API" }), { kind: "stuck", text: "Stuck" });
  assert.deepEqual(says({ peer: "Checkout API", holding: { subagents: 2 } }), { kind: "peer", text: "Waiting for Checkout API to reply" });
  // A turn held by rows of the background group: the group's own words, counting the whole group (what holds the turn
  // and what runs beside it), said by the group's line alone.
  assert.deepEqual(says({ holding: { subagents: 2, threads: 1 }, background: 3 }), { kind: "holding", text: "Waiting on 3 in the background" });
  assert.equal(says({ holding: { subagents: 1 }, background: 2 }).text, "Waiting on 2 in the background", "1 holding and 1 beside it");
  assert.equal(says({ holding: {}, background: 1 }).kind, "doing", "only beside the turn: the turn goes on");
  assert.deepEqual(says({}), { kind: "doing", text: "Running a command" });
  // At rest (B15): what the group counts alive, in the group's own words; nothing when nothing is alive.
  assert.deepEqual(says({ running: false, background: 2 }), { kind: "rest", text: "Waiting on 2 in the background" });
  assert.equal(says({ running: false, background: 1 }).text, "Waiting on 1 in the background");
  assert.equal(says({ running: false, background: 0 }), null);
});

test("T3: the head's one word, by ruling 33's order; Waiting on you only while a question holds the turn", () => {
  const base = { stopping: false, runWord: null, askHolds: false, stuck: false, queued: false, running: false, lastHow: null, settled: false };
  const w = (more) => B.headWord({ ...base, ...more });
  assert.equal(w({ stopping: true, askHolds: true }), "Stopping");
  assert.equal(w({ askHolds: true, running: true }), "Waiting on you");
  assert.equal(w({ running: true }), "Running", "an open ask that holds nothing leaves the word as it is");
  assert.equal(w({ stuck: true, running: true }), "Stuck");
  assert.equal(w({ queued: true }), "Queued");
  assert.equal(w({ lastHow: "failed" }), "Failed");
  assert.equal(w({ lastHow: "interrupted" }), "Stopped");
  assert.equal(w({ settled: true, lastHow: "failed" }), "Settled", "B8: archived and failed reads Settled");
  assert.equal(w({ settled: true, lastHow: "interrupted" }), "Stopped", "ruling 33: Stopped comes before Settled");
  assert.equal(w({}), "Idle");
  // A message no turn has taken yet (#56789): what it waits for, ahead of how the last turn ended; one that only rests in
  // the queue says so last, instead of Idle.
  assert.equal(w({ waits: "starting", lastHow: "interrupted" }), "Starting");
  // One the hub has not said it has: over how the last turn ended, and over Settled, as a message that starts one is.
  for (const more of [{}, { lastHow: "interrupted" }, { lastHow: "failed" }, { settled: true }]) assert.deepEqual([w({ waits: "sending", ...more }), w({ waits: "unsent", ...more })], ["Sending", "Waiting to send"]);
  assert.equal(w({ waits: "queued", lastHow: "failed" }), "Queued");
  assert.equal(w({ waits: "rests", lastHow: "failed" }), "Failed");
  assert.equal(w({ waits: "rests" }), "Queued");
  assert.equal(w({ waits: "starting", running: true }), "Running");
  assert.equal(w({ waits: "model" }), "Waiting for a model", "a new project's setup with nothing to run on");
  assert.equal(w({ waits: "model", running: true }), "Running");
  assert.equal(w({ waits: "starting", askHolds: true }), "Waiting on you");
  assert.equal(B.askHolds({ state: "open", blocking: true }, {}, false), true, "at rest, a blocking ask holds the thread");
  assert.equal(B.askHolds({ state: "open", blocking: false }, {}, false), false);
});

test("T3: a helper's own blocking ask holds its turn only once it is the member's (not the Hive's, not held)", () => {
  const row = { turn: "trn_1" };
  // Raised by a running helper, the hub routes it up to the Hive (`for_hive`): not the member's, so neither mode.
  const hive = { state: "open", blocking: true, turn: "trn_1", for_hive: "thr_parent" };
  assert.equal(B.askHolds(hive, row, true), false, "routed to the Hive");
  assert.equal(B.askMode(hive, row, true), null, "routed to the Hive");
  assert.equal(B.askHolds(hive, row, false), false, "routed to the Hive, at rest");
  // A paused or stopped project's ask asks nobody until it resumes.
  const held = { state: "open", blocking: true, turn: "trn_1", for_hive: null, held: true };
  assert.equal(B.askHolds(held, row, true), false, "held");
  assert.equal(B.askMode(held, row, true), null, "held");
  // Escalated to the member: `for_hive` cleared, the helper's turn kept.
  const mine = { state: "open", blocking: true, turn: "trn_1", for_hive: null };
  assert.equal(B.askHolds(mine, row, true), true, "escalated to the member");
  assert.equal(B.askMode(mine, row, true), "you", "escalated to the member");
  // Raised in an earlier turn while another runs: in the background.
  const earlier = { ...mine, turn: "trn_0" };
  assert.equal(B.askHolds(earlier, row, true), false, "an earlier turn's");
  assert.equal(B.askMode(earlier, row, true), "background", "an earlier turn's");
});

// ── T4: background lines, the group, the job sheet ─────────────────────────────────────────────────────────────────

test("T4: a tool call in the background is two lines, where it started and where it ended", () => {
  const jobs = B.bgJobs([
    { id: "job_1", command: "npm run build\n--verbose", state: "done", at: 25, ended: 85, exit_code: 0, by: { kind: "thread", thread: ME } },
    { id: "job_2", command: "tail -f log", state: "running", at: 35, by: { kind: "thread", thread: ME } },
    { id: "job_3", command: "ls", state: "done", at: 30, ended: 31, by: { kind: "member", member: "mem_x" } },
  ]);
  assert.deepEqual(jobs.map((j) => j.id), ["job_1", "job_2"], "a member's own terminal run is no tool call of the agent's");
  // Titled by what it does (AN-3 `jobLabel`): the sheet keeps the command whole.
  assert.equal(jobs[0].label, "Build the web app");
  const turns = B.withBackground(B.read([start(10), act(20, 20, "Read a file"), words(30, 30, "Building."), act(40, 40, "Ran tests"), end(50), start(80), words(90, 90, "Done."), end(100)], ME), jobs);
  const [first, second] = turns.filter((t) => t.kind === "ag");
  assert.deepEqual(first.blocks.map((b) => (b.kind === "background" ? `${b.edge}:${b.job}` : b.kind)), ["work", "start:job_1", "text", "start:job_2", "work"]);
  const endLine = second.blocks.find((b) => b.kind === "background");
  assert.equal(endLine.edge, "end");
  assert.equal(B.backgroundLine(first.blocks[1]), "Started in the background: Build the web app");
  assert.equal(B.backgroundLine({ edge: "end", state: "done", label: "npm run build", took: 240_000 }), "Finished in the background: npm run build, 4 min");
  assert.equal(B.backgroundLine({ edge: "end", state: "failed", label: "x", took: 500 }), "Failed in the background: x, under 1 s");
  assert.equal(B.backgroundLine({ edge: "end", state: "stopped", label: "x", took: 2000 }), "Stopped in the background: x, 2 s");
  assert.equal(B.bgEndWord("failed", "timed out after 60 s"), "Timed out");
  assert.equal(B.backgroundLine({ edge: "end", state: "failed", label: "x", took: 60_000, log: "timed out after 60 s" }), "Timed out in the background: x, 1 min");
  // The turns read are not changed: a turn that takes a line is a copy.
  const read = B.read([start(10), act(20, 20, "Read"), end(50)], ME);
  B.withBackground(read, jobs);
  assert.equal(read[0].blocks.length, 1);
});

test("P1-2: a quiet line never ends a live turn, so the live end, the pal and the Desk read what runs", () => {
  const live = B.read([start(10), act(20, 20, "Read a file", "done"), act(30, 30, "npm run build", "running")], ME);
  const jobs = B.bgJobs([{ id: "job_1", command: "npm run build", state: "running", at: 35 }]);
  const turn = B.withBackground(live, jobs).find((t) => t.kind === "ag");
  assert.equal(turn.live, true);
  assert.deepEqual(turn.blocks.map((b) => b.kind), ["work"], "held back while it would be the live turn's last block");
  assert.deepEqual(B.liveEnd(turn), { block: turn.blocks[0].key, item: "b30" });
  // Once the turn says more, the line takes its place where the job started.
  const more = B.withBackground(B.read([start(10), act(20, 20, "Read a file", "done"), act(30, 30, "npm run build", "done"), words(40, 40, "Building."), act(50, 50, "Waiting", "running")], ME), jobs);
  assert.deepEqual(more.find((t) => t.kind === "ag").blocks.map((b) => b.kind), ["work", "background", "text", "work"]);
  // And a reader of the last block passes any quiet line over.
  const t = { blocks: [{ kind: "work", key: "w1", items: [], from: 1, to: 2, open: true }, { kind: "background", key: "bg", at: 3 }, { kind: "discussion", key: "ds", at: 4 }] };
  assert.equal(B.lastActive(t).key, "w1");
  assert.equal(B.isFlowLine(t.blocks[1]), true);
  // A discussion whose action is the live turn's last block is held back too.
  const DISC = "Start a discussion with a project's Hive, in Search rebuild";
  const opening = B.withDiscussions(B.read([start(1), act(2, 2, DISC, "running")], ME), [{ thread: "thr_d", title: "x", project: null, discussion: true }]);
  assert.deepEqual(opening.find((x) => x.kind === "ag").blocks.map((b) => b.kind), ["work"]);
  const thread = source("thread/Thread.tsx");
  assert.equal((thread.match(/t\?\.live \? lastActive\(t\) : undefined/g) ?? []).length, 3, "Live's work, its sub-agent, and the pal's acting");
});

test("T4: the group holds what is alive and does not hold the turn, tool calls first", () => {
  const turns = B.read([
    start(1),
    entry(2, 2, { kind: "action", label: "Agent: Scan the repo", state: "done", subagent: { id: "r1", task: "Scan the repo", state: "running" } }),
    entry(3, 3, { kind: "helper", thread: "thr_h", state: "running" }),
    entry(4, 4, consult({ blocking: false })),
    entry(5, 5, consult({ consult_id: "cns_2", blocking: true })),
    end(6),
  ], ME);
  const jobs = B.bgJobs([{ id: "job_1", command: "make", state: "running", at: 9 }, { id: "job_0", command: "old", state: "done", at: 1, ended: 2 }]);
  const helpers = () => ({ state: "running", title: "Build the bundle", role: "Builder", made: false, project: null });
  const items = B.backgroundOf(turns, jobs, helpers, {}, true, false);
  assert.deepEqual(items.map((i) => [i.kind, !!i.blocking]), [["consult", true], ["job", false], ["subagent", false], ["helper", false], ["consult", false]], "what holds the turn first (the waited-on consult), then tool calls, then in the order started");
  assert.equal(B.backgroundWords(items.length), "5 in the background");
  // A helper the thread waits on holds the turn: still in the group, first, as blocking.
  const held = B.backgroundOf(turns, [], helpers, { waits_on_helpers: ["thr_h"] }, true, false);
  assert.deepEqual(held.filter((i) => i.blocking).map((i) => i.kind), ["helper", "consult"]);
  // At rest nothing holds the turn: the consult waited on ran in a turn now over, and is in the background.
  assert.equal(B.backgroundOf(turns, [], helpers, {}, false, false).some((i) => i.blocking), false);
});

test("T4: a background thread row says its title, then its role, and never the same words twice", () => {
  const L = B.backgroundThreadLabels;
  // 1. A titled thread with a role: the title, then the role, for a helper and for a thread made for another role.
  assert.deepEqual(L("Launch film storyboard", "Creative-master", false), { name: "Launch film storyboard", who: "Creative-master" });
  assert.deepEqual(L("Launch film storyboard", "Creative-master", true), { name: "Launch film storyboard", who: "Creative-master" });
  assert.deepEqual(L("  Launch film storyboard  ", "  Creative-master ", false), { name: "Launch film storyboard", who: "Creative-master" }, "trimmed");
  // 3. A titled thread with no role: the title, then its kind.
  assert.deepEqual(L("Tidy the inbox", "", false), { name: "Tidy the inbox", who: "Helper thread" });
  assert.deepEqual(L("Tidy the inbox", "   ", true), { name: "Tidy the inbox", who: "Thread for another role" });
  // 4. An untitled thread with a role: the role, then its kind, never the role twice.
  assert.deepEqual(L("", "Creative-master", false), { name: "Creative-master", who: "Helper thread" });
  assert.deepEqual(L("   ", "Creative-master", true), { name: "Creative-master", who: "Thread for another role" });
  // 5. A title that is the role, case aside: the title, then its kind.
  assert.deepEqual(L("Creative-master", "Creative-master", false), { name: "Creative-master", who: "Helper thread" });
  assert.deepEqual(L("creative-MASTER", "Creative-master", true), { name: "creative-MASTER", who: "Thread for another role" });
  // 6. Neither a title nor a role.
  assert.deepEqual(L("", "", false), { name: "New thread", who: "Helper thread" });
  assert.deepEqual(L("", "", true), { name: "New thread", who: "Thread for another role" });
});

test("T4: helper rows in the group carry their own title and role (backgroundOf)", () => {
  const turns = B.read([
    start(1),
    entry(2, 2, { kind: "helper", thread: "thr_a", state: "running" }),
    entry(3, 3, { kind: "helper", thread: "thr_b", state: "running" }),
    entry(4, 4, { kind: "helper", thread: "thr_c", state: "running" }),
    entry(5, 5, { kind: "helper", thread: "thr_d", state: "running" }),
    entry(6, 6, { kind: "helper", thread: "thr_e", state: "running" }),
    end(7),
  ], ME);
  const rows = {
    thr_a: { title: "Launch film storyboard", role: "Creative-master", made: false },
    thr_b: { title: "Pricing page hero, three directions", role: "Creative-master", made: false },
    thr_c: { title: "Review the deploy diff", role: "Reviewer", made: true },
    thr_d: { title: "", role: "Creative-master", made: true },
    thr_e: { title: "Tidy the inbox", role: "", made: false },
  };
  const helpers = (id) => ({ state: "running", ...rows[id], project: null });
  const items = B.backgroundOf(turns, [], helpers, {}, true, false);
  assert.deepEqual(items.map((i) => [i.kind, i.name, i.who]), [
    ["helper", "Launch film storyboard", "Creative-master"],
    ["helper", "Pricing page hero, three directions", "Creative-master"],
    ["made", "Review the deploy diff", "Reviewer"],
    ["made", "Creative-master", "Thread for another role"],
    ["helper", "Tidy the inbox", "Helper thread"],
  ], "two helpers of one role are told apart by their titles");
  assert.equal(new Set(items.map((i) => i.name)).size, items.length);
});

test("T4: both of the pane's thread rows read the title and the role from their rows (Thread.tsx)", () => {
  const thread = source("thread/Thread.tsx");
  const rows = source("thread/threadRows.ts");
  // The title and role name come from rows this pane watches itself (a row `the().row` peeks at is there only while
  // another view watches it), so a fresh page names the role, and a rename or a role change redraws the tray. The
  // wiring lives in `threadRows.ts` (`useChildRoles` before the discussion lines, `useTrayRows` after the turns).
  assert.match(thread, /const children = useChildRoles\(\(\) => \[\.\.\.startedRows\(\), \.\.\.openedRows\(\)\]\);/);
  assert.match(thread, /const started = createMemo\(\(\) => startedLines\(children\.childById\(\)\.values\(\), children\.roleOf, props\.id\), \{ equals: sameStarted \}\);/);
  // NI-W7: the thread's renders join the group's rows (`trayItems` wraps `useTrayRows`' own, in the group's order).
  assert.match(thread, /const \{ watchedThreads, peerHolding, trayItems: threadTrayItems \} = useTrayRows\(\{ id: \(\) => props\.id, row, turns, jobs, running, waitingByAction, startedRows, started, children \}\);/);
  assert.match(thread, /const trayItems = createMemo<TrayItem\[\]>\(\(\) => \{\s*const items = \[\.\.\.threadTrayItems\(\)\];[\s\S]*?items\.push\(\.\.\.renderTrayItems\(renders\.list\(\)\)\);\s*return trayOrder\(items\);/);
  assert.match(rows, /const childById = createMemo\(\(\) => new Map\(children\(\)\.map\(/);
  assert.match(rows, /const childRoles = useRowsOf\("role", childRoleIds\);/);
  assert.match(rows, /const extraThreadRows = useRowsOf\("thread", extraThreadIds\);/);
  assert.match(rows, /hydrator\.want\("thread", id\)/);
  assert.match(rows, /const extraRoles = useRowsOf\("role", extraRoleIds\);/);
  assert.match(rows, /const threadOf = \(id: string\): Row \| null \| undefined => watchedThreads\(\)\.get\(id\) \?\? peek\("thread", id\);/);
  assert.match(rows, /role: role \? \(roleNames\(\)\.get\(role\) \?\? cap\(str\(peek\("role", role\)\?\.name\)\)\) : ""/);
  // backgroundOf's helper rows: their state, title, role, kind and project from the watched row.
  assert.match(rows, /const r = threadOf\(id\);\s*return \{ state: threadState\(id, fallback\), \.\.\.threadTitleRole\(id\), made: str\(\(r\?\.parent/);
  // The started threads no helper block names.
  assert.match(rows, /const \{ title, role \} = threadTitleRole\(id\);\s*items\.push\(\{ key: `thr:\$\{id\}`, kind: helper \? "helper" : "made", \.\.\.backgroundThreadLabels\(title, role, !helper\),/);
  // The peer a question holds the turn on is read from the watched row too.
  assert.match(rows, /peer = peerTitle\(threadOf\(str\(on\.thread\)\), "", "another thread"\);/);
  assert.match(rows, /peer = peerTitle\(threadOf\(b\.peerThread\), b\.peerLabel, "another thread"\);/);
  // The thread holding computer use: its role watched, never only peeked.
  assert.match(thread, /const holderRole = useRow\("role", \(\) => str\(holder\(\)\?\.role\) \|\| null\);/);
  assert.match(thread, /waitLine\(holderName\(holder\(\), holderRole\(\), \(id\) => peek\("role", id\)\), /, "its name read as `holderName` reads it (tested in reactive-thread-rows)");
  assert.doesNotMatch(thread, /threadName\(/, "the role-first name is gone");
  assert.doesNotMatch(thread, /who: helper \? "Helper thread" : "Thread for another role"/);
  // A truncated title shows whole on hover; the row's name for assistive tech stays the two lines and the state.
  const tray = source("thread/Tray.tsx");
  // A job titled by what it does is words, its raw command code (AN-3 `TrayItem.code`).
  assert.match(tray, /class=\{item\(\)\.kind === "job" && item\(\)\.code !== false \? "tray-1 one code" : "tray-1 one"\} title=\{item\(\)\.name\}/);
  assert.match(tray, /aria-label=\{pair\(pair\(item\(\)\.name, item\(\)\.who\), word\(\)\)\}/);
});

test("T4: the group starts folded, the job sheet is built on the shipped output, and the pane draws both", () => {
  const tray = source("thread/Tray.tsx");
  assert.match(tray, /const open = \(\) => !sheet\(\) && props\.room\.drawn\("tray"\);/, "drawn as the foot has room (footRoom.ts, which starts with none open)");
  assert.match(tray, /trayHeaderWords\(props\.items\.length, !!props\.waiting\)/);
  assert.match(tray, /props\.onGone\(\)/, "the group gone with the focus in it gives the composer the focus");
  const sheet = source("thread/JobSheet.tsx");
  for (const w of ["Command", "Output", "Stop job", "Close"]) assert.ok(sheet.includes(w), w);
  assert.match(sheet, /<Output job=\{id\(\)\} stop=\{false\}/);
  assert.match(sheet, /send\("job\.stop", \{ job: id \}\)/);
  assert.match(source("jobs/Output.tsx"), /props\.stop !== false/);
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /<Tray thread=\{props\.id\} items=\{trayItems\(\)\}/);
  assert.match(thread, /<JobSheet job=\{jobOpen\(\)\}/);
});

// ── T5: the hub's line, another thread's line, the strip ──────────────────────────────────────────────────────────

test("T5: the message lines join the activity family, and the thread's first such message is drawn open", () => {
  const thread = source("thread/Thread.tsx");
  // The hub's line: its heading says the line.
  assert.equal(sysHeading("Scheduled wake fired"), "System message: Scheduled wake fired");
  assert.equal(sysHeading("System message"), "System message");
  assert.equal(sysHeading(" system update "), "System message");
  assert.equal(sysHeading(""), "System message");
  assert.match(thread, /import \{ sysHeading, systemSaid \} from "\.\/systemSaid";/);
  assert.match(thread, /<h3 class="sr">\{heading\(\)\}<\/h3>/);
  // Icon first, chevron last; the agent's name before its tag; "Open thread" for a sender with no name.
  assert.match(thread, /<Ic i=\{props\.icon \?\? "i-pulse"\} class="ic s act-i" \/>\s*<span class="sys-sum">/);
  assert.match(thread, /<Ic i="i-users" class="ic s act-i" \/>\s*<span class="sys-who">\{name\(\)\}<\/span>\s*<Show when=\{shownRole\(\)\}>\s*<span class="sys-tag">/);
  assert.match(thread, /"Open thread"/);
  // "Open thread", as an ask, a notice and a toast say it (Film 2 Layer 3 craft): never "Open the thread" beside them.
  assert.doesNotMatch(thread, /"Open the thread"/);
  assert.match(thread, /const sysOpen = \(key: string\) => openSys\(\)\.has\(key\) !== \(key === firstSys\(\)\);/);
});

test("T5: the queued strip starts folded, and on the phone each row ends in More", () => {
  const c = source("thread/Composer.tsx");
  assert.match(c, /function Queued\([^)]*\)[^{]*\{\s*\/\/[^\n]*\n\s*const \[open, setOpen\] = createSignal\(false\);/);
  assert.match(c, /aria-label=\{`More: \$\{plain\(str\(m\(\)\.text\), mayCarryBrief\(m\(\)\), mayCarryAttached\(m\(\)\), mayCarryInline\(m\(\)\), mayCarryDictated\(m\(\)\)\)\}`\}/);
  for (const w of ["Edit in the composer", "Send now", "Remove from queue"]) assert.ok(c.includes(w), w);
  const css = source("design/queued-reorder.css");
  assert.match(css, /min-height:44px;max-height:44px/);
  assert.match(css, /max-height:176px/);
});

// ── T11: Move to ───────────────────────────────────────────────────────────────────────────────────────────────────

test("T11: Move to lists Home first and every open project by name; the thread's place is Here now", () => {
  const projects = [
    { id: "prj_b", name: "shop" },
    { id: "prj_a", name: "Analytics" },
    { id: "prj_z", name: "Zed", state: "archived" },
    { id: "prj_c", name: "Checkout" },
  ];
  const rows = B.moveRows(projects, "prj_c");
  assert.deepEqual(rows.map((r) => r.name), ["Home", "Analytics", "Checkout", "shop"]);
  assert.deepEqual(rows.filter((r) => r.here).map((r) => r.name), ["Checkout"]);
  assert.equal(B.moveRows(projects, null)[0].here, true, "in Home, Home is here now");
  // Past eight rows, a find field: it finds by name, case aside, and leaves nothing for no match.
  const many = Array.from({ length: 36 }, (_, i) => ({ id: `prj_${i}`, name: `Project ${String(i).padStart(2, "0")}` }));
  const all = B.moveRows(many, null);
  assert.ok(all.length > B.MOVE_FIND_AT);
  assert.equal(B.MOVE_FIND_AT, 8);
  assert.deepEqual(B.findMoveRows(all, "project 3").map((r) => r.name), ["Project 30", "Project 31", "Project 32", "Project 33", "Project 34", "Project 35"]);
  assert.deepEqual(B.findMoveRows(all, "nothing"), []);
  assert.equal(B.findMoveRows(all, "  ").length, all.length);
  assert.equal(B.moveRefusedLead(true), "Couldn't move this thread out.");
  assert.equal(B.moveRefusedLead(false), "Couldn't move this thread.");
});

test("T11: More holds one Move to item, which opens one window and sends the shipped thread.move", () => {
  const thread = source("thread/Thread.tsx");
  assert.equal((thread.match(/>\s*Move to\s*</g) ?? []).length, 1);
  assert.doesNotMatch(thread, /Move out of the project|`Move to \$\{/);
  const mv = source("thread/MoveTo.tsx");
  assert.match(mv, /title="Move to"/);
  assert.match(mv, /label=\{named\(\) \? `Move \$\{named\(\)\} to` : "Move this thread to"\}/);
  assert.match(mv, /label="Find a project"/);
  assert.match(mv, /No match/);
  assert.match(mv, /Here now/);
  assert.match(mv, /send\("thread\.move", args\)/);
  // One move for the head's Move to and the palette's Move thread to… (`moveThreadSaid`, #41609): the window's pick
  // hands it the row picked, the screen following it and the window closed once it is sent.
  assert.match(mv, /export function moveThreadSaid\(o: \{/);
  assert.match(mv, /const \{ moved, undone \} = moveThreadSaid\(\{ thread, to: r, from, backTo: from \? from\.id : props\.current, title: props\.title, follow: true, sent: \(\) => props\.onClose\(\), onUndo: putAway \}\);/);
  assert.match(mv, /toast\(\{ text: `Moved to \$\{to\.name\}`, subtitle: title, actions \}\)/);
  assert.match(mv, /label: "Undo", undo: true/);
  // The screen follows the thread to its new place, over the same entry (as a moved View's does, OPT-1): the thread is
  // open there already, so the toast offers no Open.
  assert.match(mv, /import \{ go, openThread, phone, place \} from "\.\.\/route";/);
  // Whatever the screen shows of the thread (its lineage, a run in it) goes with it, and "still on it" is the thread in
  // that place, whatever of it is shown (#31550 M5).
  assert.match(mv, /const sub = now\.kind === "thread" && now\.id === thread \? \{ \.\.\.\(now\.lineage \? \{ lineage: true \} : \{\}\), \.\.\.\(now\.run \? \{ run: now\.run \} : \{\}\) \} : \{\};/);
  assert.match(mv, /function showingThread\(project: string \| null, thread: string\): boolean \{\s*const p = place\(\);\s*return p\.project === project && p\.screen\.kind === "thread" && p\.screen\.id === thread;/);
  assert.match(mv, /const actions: ToastAction\[\] = \[\];/);
  // Read in the forward move alone (`moveThreadSaid` up to its answer): Undo's toast (`moveBack`) offers Open legitimately.
  const fwdStart = mv.indexOf("export function moveThreadSaid(");
  const fwdEnd = mv.indexOf("void moved.then(({ ok, reason })", fwdStart);
  assert.ok(fwdStart >= 0 && fwdEnd > fwdStart, "locate moveThreadSaid forward-toast block");
  const fwd = mv.slice(fwdStart, fwdEnd);
  assert.match(fwd, /const tid = toast\(\{ text: `Moved to \$\{to\.name\}`, subtitle: title, actions \}\);/, "the forward toast is in the block read");
  assert.doesNotMatch(fwd, /label: "Open"/, "no Open on the forward toast");
  assert.match(mv, /o\.sent\?\.\(\);\s*if \(o\.follow\) go\(threadIn\(to\.id, thread\), \{ replace: true \}\);\s*const actions: ToastAction\[\] = \[\];\s*if \(from\) actions\.push\([^\n]*\);\s*const tid = toast\(/);
  // A refusal takes the screen back with the thread only while it still shows it where it went.
  assert.match(mv, /tone: "fault", actions: \[\] \}\);\s*if \(showingThread\(to\.id, thread\)\) go\(threadIn\(o\.backTo, thread\), \{ replace: true \}\);/);
  // Undo: the screen goes back at once while it follows the thread; Open only for a screen gone elsewhere; a refused way
  // back takes a following screen forward again.
  assert.match(mv, /const following = showingThread\(went, thread\);/);
  assert.match(mv, /if \(following\) go\(threadIn\(to\.id, thread\), \{ replace: true \}\);/);
  assert.match(mv, /showingThread\(to\.id, thread\) \? undefined : \{ label: "Open", run: \(\) => openThread\(thread, to\.id, \{ under: null \}\) \}/);
  assert.match(mv, /toast\(\{ text: `Moved back to \$\{to\.name\}`, subtitle: title, \.\.\.\(action \? \{ action \} : \{\}\) \}\)/);
  assert.match(mv, /if \(following && showingThread\(to\.id, thread\)\) go\(threadIn\(went, thread\), \{ replace: true \}\);/);
  // OPT-1: moved at once; a refusal turns the same toast to a fault (never an alert in a window already closed).
  assert.match(mv, /const tid = toast\(\{ text: `Moved to/);
  // The lead, then why, ended once whether the hub's words came with a last stop or not (said live: move-thread-follow).
  assert.match(mv, /toast\(\{ id: tid, text: moveRefused\(lead, said\), subtitle: title, tone: "fault", actions: \[\] \}\)/);
  assert.match(mv, /const moveRefused = \(lead: string, said: string\): string => \(said \? `\$\{lead\} \$\{\/\[\.!\?。！？\]\$\/\.test\(said\) \? said : said \+ fullStop\(said\)\}` : lead\);/);
  // The one alert is the resume question's own refusal (#30792), inside its open sheet; a move's refusal is a toast.
  assert.equal((mv.match(/role="alert"/g) ?? []).length, 1);
  assert.match(mv, /<p class="u-note fault mvr-why" role="alert">\s*<Ic i="i-fault" class="u-ic" \/>\s*<span>\{why\(\)\}<\/span>/);
  // #6: a reason that is only the fallback is said once.
  assert.match(mv, /const said = reason && reason !== fallback \? reason : "";/);
  assert.doesNotMatch(mv, /class="mv[ "-]/, "named apart from the app's spinner class");
  assert.match(source("thread/MindCard.tsx"), /role="group"/);
});

// ── T11: Continue in <place>? (#30792) ─────────────────────────────────────────────────────────────────────────────

const R = await load("thread/moveResume");
const BR = await load("thread/brief");
const meT = (text, more = {}) => ({ kind: "me", key: `m${text}`, text, at: 1, from: null, mentions: [], ...more });
const agT = (how, more = {}) => ({ kind: "ag", key: `a${how}`, head: "h", harness: null, model: null, at: 2, end: 3, blocks: [], live: false, how, error: null, ended: null, ...more });
const ctx = (more = {}) => ({ row: { last_turn: { how: "interrupted" } }, turns: [meT("Ship the fix")], stopping: false, running: false, queued: false, messageable: true, settled: false, ...more });

test("T11: Continue asks only of a thread stopped before it finished, that can take a message here", () => {
  assert.equal(R.RESUME_PROMPT, "Resume where you left off.");
  assert.deepEqual(R.interruptedMoveContext(ctx()).lastMessage, { rawText: "Ship the fix", preview: "Ship the fix", files: [], fileCount: 0, mentions: [] });
  // Never for one that cannot take a message, is settled, waits in the queue, or runs on.
  assert.equal(R.interruptedMoveContext(ctx({ messageable: false })), null);
  assert.equal(R.interruptedMoveContext(ctx({ settled: true })), null);
  assert.equal(R.interruptedMoveContext(ctx({ queued: true })), null);
  assert.equal(R.interruptedMoveContext(ctx({ running: true })), null);
  // Stop pressed and on its way: asked, running or not.
  assert.ok(R.interruptedMoveContext(ctx({ row: { last_turn: { how: "completed" } }, running: true, stopping: true })));
  // A turn that ended any other way: not asked.
  assert.equal(R.interruptedMoveContext(ctx({ row: { last_turn: { how: "completed" } } })), null);
  assert.equal(R.interruptedMoveContext(ctx({ row: { last_turn: { how: "failed" } } })), null);
  // A row that says nothing of its last turn: the last turn that ended, as the transcript has it (a live one passed).
  assert.ok(R.interruptedMoveContext(ctx({ row: {}, turns: [meT("Go"), agT("interrupted"), agT(null, { live: true })] })));
  assert.equal(R.interruptedMoveContext(ctx({ row: {}, turns: [meT("Go"), agT("interrupted"), agT("completed")] })), null);
  assert.equal(R.interruptedMoveContext(ctx({ row: {}, turns: [meT("Go")] })), null);
});

test("T11: Continue's last message: the member's newest in the app, as drawn and as sent; Resume alone without one", () => {
  const files = [{ id: "att_1", name: "a.png", mime: "image/png" }];
  const m = R.interruptedMoveContext(ctx({ turns: [meT("Old"), agT("completed"), meT("New words", { files, mentions: [{ kind: "model", model: "Sonnet 5.5" }] }), agT("interrupted")] })).lastMessage;
  assert.equal(m.rawText, "New words");
  assert.equal(m.fileCount, 1);
  assert.deepEqual(m.files, files);
  assert.deepEqual(m.mentions, [{ kind: "model", model: "Sonnet 5.5" }]);
  // Files alone are a message; nothing at all is skipped for the one before it.
  assert.equal(R.interruptedMoveContext(ctx({ turns: [meT("", { files })] })).lastMessage.fileCount, 1);
  assert.equal(R.interruptedMoveContext(ctx({ turns: [meT("Before"), meT("  ")] })).lastMessage.rawText, "Before");
  // Words whose block lists what they carry: counted from the block (uploads and a node's files), drawn without it.
  const att = "att_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  const block = "Look\n\nAttached:\n- x.png\n- /a.txt\n\n```pill-attached\n" + JSON.stringify({ v: 1, attachments: [{ id: att, name: "x.png", mime: "image/png" }], files: [{ node: "nod_1", path: "/a.txt" }] }) + "\n```";
  const viaBlock = R.interruptedMoveContext(ctx({ turns: [meT(block)] })).lastMessage;
  assert.deepEqual([viaBlock.fileCount, viaBlock.preview, viaBlock.files.length], [2, "Look", 0]);
  // Sent again with what it carried (#31550 M4): a composer's upload always writes the block, so its words go with its
  // uploads and a node's files staged again, the block left for the hub to write anew.
  assert.deepEqual(R.buildResendCommand("thr_1", { ...viaBlock, files: [{ id: att, name: "x.png", mime: "image/png" }] }, null, () => null), {
    name: "thread.send_attached",
    args: { thread: "thr_1", text: "Look", attachments: [att], files: [{ node: "nod_1", path: "/a.txt" }] },
  });
  // A block with comments or references in it (#44299 P2-1): everything it says goes again through
  // `thread.send_attached`, never its words as a plain send that would come back `attached: false`.
  const anchor = { on: "diff", path: "src/a.ts", line: 3 };
  const noted = "Look\n\nAttached:\n- a note\n\n```pill-attached\n" + JSON.stringify({ v: 1, notes: [{ anchor, text: "here" }], attachments: [{ id: att, name: "x.png", mime: "image/png" }] }) + "\n```";
  const notedMsg = R.interruptedMoveContext(ctx({ turns: [meT(noted)] })).lastMessage;
  assert.deepEqual(R.buildResendCommand("thr_1", notedMsg, null, () => null), {
    name: "thread.send_attached",
    args: { thread: "thr_1", text: "Look", notes: [{ anchor, text: "here" }], attachments: [att] },
  });
  // A channel's message is never sent again as the member's own: Resume alone.
  assert.deepEqual(R.interruptedMoveContext(ctx({ turns: [meT("From a contact", { via: "telegram" })] })), { lastMessage: null });
  assert.deepEqual(R.interruptedMoveContext(ctx({ turns: [] })), { lastMessage: null });
});

test("T11: Continue's preview reads as a person wrote it: link names, no ids, no dictation note, a brief's own words (#31550 P2-2)", () => {
  const THR = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  const ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FAW";
  const ref = R.previewOf(`Check [Payments](pill-ref://thread/${THR}) first`);
  assert.equal(ref, "Check Payments first");
  const pic = R.previewOf(`See ![shot.png](pill-att://${ATT}) now`);
  assert.ok(pic.includes("shot.png") && !pic.includes(ATT) && !pic.includes("pill-att://"), pic);
  for (const p of [ref, pic]) assert.doesNotMatch(p, /pill-(ref|att|file):\/\/|thr_|att_/, p);
  const said = R.previewOf("Ship the fix\n\n[Sent with dictation — transcribed from speech; infer obvious speech-to-text typos or homophones from context and clarify anything ambiguous.]");
  assert.equal(said, "Ship the fix");
  const briefed = BR.withBrief("Look at this one", { kind: "Outcome", subject: "Payments", instruction: "Finish the release notes.", facts: [["State", "Open"]], context: "the full spec" });
  assert.equal(R.previewOf(briefed), "Look at this one");
  const headOnly = BR.withBrief("", { kind: "Outcome", subject: "Payments", instruction: "Finish the release notes.", facts: [] });
  assert.equal(R.previewOf(headOnly), "Outcome, Payments");
  // What goes again is untouched: the preview is only what is shown.
  assert.equal(R.interruptedMoveContext(ctx({ turns: [meT(briefed)] })).lastMessage.rawText, briefed);
});

test("T11: Resend keeps the tags that reach the new place, and goes with its files unless its words list them", () => {
  const roles = { rol_w: { scope: { kind: "workspace" } }, rol_a: { scope: { kind: "project", project: "prj_a" } }, rol_b: { scope: { kind: "project", project: "prj_b" } } };
  const roleOf = (id) => roles[id];
  const tags = [{ kind: "model", model: "Sonnet 5.5" }, { kind: "role", role: "rol_w", name: "Writer" }, { kind: "role", role: "rol_a", name: "Tester" }, { kind: "role", role: "rol_b", name: "Reviewer" }, { kind: "role", role: "rol_gone", name: "Gone" }];
  assert.deepEqual(R.filterMentionsForProject(tags, "prj_b", roleOf).map((t) => t.model ?? t.role), ["Sonnet 5.5", "rol_w", "rol_b"]);
  // Home takes no role's tag, not even a workspace role's (the record's run.rs refuses each); a built-in role nowhere.
  assert.deepEqual(R.filterMentionsForProject(tags, null, roleOf).map((t) => t.model ?? t.role), ["Sonnet 5.5"], "Home: models only");
  const builtIn = (id) => (id === "rol_hive" ? { built_in: true, scope: { kind: "project", project: "prj_b" } } : roles[id]);
  assert.deepEqual(R.filterMentionsForProject([...tags, { kind: "role", role: "rol_hive", name: "Hive" }], "prj_b", builtIn).map((t) => t.model ?? t.role), ["Sonnet 5.5", "rol_w", "rol_b"], "no built-in role");
  const msg = { rawText: "Ship it", preview: "Ship it", files: [], fileCount: 0, mentions: tags };
  assert.deepEqual(R.buildResendCommand("thr_1", msg, "prj_b", roleOf), { name: "thread.send", args: { thread: "thr_1", text: "Ship it", mentions: R.filterMentionsForProject(tags, "prj_b", roleOf) } });
  assert.deepEqual(R.buildResendCommand("thr_1", { ...msg, mentions: [] }, null, roleOf), { name: "thread.send", args: { thread: "thr_1", text: "Ship it" } });
  const withFiles = { ...msg, mentions: [], files: [{ id: "att_1", name: "a.png", mime: "image/png" }, { id: "att_2", name: "b.pdf", mime: "application/pdf" }], fileCount: 2 };
  assert.deepEqual(R.buildResendCommand("thr_1", withFiles, "prj_b", roleOf), { name: "thread.send_attached", args: { thread: "thr_1", text: "Ship it", attachments: ["att_1", "att_2"] } });
});

test("T11: Continue's sheet: asked once the move is taken, put away by Undo, and sent as Resend or Resume", () => {
  const mv = source("thread/MoveTo.tsx");
  const th = source("thread/Thread.tsx");
  assert.match(th, /row=\{row\(\)\}\s*turns=\{turns\(\)\}\s*stopping=\{stopping\(\)\}\s*running=\{running\(\)\}\s*queued=\{queued\(\)\}\s*messageable=\{messageable\(\)\}\s*settled=\{settled\(\)\}/);
  assert.match(th, /onResent=\{sentHere\}/);
  assert.match(mv, /const resume: MoveResume \| null = props\.turns\s*\? interruptedMoveContext\(/);
  assert.match(mv, /: null;\s*const seq = \+\+moveSeq;/);
  assert.match(mv, /class="u-sheet-d mvr-lead"\s*id=\{`\$\{id\}-mvr-lead`\}/);
  assert.match(mv, /setAttribute\("aria-describedby", `\$\{id\}-mvr-lead`\)/);
  assert.match(mv, /"1 attachment" : `\$\{m\(\)\.fileCount\} attachments`/);
  assert.match(mv, /if \(ok && resume && !undone\(\) && seq === moveSeq && showingThread\(r\.id, thread\)\) setAsking\(/);
  // #31550 M2/M3: the safe button takes the focus; a send on its way holds the sheet (aria-disabled, never disabled);
  // another screen still puts it away. M6: the kit's own foot. M8: roles read only while they can matter.
  assert.match(mv, /initialFocus="\.mvr-safe"/);
  assert.match(mv, /<Btn class="mvr-safe" aria-disabled=\{sending\(\) \? "true" : undefined\} onClick=\{\(\) => !sending\(\) && putAway\(\)\}>/);
  assert.match(mv, /onClose=\{\(\) => !sending\(\) && putAway\(\)\}/);
  assert.doesNotMatch(mv, /disabled=\{!!sending\(\)\}/);
  assert.match(mv, /onAddressChange\(\(\) => asking\(\) && putAway\(\)\);/);
  assert.match(mv, /foot=\{\s*<>\s*<Btn class="mvr-safe"/);
  assert.doesNotMatch(mv, /class="mvr-f"/);
  assert.match(mv, /useRowsLoaded\("role", \(\) => \(props\.open \|\| asking\(\)\?\.project \? \{ kind: "role", order: \[\{ field: "name" \}\] \} : null\)\)/);
  assert.match(mv, /label: "Undo", undo: true, run: \(\) => \(\(undone = true\), o\.onUndo\?\.\(\), moveBack\(/);
  assert.match(mv, /moveThreadSaid\(\{[^\n]*onUndo: putAway \}\)/, "Undo puts the question away");
  assert.match(mv, /title=\{`Continue in \$\{asking\(\)\?\.name \?\? ""\}\?`\}/);
  assert.match(mv, /This thread was stopped before it finished\./);
  for (const w of ["Not now", "Resume where left off", "Resend last message"]) assert.match(mv, new RegExp(`>\\s*${w}\\s*<`), w);
  assert.match(mv, /<Btn kind="pri"[^>]*onClick=\{\(\) => goOn\("resend"\)\}/);
  assert.match(mv, /\{ name: "thread\.send", args: \{ thread: a\.thread, text: RESUME_PROMPT \} \}/);
  assert.match(mv, /class="mvr-sheet"/);
  assert.match(mv, /import "\.\/move-resume\.css";/);
});

// ── S6, the thread half ────────────────────────────────────────────────────────────────────────────────────────────

test("S6: only an agent's or Pill's Hive discussion says how to keep it, until it is pinned or a person wrote in it", () => {
  const base = { origin: "thread", hidden: false, dispatched: false, helper: false, project: "prj_1", hive: true, pinned: false, joined: false, opener: "Hive", projectName: "Search rebuild" };
  assert.equal(B.unlistedLine(base), "Started by Hive in Search rebuild. Reply or pin to add it to Discussions.");
  assert.equal(B.unlistedLine({ ...base, origin: "hub" }), "Started by Pill in Search rebuild. Reply or pin to add it to Discussions.");
  assert.equal(B.unlistedLine({ ...base, pinned: true }), null);
  assert.equal(B.unlistedLine({ ...base, joined: true }), null);
  assert.equal(B.unlistedLine({ ...base, origin: "member" }), null);
  assert.equal(B.unlistedLine({ ...base, helper: true }), null);
  // P1-1: a thread in a worker's role (workhorse, reviewer, any role but Hive's) is a task: never listed by a pin.
  assert.equal(B.unlistedLine({ ...base, hive: false }), null, "a worker-role thread Hive started");
  assert.equal(B.agentsDiscussion({ ...base, hive: false }), false);
  // A worker the hub dispatched for an item is never a discussion, whatever its role says.
  assert.equal(B.unlistedLine({ ...base, origin: "hub", dispatched: true }), null);
  // #13: a hidden check-in is never listed (`listedThread`): no line, and a pin never says it joined Discussions.
  assert.equal(B.unlistedLine({ ...base, origin: "hub", hidden: true }), null);
  assert.equal(B.agentsDiscussion({ ...base, origin: "hub", hidden: true }), false);
  assert.equal(B.unlistedLine({ ...base, project: null }), null, "outside a project");
  // A project's Project setup discussion is the member's from the start, whoever opened it: never a line, nor a pin.
  assert.equal(B.unlistedLine({ ...base, setup: true }), null, "a project's setup discussion");
  assert.equal(B.unlistedLine({ ...base, origin: "hub", setup: true }), null);
  assert.equal(B.agentsDiscussion({ ...base, setup: true }), false);
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /aria-label=\{`Pin \$\{str\(row\(\)\?\.title\) \|\| "this thread"\}`\}/);
  assert.match(thread, /const keeps = !!row\(\) && agentsDiscussion\(discussionFacts\(\)\) && !joined\(\);/, "the toast follows the same rule as the line");
  assert.match(thread, /keeps \? "Added to Discussions" : "Pinned"/);
  assert.match(thread, /"Removed from Discussions"/);
  // #14: U1-Nav's noteJoined, called where a reply is taken (Stage 2 seam).
  assert.match(source("thread/Composer.tsx"), /if \(a\.ok\) noteJoined\(thread\);/);
  assert.match(thread, /joinedHere\(props\.id\)/, "a reply sent from this device counts as joined");
});

test("S6: a discussion this thread opened is one quiet line after the action that opened it", () => {
  // `discussion_create`'s own label, as the hub writes it; a thread for another role (`thread_create`) and a helper
  // never take a discussion's place.
  const DISC = "Start a discussion with a project's Hive, in Search rebuild";
  const turns = B.read([start(1), act(2, 2, "Create a thread, in a project or outside any"), words(3, 3, "Made it."), act(4, 4, DISC), words(5, 5, "Opened."), act(6, 6, DISC), end(7)], ME);
  const out = B.withDiscussions(turns, [
    { thread: "thr_made", title: "Fix the gateway", project: "prj_1", discussion: false },
    { thread: "thr_disc", title: "Search rebuild", project: "prj_1", discussion: true },
    { thread: "thr_disc2", title: "Billing", project: "prj_1", discussion: true },
  ]);
  const ag = out.find((t) => t.kind === "ag");
  assert.deepEqual(ag.blocks.map((b) => (b.kind === "discussion" ? `discussion:${b.thread}` : b.kind)), ["work", "text", "work", "discussion:thr_disc", "text", "work", "discussion:thr_disc2"]);
  assert.ok(B.DISCUSSION_ACTION.test(DISC));
  assert.equal(B.DISCUSSION_ACTION.test("Started another thread"), false);
  assert.equal(B.discussionLine("Search rebuild"), "Opened a discussion with Hive: Search rebuild");
  // No action to match: no line (its lineage row alone shows it).
  const none = B.withDiscussions(B.read([start(1), words(2, 2, "Hi"), end(3)], ME), [{ thread: "thr_disc", title: "x", project: null, discussion: true }]);
  assert.deepEqual(none.find((t) => t.kind === "ag").blocks.map((b) => b.kind), ["text"]);
});

// ── Fix round (#10112): the pane's own wiring ─────────────────────────────────────────────────────────────────────────

test("#5, #9, #10 and the kept dismissed ask: how the pane reads and shows", () => {
  const thread = source("thread/Thread.tsx");
  // #5: the transcript is read apart from the lines laid over it.
  assert.match(thread, /const readTurns = createMemo<Turn\[\]>\(/);
  // Wave S3b: a working set pairs discussion lines only once every discussion is known (`whole`).
  assert.match(thread, /const laidTurns = createMemo<Turn\[\]>\(\(was\) => keepTurns\(was, withDiscussions\(withBackground\(readTurns\(\), jobs\(\)\), started\(\)(, \{ whole: !workingSetActive\(\)( \|\| originComplete\(\))? \})?\)\)\);/);
  assert.match(thread, /const jobs = createMemo<BgJob\[\]>\(\(\) => bgJobs\(jobRows\(\)\), \{ equals:/);
  // #9: the ask a discussion was opened about never holds this thread's turn.
  const holds = thread.slice(thread.indexOf("const askHoldsNow"), thread.indexOf("useTrayRows({"));
  assert.doesNotMatch(holds, /attachedAsk/);
  // #10: a card outside the drawn turns is walked to through the list's own span.
  const show = thread.slice(thread.indexOf("const showCard"), thread.indexOf("const focusComposer"));
  assert.match(show, /list\.span\(\)/);
  assert.match(show, /requestAnimationFrame\(step\)/);
  // U3-N1 #10099: a loose ask dismissed while on screen stays mounted, to repaint as dismissed.
  assert.match(thread, /const kept = shownLoose\.filter\(\(id\) => !now\.has\(id\) && !drawn\.has\(id\) && staysDrawn\(id\)\);/);
  assert.match(thread, /return isDismissed\(id\) \|\| \(!!r && mayAnswerLate\(r\)\);/, "one dismissed, or one that may still take a part answered late");
});

test("#7, #8 and the scoped classes: the lines' time, their chevrons, no global rule redefined", () => {
  const css = source("design/thread-unified.css");
  assert.match(css, /@container \(max-width:520px\)\{\.th \.sys\.act \.sys-ts\{display:none\}\}/);
  assert.match(css, /min-height:56px;max-height:56px/);
  assert.doesNotMatch(css, /rotate\(-90deg\)/, "a folded chevron points right, as the sprite draws it");
  assert.match(css, /\.tray-h\[aria-expanded="true"\] \.chv\{transform:rotate\(90deg\)\}/);
  assert.match(css, /\.fold\[aria-expanded="true"\]>\.act-i\{transform:none\}/, "the leading kind icon never turns");
  assert.doesNotMatch(css, /^\.one\{/m);
  assert.doesNotMatch(css, /^\.mv[{ -]/m);
});

// ── Extra Round 1 (#10184) ──────────────────────────────────────────────────────────────────────────────────────────

test("P2-4: a failed discussion_create takes no place, and a settled discussion keeps its own", () => {
  const DISC = "Start a discussion with a project's Hive, in Search rebuild";
  const failed = { seq: 4, at: 4, block: 4, entry: { kind: "action", label: DISC, state: "failed" } };
  const turns = B.read([start(1), act(2, 2, DISC), words(3, 3, "One."), failed, words(5, 5, "Refused."), act(6, 6, DISC), words(7, 7, "Two."), end(8)], ME);
  // The first discussion is settled (archived): the pane still hands it over, so the second keeps the second action.
  const out = B.withDiscussions(turns, [
    { thread: "thr_settled", title: "Old", project: "prj_1", discussion: true },
    { thread: "thr_live", title: "New", project: "prj_1", discussion: true },
  ]);
  const ag = out.find((t) => t.kind === "ag");
  assert.deepEqual(ag.blocks.map((b) => (b.kind === "discussion" ? `discussion:${b.thread}` : b.kind)), ["work", "discussion:thr_settled", "text", "work", "text", "work", "discussion:thr_live", "text"]);
  // The pane pairs against its settled discussions too, not only the live children.
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /const openedRows = useRows\("thread", \(\) => \(\{ kind: "thread", where: \{ "origin\.thread": props\.id \} \}\)\);/);
  assert.match(thread, /\[\.\.\.startedRows\(\), \.\.\.openedRows\(\)\]/);
});

test("Minor: the Desk passes over a quiet line after the last words, and every finished run of words keeps its time", async () => {
  const { deskStatus } = await load("thread/deskState", { "../shell/refusals": "const plainWords = (r, f) => String(r || f);" });
  const work = { kind: "work", key: "w1", items: [{ kind: "action", text: "npm test", state: "running", key: "b1", at: 1, end: 2 }], from: 1, to: 2, open: true };
  const line = { kind: "background", key: "bg-1", job: "job_1", label: "npm test", edge: "start", state: "running", log: null, took: null, at: 3, end: 3 };
  assert.equal(deskStatus("tool", { live: true, blocks: [work, line] }), "npm test");
  assert.equal(deskStatus("tool", { live: true, blocks: [work, { ...line, kind: "discussion", thread: "thr_d", title: "x", project: null }] }), "npm test");
  // Hover timestamps on all messages: the turn's last words say when too, whatever follows them (lastActive no longer
  // hides their time).
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /<Show when=\{!textOf\(b\(\)\)\.open\}>\s*<Stamp at=\{knownAt\(textOf\(b\(\)\)\.at\) \? textOf\(b\(\)\)\.at : props\.turn\.end\} class="txs" \/>/);
  assert.doesNotMatch(thread, /lastActive\(props\.turn\)\?\.key !== b\(\)\.key/);
});

// ── The combined group line: "Waiting on N in the background" is said once, by the group ────────────────────────────

test("Tray: the group's one line, waiting or not, and what holds the turn first", () => {
  assert.equal(B.trayHeaderWords(2, true), "Waiting on 2 in the background");
  assert.equal(B.trayHeaderWords(1, false), "1 in the background");
  const it = (key, kind, at, blocking) => ({ key, kind, name: key, who: "", state: "running", at, ...(blocking === undefined ? {} : { blocking }) });
  assert.deepEqual(B.trayOrder([it("c", "consult", 1), it("j", "job", 5), it("s", "subagent", 9, true), it("h", "helper", 2, false)]).map((i) => i.key), ["s", "j", "c", "h"], "blocking first, then tool calls, then by start");
  assert.deepEqual(B.trayOrder([it("c", "consult", 1), it("j", "job", 5)]).map((i) => i.key), ["j", "c"], "none blocking: the order as it was");
});

test("Tray: the owner's walkthrough, one holding and one beside it, then cleared, then at rest", () => {
  const agent = (seq, id, task, state, run) => entry(seq, seq, { kind: "action", label: `Agent: ${task}`, state, subagent: { id, task, state: run } });
  const facts = (turns, running) => {
    const items = B.backgroundOf(turns, [], () => ({ state: "done", title: "", role: "", made: false, project: null }), {}, running, false);
    const says = B.liveEndSays({ stopping: false, askHolds: false, ended: null, stuck: false, peer: null, holding: B.trayHolding(items), running, doing: "", background: items.length });
    const waiting = B.trayWaitsOn(says, items.length);
    return { items, says, waiting, line: items.length ? B.trayHeaderWords(items.length, waiting) : null };
  };
  // 1. #1 holds the turn (its call runs), #2 runs beside it: one line, "Waiting on 2", nothing at the live end.
  const mixed = B.read([start(1), agent(2, "r2", "Audit the tests", "done", "running"), agent(3, "r1", "Map the module", "running", "running")], ME);
  const a = facts(mixed, true);
  assert.equal(a.line, "Waiting on 2 in the background");
  assert.equal(a.says.kind, "holding", "the live end draws no line of its own and no Thinking");
  assert.deepEqual(a.items.map((i) => [i.name, !!i.blocking]), [["Map the module", true], ["Audit the tests", false]]);
  // 2. #1 is done, #2 runs on, the turn goes on: "1 in the background", and the live strip is back.
  const cleared = B.read([start(1), agent(2, "r2", "Audit the tests", "done", "running"), agent(3, "r1", "Map the module", "done", "done")], ME);
  const b = facts(cleared, true);
  assert.equal(b.line, "1 in the background");
  assert.equal(b.says.kind, "doing");
  // 3. The turn ends with #2 still alive: "Waiting on 1 in the background", and no line above the hairline.
  const rest = B.read([start(1), agent(2, "r2", "Audit the tests", "done", "running"), agent(3, "r1", "Map the module", "done", "done"), end(4)], ME);
  const c = facts(rest, false);
  assert.equal(c.line, "Waiting on 1 in the background");
  assert.equal(c.says.kind, "rest");
  // 4. #2 ends: the group goes.
  const gone = B.read([start(1), agent(2, "r2", "Audit the tests", "done", "done"), agent(3, "r1", "Map the module", "done", "done"), end(4)], ME);
  assert.equal(facts(gone, false).line, null);
  assert.equal(facts(gone, false).says, null);
});

test("Tray: the pane says the wait once, by the group, and a thread with no composer keeps its Stop beside the line", () => {
  const thread = source("thread/Thread.tsx");
  // Only a question for the member, Stuck and a question to another thread draw a line of their own at the live end.
  assert.match(thread, /return k === "you" \|\| k === "stuck" \|\| k === "peer" \? liveSays\(\) : null;/);
  // NI-W7: a render waiting on the member's Approve is no background work (its card asks, in Pre-flight).
  assert.match(thread, /const trayWaits = \(\) => trayWaitsOn\(liveSays\(\), backgroundCount\(\)\);/);
  assert.match(thread, /return trayItems\(\)\.filter\(\(i\) => !\(i\.kind === "render" && i\.state === "open"\)\)\.length;/);
  // What holds the turn is the group's own blocking rows, counted once (P2-1): never the turn's blocks counted apart.
  assert.match(thread, /holding: trayHolding\(trayItems\(\)\),/);
  assert.match(thread, /peer: peerHolding\(\),/);
  // While it waits on the group, no live strip ("Thinking") either: only what a message just sent waits on, no turn running.
  assert.match(thread, /const sentSays = \(\) => \(live\(\) \? null : sentStage\(\)\.says\);/);
  assert.match(thread, /fallback=\{<Show when=\{!trayWaits\(\) \|\| runsBeside\(\) \|\| sentSays\(\)\}><Live turn=\{liveAg\(\)\}/);
  assert.doesNotMatch(thread, /said\(\)\.kind === "rest"/, "the at-rest line in the flow is gone");
  assert.match(thread, /<Tray thread=\{props\.id\} items=\{trayItems\(\)\} waiting=\{trayWaits\(\)\} stop=\{!messageable\(\) && live\(\) && trayWaits\(\)\}/);
  // The started threads no helper block names: those that hold the turn too, as blocking, in the group's order
  // (`useTrayRows`, thread/threadRows.ts).
  const rows = source("thread/threadRows.ts");
  assert.match(rows, /blocking: mode === "holds", state, at:/);
  assert.match(rows, /return trayOrder\(items\);/);
  const tray = source("thread/Tray.tsx");
  // Stop is the line's sibling in `.tray-bar`, never inside the line's button.
  assert.match(tray, /<div class="tray-bar">\s*<button\s+type="button"\s+class="tray-h"[\s\S]*?<\/button>\s*<Show when=\{props\.stop\}>\s*<button\s+type="button"\s+class="btn tray-stop"/);
  assert.match(tray, /data-waiting=\{props\.waiting \? "" : undefined\}/);
  // No live region in the group (live-regions.test.mjs: ui-sdk keeps one and its ancestors live behind a modal): the
  // wait is said by the app's one announcer, as it starts or its count changes, never on opening a thread.
  assert.doesNotMatch(tray, /role=|aria-live/);
  assert.match(tray, /import \{ announce \} from "\.\.\/shell\/Announcer";/);
  // Only what changes live: the baseline is what the pane holds once its rows are in (`ready`), a burst is said once,
  // a moment after its last change (P2-A, M-A): the pane hands every sight to `traySayer`.
  assert.match(tray, /const sayer = traySayer\(\(words\) => announce\(words\)\);/);
  assert.match(tray, /\(\[thread, ready, waiting, count\]\) => sayer\.see\(\{ thread, ready, waiting, count \}\)/);
  assert.match(tray, /onCleanup\(\(\) => sayer\.stop\(\)\);/);
  assert.match(source("thread/Thread.tsx"), /ready=\{trayReady\(\)\}/);
  assert.match(source("thread/Thread.tsx"), /const trayReady = \(\) => trayReadyOf\(\{ window: window\(\) as Window \| undefined, row: row\(\), jobs: jobsLoaded\(\), threads: startedLoaded\(\) \}\);/);
  assert.equal(B.TRAY_SAY_MS, 1000);
  const said = (was, now) => B.trayWaitSaid(was, now);
  assert.equal(said({ waiting: false, count: 0 }, { waiting: true, count: 2 }), "Waiting on 2 in the background", "starts to wait");
  assert.equal(said({ waiting: true, count: 2 }, { waiting: true, count: 5 }), "Waiting on 5 in the background", "its count changes while it waits");
  assert.equal(said({ waiting: true, count: 2 }, { waiting: true, count: 2 }), null, "nothing changed");
  assert.equal(said({ waiting: true, count: 2 }, { waiting: false, count: 2 }), null, "no longer waits: the line says so, unsaid");
  assert.equal(said({ waiting: false, count: 2 }, { waiting: true, count: 0 }), null, "nothing alive");
  // A plain-text click (no `relatedTarget`) with the Stop still there and no longer focused lets it go; its own going,
  // or the window or app away with it still focused, keeps it (M-B, M-1).
  assert.match(tray, /if \(e\.relatedTarget\) stopFocused = false;\s*else queueMicrotask\(\(\) => void \(el\.isConnected && document\.activeElement !== el && \(stopFocused = false\)\)\);/);
  assert.doesNotMatch(tray, /latest\.ready|ready: boolean \}/, "no write-only ready kept in the pane");
  // The Stop gone with the focus on it: the group's line takes the focus (M2); it says only "Stop".
  assert.match(tray, /if \(head\?\.isConnected\) head\.focus\(\{ preventScroll: true \}\);\s*else props\.onGone\(\);/);
  assert.match(tray, /onClick=\{\(\) => \{[\s\S]*?if \(head\?\.isConnected\) head\.focus\(\{ preventScroll: true \}\);\s*props\.onStop\?\.\(\);/);
  assert.doesNotMatch(tray, /props\.stopping/);
  // One icon on the line: the chevron.
  const head = tray.slice(tray.indexOf('class="tray-h"'), tray.indexOf("</button>", tray.indexOf('class="tray-h"')));
  assert.equal((head.match(/<Ic /g) ?? []).length, 1);
  // A row that holds the turn says "Waiting on it"; a fault says itself first.
  assert.match(tray, /item\(\)\.blocking && !bad\(\) \? MODE\.holds : \(STATE\[item\(\)\.state\] \?\? STATE\.running!\)/);
  const css = source("design/thread-unified.css");
  assert.match(css, /\.tray-bar\{display:flex;/);
  assert.match(css, /:is\(\.phn,\.phw\) :is\(\.tray-h,\.tray-stop\)\{min-height:44px\}/);
  assert.match(css, /@media \(pointer:coarse\)\{\.tray-h,\.tray-stop\{min-height:44px\}\}/);
});

test("Tray: a thread found only by its row, waited on while the turn runs, makes the group wait (P2-1)", () => {
  // A child the thread made with no helper block in its turns (`startedRows` alone), listed in `waits_on_helpers`.
  const row = { waits_on_helpers: ["thr_child"] };
  const mode = B.helperMode("thr_child", "running", row, false);
  assert.equal(mode, "holds");
  const items = B.trayOrder([
    { key: "thr:thr_child", kind: "made", name: "Review the deploy diff", who: "Reviewer", state: "running", at: 5, thread: "thr_child", blocking: mode === "holds" },
  ]);
  const holding = B.trayHolding(items);
  assert.deepEqual(holding, { subagents: 0, threads: 1, consults: 0 });
  const says = B.liveEndSays({ stopping: false, askHolds: false, ended: null, stuck: false, peer: null, holding, running: true, doing: "", background: items.length });
  assert.equal(says.kind, "holding", "no live strip under it");
  assert.equal(B.trayWaitsOn(says, items.length), true);
  assert.equal(B.trayHeaderWords(items.length, B.trayWaitsOn(says, items.length)), "Waiting on 1 in the background");
  // Its count by kind, and nothing counted twice: jobs and rows beside the turn hold nothing.
  assert.deepEqual(B.trayHolding([{ kind: "subagent", blocking: true }, { kind: "consult", blocking: true }, { kind: "helper", blocking: true }, { kind: "job" }, { kind: "helper", blocking: false }]), { subagents: 1, threads: 1, consults: 1 });
  // Stopping comes first: the group then does not wait, and the live strip says Stopping.
  assert.equal(B.trayWaitsOn(B.liveEndSays({ stopping: true, askHolds: false, ended: null, stuck: false, peer: null, holding, running: true, doing: "", background: 1 }), 1), false);
});

test("the background group's wait: said only as it changes live, a burst once, after the pane's rows are in (traySayer)", () => {
  // A clock of the test's own: `set` keeps the one pending say, `tick` runs it once its time has come.
  const clock = () => {
    let at = 0;
    const due = new Map();
    let n = 0;
    return {
      timers: { set: (fn, ms) => (due.set(++n, { fn, when: at + ms }), n), clear: (h) => void due.delete(h) },
      tick(ms) {
        at += ms;
        for (const [h, d] of [...due]) if (d.when <= at) (due.delete(h), d.fn());
      },
      pending: () => due.size,
    };
  };
  const run = () => {
    const c = clock();
    const heard = [];
    const s = B.traySayer((w) => heard.push(w), c.timers);
    const see = (count, waiting = true, ready = true, thread = "thr_a") => s.see({ thread, ready, waiting, count });
    return { c, heard, s, see };
  };

  // Before the pane's rows are in, what comes is opening it: the thread already waits, nothing is said.
  let t = run();
  t.see(0, false, false);
  t.see(2, true, false);
  t.see(3, true, false);
  t.see(3, true, true);
  t.c.tick(5_000);
  assert.deepEqual(t.heard, [], "opening a thread that already waits says nothing");
  t.see(4);
  t.c.tick(999);
  assert.deepEqual(t.heard, [], "said only once the count has rested a moment");
  t.c.tick(1);
  assert.deepEqual(t.heard, ["Waiting on 4 in the background"], "a change seen live is said");

  // A burst within the moment: said once, as the count it settled on.
  t = run();
  t.see(0, false);
  t.see(2);
  t.c.tick(300);
  t.see(3);
  t.c.tick(300);
  t.see(5);
  t.c.tick(1_000);
  assert.deepEqual(t.heard, ["Waiting on 5 in the background"]);

  // A count that comes back to where it was within the moment: nothing.
  t = run();
  t.see(2);
  t.see(3);
  t.c.tick(400);
  t.see(2);
  t.c.tick(2_000);
  assert.deepEqual(t.heard, []);
  t.see(2, false);
  t.c.tick(400);
  t.see(2, true);
  t.c.tick(2_000);
  assert.deepEqual(t.heard, [], "a wait that ends and comes back within the moment is the same wait");

  // No longer waiting is the line's to show, unsaid; waiting again later is said.
  t = run();
  t.see(2);
  t.see(1, false);
  t.c.tick(1_000);
  t.see(1, true);
  t.c.tick(1_000);
  assert.deepEqual(t.heard, ["Waiting on 1 in the background"]);

  // Another thread in the pane: what was pending for the last goes, and the new one starts from its own rows.
  t = run();
  t.see(2);
  t.see(3);
  assert.equal(t.c.pending(), 1);
  t.see(4, true, false, "thr_b");
  assert.equal(t.c.pending(), 0, "the last thread's pending say goes");
  t.see(4, true, true, "thr_b");
  t.c.tick(2_000);
  assert.deepEqual(t.heard, [], "the new thread already waits: nothing");

  // The pane gone (`stop`): a pending say goes with it.
  t = run();
  t.see(2);
  t.see(3);
  t.s.stop();
  assert.equal(t.c.pending(), 0);
  t.c.tick(2_000);
  assert.deepEqual(t.heard, []);
});

test("the pane's rows are in only once the thread's window is live from the hub (trayReadyOf)", () => {
  const base = { window: { live: true, loading: false }, row: { id: "thr_a" }, jobs: true, threads: true };
  const ready = (more) => B.trayReadyOf({ ...base, ...more });
  assert.equal(ready({}), true);
  assert.equal(ready({ window: { live: false, loading: false } }), false, "the device's copy, before the hub's answer: a stale baseline never taken");
  assert.equal(ready({ window: { live: true, loading: true } }), false);
  assert.equal(ready({ window: { loading: false } }), false);
  assert.equal(ready({ window: undefined }), false);
  assert.equal(ready({ window: null }), false);
  assert.equal(ready({ row: undefined }), false, "the thread's row not in yet");
  assert.equal(ready({ row: null }), true, "a thread known gone is known");
  assert.equal(ready({ jobs: false }), false);
  assert.equal(ready({ threads: false }), false);
});
