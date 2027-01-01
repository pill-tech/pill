// UI Perf Wave E: a new discussion whose first message carries comments, references or files opens at once, as one of
// words alone does, wherever that is safe (`atOnce`): drawn as sent with what it carries over its words while the hub
// makes the thread and takes the message, and rolled back whole to the draft on the hub's explicit no.
//
// - attach/format.ts `previewAttached`: the words, then the hub's list line and block, read back by `readAttached`.
// - thread/pending.ts `sentCarrying`: the bubble, handed to the hub's queued row (its words as the hub wrote them, the
//   parts placed among them rewritten), else to the first transcript copy carrying a list; never another's.
// - thread/Composer.tsx: `thread.send_attached` right behind `thread.create`, the composer cleared and the thread opened
//   before either answers; each refusal (`thread.create`, `thread.send_attached`, `not_set_up`) rolls back.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const composer = readFileSync(resolve(here, "../src/thread/Composer.tsx"), "utf8");
const threadTsx = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
const [F, P] = await loadMany(["attach/format", "thread/pending"]);
const settle = () => new Promise((r) => setTimeout(r, 0));
const me = (text, at = Date.now()) => ({ kind: "me", key: `m${at}${text}`, text, at, from: null, mentions: [] });
const member = { kind: "member", member: "mem_me" };
const q = (id, text, more = {}) => ({ id, text, at: Date.now(), mentions: [], by: member, ...more });

const REF = { kind: "thread", id: "thr_01JD00000000000000000000AA", title: "Payments" };
const NOTE = { id: "n1", anchor: { on: "diff", path: "src/pay.ts", line: 4 }, text: "why this?" };
/** As the hub writes a message carrying a reference (`render_with`): its list, then its block. */
const hubCopy = (words) =>
  `${words}\n\nAttached:\n- Reference to the thread \u201CPayments\u201D (${REF.id}). Read it with \`thread_read\`.\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, refs: [{ kind: "thread", id: REF.id, title: "Payments" }] })}\n\`\`\``;

// ------------------------------------------------------------ previewAttached

test("previewAttached: the words, then what is listed under them, read back as the hub's copy is", () => {
  const shown = F.previewAttached("Look at these", [NOTE], [REF]);
  const a = F.readAttached(shown);
  assert.ok(a, shown);
  assert.equal(a.words, "Look at these");
  assert.deepEqual(a.refs, [{ kind: "thread", id: REF.id, title: "Payments" }]);
  assert.deepEqual(a.notes, [{ anchor: NOTE.anchor, text: "why this?" }], "the screen's own id never goes with it");
  assert.deepEqual([a.attachments, a.files, a.events], [[], [], []]);
  // The words before the list, as `splitAttached` cuts them for a brief.
  assert.equal(F.splitAttached(shown).text, "Look at these");
});

test("previewAttached: words alone with parts in place, no words at all, a comment over lines, a voice note", () => {
  const inline = "See [[pill:att:att_01JD0000000000000000000001:plan.pdf]] and [[pill:ref:thread:thr_x]]";
  const a = F.readAttached(F.previewAttached(inline, [], []));
  assert.equal(a.words, inline, "the composer's tokens stay in the words, drawn as chips in place");
  assert.deepEqual([a.refs, a.notes], [[], []]);
  const bare = F.previewAttached("", [], [REF]);
  assert.ok(bare.startsWith("Attached:\n"), "no blank words before the list");
  assert.equal(F.readAttached(bare)?.words, "");
  const lines = F.readAttached(F.previewAttached("x", [{ ...NOTE, text: "one\ntwo" }], []));
  assert.equal(lines?.notes[0]?.text, "one\ntwo", "a comment over lines keeps the block on one line");
  const voice = F.readAttached(F.previewAttached("x", [{ ...NOTE, voice: true, title: "Screen shot" }], []));
  assert.deepEqual(voice?.notes, [{ anchor: NOTE.anchor, text: "why this?", voice: true }], "said aloud; the title is the screen's");
});

test("previewAttached: references in the hub's kinds, so a chip in the bubble opens what it names (Review 1 minor 1)", () => {
  const refs = [
    { kind: "item", id: "itm_01JD0000000000000000000001", title: "Ship it" },
    { kind: "thread", id: REF.id, title: "Payments" },
    { kind: "outcome", id: "out_01JD0000000000000000000001", title: "Launch" },
  ];
  const kinds = (inProject) => F.readAttached(F.previewAttached("x", [], refs, inProject)).refs.map((r) => r.kind);
  assert.deepEqual(kinds(true), ["task", "discussion", "outcome"], "a task, never a thread opened by an item's id");
  assert.deepEqual(kinds(false), ["task", "thread", "outcome"], "a thread at Home stays a thread");
});

// ------------------------------------------------------------ sentCarrying

test("sentCarrying: drawn at once with what it carries, handed to the hub's queued copy, then to its transcript copy", async () => {
  const t = "thr-wave-e-1";
  const words = "Look at [[pill:ref:thread:thr_x]] please";
  const shown = F.previewAttached(words, [], [REF]);
  const id = P.sentCarrying(t, words, shown, []);
  await settle();
  const now = Date.now();
  let drawn = P.pendingFor(t, [], [], "asleep", true, now);
  assert.deepEqual(drawn.map((x) => [x.id, x.text, x.shown, !!x.attached, !!x.first]), [[id, words, shown, true, true]]);
  assert.ok(F.readAttached(drawn[0].shown), "its bubble draws the references over its words");
  // The hub wrote the chip in place as its link: not the words sent, but the member's first message there carrying a list.
  const hubWords = hubCopy("Look at [Payments](pill-ref://thread/thr_x) please");
  drawn = P.pendingFor(t, [], [q("q_hub_1", hubWords)], "asleep", true, now + 50);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.text, !!x.attached, !!x.first]), [[id, "q_hub_1", hubWords, false, false]]);
  assert.equal(drawn[0].shown, shown, "still drawn as previewed until the copy comes");
  assert.equal(P.drawnAsSent(drawn, q("q_hub_1", hubWords)), true, "the queue does not list it beside its bubble");
  // The turn takes it; its copy, verbatim, lets it go.
  drawn = P.pendingFor(t, [], [], "running", false, now + 100);
  assert.deepEqual(drawn.map((x) => x.id), [id]);
  drawn = P.pendingFor(t, [me(hubWords, now + 150)], [], "running", false, now + 200);
  await settle();
  drawn = P.pendingFor(t, [me(hubWords, now + 150)], [], "running", false, now + 250);
  assert.equal(drawn.some((x) => x.id === id), false, "its copy came: drawn once");
  P.forget(t);
});

test("sentCarrying: a queue never seen (taken at once), its first transcript copy carrying a list is its", async () => {
  const t = "thr-wave-e-2";
  const words = "Files: [[pill:att:att_01JD0000000000000000000001:plan.pdf]]";
  const id = P.sentCarrying(t, words, F.previewAttached(words, [], []), []);
  await settle();
  const now = Date.now();
  P.pendingFor(t, [], [], "asleep", true, now);
  // A copy of other words with no list is no copy of it.
  let drawn = P.pendingFor(t, [me("something else", now + 10)], [], "running", false, now + 20);
  assert.deepEqual(drawn.map((x) => x.id), [id]);
  const copy = `Files: [plan.pdf](pill-att://att_01JD0000000000000000000001)\n\nAttached:\n\n\`\`\`pill-attached\n{"v":1,"attachments":[{"id":"att_01JD0000000000000000000001","name":"plan.pdf","mime":"application/pdf","inline":true}]}\n\`\`\``;
  drawn = P.pendingFor(t, [me("something else", now + 10), me(copy, now + 30)], [], "running", false, now + 40);
  await settle();
  drawn = P.pendingFor(t, [me("something else", now + 10), me(copy, now + 30)], [], "running", false, now + 50);
  assert.equal(drawn.some((x) => x.id === id), false);
  P.forget(t);
});

test("sentCarrying: its landed copy is taken before a later queued message carrying a list (Review 1 minor 2)", async () => {
  const t = "thr-wave-e-6";
  const id = P.sentCarrying(t, "first", F.previewAttached("first", [], [REF]), []);
  await settle();
  const now = Date.now();
  P.pendingFor(t, [], [], "asleep", true, now);
  // Its own queued row went by unseen (a turn took it between two reads); a later message of the member's waits.
  const later = q("q2", hubCopy("second"));
  let drawn = P.pendingFor(t, [me(hubCopy("first"), now + 10)], [later], "running", false, now + 20);
  assert.equal(drawn.find((x) => x.id === id)?.qid, undefined, "never bound to the later message");
  assert.equal(P.drawnAsSent(drawn, later), false, "the later message stays listed as queued");
  await settle();
  drawn = P.pendingFor(t, [me(hubCopy("first"), now + 10)], [later], "running", false, now + 30);
  assert.equal(drawn.some((x) => x.id === id), false, "its copy came: drawn once");
  P.forget(t);
});

test("sentCarrying: never another's queued message, one with no list, nor one another bubble stands for", async () => {
  const t = "thr-wave-e-3";
  const id = P.sentCarrying(t, "mine", F.previewAttached("mine", [], [REF]), []);
  await settle();
  const now = Date.now();
  const hubs = q("q_hub", hubCopy("the hub's"), { by: { kind: "hub" } });
  const plain = q("q_plain", "no list");
  let drawn = P.pendingFor(t, [], [hubs, plain], "warm", false, now);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid ?? null, !!x.first]), [[id, null, true]], "still waiting for its own");
  drawn = P.pendingFor(t, [], [hubs, plain, q("q_mine", hubCopy("mine"))], "warm", false, now + 10);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid]), [[id, "q_mine"]]);
  P.forget(t);
});

test("sentCarrying: unsent takes the bubble away at once (a refusal)", async () => {
  const t = "thr-wave-e-4";
  const id = P.sentCarrying(t, "gone", F.previewAttached("gone", [NOTE], []), []);
  await settle();
  assert.equal(P.pendingFor(t, [], [], "asleep", true).length, 1);
  P.unsent(id);
  await settle();
  assert.equal(P.pendingFor(t, [], [], "asleep", true).length, 0);
  P.forget(t);
});

test("plain messages are matched as before: sentNow never takes a copy only for carrying a list", async () => {
  const t = "thr-wave-e-5";
  const id = P.sentNow(t, "words", []);
  await settle();
  const now = Date.now();
  P.pendingFor(t, [], [], "asleep", true, now);
  const drawn = P.pendingFor(t, [me(hubCopy("other words"), now + 10)], [q("q_other", hubCopy("other words"))], "running", false, now + 20);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid ?? null, x.copy ?? null]), [[id, null, null]]);
  P.forget(t);
});

// ------------------------------------------------------------ Composer wiring

const branchAt = composer.indexOf("if (withAttached && atOnce) {");
const waitAt = composer.indexOf("if (withAttached) {", branchAt);
const branch = composer.slice(branchAt, waitAt);

test("Composer: a new discussion carrying parts opens at once only where words alone do", () => {
  assert.ok(branchAt > 0, "the optimistic branch");
  assert.ok(waitAt > branchAt, "the wait for the hub's word stays for a Home thread not known to be set up");
  // Only a model the member picked counts: the one last used is sent too (`says()`), but may be set up no more (#63340).
  // So it reads `choice()`, what was picked, never what is shown: that takes the default model once a place is picked.
  assert.match(composer, /const named = Object\.keys\(createdOn\(choice\(\), picked\(\), inProject\(\)\)\)\.length > 0;\n\s+const atOnce = !!\(props\.project \|\| named \|\| hub\.setup\(\)\.ready === true\);/);
  // Drawn with what it carries, then sent right behind thread.create, before the composer clears and the thread opens.
  // Sent, then drawn in the same beat knowing the command's id (residual B: its queued row is known by it), then opened.
  const sentAt = branch.indexOf('const sent = p.send("thread.send_attached", { ...sendArgs(id, body, x.notes, x.refs, false, tagged as unknown as Json[], inline), ...sentIn });');
  const drawnAt = branch.indexOf("const shown = sentCarrying(id, body, previewAttached(body, x.notes, x.refs, !!project), tagged as unknown as Row[], sent.id);");
  const openAt = branch.indexOf("go_();");
  assert.ok(sentAt > 0 && drawnAt > sentAt && openAt > drawnAt, "sent, drawn, then opened");
  assert.doesNotMatch(branch.slice(sentAt, drawnAt), /await|\.then\(/, "nothing answered is read between the send and the bubble");
  assert.ok(composer.indexOf('const created = p.send("thread.create"') < branchAt, "thread.create is sent first (in order)");
  // Nothing waits: no in-flight flag, no Sending state, no slow-send watch on this branch.
  assert.doesNotMatch(branch, /inFlight = true|setSending\(true\)|watchSend\(\)/);
  assert.doesNotMatch(branch, /created\.answer\s*\.then\(\(a\) => \{\s*\/\/ Its message still goes over/);
  // Wave B's tracking of where it was sent to run is kept: noted before the send, forgotten on a refusal.
  assert.ok(composer.indexOf("notePendingCreate(id, { project: props.project ?? null });") < branchAt);
  assert.match(composer, /void created\.answer\.then\(\(a\) => void \(!a\.ok && forgetPendingCreate\(id\)\), \(\) => \{\}\);/);
});

test("Composer: every explicit refusal rolls back to the draft, whole, and a thread made for it goes", () => {
  // thread.send_attached refused: its bubble goes; made, back to the draft with why (a not_set_up one asks the hub again).
  assert.match(branch, /if \(s\.ok\) return void created\.answer\.then\(\(c\) => void \(c\.ok && flushCarry\(\)\), \(\) => \{\}\);(?:\n\s+\/\/[^\n]*)*\n\s+droppedHere\(sent\.id\);\n\s+unsent\(shown\);/);
  assert.match(branch, /const why = attachReason\(s, \{ inProject: !!project, isAssistant, receiver: id \}\);/);
  assert.match(branch, /\(c\) => void \(c\.ok && rollBack\(why, true, \{ pending: shown, cmd: sent\.id \}\)\),\n\s+\(\) => rollBack\(why, true, \{ pending: shown, cmd: sent\.id \}\),/);
  assert.doesNotMatch(branch, /notSetUp\(s\)/, "not_set_up answers a Home thread.create only");
  // thread.create refused: its bubble goes, nothing to remove; not_set_up asks the hub again.
  assert.match(branch, /if \(a\.ok\) return;\n\s+droppedHere\(sent\.id\);\n\s+unsent\(shown\);\n\s+if \(notSetUp\(a\)\) \{\n\s+hub\.refresh\(\);\n\s+return rollBack\("", false\);\n\s+\}\n\s+rollBack\(plainReason\(\(a as \{ reason\?: unknown \}\)\.reason, t\("composer\.box\.notSent"\)\), false\);/);
  // A page's own error never removes the thread.
  assert.match(branch, /\.catch\(\(err\) => console\.error\("new thread: its first message", err\)\);/);
  // rollBack: the words, citations, tags, comments and references back; the screen back; the made thread removed.
  const rb = composer.slice(composer.indexOf("const rollBack = (why: string, made: boolean, refused: { pending?: string; cmd?: string } = {}) => {"), composer.indexOf("const deliver = () => {"));
  for (const part of ["keepDraft(key, typed);", "restoreCites(key, citedNow);", "restoreAttached(key, x.notes, x.refs);", "setTagPicks(picks);", "go(from, { replace: true });", "if (made && !removeEmptyThread(id, refused)) return keptThread(why);", "say(why);", "forgetPendingCreate(id);"])
    assert.ok(rb.includes(part), part);
  // Whether the thread goes is settled before anything is put back or the screen moves (#31985 minor 3).
  assert.ok(rb.indexOf("removeEmptyThread(id, refused)") < rb.indexOf("keepDraft(key, typed);"), "decided first");
  assert.ok(rb.indexOf("removeEmptyThread(id, refused)") < rb.indexOf("go(from, { replace: true });"), "before the screen goes back");
  // Review 1 P2-1: the brief Send let go comes back, set after go() (Solid 2.0), only on that project's New and
  // only while no other brief was opened there since.
  assert.match(rb, /if \(back\) go\(from, \{ replace: true \}\);[\s\S]*const now = back \? from : place\(\);\n\s+if \(now\.screen\.kind === "new" && \(now\.project \?\? null\) === project && b && !brief\(\)\) setBrief\(b\);/);
  assert.ok(rb.indexOf("go(from, { replace: true });") < rb.indexOf("setBrief(b);"), "after go()");
  // A late refusal never removes a thread that holds anything else by now (residual C): `untouched` first.
  assert.match(composer, /const removeEmptyThread = \(tid: string, refused: \{ pending\?: string; cmd\?: string \} = \{\}\): boolean => \{[\s\S]*?row = p\.row\("thread", tid\);[\s\S]*?if \(!untouched\(tid, row, refused\)\) return false;\n\s+if \(outgoing\(\)\.some\(\(i\) => i\.thread === tid\)\) return false;\n\s+void p\.send\("thread\.remove", \{ thread: tid, only_if_empty: true \}\)\.answer\.catch\(\(\) => \{\}\);\n\s+return true;\n\s+\};/);
  assert.match(composer, /const removeEmpty = \(refused: \{ pending\?: string; cmd\?: string \} = \{\}\) => void removeEmptyThread\(id, refused\);/);
  assert.equal(composer.match(/p\.send\("thread\.remove"/g)?.length, 1, "removed nowhere else");
  // Send while uploading (d021788): its refused first message takes the same guard, named by its command; only a thread
  // that went has the lane start a fresh one.
  assert.match(composer, /const sent = p\.send\("thread\.send_attached", \{ \.\.\.sendArgs\(id, body, x\.notes, x\.refs, false, tagged, inline\), \.\.\.sentIn \}\);\n\s+heldUntilAnswered\(sent, gone\);\n\s+const s = await sent\.answer\.catch\(\(\) => null\);/);
  assert.match(composer, /if \(makes && removeEmptyThread\(id, \{ cmd: sent\.id \}\)\) \{\n\s+lane\.id = p\.newId\("thr_"\);\n\s+lane\.setMade\(false\);\n\s+\}/);
  // Refused, its copy in the queue goes with its bubble (#24966 P2-A, both answers above), and where nothing had opened yet.
  assert.match(composer, /droppedHere\(sent\.id\);\n\s+removeEmpty\(\{ cmd: sent\.id \}\);/);
  // Every caller names what was refused, so the refused message's own bubble and queued entry are not counted.
  assert.equal(composer.match(/rollBack\(why, true, \{ pending: shown, cmd: sent\.id \}\)/g)?.length, 4, "words alone and with what it carries, both answers");
  assert.match(composer, /removeEmpty\(\{ cmd: sent\.id \}\);\n\s+say\(attachReason\(s,/, "the waited-for Home send");
});

test("Composer: a refusal while the composer is still drawn gives its emptied field the words back, never over what was typed since", () => {
  const rb = composer.slice(composer.indexOf("const rollBack = (why: string, made: boolean"), composer.indexOf("const keptThread = (why: string) => {"));
  const at = (part) => {
    const i = rb.indexOf(part);
    assert.ok(i >= 0, part);
    assert.equal(rb.indexOf(part, i + 1), -1, `once: ${part}`);
    return i;
  };
  const inOrder = (...parts) => parts.map(at).reduce((a, b, i) => (assert.ok(a < b, `${parts[i - 1]} before ${parts[i]}`), b));
  assert.match(rb, /const here = mounted && shownKey === key;\n\s+const empty = !draftOf\(key\)\.trim\(\) && \(!here \|\| \(!editing\(\) && !\(field\?\.value \?\? ""\)\.trim\(\)\)\);\n\s+if \(empty\) \{/);
  // The pastes before the words that name them; the field's words before the citations that go into it; why last.
  inOrder("return keptThread(why);", "restorePastes(key, pasted);", "if (empty) {", "keepDraft(key, typed);", "putBack(typed);", "restoreCites(key, citedNow);", "restoreAttached(key, x.notes, x.refs);", "go(from, { replace: true });", "say(why);");
  // Marked as given back only with the field given them: else the draft's own sync skips it, and leaving wipes the draft.
  assert.match(rb, /if \(shownKey === key\) lastKept = lastStored = typed;\n\s+if \(here\) \{\n\s+setText\(typed\);\n\s+if \(spoken\) setDictatedSig\(true\);\n\s+setTagPicks\(picks\);\n\s+putBack\(typed\);\n\s+\}\n\s+\}/);
  // A file put in since and still uploading reads as an empty field: the words go before it, never in its place.
  assert.match(composer, /const putBack = \(words: string\) => \{\n\s+if \(!field\?\.serialized\(\)\.pending\) field\?\.load\(words\);\n\s+else if \(words\) field\.prepend\(words\);\n\s+\};/);
  assert.equal(composer.match(/field\?\.load\((?:typed|back)\)/g), null, "every refused message comes back by it");
});

test("Composer: the project is read once, at Send; nothing answered later reads the screen's (Review 2 P2-A, minor C)", () => {
  // The synchronous attached create (the last snapshot): the send-while-uploading path above it takes its own.
  const send = composer.slice(composer.lastIndexOf("const from = place();"), composer.indexOf("const was = editing();"));
  assert.match(send, /^const from = place\(\);\n(\s+\/\/.*\n)+\s+const project = props\.project \?\? null;/);
  // After the snapshot nothing reads the prop: the row noted at Send (`pendingCreate.ts`) takes the snapshot's too.
  const after = send.slice(send.indexOf("const project = props.project ?? null;") + 40);
  assert.equal(after.match(/props\.project/g), null, "read once, at Send");
  assert.match(after, /notePendingCreate\(id, \{ project, row: rowSent\(createArgs, c, /);
  for (const use of ["go({ project, screen: { kind: \"thread\", id } }", "previewAttached(body, x.notes, x.refs, !!project)", "(now.project ?? null) === project", "&& b && !brief()) setBrief(b);"])
    assert.ok(after.includes(use), use);
  assert.equal(after.match(/inProject: !!project, isAssistant, receiver: id/g)?.length, 2, "both refusals, optimistic and waited for");
  // Send while uploading takes its own snapshot: its dispatch creates the thread and never reads the prop.
  const uploadDispatch = composer.slice(composer.indexOf("dispatch = async (text, inline, gone) => {"), composer.indexOf("const { value, handles, caret } = field.detachForSend();"));
  assert.equal(uploadDispatch.match(/createArgs\(id\)/g)?.length, 1, "what the thread is made of, taken once");
  assert.match(uploadDispatch, /const args = createArgs\(id\);\n\s+notePendingCreate\(id, \{ project, row: rowSent\(args, c, /, "drawn as it is sent");
  assert.ok(uploadDispatch.includes('p.send("thread.create", args)'), "send-while-uploading dispatch creates the thread");
  assert.doesNotMatch(uploadDispatch, /props\.project/, "send-while-uploading dispatch never reads props.project");
});

test("Composer: the wait for a Home thread keeps its watch; the plain path is untouched", () => {
  assert.equal(composer.match(/const slow = watchSend\(\);/g)?.length, 2);
  assert.match(composer, /const shown = sentFirst\(id, body, tagged as unknown as Row\[\]\);/);
  assert.match(composer, /import \{ attachReason, choicesOf, isAssistantThread, mayCarryAttached, placeShown, plainReason, previewAttached, readAttached, sendArgs \} from "\.\.\/attach\/format";/);
});

test("Thread: a bubble drawn as sent shows what it carries from the start", () => {
  // What it carries (`shown`) or its words, cut from an ask's context, then from what goes unseen with a brief.
  assert.match(threadTsx, /const raw = createMemo\(\(\) => \{\s*const text = p\(\)\.shown \?\? p\(\)\.text;\s*const aid = attachedAsk\(\);\s*return aid \? stripAskContext\(text, aid\) : text;\s*\}\);/);
  // Cut from what goes unseen with a brief only where the message it stands for may carry one (#44299 P1-2).
  assert.match(threadTsx, /fallback=\{\s*<Said\s+text=\{pBriefable\(\) \? stripBriefContext\(raw\(\)\)\.shown : raw\(\)\}\s+mentions=\{p\(\)\.mentions\}/);
  // A discussion's first message, drawn as sent: its brief as its copy's will be (#39137 N1), the same renderer.
  assert.match(threadTsx, /<BriefedWords\s+brief=\{b\(\)\}\s+target=\{briefDeliverable\(raw\(\)\)\}\s+mentions=\{p\(\)\.mentions\}/);
  assert.match(threadTsx, /const sentDictated = \(\) => dictatedMessage\(raw\(\), briefed\(\), pAttachable\(\), pDictatable\(\)\);/);
  assert.match(threadTsx, /<MeDictated when=\{sentDictated\(\)\} \/>\s*<\/div>/);
});

test("Composer: a message with what it carries is drawn as sent only where the next turn takes it, as words alone are", () => {
  const now = /const waiting = \(props\.row\?\.queued as Row\[\] \| undefined\) \?\? \[\];\n\s+const now = (?:takesHere\(thread\)|takes\(\)) && !behindQueued\(waiting, props\.ahead\?\.\(waiting\) \?\? null\);/g;
  assert.equal(composer.match(now)?.length, 2, "with what it carries, and words alone");
});

test("Composer: Edit is offered by one rule on the phone and beside the row: never the device's own copy, nor a block its hub wrote", () => {
  assert.match(composer, /const editable = \(m: Row\) => m\.local !== true && m\.carries !== true && !\(mayCarryAttached\(m\) && readAttached\(str\(m\.text\)\)\);/);
  assert.equal(composer.match(/<Show when=\{editable\(m\(\)\)\}>/g)?.length, 2);
});
