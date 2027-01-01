// UI Perf Wave E residuals: four follow-ups to the new discussion that opens at once carrying what it was sent with.
//
// - A: a reference chip in the bubble drawn before the hub's copy (`previewAttached`, which names no project) opens
//   where what it names is: the device's row of it says, else the hub is asked (`refWhere`, attach/Sent.tsx `open`).
// - B: that bubble knows its queued row by the command that sent it (`sent_with`), never by what it carries alone: its
//   own row gone by unseen, a later message of the member's carrying a list is not taken for it (thread/pending.ts).
// - C: a late refusal never removes a thread that holds anything else by now (`untouched`, thread/Composer.tsx).
// - D: an ask-opened discussion's bubble keeps its chips: `stripAskContext` cuts the ask, never what is listed after it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const source = (rel) => readFileSync(resolve(here, "../src", rel), "utf8");
const [F, P, C] = await loadMany(["attach/format", "thread/pending", "asks/context"], {
  "../ui": 'const str = (v) => (typeof v === "string" ? v : v == null ? "" : String(v));',
  "./AskCard": 'const options = () => []; const question = (p) => (p && p.q) || "";',
  "./Draft": "const messages = () => [];",
});
const settle = () => new Promise((r) => setTimeout(r, 0));
const me = (text, at = Date.now()) => ({ kind: "me", key: `m${at}${text}`, text, at, from: null, mentions: [] });
const member = { kind: "member", member: "mem_me" };
const q = (id, text, more = {}) => ({ id, text, at: Date.now(), mentions: [], by: member, ...more });

const REF = { kind: "thread", id: "thr_01JD00000000000000000000AA", title: "Payments" };
const hubCopy = (words) =>
  `${words}\n\nAttached:\n- Reference to the thread \u201CPayments\u201D (${REF.id}). Read it with \`thread_read\`.\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, refs: [{ kind: "thread", id: REF.id, title: "Payments" }] })}\n\`\`\``;

// ------------------------------------------------------------ A: a preview's reference opens where it is

test("A refWhere: a preview's references name no project; the device's row says it, else the hub is asked", () => {
  const refs = [
    { kind: "item", id: "itm_01JD0000000000000000000001", title: "Ship it" },
    { kind: "thread", id: REF.id, title: "Payments" },
    { kind: "outcome", id: "out_01JD0000000000000000000001", title: "Launch" },
  ];
  const preview = F.readAttached(F.previewAttached("x", [], refs, true)).refs;
  assert.ok(preview.every((r) => r.project === undefined), "the preview knows no project");
  // No row on the device: asked of the hub (`openEntity`), in the wire's kinds.
  assert.deepEqual(
    preview.map((r) => F.refWhere(r, null)),
    [
      { kind: "item", project: undefined },
      { kind: "thread", project: undefined },
      { kind: "outcome", project: undefined },
    ],
  );
  // A row held: its project, straight away (no hub round trip); a Home thread's row says none.
  assert.deepEqual(F.refWhere(preview[0], { project: "prj_a" }), { kind: "item", project: "prj_a" });
  assert.deepEqual(F.refWhere(preview[1], { project: null }), { kind: "thread", project: null });
  // The hub's copy says it: that wins over the row's, as before.
  assert.deepEqual(F.refWhere({ kind: "discussion", project: "prj_hub" }, { project: "prj_row" }), { kind: "thread", project: "prj_hub" });
  assert.deepEqual(F.refWhere({ kind: "task", project: "prj_hub" }, null), { kind: "item", project: "prj_hub" });
});

test("A Sent.tsx open(): no project known opens through openEntity, other kinds never as a thread", () => {
  const sent = source("attach/Sent.tsx");
  const open = sent.slice(sent.indexOf("function open("), sent.indexOf("function localOf("));
  assert.match(open, /const \{ kind, project \} = refWhere\(r, local\);\n\s+if \(project === undefined\) return void openEntity\(kind, r\.id\);/);
  assert.match(open, /\} else if \(kind === "thread"\) openThread\(r\.id, project\);\n(\s+\/\/.*\n)+\s+else void openEntity\(kind, r\.id\);/);
  assert.doesNotMatch(open, /r\.project \?\? null/, "never a null project read as Home for a preview's chip");
  // The device's row of what it names: an outcome's read only for a reference with no project.
  assert.match(sent, /useRow\("outcome", \(\) => \(kind\(\) === "outcome" && !props\.r\.project \? props\.r\.id : null\)\)/);
  assert.match(sent, /onClick=\{\(\) => open\(props\.r, localOf\(kind\(\), item\(\), thread\(\), outcome\(\)\)\)\}/);
});

// ------------------------------------------------------------ B: known by its command's id

test("B its own row gone by unseen, a later queued message named with another command is never its", async () => {
  const t = "thr-wave-e-r-1";
  const id = P.sentCarrying(t, "first", F.previewAttached("first", [], [REF]), [], "cmd_first");
  await settle();
  const now = Date.now();
  P.pendingFor(t, [], [], "asleep", true, now);
  // The turn took its row between two reads; the member's second message (with a list) waits, its copy not come yet.
  const later = q("q2", hubCopy("second"));
  const sentWith = { q2: "cmd_second" };
  let drawn = P.pendingFor(t, [], [later], "running", false, now + 20, true, 0, null, sentWith);
  assert.equal(drawn.find((x) => x.id === id)?.qid, undefined, "never bound to the later message (the race of Review 2 minor B)");
  assert.equal(P.drawnAsSent(drawn, later), false, "the later message stays listed as queued");
  // Read again: still not.
  drawn = P.pendingFor(t, [], [later], "running", false, now + 30, true, 0, null, sentWith);
  assert.equal(drawn.find((x) => x.id === id)?.qid, undefined);
  // Its copy lands: matched there, drawn once.
  drawn = P.pendingFor(t, [me(hubCopy("first"), now + 40)], [later], "running", false, now + 50, true, 0, null, sentWith);
  await settle();
  drawn = P.pendingFor(t, [me(hubCopy("first"), now + 40)], [later], "running", false, now + 60, true, 0, null, sentWith);
  assert.equal(drawn.some((x) => x.id === id), false, "its copy came: drawn once");
  P.forget(t);
});

test("B its own row named with its command is its, whatever else waits ahead of it", async () => {
  const t = "thr-wave-e-r-2";
  const id = P.sentCarrying(t, "mine", F.previewAttached("mine", [], [REF]), [], "cmd_mine");
  await settle();
  const now = Date.now();
  const other = q("q_other", hubCopy("another device's"));
  const own = q("q_own", hubCopy("mine"));
  const drawn = P.pendingFor(t, [], [other, own], "warm", false, now, true, 0, null, { q_other: "cmd_elsewhere", q_own: "cmd_mine" });
  assert.deepEqual(drawn.map((x) => [x.id, x.qid]), [[id, "q_own"]]);
  assert.equal(P.drawnAsSent(drawn, own), true);
  assert.equal(P.drawnAsSent(drawn, other), false);
  P.forget(t);
});

test("B the device's own entry's command (`cmd`) counts as the hub's naming does", async () => {
  const t = "thr-wave-e-r-3";
  const id = P.sentCarrying(t, "mine", F.previewAttached("mine", [], [REF]), [], "cmd_mine");
  await settle();
  const now = Date.now();
  // A later send's entry, marked with its command by the sync layer while its answer is on the way.
  const drawn = P.pendingFor(t, [], [q("q_later", hubCopy("later"), { cmd: "cmd_later" })], "warm", false, now);
  assert.equal(drawn.find((x) => x.id === id)?.qid, undefined);
  P.forget(t);
});

test("B a hub that names no commands, or a bubble that knows none, is matched as before", async () => {
  const t = "thr-wave-e-r-4";
  const id = P.sentCarrying(t, "mine", F.previewAttached("mine", [], [REF]), [], "cmd_mine");
  await settle();
  const now = Date.now();
  let drawn = P.pendingFor(t, [], [q("q_mine", hubCopy("mine"))], "warm", false, now);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid]), [[id, "q_mine"]], "no `sent_with`: the first of the member's carrying a list");
  P.forget(t);
  const t2 = "thr-wave-e-r-5";
  const id2 = P.sentCarrying(t2, "mine", F.previewAttached("mine", [], [REF]), []);
  await settle();
  drawn = P.pendingFor(t2, [], [q("q_mine2", hubCopy("mine"))], "warm", false, now, true, 0, null, { q_mine2: "cmd_x" });
  assert.deepEqual(drawn.map((x) => [x.id, x.qid]), [[id2, "q_mine2"]], "no command of its own: by what it carries");
  P.forget(t2);
});

test("B a bubble with a command whose row went by unseen: a later message of the same words, another command's, is neither bound nor hidden", async () => {
  const t = "thr-wave-e-r-6";
  const id = P.sentCarrying(t, "same", F.previewAttached("same", [], [REF]), [], "cmd_mine");
  await settle();
  const now = Date.now();
  P.pendingFor(t, [], [], "asleep", true, now);
  // Its row went by unseen; a later message of the very words sent (no list) waits, named with another command.
  const plain = q("q_plain", "same");
  const drawn = P.pendingFor(t, [], [plain], "running", false, now + 10, true, 0, null, { q_plain: "cmd_other" });
  assert.equal(drawn.find((x) => x.id === id)?.qid, undefined, "not by its words either");
  assert.equal(P.drawnAsSent(drawn, plain), false, "still shown queued: the bubble's words alone never stand for it");
  P.forget(t);
});

test("B Thread.tsx gives pendingFor the row's `sent_with`; Composer sends first, then draws with the command's id", () => {
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /const sentWith = r\?\.sent_with && typeof r\.sent_with === "object" && !Array\.isArray\(r\.sent_with\) \? \(r\.sent_with as Row\) : null;/);
  assert.match(thread, /pendingFor\(props\.id, turns\(\), queued, state, [^;]*, taking, sentWith, turnSince\(r\), turnUnsaid\(r\), turnFailedAt\(r\), waitCancelledAt\(r\)\);/);
  const composer = source("thread/Composer.tsx");
  assert.match(composer, /const sent = p\.send\("thread\.send_attached", [^;]+;\n\s+const shown = sentCarrying\([^;]+, sent\.id\);/);
});

// ------------------------------------------------------------ C: a late refusal leaves a thread in use

test("C untouched: a thread just made, holding nothing but the refused message, may go", async () => {
  const t = "thr-wave-e-r-c1";
  const fresh = { id: t, state: "asleep", queued: [], last_seq: 0 };
  assert.equal(P.untouched(t, fresh), true);
  assert.equal(P.untouched(t, null), true, "gone already: nothing to keep");
  assert.equal(P.untouched(t, undefined), true);
  // The refused message's own bubble and its own queued entry (the device's, under the command's id) are not counted.
  const shown = P.sentNow(t, "refused words", []);
  await settle();
  const own = { ...fresh, queued: [{ id: "cmd_refused", text: "refused words", by: member, local: true, cmd: "cmd_refused" }] };
  assert.equal(P.untouched(t, own, { pending: shown, cmd: "cmd_refused" }), true);
  assert.equal(P.untouched(t, own, { pending: shown }), false, "an entry not known to be the refused one's keeps it");
  P.unsent(shown);
  await settle();
});

test("C untouched: a follow-up sent, a queued message, a transcript or a turn keep the thread", async () => {
  const t = "thr-wave-e-r-c2";
  const fresh = { id: t, state: "asleep", queued: [], last_seq: 0 };
  // The member wrote in it again from here: drawn as sent there.
  const follow = P.sentNow(t, "and also", []);
  await settle();
  assert.equal(P.untouched(t, fresh, { pending: "pnd-refused" }), false);
  P.unsent(follow);
  await settle();
  assert.equal(P.untouched(t, fresh), true);
  // From elsewhere, or still on its way here: in its queue.
  assert.equal(P.untouched(t, { ...fresh, queued: [q("q_follow", "and also")] }, { cmd: "cmd_refused" }), false);
  assert.equal(P.untouched(t, { ...fresh, queued: [q("cmd_follow", "x", { local: true, cmd: "cmd_follow" })] }, { cmd: "cmd_refused" }), false);
  // Its transcript holds something, or a turn runs.
  assert.equal(P.untouched(t, { ...fresh, last_seq: 3 }), false);
  assert.equal(P.untouched(t, { ...fresh, state: "running" }), false);
  assert.equal(P.untouched(t, { ...fresh, turn: "trn_1" }), false);
});

// ------------------------------------------------------------ D: an ask-opened bubble keeps its chips

const ASK = "ask_01JD0000000000000000000001";
const askBlock = `About the ask \u201CShip the release\u201D (${ASK}):\n- Which day?`;

test("D stripAskContext: the preview drawn at once keeps what it carries, the ask cut", () => {
  const body = `Look at this\n\n${askBlock}`;
  const shown = F.previewAttached(body, [], [REF]);
  const out = C.stripAskContext(shown, ASK);
  assert.ok(!out.includes("About the ask"), out);
  const a = F.readAttached(out);
  assert.ok(a, `its chips are still drawn: ${out}`);
  assert.equal(a.words, "Look at this");
  assert.deepEqual(a.refs, [{ kind: "thread", id: REF.id, title: "Payments" }]);
});

test("D stripAskContext: the hub's copy keeps its list and block, the ask cut", () => {
  const out = C.stripAskContext(hubCopy(`Look at this\n\n${askBlock}`), ASK);
  assert.ok(!out.includes("About the ask"), out);
  const a = F.readAttached(out);
  assert.ok(a, out);
  assert.equal(a.words, "Look at this");
  assert.deepEqual(a.refs.map((r) => r.id), [REF.id]);
  // No words of the member's: the list alone, read back as the hub's.
  const bare = C.stripAskContext(hubCopy(askBlock), ASK);
  assert.ok(bare.startsWith("Attached:\n"), bare);
  assert.equal(F.readAttached(bare)?.words, "");
});

test("D stripAskContext: as before with nothing listed, or with no ask in it", () => {
  assert.equal(C.stripAskContext(`Hello\n\n${askBlock}`, ASK), "Hello");
  assert.equal(C.stripAskContext("Hello", ASK), "Hello");
  const other = hubCopy("No ask here");
  assert.equal(C.stripAskContext(other, ASK), other, "untouched without the ask");
  // A title over lines: cut from the "About the ask" line that starts it.
  assert.equal(C.stripAskContext(`Hi\n\nAbout the ask \u201CTwo\nlines\u201D (${ASK}):\n- Q`, ASK), "Hi");
  // The ask's id named only in what is listed (a reference to the ask) is no ask context.
  const listed = `Words\n\nAttached:\n- Reference (${ASK}):\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, refs: [{ kind: "ask", id: ASK, title: "Ship" }] })}\n\`\`\``;
  assert.equal(C.stripAskContext(listed, ASK), listed);
});

// ------------------------------------------------------------ E: follow-up (#31985 minors 1/3 + nit 2, #35749 minors 1/2)
//
// - (a) a follow-up sent into the new thread (carrying parts, never drawn) marks it in use: `sentHere`, never lapsing.
// - (b) a row the device no longer watches (the member left) is not read as empty past what was sent from here; the
//   hub removes it only if it is empty then (`only_if_empty`).
// - (c) a message still waiting on its files to go into the thread keeps it.
// - rollBack decides first: a kept thread is where the member stays, why said there, never taken back to New.
// - `meText` is read once a draw.

const composerSrc = source("thread/Composer.tsx");
const sliceOf = (src, from, to) => src.slice(src.indexOf(from), src.indexOf(to, src.indexOf(from)));

test("E(a) a follow-up sent into the thread marks it in use, drawn or not, and the mark never lapses", async () => {
  const t = "thr-wave-e-f-a1";
  const fresh = { id: t, state: "asleep", queued: [], last_seq: 0 };
  assert.equal(P.untouched(t, fresh), true);
  // Sent with what it carries (`thread.send_attached`): no bubble, no queue entry the device knows of yet.
  P.sentHere(t);
  assert.equal(P.untouched(t, fresh), false, "sent into from here");
  assert.equal(P.untouched(t, fresh, { pending: "pnd-refused", cmd: "cmd_refused" }), false, "whatever was refused");
  assert.equal(P.untouched(t, undefined), false, "an unwatched row too");
  assert.equal(P.untouched(t, null), false);
  // Another thread is not marked by it.
  assert.equal(P.untouched("thr-wave-e-f-a2", fresh), true);
});

test("E(a) Composer marks every send into a thread already there, never the first message that makes one", () => {
  // The existing thread's paths: words alone (`message`), a steer, a message carrying parts (Send and while uploading),
  // and a new discussion's message sent behind the one that made its thread.
  assert.equal(composerSrc.match(/sentHere\(/g)?.length, 5, "five sends, each marked");
  assert.match(composerSrc, /sentHere\(thread\);\n\s+const sent = send\("thread\.send", queuedArgs\);/, "message()");
  assert.match(composerSrc, /const shown = steeredNow\(thread, words, tagged\);\n\s+sentHere\(thread\);\n\s+send\("thread\.steer", args\)/, "a steer");
  assert.equal(composerSrc.match(/sentHere\(thread\);\n\s+return send\("thread\.send_attached"/g)?.length, 2, "carrying parts: at Send and while uploading");
  assert.match(composerSrc, /lane\.setMade\(true\);\n\s+\} else sentHere\(id\);/, "behind the message that made the lane's thread");
  // The first message's own sends (words alone, carrying parts, or waited for) mark nothing.
  const create = sliceOf(composerSrc, "if (!props.thread) {\n      if (inFlight) return;", "const was = editing();");
  assert.ok(create.length > 1000, "the new thread's send found");
  assert.doesNotMatch(create, /sentHere\(/);
});

test("E(b) an unwatched row: nothing known beyond what was sent here; the hub removes it only if it is empty", async () => {
  const t = "thr-wave-e-f-b1";
  // A follow-up drawn as sent, then let go (settled, or given up after the member left): the mark still keeps it.
  const follow = P.sentNow(t, "and also", []);
  P.sentHere(t);
  await settle();
  P.unsent(follow);
  await settle();
  assert.equal(P.untouched(t, undefined), false, "left the thread, its follow-up no longer drawn: kept");
  // Nothing sent here: the device knows of nothing in it; the hub decides.
  assert.equal(P.untouched("thr-wave-e-f-b2", undefined), true);
  assert.match(composerSrc, /void p\.send\("thread\.remove", \{ thread: tid, only_if_empty: true \}\)/);
  const pending = source("thread/pending.ts");
  const doc = pending.slice(pending.indexOf("const sentInto = new Set<string>();") - 600, pending.indexOf("export function untouched("));
  assert.match(doc, /the mark does not lapse with time/);
  assert.match(doc, /`only_if_empty`/);
  assert.match(doc, /no longer watched once the member left it/);
});

test("E(c) a message waiting on its files to go into the thread keeps it; a new discussion's own never counts", () => {
  const remove = sliceOf(composerSrc, "const removeEmptyThread = ", "const sendLater = ");
  assert.match(remove, /if \(!untouched\(tid, row, refused\)\) return false;\n\s+if \(outgoing\(\)\.some\(\(i\) => i\.thread === tid\)\) return false;/);
  assert.doesNotMatch(remove, /newThread\?\.id === tid|laneOf/, "only those sent into the thread itself");
  assert.match(composerSrc, /import \{ HELD_AS_SECRET, editBackFor, leadFor, newThread, outgoing, sendWhenUploaded, takeEditBack, waitsBehind \} from "\.\/uploadSend";/);
  // The one place a composer removes a thread, and the one `thread.remove` in the app's sources.
  assert.equal(composerSrc.match(/"thread\.remove"/g)?.length, 1);
});

test("E rollBack: the removal decided first; a kept thread keeps the member there, why said there, no brief put back on New", () => {
  const rb = sliceOf(composerSrc, "const rollBack = (why: string, made: boolean", "const deliver = () => {");
  const first = rb.indexOf("if (made && !removeEmptyThread(id, refused)) return keptThread(why);");
  assert.ok(first > 0 && first < rb.indexOf("keepDraft(key, typed);") && first < rb.indexOf("go(from, { replace: true });") && first < rb.indexOf("setBrief("), "decided first");
  assert.doesNotMatch(rb, /if \(made\) removeEmpty\(refused\);/, "never removed after the screen went back");
  const kept = sliceOf(composerSrc, "const keptThread = (why: string) => {", "const deliver = () => {");
  assert.ok(kept.length > 200, "keptThread found");
  for (const never of ["go(", "setBrief(", "keepDraft(key", "thread.remove"]) assert.ok(!kept.includes(never), `kept: never ${never}`);
  // The words come back to the kept thread's own draft only while it is empty, never over what is typed there.
  assert.match(kept, /const empty = here \? !editing\(\) && !\(field\?\.value \?\? ""\)\.trim\(\) : !draftOf\(id\)\.trim\(\);/);
  assert.match(kept, /if \(here && empty\) \{\n\s+keepTyped\(back\);/);
  assert.match(kept, /if \(!here && empty\) giveBack\(\{ thread: id, words: back, picks, notes: x\.notes, refs: x\.refs/);
  assert.match(kept, /if \(mounted && draftKey\(\) === id\) setWhySent\(told\);\n\s+else noteSendError\(id, told\);/);
  // Step 4 (#36383 minor 2): the brief comes back with the words, what is unseen kept apart.
  // Step 4b (#36910 minor 1): the field shows the member's words and a brief as drawn: a brief's rest is
  // kept apart, once the draft holds the words.
  assert.match(kept, /const \{ shown: back, tail \} = stripBriefContext\(b \? withBrief\(typed, b\) : typed\);/);
  assert.match(kept, /if \(empty && b\) keepBriefTail\(id, briefHead\(b\), tail\);/);
  assert.ok(kept.indexOf("keepBriefTail(") > kept.indexOf("putBack(back);") && kept.indexOf("keepBriefTail(") > kept.indexOf("giveBack("), "kept after the draft holds the words");
  assert.match(kept, /const told = empty \|\| !b \? why : why \? t\("composer\.box\.briefLostWhy", \{ why \}\) : t\("composer\.box\.briefLost"\);/);
});

test("E upload lane: a lead refused into a kept thread stays in New's strip, failed, and Retry opens that thread, never a second", () => {
  const lane = sliceOf(composerSrc, "dispatch = async (text, inline, gone) => {", "const { value, handles } = field.detachForSend();");
  assert.match(lane, /const opens = !lane\.landed\(\);/);
  assert.match(lane, /return attachReason\(s, \{ inProject: inProj, isAssistant, receiver: id \}\);\n\s+\}\n\s+lane\.setLanded\(true\);/);
  assert.match(lane, /if \(opens && now\.screen\.kind === from\.screen\.kind/);
  assert.doesNotMatch(lane, /if \(makes && now\.screen/, "opened by the first it took, not only by the one that made it");
  const up = source("thread/uploadSend.ts");
  assert.match(up, /const rehomed = \(i: OutgoingInput\): boolean => !i\.thread && !!i\.newThread\?\.landed\(\);/);
});

test("E Thread.tsx: meText is a memo, read once a draw", () => {
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /const meText = createMemo\(\(\) => \{\n\s+const turn = t\(\);\n\s+if \(turn\.kind !== "me"\) return "";\n\s+const aid = attachedAsk\(\);\n\s+return aid \? stripAskContext\(turn\.text, aid\) : turn\.text;\n\s+\}\);/);
  assert.doesNotMatch(thread, /const meText = \(\) => \{/);
});

// ------------------------------------------------------------ Step 4 (#36383): fix round

test("Step 4 untouched reads empty as the hub's holds_nothing does: asleep, no turn, no person's message taken", () => {
  const t = "thr-wave-e-s4-1";
  const fresh = { id: t, state: "asleep", queued: [], last_seq: 0 };
  assert.equal(P.untouched(t, fresh), true);
  for (const state of ["warm", "archived", "parked", "queued", "running"]) assert.equal(P.untouched(t, { ...fresh, state }), false, state);
  assert.equal(P.untouched(t, { ...fresh, joined_at: 42 }), false, "a person wrote in it");
  const pending = source("thread/pending.ts");
  assert.match(pending, /return row\.state === "asleep" && row\.turn == null && row\.joined_at == null;/);
  assert.match(pending, /Only the most\n \* recent 500 threads are kept/);
});

test("Step 4 a brief's unseen rest goes with the next send from its kept thread that still holds its head, once", async () => {
  const B = await load("thread/brief");
  const brief = { kind: "New role", subject: "Writer", instruction: "Write the role", facts: [], context: "{\"spec\": 1}" };
  const whole = B.withBrief("Plan it", brief);
  const { shown, tail } = B.stripBriefContext(whole);
  assert.ok(!shown.includes(B.CONTEXT_MARK) && tail.includes(B.CONTEXT_MARK), "drawn and unseen apart");
  const head = B.briefHead(brief);
  assert.equal(head, "Brief: New role, Writer");
  B.keepBriefTail("thr-s4-b", head, tail);
  assert.equal(B.withKeptTail("thr-s4-other", shown), shown, "another thread's send: nothing added");
  assert.equal(B.withKeptTail("thr-s4-b", "something else"), "something else", "a send without the brief: kept for later");
  assert.equal(B.withKeptTail("thr-s4-b", shown), whole, "sent again whole, as first sent");
  assert.equal(B.withKeptTail("thr-s4-b", shown), shown, "once");
  assert.equal(B.withKeptTail(null, shown), shown);
  B.keepBriefTail("thr-s4-c", head, tail);
  B.keepBriefTail("thr-s4-c", head, "");
  assert.equal(B.withKeptTail("thr-s4-c", shown), shown, "an empty tail lets an earlier one go");
});

test("Step 4 Composer: a kept brief's rest is added where words are sent now, and where a deferred send goes", () => {
  assert.match(composerSrc, /const words = editing\(\) \? said0 : withKeptTail\(props\.thread, said0\);/);
  assert.ok(composerSrc.indexOf("return void sendLater(how,") < composerSrc.indexOf("withKeptTail(props.thread, said0)"), "never consumed before a deferred send");
  // The words are completed from the kept brief first thing in dispatch, right after a spoken send's secret hold (#50045), which reads
  // each long paste's words in place of its chip.
  assert.match(composerSrc, /dispatch = \(text, inline, gone\) => \{\n(?:\s+\/\/[^\n]*\n)*\s+if \(dictation && looksSecret\(withoutVaultChips\(expandInlinePastes\(text, pasted\)\.text\)\)[^\n]*return Promise\.resolve\(HELD_AS_SECRET\);\n\s+const words = withKeptTail\(thread, compose\(text\)\);/);
  assert.match(composerSrc, /says whether it asked for the removal/);
  const up = source("thread/uploadSend.ts");
  assert.match(up, /const heldInThread = \(i: OutgoingInput, thread: string\): boolean =>\n\s+!i\.thread && !!i\.newThread && i\.newThread\.id === thread && i\.newThread\.made\(\) && !i\.newThread\.landed\(\) && items\(\)\.some\(\(j\) => j\.thread === thread\);/);
  assert.match(up, /const key = into && !item\.brief \? into : item\.key;/);
  assert.doesNotMatch(up, /keptLead/, "Edit's target is where it was pressed, never its thread's state (#36910 P2-1)");
  const ui = source("thread/UploadSend.tsx");
  assert.match(source("thread/UploadBubbles.tsx"), /<Foot item=\{item\(\)\} into=\{props\.thread\} \/>/, "the thread's bubbles say their thread");
  assert.match(ui, /<Foot item=\{item\(\)\} tag=\{[^}]+\{t\("composer\.upload\.nextTurn"\)\}[^}]+\} \/>/, "New's strip says none");
  assert.match(ui, /if \(into && went && went !== into\) go\(\{ project: item\.brief\?\.project \?\? null, screen: \{ kind: "new" \} \}\);/);
});

test("Step 4b a brief's rest kept for a kept thread goes with the next send that holds its head, once; emptied, it goes", async () => {
  const B = await load("thread/brief");
  const [head, tail] = ["Brief: New role, Editor", "\n\nWhat the member never sees"];
  B.keepBriefTail("thr-s4b-a", head, tail);
  assert.equal(B.withKeptTail(null, `${head} hi`), `${head} hi`, "never on New");
  assert.equal(B.withKeptTail("thr-s4b-other", `${head} hi`), `${head} hi`);
  assert.equal(B.withKeptTail("thr-s4b-a", "Plan it"), "Plan it", "without its head: left for one that holds it");
  assert.equal(B.withKeptTail("thr-s4b-a", `Plan it\n\n${head}`), `Plan it\n\n${head}${tail}`, "after the words, as the first message carried it");
  assert.equal(B.withKeptTail("thr-s4b-a", head), head, "once");
  B.keepBriefTail("thr-s4b-c", head, tail);
  B.dropKeptTail("thr-s4b-c");
  assert.equal(B.withKeptTail("thr-s4b-c", head), head, "the draft emptied: let go");
  // Composer lets it go only when the member empties a draft that held words, never on its own loading.
  assert.match(composerSrc, /if \(!editing\(\) && !words\.trim\(\) && lastKept\.trim\(\)\) dropKeptTail\(props\.thread\);/);
});
