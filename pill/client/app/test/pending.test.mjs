// Messages drawn as sent before the transcript has them (thread/pending.ts): sent from here, handed from the queue to
// a turn, or the queue's own while no turn runs; each kept until its copy comes, and the queue's to show again when no
// turn takes it in time.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany, SYNC_FRAMES } from "./ts.mjs";

const { takesNow, projectArchivedOf, sentNow, sentFirst, steeredNow, steerResent, unsent, droppedHere, predictedHere, drawnAsSent, aheadOfQueue, pendingFor, forget, turnTakes, turnSince, turnUnsaid, turnFailedAt, waitCancelledAt, sentWait, hubHolds, behindQueued, isInlineQueued, replyEarly, sentTurn, carriedKey, heldFailed, wakeDue, FEEDBACK_MS, SETTLE_MS, AHEAD_MS, RESTS_MS } = await load("thread/pending");
const { headWord, read } = await load("thread/blocks", SYNC_FRAMES);
const J = JSON.stringify;
const settle = () => new Promise((r) => setTimeout(r, 0));
const me = (text, at = Date.now()) => ({ kind: "me", key: `m${at}${text}`, text, at, from: null, mentions: [] });
const q = (id, text, at = Date.now()) => ({ id, text, at, mentions: [] });

test("a message goes to a turn at once only where a turn can take it", () => {
  assert.equal(takesNow("warm", "t", []), true);
  assert.equal(takesNow("asleep", "t", []), true);
  for (const state of ["running", "queued", "parked"]) assert.equal(takesNow(state, "t", []), false, state);
  // A settled thread the member writes in comes back with the message and takes it at once, but for one of an
  // archived project, which stays settled and refuses it.
  assert.equal(takesNow("archived", "t", []), true, "settled, at Home or in a live project");
  assert.equal(takesNow("archived", "t", [], false, true), false, "settled, its project archived");
  assert.equal(takesNow("archived", "t", [], true), false, "settled, its machine away");
  assert.equal(takesNow("archived", "t", [{ thread: "t", blocking: true }]), false, "settled, an ask of its own blocks it");
  assert.equal(takesNow("archived", "t", [], false, false, 1), false, "settled with a message left in its queue: the new one waits behind it");
  assert.equal(takesNow("archived", "t", [], false, false, 0), true, "settled, its queue empty");
  assert.equal(takesNow("asleep", "t", [], false, true), true, "only a settled thread waits on its project");
  assert.equal(takesNow("warm", "t", [], true), false, "its machine is away");
  assert.equal(takesNow("warm", "t", [{ thread: "t", blocking: true }]), false, "an ask of its own blocks it");
  assert.equal(takesNow("warm", "t", [{ thread: "u", blocking: true }]), true, "another thread's ask");
});

test("whether a thread's project is archived, as the workspace's projects say", () => {
  const projects = [{ id: "p1", state: "live" }, { id: "p2", state: "archived" }];
  assert.equal(projectArchivedOf({ project: "p1" }, projects), false);
  assert.equal(projectArchivedOf({ project: "p2" }, projects), true);
  assert.equal(projectArchivedOf({ project: null }, projects), false, "at Home");
  assert.equal(projectArchivedOf({ project: "p3" }, projects), false, "not read yet");
  assert.equal(projectArchivedOf(undefined, projects), false);
});

test("sent from here: drawn as sent, matched to its place in the queue, and the queue's again if it waits for more than the hub", async () => {
  const t = "t-sent";
  sentNow(t, "plan the launch", []);
  await settle();
  const now = Date.now();
  let drawn = pendingFor(t, [], [q("q1", "plan the launch")], "warm", true, now);
  assert.deepEqual(drawn.map((x) => [x.text, x.qid]), [["plan the launch", "q1"]]);
  assert.equal(drawnAsSent(drawn, q("q1", "plan the launch")), true, "not also shown as queued");
  // The hub is slow to start its turn: still the one bubble.
  drawn = pendingFor(t, [], [q("q1", "plan the launch")], "warm", true, now + 4 * SETTLE_MS);
  assert.deepEqual(drawn.map((x) => [x.text, x.qid, x.id.startsWith("pnd")]), [["plan the launch", "q1", true]]);
  // An ask of the thread's own keeps it from a turn: queued again, a few seconds after.
  const blocked = now + 4 * SETTLE_MS + 1_000;
  assert.equal(pendingFor(t, [], [q("q1", "plan the launch")], "warm", false, blocked).length, 1);
  assert.deepEqual(pendingFor(t, [], [q("q1", "plan the launch")], "warm", false, blocked + SETTLE_MS + 1), []);
  await settle();
  forget(t);
});

test("a turn takes it: drawn as sent until its copy comes, however long the turn starts", async () => {
  const t = "t-taken";
  sentNow(t, "draw a lamp", []);
  await settle();
  const now = Date.now();
  pendingFor(t, [], [q("q2", "draw a lamp")], "warm", true, now);
  // The turn starts and the queue hands it over; the transcript has not caught up.
  let drawn = pendingFor(t, [], [], "running", false, now + 1_000);
  assert.deepEqual(drawn.map((x) => x.text), ["draw a lamp"]);
  drawn = pendingFor(t, [], [], "running", false, now + SETTLE_MS + 5_000);
  assert.deepEqual(drawn.map((x) => x.text), ["draw a lamp"], "kept past the settle time once a turn has it");
  // Its copy comes.
  drawn = pendingFor(t, [me("draw a lamp")], [], "running", false, now + SETTLE_MS + 6_000);
  await settle();
  assert.deepEqual(pendingFor(t, [me("draw a lamp")], [], "running", false, now + SETTLE_MS + 7_000), []);
  forget(t);
});

test("queued while a turn runs, then handed to the next one: never drawn nowhere", async () => {
  const t = "t-handed";
  const now = Date.now();
  // Queued behind an ask: the queue shows it, the thread does not.
  let drawn = pendingFor(t, [], [q("q3", "> \"x\"\nComment: is this right?")], "running", false, now);
  assert.deepEqual(drawn, []);
  // The ask is answered and the turn takes it: out of the queue, not yet in the transcript.
  drawn = pendingFor(t, [], [], "running", false, now + 500);
  assert.deepEqual(drawn.map((x) => [x.id, x.taken]), [["qq3", true]]);
  await settle();
  drawn = pendingFor(t, [], [], "running", false, now + 900);
  assert.deepEqual(drawn.map((x) => x.id), ["qq3"], "still drawn on the next look");
  await settle();
  assert.deepEqual(pendingFor(t, [me("> \"x\"\nComment: is this right?")], [], "running", false, now + 1_200), []);
  await settle();
  forget(t);
});

test("a queued message taken back here is not drawn as sent", async () => {
  const t = "t-dropped";
  const now = Date.now();
  pendingFor(t, [], [q("q4", "never mind")], "running", false, now);
  droppedHere("q4");
  assert.deepEqual(pendingFor(t, [], [], "running", false, now + 500), []);
  forget(t);
});

test("the head of the queue, while no turn runs: drawn as sent until its turn, or as queued where it rests", () => {
  const t = "t-elsewhere";
  const now = Date.now();
  let drawn = pendingFor(t, [], [q("q5", "from my phone")], "warm", true, now);
  assert.deepEqual(drawn.map((x) => x.text), ["from my phone"]);
  const sent = q("q5", "from my phone", now);
  drawn = pendingFor(t, [], [sent], "warm", true, now + 4 * SETTLE_MS);
  assert.deepEqual(drawn.map((x) => x.text), ["from my phone"]);
  // There since long before this device looked: a wait someone cancelled may have left it. Queued after a few seconds.
  forget(t);
  const old = q("q5", "from my phone", now - RESTS_MS - 1);
  assert.equal(pendingFor(t, [], [old], "warm", true, now).length, 1);
  assert.deepEqual(pendingFor(t, [], [old], "warm", true, now + SETTLE_MS + 1), []);
  // Parked, or its machine away: the queue shows it from the start.
  forget(t);
  assert.deepEqual(pendingFor(t, [], [q("q6", "later")], "parked", false, now), []);
  forget(t);
});

// Review 1 P2-1: settling keeps the thread's queue. Opened while settled, what was left in it is not drawn as the
// member's own sent messages: no turn takes it until someone writes, so the queue shows it, editable, from the start.
test("a settled thread's leftover queue is shown as queued, never drawn as sent", () => {
  const t = "t-settled-leftover";
  const now = Date.now();
  const left = [q("q7", "left from before it was settled")];
  const takes = takesNow("archived", t, [], false, false, left.length);
  assert.equal(takes, false);
  assert.deepEqual(pendingFor(t, [], left, "archived", takes, now), []);
  // Opened again (forget, then drawn anew): still the queue's.
  forget(t);
  assert.deepEqual(pendingFor(t, [], left, "archived", takesNow("archived", t, [], false, false, left.length), now + 1), []);
  forget(t);
  // With nothing left in it, the member's message takes it at once.
  assert.equal(takesNow("archived", t, [], false, false, 0), true);
});

// Written in while it still held one: the hub brings it back asleep with both queued until a turn takes the oldest.
// Only that one is a turn's at once; the member's new message waits behind it, in the queue, never drawn as sent first.
test("a settled thread written in with a leftover queue: only the oldest is drawn as taken once it is back", () => {
  const t = "t-settled-behind";
  const now = Date.now();
  const left = q("q8", "left from before it was settled");
  assert.deepEqual(pendingFor(t, [], [left], "archived", takesNow("archived", t, [], false, false, 1), now), []);
  const both = [left, q("q9", "written now")];
  const drawn = pendingFor(t, [], both, "asleep", takesNow("asleep", t, [], false, false, both.length), now + 200);
  assert.deepEqual(drawn.map((x) => x.qid), ["q8"]);
  forget(t);
});

// B18: Send while a turn runs gives the words to it (a steer), drawn as sent from that moment.

test("a steer is drawn as sent at once, and its copy replaces it in the same look: never both", async () => {
  const t = "t-steer";
  const now = Date.now();
  const before = [me("Walk me through it", now - 60_000)];
  steeredNow(t, "Use the staging cluster.", []);
  await settle();
  let drawn = pendingFor(t, before, [], "running", false, now);
  assert.deepEqual(drawn.map((x) => [x.text, x.steer, x.taken]), [["Use the staging cluster.", true, true]]);
  // The transcript has it: the same look that sees the copy no longer draws the bubble.
  drawn = pendingFor(t, [...before, me("Use the staging cluster.", now + 800)], [], "running", false, now + 900);
  assert.deepEqual(drawn, [], "the copy is drawn, the bubble is not");
  await settle();
  assert.deepEqual(pendingFor(t, [...before, me("Use the staging cluster.", now + 800)], [], "running", false, now + 1_000), []);
  forget(t);
});

test("a steer the node holds for the action in progress stays drawn while the turn runs, past every timeout", async () => {
  const t = "t-held";
  const now = Date.now();
  steeredNow(t, "And check the logs.", []);
  await settle();
  pendingFor(t, [], [], "running", false, now);
  for (const later of [SETTLE_MS + 1, 60_000, 121_000, 600_000]) {
    const drawn = pendingFor(t, [], [], "running", false, now + later);
    assert.deepEqual(drawn.map((x) => x.text), ["And check the logs."], `still drawn ${later} ms on`);
  }
  // The turn took it at last.
  const drawn = pendingFor(t, [me("And check the logs.", now + 600_500)], [], "running", false, now + 601_000);
  assert.deepEqual(drawn, []);
  await settle();
  forget(t);
});

test("a steer is never taken for a queued message of the same words, nor hides one from the queue", async () => {
  const t = "t-steer-queue";
  const now = Date.now();
  steeredNow(t, "ship it", []);
  await settle();
  const queued = [q("q7", "ship it")];
  const drawn = pendingFor(t, [], queued, "running", false, now);
  assert.deepEqual(drawn.map((x) => [x.text, x.qid]), [["ship it", undefined]], "no queue id taken");
  assert.equal(drawnAsSent(drawn, queued[0]), false, "the queued one is still the queue's to show");
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
});

test("a steer refused as a conflict: the same bubble stands for the message, or goes when the message waits", async () => {
  const t = "t-fallback";
  const now = Date.now();
  // A turn takes the message at once: one bubble, now a message's.
  const a = steeredNow(t, "retry with the new role", []);
  await settle();
  pendingFor(t, [], [], "running", false, now);
  steerResent(a, true);
  await settle();
  let drawn = pendingFor(t, [], [q("q8", "retry with the new role")], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid]), [[a, false, "q8"]], "one bubble, matched to its place in the queue");
  assert.equal(drawnAsSent(drawn, q("q8", "retry with the new role")), true, "not also drawn as queued");
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
  // It waits in the queue (the turn waits for a slot): the bubble goes, so the queue alone shows it.
  const b = steeredNow(t, "after the slot frees", []);
  await settle();
  steerResent(b, false);
  await settle();
  drawn = pendingFor(t, [], [q("q9", "after the slot frees")], "queued", false, now + 200);
  assert.deepEqual(drawn, []);
  forget(t);
});

test("a steer refused for any other reason is taken back: nothing is left drawn", async () => {
  const t = "t-refused";
  const now = Date.now();
  const id = steeredNow(t, "tag five roles", []);
  await settle();
  assert.equal(pendingFor(t, [], [], "running", false, now).length, 1);
  unsent(id);
  await settle();
  assert.deepEqual(pendingFor(t, [], [], "running", false, now + 50), []);
  forget(t);
});

test("a message queued from here keeps its place when the hub's row gives it the hub's id: never drawn as handed", async () => {
  const t = "t-swap";
  const now = Date.now();
  // Queued while a turn runs: the device's own copy first, then the hub's, the same words under another id.
  predictedHere("local-1");
  assert.deepEqual(pendingFor(t, [], [q("local-1", "time the cold start")], "running", false, now), []);
  assert.deepEqual(pendingFor(t, [], [q("srv-1", "time the cold start")], "running", false, now + 300), [], "not handed to a turn");
  await settle();
  assert.deepEqual(pendingFor(t, [], [q("srv-1", "time the cold start")], "running", false, now + 600), [], "nor drawn on the next look");
  // Then a turn really takes it: drawn as sent until its copy comes.
  assert.deepEqual(pendingFor(t, [], [], "running", false, now + 900).map((x) => x.qid), ["srv-1"]);
  await settle();
  forget(t);
  for (const x of pendingFor(t, [], [], "running", false, now + 1_000)) unsent(x.id);
  await settle();

  // Sent while no turn runs: drawn as sent, and its place in the queue followed to the hub's id.
  const u = "t-swap-sent";
  predictedHere("local-2");
  sentNow(u, "plan the launch", []);
  await settle();
  let drawn = pendingFor(u, [], [q("local-2", "plan the launch")], "warm", true, now);
  assert.equal(drawn[0]?.qid, "local-2");
  drawn = pendingFor(u, [], [q("srv-2", "plan the launch")], "warm", true, now + 300);
  assert.deepEqual(drawn.map((x) => [x.text, x.qid]), [["plan the launch", "srv-2"]]);
  assert.equal(drawnAsSent(drawn, q("srv-2", "plan the launch")), true, "not also shown as queued");
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(u);

  // The hub's copy comes while the device's own is still there, then the device's goes: still the one message, waiting.
  const v = "t-swap-overlap";
  predictedHere("local-3");
  assert.deepEqual(pendingFor(v, [], [q("local-3", "use staging")], "running", false, now), []);
  assert.deepEqual(pendingFor(v, [], [q("local-3", "use staging"), q("srv-3", "use staging")], "running", false, now + 100), []);
  assert.deepEqual(pendingFor(v, [], [q("srv-3", "use staging")], "running", false, now + 200), [], "not handed to a turn");
  await settle();
  assert.deepEqual(pendingFor(v, [], [q("srv-3", "use staging")], "running", false, now + 300), []);
  forget(v);
});

// Review 1 (Step 4): copies matched by where the transcript stood, ids swapped only for messages queued from here.
const at = (seq, text) => ({ kind: "me", key: `m${seq}`, text, at: Date.now(), from: null, mentions: [] });
const ag = (seq) => ({ kind: "ag", key: `t${seq}`, blocks: [], at: Date.now(), end: Date.now(), live: true, harness: null, model: null, how: null });

test("a steer's copy is the first message of its words after it was drawn, whatever the window drops or loads", async () => {
  const t = "t-window";
  const now = Date.now();
  steeredNow(t, "continue", []);
  await settle();
  // An older "continue" is in the window when it is drawn.
  assert.equal(pendingFor(t, [at(10, "continue"), ag(11)], [], "running", false, now).length, 1);
  // The window slides past the older one before the copy comes: still drawn, then its copy clears it.
  assert.equal(pendingFor(t, [ag(11), ag(14)], [], "running", false, now + 100).length, 1, "kept while no copy");
  assert.deepEqual(pendingFor(t, [ag(11), ag(14), at(15, "continue")], [], "running", false, now + 200), [], "its copy clears it");
  await settle();
  forget(t);

  // Older messages read in above (more): one of the same words is never its copy.
  const u = "t-more";
  steeredNow(u, "go on", []);
  await settle();
  assert.equal(pendingFor(u, [ag(50), ag(51)], [], "running", false, now).length, 1);
  assert.equal(pendingFor(u, [at(5, "go on"), ag(6), ag(50), ag(51)], [], "running", false, now + 100).length, 1, "an older one read in is not its copy");
  assert.deepEqual(pendingFor(u, [at(5, "go on"), ag(6), ag(50), ag(51), at(52, "go on")], [], "running", false, now + 200), []);
  await settle();
  forget(u);
});

test("two steers of the same words each wait for their own copy", async () => {
  const t = "t-twice";
  const now = Date.now();
  steeredNow(t, "yes", []);
  steeredNow(t, "yes", []);
  await settle();
  assert.equal(pendingFor(t, [ag(1)], [], "running", false, now).length, 2);
  // The first copy: one goes, the other stays, on this look and the next.
  assert.equal(pendingFor(t, [ag(1), at(2, "yes")], [], "running", false, now + 100).length, 1);
  await settle();
  assert.equal(pendingFor(t, [ag(1), at(2, "yes")], [], "running", false, now + 200).length, 1, "the first copy is not taken twice");
  // The second copy.
  assert.deepEqual(pendingFor(t, [ag(1), at(2, "yes"), at(3, "yes")], [], "running", false, now + 300), []);
  await settle();
  assert.deepEqual(pendingFor(t, [ag(1), at(2, "yes"), at(3, "yes")], [], "running", false, now + 400), []);
  forget(t);
});

test("two queued messages of the same words: the one handed to a turn is drawn as sent, the one waiting stays queued", async () => {
  const t = "t-same-words";
  const now = Date.now();
  // Both the hub's (sent from elsewhere, or confirmed long ago): neither was queued from here just now.
  assert.deepEqual(pendingFor(t, [], [q("h1", "ship it"), q("h2", "ship it")], "running", false, now), []);
  const drawn = pendingFor(t, [], [q("h2", "ship it")], "running", false, now + 100);
  assert.deepEqual(drawn.map((x) => x.qid), ["h1"], "the handed one is drawn");
  assert.equal(drawnAsSent(drawn, q("h2", "ship it")), false, "the waiting one is still the queue's to show");
  await settle();
  for (const x of pendingFor(t, [], [q("h2", "ship it")], "running", false, now + 200)) unsent(x.id);
  await settle();
  forget(t);
});

test("a queued message cancelled and the same words queued again in one update: neither is drawn as handed", async () => {
  const t = "t-requeue";
  const now = Date.now();
  assert.deepEqual(pendingFor(t, [], [q("h3", "retry it")], "running", false, now), []);
  droppedHere("h3");
  predictedHere("local-4");
  assert.deepEqual(pendingFor(t, [], [q("local-4", "retry it")], "running", false, now + 100), []);
  assert.deepEqual(pendingFor(t, [], [q("h4", "retry it")], "running", false, now + 200), [], "the hub's copy of the new one: the same message");
  await settle();
  assert.deepEqual(pendingFor(t, [], [q("h4", "retry it")], "running", false, now + 300), []);
  forget(t);
});

test("a refused Queue draws nothing as sent", async () => {
  const t = "t-refused-queue";
  const now = Date.now();
  predictedHere("local-5");
  assert.deepEqual(pendingFor(t, [], [q("local-5", "tag five roles")], "running", false, now), []);
  // Refused: the composer says so, and the sync layer takes its copy back out of the queue.
  droppedHere("local-5");
  assert.deepEqual(pendingFor(t, [], [], "running", false, now + 100), [], "not handed to a turn");
  await settle();
  assert.deepEqual(pendingFor(t, [], [], "running", false, now + 200), []);
  forget(t);

  // The sync layer takes its copy back before the composer hears the refusal: drawn for that moment, then gone.
  const u = "t-refused-late";
  predictedHere("local-6");
  assert.deepEqual(pendingFor(u, [], [q("local-6", "too long")], "running", false, now), []);
  pendingFor(u, [], [], "running", false, now + 100);
  await settle();
  droppedHere("local-6");
  await settle();
  assert.deepEqual(pendingFor(u, [], [], "running", false, now + 200), [], "taken back once refused");
  forget(u);
});

// Review 2 (Step 4b).

test("the first message of a new thread: one bubble from Send to its copy, never listed as queued as well", async () => {
  const t = "t-new-thread";
  const now = Date.now();
  // deliver(): drawn as sent at once, and its command's id registered.
  sentNow(t, "plan my week", []);
  predictedHere("cmd-new-1");
  await settle();
  const counts = [];
  const look = async (turns, queued, state, takes, at) => {
    const d = pendingFor(t, turns, queued, state, takes, at);
    await settle();
    const again = pendingFor(t, turns, queued, state, takes, at + 1);
    counts.push(d.length, again.length);
    return again;
  };
  // The device's copy of it in the queue, then the hub's row under the hub's id while the turn starts.
  let d = await look([], [q("cmd-new-1", "plan my week", now)], "asleep", true, now);
  assert.equal(d.length, 1);
  assert.equal(drawnAsSent(d, q("cmd-new-1", "plan my week")), true, "not listed as queued");
  d = await look([], [q("01HUBNEW1", "plan my week", now)], "asleep", true, now + 100);
  assert.deepEqual(d.map((x) => x.qid), ["01HUBNEW1"], "followed to the hub's id");
  assert.equal(drawnAsSent(d, q("01HUBNEW1", "plan my week")), true, "still not listed as queued during the hop");
  // The turn takes it (the queue empties), then its copy comes.
  d = await look([], [], "running", false, now + 200);
  assert.equal(d.length, 1, "not drawn as handed as well");
  d = await look([at(3, "plan my week")], [], "running", false, now + 300);
  assert.deepEqual(d, [], "its copy took its place");
  assert.ok(counts.every((c) => c <= 1), `never two: ${counts}`);
  forget(t);
});

test("a queued message stays listed when a steer of the same words lands, and after", async () => {
  const t = "t-ahead-steer";
  const now = Date.now();
  const waiting = [q("h5", "continue", now)];
  assert.deepEqual(pendingFor(t, [ag(1)], waiting, "running", false, now), []);
  steeredNow(t, "continue", []);
  await settle();
  assert.equal(pendingFor(t, [ag(1)], waiting, "running", false, now + 100).length, 1, "the steer is drawn");
  // The steer's copy lands while the same words wait at the head of the queue.
  const turns = [ag(1), { ...at(2, "continue"), at: now + 200 }];
  assert.equal(aheadOfQueue(t, turns, waiting, now + 250), null, "the steer's copy is the steer's, before it is matched");
  assert.deepEqual(pendingFor(t, turns, waiting, "running", false, now + 300), [], "the steer goes under its copy");
  await settle();
  assert.equal(aheadOfQueue(t, turns, waiting, now + 400), null, "still listed once the steer has gone");
  assert.equal(aheadOfQueue(t, turns, waiting, now + 5_000), null, "and after the beat has passed");
  forget(t);
});

test("the head of the queue whose own copy lands a beat before the queue updates is not listed twice, for a beat", () => {
  const t = "t-ahead-lag";
  const now = Date.now();
  const queued = [q("h6", "then deploy", now)];
  assert.equal(aheadOfQueue(t, [ag(8)], queued, now), null);
  const turns = [ag(8), { ...at(9, "then deploy"), at: now + 100 }];
  assert.equal(aheadOfQueue(t, turns, queued, now + 150), "h6", "the transcript has it: the tray does not list it as well");
  assert.equal(aheadOfQueue(t, turns, queued, now + 2_000), "h6");
  assert.equal(aheadOfQueue(t, turns, queued, now + 3_500), null, "a queue still listing it after the beat: listed again");
  // Only the head: the hub hands a turn the head of the queue alone.
  const u = "t-ahead-second";
  const two = [q("h7", "something else", now), q("h8", "then deploy", now)];
  assert.equal(aheadOfQueue(u, [ag(8)], two, now), null);
  assert.equal(aheadOfQueue(u, turns, two, now + 150), null, "a message behind the head was never handed to a turn");
  // An older message of the same words is not its copy.
  const v = "t-ahead-old";
  assert.equal(aheadOfQueue(v, [{ ...at(3, "then deploy"), at: now - 60_000 }], queued, now), null);
  forget(t);
  forget(u);
  forget(v);
});

test("a message's own bubble taking its copy never leaves it drawn as handed as well", async () => {
  const t = "t-own-copy";
  const now = Date.now();
  // Sent from somewhere that did not say its command's id (the id swap is not followed): drawn as sent at once.
  sentNow(t, "run the checks", []);
  await settle();
  pendingFor(t, [ag(20)], [q("cmd-x", "run the checks", now)], "asleep", true, now);
  pendingFor(t, [ag(20)], [q("hub-x", "run the checks", now)], "asleep", true, now + 100);
  // The turn takes it and its copy comes in the same look: the bubble takes the copy, and nothing is drawn as handed.
  const d = pendingFor(t, [ag(20), { ...at(21, "run the checks"), at: now + 200 }], [], "running", false, now + 200);
  assert.deepEqual(d.map((x) => x.id), [], J(d));
  await settle();
  assert.deepEqual(pendingFor(t, [ag(20), { ...at(21, "run the checks"), at: now + 200 }], [], "running", false, now + 300), [], "none on the next look either");
  forget(t);
});

test("a turn's part after a steer (s<seq>) is read for where the transcript stands, like the message it follows", async () => {
  const t = "t-steer-part";
  const now = Date.now();
  const part = (seq) => ({ ...ag(seq), key: `s${seq}` });
  const turns = [at(2, "go"), ag(1), at(5, "also X"), part(5)];
  steeredNow(t, "and Y", []);
  await settle();
  const [d] = pendingFor(t, turns, [], "running", false, now);
  assert.equal(d.text, "and Y");
  assert.equal(d.since, 5, J(d));
  assert.equal(d.seenKeys, undefined, "no turn of the transcript is taken for one with no seq");
  // Its copy comes after the part: taken, and no longer drawn.
  assert.deepEqual(pendingFor(t, [...turns, at(7, "and Y"), part(7)], [], "running", false, now + 100), []);
  forget(t);
});

// Wave I follow-up: the sync layer marks the device's own queued copies (`local`, `cmd`), and the hub's entry names its
// command while the answer is on its way. Each case loads the module afresh: a page just loaded, nothing said to it.
const fresh = () => load("thread/pending");
const mine = (id, text, at = Date.now()) => ({ id, text, at, mentions: [], local: true, cmd: id });
/** What the tray lists: the queue less what the thread draws as sent, and the head whose copy is a beat ahead. */
const tray = (p, t, turns, queued, drawn, now) => {
  const ahead = p.aheadOfQueue(t, turns, queued, now);
  return queued.filter((x) => !p.drawnAsSent(drawn, x) && String(x.id) !== ahead).map((x) => x.id);
};

test("after a reload, a message queued offline keeps its place when the hub's row gives it the hub's id: never drawn as handed", async () => {
  const p = await fresh();
  const t = "t-reload";
  const now = Date.now();
  // Read back from the kept outbox: the device's copy, marked; no caller has said its id on this page.
  assert.deepEqual(p.pendingFor(t, [], [mine("cmd-r1", "use staging")], "running", false, now), []);
  // The line is back and the hub's row has it, the answer already in: the hub's entry as it is.
  assert.deepEqual(p.pendingFor(t, [], [q("01HUBR1", "use staging")], "running", false, now + 100), [], "not handed to a turn");
  await settle();
  assert.deepEqual(p.pendingFor(t, [], [q("01HUBR1", "use staging")], "running", false, now + 200), []);
  // Then a turn takes it: drawn as sent until its copy comes.
  assert.deepEqual(p.pendingFor(t, [], [], "running", false, now + 300).map((x) => x.qid), ["01HUBR1"]);
  p.forget(t);
});

test("the hub's entry naming its command is that command's message, never another's of the same words", async () => {
  const p = await fresh();
  const t = "t-cmd";
  const now = Date.now();
  // Two of the same words queued from here.
  assert.deepEqual(p.pendingFor(t, [], [mine("cmd-a", "continue"), mine("cmd-b", "continue")], "running", false, now), []);
  // In one update the hub refuses the first and has the second, and says so: the hub's entry is the second's.
  let d = p.pendingFor(t, [], [{ ...q("01HB", "continue"), cmd: "cmd-b" }], "running", false, now + 100);
  assert.deepEqual(d.map((x) => x.qid), ["cmd-a"], "only the one that left is drawn, for the moment its refusal is on the way");
  await settle();
  // The refusal: taken back, and the second still waiting.
  p.droppedHere("cmd-a");
  await settle();
  assert.deepEqual(p.pendingFor(t, [], [{ ...q("01HB", "continue"), cmd: "cmd-b" }], "running", false, now + 200), []);
  // The second's answer: the hub's entry as it is, still the same message, waiting.
  assert.deepEqual(p.pendingFor(t, [], [q("01HB", "continue")], "running", false, now + 300), []);
  await settle();
  // Handed to a turn: drawn under the hub's id.
  d = p.pendingFor(t, [], [], "running", false, now + 400);
  assert.deepEqual(d.map((x) => x.qid), ["01HB"]);
  p.forget(t);
});

test("Queue while a turn runs: the tray lists the message once through the whole id swap, and nothing is drawn as sent", async () => {
  const p = await fresh();
  const t = "t-tray-once";
  const now = Date.now();
  const turns = [ag(1)];
  const looks = [
    [mine("cmd-q1", "then deploy")], // drawn ahead of the hub
    [{ ...q("01HQ1", "then deploy"), cmd: "cmd-q1" }], // the hub's batch first, its answer on the way
    [q("01HQ1", "then deploy")], // answered
  ];
  let clock = now;
  for (const queued of looks) {
    for (let again = 0; again < 2; again++) {
      const d = p.pendingFor(t, turns, queued, "running", false, (clock += 50));
      await settle();
      assert.deepEqual(d, [], "nothing drawn as sent");
      assert.equal(tray(p, t, turns, queued, d, clock).length, 1, `listed once: ${J(queued)}`);
    }
  }
  p.forget(t);
});

test("the first message of a new thread, its hub entry naming the command: one bubble, never listed as queued", async () => {
  const p = await fresh();
  const t = "t-new-cmd";
  const now = Date.now();
  // No caller said the command's id: the queue's marks are enough.
  p.sentNow(t, "plan my week", []);
  await settle();
  const looks = [
    [[mine("cmd-n1", "plan my week", now)], "asleep", true],
    [[{ ...q("01HN1", "plan my week", now), cmd: "cmd-n1" }], "asleep", true],
    [[q("01HN1", "plan my week", now)], "asleep", true],
    [[], "running", false],
  ];
  let clock = now;
  for (const [queued, state, takes] of looks) {
    for (let again = 0; again < 2; again++) {
      const d = p.pendingFor(t, [], queued, state, takes, (clock += 50));
      await settle();
      assert.equal(d.length, 1, `one bubble: ${J(d)}`);
      assert.equal(tray(p, t, [], queued, d, clock).length, 0, "never listed as queued as well");
    }
  }
  assert.deepEqual(p.pendingFor(t, [at(3, "plan my week")], [], "running", false, clock + 50), [], "its copy took its place");
  p.forget(t);
});

test("the head of the queue is not hidden by a copy a bubble took for another queued message", async () => {
  const p = await fresh();
  const t = "t-ahead-claimed";
  const now = Date.now();
  // Two of the same words; the first is handed to a turn and drawn as sent.
  p.pendingFor(t, [ag(1)], [q("01S1", "ship it", now), q("01S2", "ship it", now)], "running", false, now);
  const d = p.pendingFor(t, [ag(1)], [q("01S2", "ship it", now)], "running", false, now + 100);
  assert.deepEqual(d.map((x) => x.qid), ["01S1"]);
  await settle();
  // Its copy lands: the first's bubble takes it, and the second, now the head, stays listed.
  const turns = [ag(1), { ...at(2, "ship it"), at: now + 200 }];
  assert.equal(p.aheadOfQueue(t, turns, [q("01S2", "ship it", now)], now + 210), null, "the copy is the handed one's, while its bubble is drawn");
  assert.deepEqual(p.pendingFor(t, turns, [q("01S2", "ship it", now)], "running", false, now + 250), []);
  await settle();
  assert.equal(p.aheadOfQueue(t, turns, [q("01S2", "ship it", now)], now + 300), null, "and once it has gone");
  p.forget(t);

  // The head's own copy, taken by the bubble that followed it to the hub's id, still hides it for the beat.
  const u = "t-ahead-own";
  p.sentNow(u, "then deploy", []);
  await settle();
  p.pendingFor(u, [ag(5)], [mine("cmd-o1", "then deploy", now)], "asleep", true, now);
  p.pendingFor(u, [ag(5)], [q("01O1", "then deploy", now)], "asleep", true, now + 100);
  const own = [ag(5), { ...at(6, "then deploy"), at: now + 200 }];
  assert.deepEqual(p.pendingFor(u, own, [q("01O1", "then deploy", now)], "running", false, now + 200), []);
  await settle();
  assert.equal(p.aheadOfQueue(u, own, [q("01O1", "then deploy", now)], now + 250), "01O1", "not listed beside its copy");
  p.forget(u);
});

test("the drawing is woken at the soonest moment asked for: a later ask never puts it off", async () => {
  const p = await fresh();
  assert.equal(p.wakeDue(), Infinity, "nothing asked yet");
  const t = "t-wake";
  const now = Date.now();
  // Handed to a turn: given up on after 120 s with no copy.
  p.pendingFor(t, [ag(1)], [q("01W1", "go on", now)], "running", false, now);
  p.pendingFor(t, [ag(1)], [], "running", false, now);
  await settle();
  p.pendingFor(t, [ag(1)], [], "running", false, now);
  const late = p.wakeDue() - Date.now();
  assert.ok(late > 110_000 && late <= 120_010, `about 120 s: ${late}`);
  // The head of another thread's queue whose copy is a beat ahead: listed again after 3 s.
  const u = "t-wake-ahead";
  p.aheadOfQueue(u, [ag(1)], [q("01W2", "then deploy", now)], now);
  assert.equal(p.aheadOfQueue(u, [ag(1), { ...at(2, "then deploy"), at: now }], [q("01W2", "then deploy", now)], now), "01W2");
  const soon = p.wakeDue() - Date.now();
  assert.ok(soon > 2_900 && soon <= 3_010, `about 3 s: ${soon}`);
  // A later ask leaves the sooner one.
  p.pendingFor(t, [ag(1)], [], "running", false, Date.now());
  assert.equal(p.wakeDue() - Date.now() <= 3_010, true, "still the 3 s one");
  p.forget(t);
  p.forget(u);
});

test("the ids kept are the newest 500: the oldest is let go, and one said again is newest", async () => {
  const p = await fresh();
  const now = Date.now();
  for (let i = 0; i <= 500; i++) p.predictedHere(`cmd-k${i}`);
  // cmd-k0 is no longer known as one queued from here: its id leaving the queue reads as a hand-off.
  const t = "t-kept-old";
  p.pendingFor(t, [], [q("cmd-k0", "old one")], "running", false, now);
  assert.deepEqual(p.pendingFor(t, [], [q("01K0", "old one")], "running", false, now + 100).map((x) => x.qid), ["cmd-k0"]);
  await settle();
  p.forget(t);
  // The newest is still known: its swap is followed.
  const u = "t-kept-new";
  p.pendingFor(u, [], [q("cmd-k500", "new one")], "running", false, now);
  assert.deepEqual(p.pendingFor(u, [], [q("01K500", "new one")], "running", false, now + 100), []);
  p.forget(u);
  // Said again, cmd-k1 moves to the newest end and outlives 499 more.
  p.predictedHere("cmd-k1");
  for (let i = 501; i < 1000; i++) p.predictedHere(`cmd-k${i}`);
  const v = "t-kept-again";
  p.pendingFor(v, [], [q("cmd-k1", "said again")], "running", false, now);
  assert.deepEqual(p.pendingFor(v, [], [q("01K1", "said again")], "running", false, now + 100), []);
  p.forget(v);
});

// Steers that disappeared (owner report): a thread drawn again (another thread or tab and back, a reload) reads its row
// and its transcript afresh, and for a beat has neither. A steer is never let go of nor matched in that beat.

test("a steer outlives the thread being drawn again long after it was sent, through the beat its row and window load", async () => {
  const t = "t-remount";
  const now = Date.now();
  steeredNow(t, "continue", []);
  await settle();
  // Drawn once while the turn runs, an older "continue" in the window.
  assert.equal(pendingFor(t, [at(10, "continue"), ag(11)], [], "running", false, now).length, 1);
  // Another thread opened, then this one again, well past the give-up time: no row yet, no window yet.
  forget(t);
  const later = now + 200_000;
  assert.equal(pendingFor(t, [], [], "", true, later, false).length, 1, "kept while the row and the window load");
  await settle();
  assert.equal(pendingFor(t, [], [], "running", false, later + 10, false).length, 1, "kept while the window loads");
  await settle();
  // The window is in: the older one of the same words is not its copy.
  assert.equal(pendingFor(t, [at(10, "continue"), ag(11)], [], "running", false, later + 20, true).length, 1, "the older one is not its copy");
  await settle();
  assert.deepEqual(pendingFor(t, [at(10, "continue"), ag(11), at(12, "continue")], [], "running", false, later + 30, true), [], "its copy clears it");
  await settle();
  forget(t);
});

test("a steer first drawn while the window loads is never matched to an older message of its words", async () => {
  const t = "t-loading";
  const now = Date.now();
  steeredNow(t, "go on", []);
  await settle();
  // Nothing of the transcript yet: not marked, not matched.
  assert.equal(pendingFor(t, [], [], "running", false, now, false).length, 1);
  await settle();
  // The window arrives with an older "go on": marked after it, so it stays.
  assert.equal(pendingFor(t, [at(5, "go on"), ag(6)], [], "running", false, now + 50, true).length, 1, "an older one is not its copy");
  await settle();
  assert.deepEqual(pendingFor(t, [at(5, "go on"), ag(6), at(7, "go on")], [], "running", false, now + 100, true), []);
  await settle();
  forget(t);
});

test("a steer is let go of once the thread is seen not running and no copy came, never before", async () => {
  const t = "t-given-up";
  const now = Date.now();
  steeredNow(t, "one more thing", []);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  assert.equal(pendingFor(t, [ag(1)], [], "", true, now + 130_000, true).length, 1, "the row not read yet");
  assert.equal(pendingFor(t, [ag(1)], [], "warm", true, now + 130_000, false).length, 1, "the window not read yet");
  assert.deepEqual(pendingFor(t, [ag(1)], [], "warm", true, now + 130_000, true), [], "seen not running, long after");
  await settle();
  forget(t);
});

test("a steer sent with what it carries is matched to its words with the list after them", async () => {
  const t = "t-attached";
  const now = Date.now();
  steeredNow(t, "look at this", [], true);
  await settle();
  assert.equal(pendingFor(t, [ag(1)], [], "running", false, now).length, 1);
  // Other words that begin the same are not its copy.
  assert.equal(pendingFor(t, [ag(1), at(2, "look at this too\n\nAttached:\n- x")], [], "running", false, now + 10).length, 1);
  await settle();
  const copy = at(3, 'look at this\n\nAttached:\n1. Comment on line 4: why\n\n```pill-attached\n{"v":1}\n```');
  assert.deepEqual(pendingFor(t, [ag(1), at(2, "look at this too\n\nAttached:\n- x"), copy], [], "running", false, now + 20), []);
  await settle();
  forget(t);

  // A plain steer is never matched so.
  const u = "t-plain";
  steeredNow(u, "look at this", []);
  await settle();
  pendingFor(u, [ag(1)], [], "running", false, now);
  assert.equal(pendingFor(u, [ag(1), at(2, "look at this\n\nAttached:\n- x")], [], "running", false, now + 10).length, 1);
  await settle();
  unsent(pendingFor(u, [ag(1)], [], "running", false, now + 20)[0].id);
  await settle();
  forget(u);
});

test("a steer sent with what it carries falls back to a message when no turn runs any more, as a plain one does", async () => {
  const p = await load("thread/pending");
  const conflict = { ok: false, rejected: { why: "conflict" } };
  const refused = { ok: false, rejected: { why: "invalid" }, reason: "too big" };
  const run = async (answers, attached = true) => {
    const t = `t-fallback-${Math.random()}`;
    const asked = [];
    const backs = [];
    const shown = attached ? p.steeredNow(t, "see this", [], true) : null;
    await settle();
    await p.steerAttached(
      async (steer) => {
        asked.push(steer);
        const a = answers.shift();
        if (a instanceof Error) throw a;
        return a;
      },
      shown,
      (a) => backs.push(a ?? "unreached"),
    );
    await settle();
    return { asked, backs, drawn: p.pendingFor(t, [], [], "running", false).length };
  };
  assert.deepEqual(await run([{ ok: true }]), { asked: [true], backs: [], drawn: 1 }, "given: the bubble stays for its copy");
  assert.deepEqual(await run([conflict, { ok: true }]), { asked: [true, false], backs: [], drawn: 0 }, "sent as a message instead");
  assert.deepEqual(await run([conflict, refused]), { asked: [true, false], backs: [refused], drawn: 0 }, "the message refused too: words back");
  assert.deepEqual(await run([refused]), { asked: [true], backs: [refused], drawn: 0 }, "any other refusal: words back, never resent");
  assert.deepEqual(await run([new Error("line down")]), { asked: [true], backs: ["unreached"], drawn: 0 });
  assert.deepEqual(await run([conflict, new Error("line down")]), { asked: [true, false], backs: ["unreached"], drawn: 0 });
  assert.deepEqual(await run([conflict, { ok: true }], false), { asked: [true, false], backs: [], drawn: 0 }, "with no bubble drawn");
});

test("a steer not in its transcript yet is drawn again after a reload, and forgotten once its copy comes", async () => {
  const kept = new Map();
  globalThis.sessionStorage = {
    getItem: (k) => (kept.has(k) ? kept.get(k) : null),
    setItem: (k, v) => void kept.set(k, String(v)),
    removeItem: (k) => void kept.delete(k),
  };
  try {
    const before = await load("thread/pending");
    const t = "t-reload";
    const now = Date.now();
    before.steeredNow(t, "deploy after the tests", [{ kind: "model", model: "Opus" }]);
    await settle();
    before.pendingFor(t, [at(20, "deploy after the tests"), ag(21)], [], "running", false, now);
    const saved = JSON.parse(kept.get("pill.pending-steers.v1"));
    assert.deepEqual(saved.map((x) => [x.thread, x.text, x.since]), [[t, "deploy after the tests", 21]], "kept with where the transcript stood");

    // The page is loaded again: a fresh copy of the module reads it back.
    const after = await load("thread/pending");
    let drawn = after.pendingFor(t, [], [], "", true, now + 1_000, false);
    assert.deepEqual(drawn.map((x) => [x.text, x.steer, x.mentions.length]), [["deploy after the tests", true, 1]]);
    drawn = after.pendingFor(t, [at(20, "deploy after the tests"), ag(21)], [], "running", false, now + 2_000, true);
    assert.equal(drawn.length, 1, "the older message of its words is still not its copy");
    // Its copy comes: drawn once, and no longer kept.
    drawn = after.pendingFor(t, [at(20, "deploy after the tests"), ag(21), at(22, "deploy after the tests")], [], "running", false, now + 3_000, true);
    assert.deepEqual(drawn, []);
    await settle();
    assert.equal(kept.has("pill.pending-steers.v1"), false, "nothing left to keep");
    after.forget(t);
    before.forget(t);

    // What was kept too long ago, or is not a steer's, is not drawn again.
    kept.set("pill.pending-steers.v1", JSON.stringify([{ thread: "t-old", text: "old", mentions: [], at: now - 7 * 60 * 60_000, since: 1 }, { thread: "t-bad" }]));
    const stale = await load("thread/pending");
    assert.deepEqual(stale.pendingFor("t-old", [], [], "", true, now, false), []);
    assert.deepEqual(stale.pendingFor("t-bad", [], [], "", true, now, false), []);
    // Storage that refuses: drawn as before, for as long as the page is.
    globalThis.sessionStorage = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("full");
      },
      removeItem: () => {},
    };
    const refused = await load("thread/pending");
    refused.steeredNow("t-denied", "still here", []);
    await settle();
    assert.equal(refused.pendingFor("t-denied", [], [], "running", false, now).length, 1);
    refused.forget("t-denied");
  } finally {
    delete globalThis.sessionStorage;
  }
});

test("a steer kept through a reload stays drawn when the hub answers, with nothing newer, before the device's own pieces are read", async () => {
  const kept = new Map();
  globalThis.sessionStorage = {
    getItem: (k) => (kept.has(k) ? kept.get(k) : null),
    setItem: (k, v) => void kept.set(k, String(v)),
    removeItem: (k) => void kept.delete(k),
  };
  // The real engine over a device whose read of the thread is held, and a hub the test plays (its messages not deflated).
  const { Engine } = await load("../../sync/src/engine", { fflate: "const Inflate = class {};" });
  let line;
  class Hub {
    static OPEN = 1;
    readyState = 0;
    bufferedAmount = 0;
    sent = 0;
    constructor() {
      line = this;
      setTimeout(() => ((this.readyState = 1), this.onopen?.({ type: "open" })), 0);
    }
    send() {
      this.sent++;
    }
    close(code = 1000, reason = "") {
      this.readyState = 3;
      setTimeout(() => this.onclose?.({ type: "close", code, reason }), 0);
    }
    hub(frame) {
      this.onmessage?.({ data: new Uint8Array([1, 0, ...new TextEncoder().encode(J(frame))]).buffer });
    }
  }
  const until = async (ok, what) => {
    for (let i = 0; i < 400 && !ok(); i++) await new Promise((r) => setTimeout(r, 5));
    assert.ok(ok(), what);
  };
  const t = "thr_03100000000000000000000000";
  const words = "deploy after the tests";
  let engine;
  let release;
  try {
    const now = Date.now();
    const before = await load("thread/pending");
    before.steeredNow(t, words, []);
    await settle();
    before.pendingFor(t, [at(20, "first"), ag(21)], [], "running", false, now);
    assert.equal(JSON.parse(kept.get("pill.pending-steers.v1"))[0].since, 21);

    // The page is loaded again. The thread went on to 40 before it was, and the device holds it all.
    const after = await load("thread/pending");
    const piece = (seq) => ({ seq, at: seq, block: seq, entry: { kind: "note", text: `p${seq}` } });
    const reading = new Promise((r) => (release = r));
    const nothing = async () => {};
    const disk = {
      loadFirst: async () => ({ member: "mem_1", have: { core: 5, open: 5, threads: 5 }, tails: { [t]: 40 }, rows: [], outbox: [], deltas: new Map(), slim: [] }),
      loadRest: async () => ({ rows: [], deltas: new Map() }),
      loadRuns: async () => (await reading, [{ thread: t, after: 0, last: 40, pieces: Array.from({ length: 40 }, (_, i) => piece(i + 1)), bytes: 2_000, live: false, touched: 1 }]),
      loadOutbox: async () => [],
      ...Object.fromEntries(["saveRoute", "save", "putCommand", "dropCommand", "replaceOutbox", "clear"].map((k) => [k, nothing])),
      close() {},
    };
    const windows = [];
    const post = (m) => m.op === "values" && windows.push(...m.values.filter((v) => v.sub === 7).map((v) => v.value));
    engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, post, socket: Hub, locks: null, waitFirst: 10_000, saveEvery: 600_000, checkpointAfter: 600_000, slowRead: 100 });
    await engine.start();
    await until(() => line?.sent > 0, "the hello");
    line.hub({ t: "welcome", member: "mem_1", rev: 5, version: 1, features: ["catch_up_parts"], hub_key: "hpk_0123456789abcdef0123", device: "dev_1" });
    engine.handle({ op: "sub", sub: 7, what: { thread: t } });
    // As the pane draws it (Thread.tsx `sentAhead`), at every window it is given and before the first.
    let looked = 0;
    const look = () => {
      for (const w of [undefined, ...windows].slice(looked ? looked + 1 : 0)) {
        looked = w ? looked + 1 : looked;
        const turns = w?.pieces.length ? [at(20, "first"), ag(w.last)] : [];
        const drawn = after.pendingFor(t, turns, [], "running", false, now + 1_000, after.transcriptRead(w, turns.length), w?.after ?? 0);
        assert.deepEqual(drawn.map((x) => x.text), [words], `drawn over ${J(w && { ...w, pieces: w.pieces.length })}`);
      }
    };
    look();
    line.hub({ t: "pieces", thread: t, after: 40, pieces: [], live: true });
    await until(() => engine.threads.run(t), "the hub's answer taken");
    await new Promise((r) => setTimeout(r, 20));
    look();
    // The device is slow to answer: the window says that it loads.
    await until(() => windows.length > 0, "said to load");
    assert.deepEqual([windows.at(-1).loading, windows.at(-1).pieces.length], [true, 0]);
    look();
    release();
    await until(() => windows.at(-1)?.pieces.length === 40, "drawn from the device");
    look();
    await settle();
    assert.equal(JSON.parse(kept.get("pill.pending-steers.v1") ?? "[]").length, 1, "still kept for the next reload");
    after.forget(t);
    before.forget(t);
  } finally {
    release?.();
    engine?.stop();
    delete globalThis.sessionStorage;
  }
});

// Step 4 (Review 1, M2 and M3): a copy above the window, and a message handed over while the window loads.

test("a message whose copy is above the window is scrolled past: no longer drawn at the end, nor kept", async () => {
  const t = "t-scrolled";
  const now = Date.now();
  steeredNow(t, "keep going", []);
  await settle();
  assert.equal(pendingFor(t, [at(10, "older"), ag(11)], [], "running", false, now, true, 0).length, 1, "drawn where the transcript stood");
  // The window still reaches where it was drawn: kept.
  assert.equal(pendingFor(t, [ag(11), ag(40)], [], "running", false, now + 10, true, 11).length, 1);
  // The window now starts past it, its copy out of reach: let go, while the turn runs as well.
  assert.deepEqual(pendingFor(t, [ag(300)], [], "running", false, now + 20, true, 250), []);
  await settle();
  assert.deepEqual(pendingFor(t, [ag(300)], [], "running", false, now + 30, true, 0), [], "gone for good");
  // Not while the window is still being read.
  steeredNow(t, "and this", []);
  await settle();
  pendingFor(t, [ag(300)], [], "running", false, now + 40, true, 250);
  assert.equal(pendingFor(t, [], [], "running", false, now + 50, false, 400).length, 1, "kept while the window loads");
  await settle();
  forget(t);

  // First drawn with nothing of the window in it but where it starts: marked there, never before it.
  const u = "t-empty-window";
  steeredNow(u, "hello", []);
  await settle();
  assert.equal(pendingFor(u, [], [], "running", false, now, true, 250).length, 1);
  assert.equal(pendingFor(u, [], [], "running", false, now + 10, true, 250).length, 1, "not scrolled past");
  assert.deepEqual(pendingFor(u, [at(251, "hello")], [], "running", false, now + 20, true, 250), [], "its copy, just after it");
  await settle();
  forget(u);
});

test("a queued message handed to a turn while the window loads is never matched to an older one of its words", async () => {
  const t = "t-handed-loading";
  const now = Date.now();
  const window = [at(10, "ship it"), ag(11)];
  pendingFor(t, window, [q("q9", "ship it")], "running", false, now, true);
  // Handed to the turn while the window is being read again.
  const drawn = pendingFor(t, [], [], "running", false, now + 100, false);
  assert.deepEqual(drawn.map((x) => [x.id, x.since]), [["qq9", -1]], "not marked yet");
  await settle();
  assert.equal(pendingFor(t, window, [], "running", false, now + 200, true).length, 1, "the older one is not its copy");
  await settle();
  assert.deepEqual(pendingFor(t, [...window, at(12, "ship it")], [], "running", false, now + 300, true), []);
  await settle();
  forget(t);
});

// The hand-off: a stopped or brand-new thread's turn starts (running) at once, but the node takes the message it took
// only seconds later (a stopped harness waking), and until then the hub's queue still holds it as the turn's
// (`turn_message`). It is drawn as sent all the while, never listed as queued, however it was sent.
const members = (id, text, at = Date.now()) => ({ ...q(id, text, at), by: { kind: "member", member: "mem_1" } });

test("the message a running turn took is drawn as sent while the node takes it, however it was sent", async () => {
  const t = "t-handoff-carried";
  const now = Date.now();
  // Sent with what it carries (or from another device): no bubble of its own, the queue's own message drawn as sent
  // while no turn runs.
  const carried = members("h1", "look at this\n\nAttached:\n- a thread");
  let drawn = pendingFor(t, [ag(5)], [carried], "warm", true, now, true);
  assert.equal(drawnAsSent(drawn, carried), true, "warm: drawn as sent");
  // Its turn starts; the node has not taken it yet.
  drawn = pendingFor(t, [ag(5)], [carried], "running", false, now + 50, true, 0, "h1");
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken]), [["qh1", "h1", true]], "drawn once, as the turn's");
  assert.equal(drawnAsSent(drawn, carried), true, "never listed as queued while the node takes it");
  // Still taking it seconds later, well past the settle time.
  drawn = pendingFor(t, [ag(5)], [carried], "running", false, now + SETTLE_MS + 4_000, true, 0, "h1");
  assert.equal(drawnAsSent(drawn, carried), true, "however long the node takes");
  // The node has it: out of the queue, drawn as sent until its copy comes.
  drawn = pendingFor(t, [ag(5)], [], "running", false, now + SETTLE_MS + 5_000, true);
  assert.deepEqual(drawn.map((x) => [x.id, x.taken]), [["qh1", true]], "the same bubble, handed on");
  await settle();
  assert.equal(pendingFor(t, [ag(5)], [], "running", false, now + SETTLE_MS + 5_500, true).length, 1);
  assert.deepEqual(pendingFor(t, [ag(5), at(6, carried.text)], [], "running", false, now + SETTLE_MS + 6_000, true), [], "its copy took its place");
  await settle();
  forget(t);
});

test("while a turn runs, only what its turn took is drawn as sent: what came after it is queued, and so is a hub's", async () => {
  const t = "t-handoff-behind";
  const now = Date.now();
  const first = members("h2", "first words");
  const later = members("h3", "said while it runs");
  pendingFor(t, [ag(5)], [first], "warm", true, now, true);
  const drawn = pendingFor(t, [ag(5)], [first, later], "running", false, now + 50, true, 0, "h2");
  assert.equal(drawnAsSent(drawn, first), true, "the turn's own");
  assert.equal(drawnAsSent(drawn, later), false, "one sent while it runs waits in the queue, with Send now");
  assert.equal(drawn.length, 1);
  // A turn's message that is no member's (another thread's) is never drawn as the member's own.
  const u = "t-handoff-peer";
  const peer = { ...q("h4", "a peer asks"), by: { kind: "thread", thread: "thr_peer" } };
  assert.deepEqual(pendingFor(u, [ag(5)], [peer], "running", false, now, true, 0, "h4"), []);
  // Nor while the turn is not running (it waits for room): the queue shows it once no turn takes it in time.
  const v = "t-handoff-waits";
  const waits = members("h5", "waits for room");
  assert.deepEqual(pendingFor(v, [ag(5)], [waits], "queued", false, now, true, 0, "h5"), []);
  await settle();
  forget(t);
  forget(u);
  forget(v);
});

test("a bubble sent from here stands for the turn's message even where its queued id was never swapped", async () => {
  const t = "t-handoff-stale";
  sentNow(t, "plan the launch", []);
  await settle();
  const now = Date.now();
  // Matched to the device's own entry; the hub's then comes under its own id with nothing to swap it by (read afresh).
  pendingFor(t, [ag(5)], [{ ...members("cmd_1", "plan the launch"), local: true }], "warm", true, now, true);
  forget(t);
  const hub = members("h6", "plan the launch");
  const drawn = pendingFor(t, [ag(5)], [hub], "running", false, now + 50, true, 0, "h6");
  assert.deepEqual(drawn.map((x) => [x.id.startsWith("pnd"), x.qid, x.taken]), [[true, "h6", true]], "one bubble, now the turn's");
  assert.equal(drawnAsSent(drawn, hub), true, "not also listed as queued");
  await settle();
  forget(t);
});

test("the turn's message whose copy is in the transcript ahead of the queue: no bubble, and the strip does not list it", async () => {
  const t = "t-handoff-ahead";
  const now = Date.now();
  const took = members("e1", "plan the launch");
  const turns = [ag(5), at(6, took.text)];
  const drawn = pendingFor(t, turns, [took], "running", false, now, true, 0, "e1");
  assert.deepEqual(drawn, [], "its copy is drawn: never a bubble beside it");
  assert.equal(drawnAsSent(drawn, took), false);
  assert.equal(aheadOfQueue(t, turns, [took], now + 50), "e1", "the queue a beat behind: not listed as well");
  await settle();
  forget(t);
});

test("the turn's message while the window loads: drawn as sent, then gone once the window has its copy", async () => {
  const t = "t-handoff-loading";
  const now = Date.now();
  const took = members("g1", "plan the launch");
  let drawn = pendingFor(t, [], [took], "running", false, now, false, 0, "g1");
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken, x.since]), [["qg1", "g1", true, -1]], "drawn, not marked yet");
  assert.equal(drawnAsSent(drawn, took), true, "never listed as queued");
  drawn = pendingFor(t, [ag(5)], [took], "running", false, now + 100, true, 0, "g1");
  assert.deepEqual(drawn.map((x) => [x.id, x.taken]), [["qg1", true]], "still drawn once the window is read");
  assert.ok(drawn[0].since >= 0, "marked where the transcript stands");
  await settle();
  assert.deepEqual(pendingFor(t, [ag(5), at(6, took.text)], [], "running", false, now + 200, true), [], "its copy took its place");
  await settle();
  assert.deepEqual(pendingFor(t, [ag(5), at(6, took.text)], [], "running", false, now + 300, true), [], "and nothing is left");
  await settle();
  forget(t);
});

test("what a running turn takes: what the hub said it handed, else the head while the hub has not said", () => {
  const queued = [{ id: "h1" }, { id: "h2" }];
  assert.equal(turnTakes({ state: "running", turn_message: "h2", turn_unsaid: false, queued }), "h2", "said: what it handed");
  assert.equal(turnTakes({ state: "running", turn_message: "h0", queued }), "h0", "a carry-on in no queue");
  assert.equal(turnTakes({ state: "running", turn_message: null, turn_unsaid: true, queued }), "h1", "unsaid: the head it may be taking");
  assert.equal(turnTakes({ state: "running", turn_message: null, turn_unsaid: true, queued: [] }), null, "unsaid, nothing queued");
  assert.equal(turnTakes({ state: "running", turn_message: null, turn_unsaid: false, queued }), null, "the node has it: nothing queued is the turn's");
  assert.equal(turnTakes({ state: "warm", turn_message: "h1", turn_unsaid: true, queued }), null, "out of running: none");
  assert.equal(turnTakes(undefined), null);
});

test("a turn the hub carries on, its message not in the queue: nothing drawn, and the head of the queue stays listed", async () => {
  const t = "t-handoff-carry-on";
  const now = Date.now();
  const head = members("h1", "then deploy");
  const drawn = pendingFor(t, [ag(5)], [head], "running", false, now, true, 0, "h0");
  assert.deepEqual(drawn, [], "the turn's message is the node's already");
  assert.equal(drawnAsSent(drawn, head), false, "the head waits for a later turn, with Send now");
  assert.equal(aheadOfQueue(t, [ag(5)], [head], now + 50), null, "listed");
  await settle();
  forget(t);
});

// A steer that never reached its turn (it ended first, or its node could not take it) is put back in the queue by the
// hub under an id of its own (`folded-…`, or `failed-…` once a turn failed before its harness answered), in the words
// sent, and a later turn takes it. Drawn once all the while: its own bubble stands for the queued message, never beside
// the queue's bubble or its row in the strip, nor drawn again as handed once the node has it.

test("a steer put back in the queue: one bubble through the fold, the next turn's hand-off and its copy", async () => {
  const t = "t-folded";
  const now = Date.now();
  const id = steeredNow(t, "and check the logs", []);
  await settle();
  let drawn = pendingFor(t, [ag(5)], [], "running", false, now);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer]), [[id, true]]);
  // Its turn ended first: the hub puts it back, and the thread waits warm for a beat.
  const folded = members("folded-01K0", "and check the logs");
  drawn = pendingFor(t, [ag(5)], [folded], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid]), [[id, false, "folded-01K0"]], "the same bubble, now the queued message's");
  assert.equal(drawnAsSent(drawn, folded), true, "never listed in the strip as well");
  // The next turn takes it; the node has not yet.
  drawn = pendingFor(t, [ag(5)], [folded], "running", false, now + 200, true, 0, "folded-01K0");
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken]), [[id, "folded-01K0", true]], "drawn once, as the turn's");
  assert.equal(drawnAsSent(drawn, folded), true);
  drawn = pendingFor(t, [ag(5)], [folded], "running", false, now + SETTLE_MS + 4_000, true, 0, "folded-01K0");
  assert.deepEqual(drawn.map((x) => x.id), [id], "however long the node takes");
  // The node has it: out of the queue, never drawn again as handed.
  drawn = pendingFor(t, [ag(5)], [], "running", false, now + SETTLE_MS + 5_000, true);
  assert.deepEqual(drawn.map((x) => x.id), [id]);
  await settle();
  drawn = pendingFor(t, [ag(5)], [], "running", false, now + SETTLE_MS + 5_500, true);
  assert.deepEqual(drawn.map((x) => x.id), [id], "one bubble, not a second one handed");
  // Its copy comes: it takes the bubble's place, and nothing is left waiting for another.
  const turns = [ag(5), at(6, "and check the logs")];
  assert.deepEqual(pendingFor(t, turns, [], "running", false, now + SETTLE_MS + 6_000, true), []);
  await settle();
  assert.deepEqual(pendingFor(t, turns, [], "running", false, now + SETTLE_MS + 7_000, true), [], "and nothing is left");
  await settle();
  forget(t);
});

test("a steer put back while the turn still runs waits behind the turn's message: drawn once, and its copy ahead of the queue is not listed", async () => {
  const t = "t-folded-behind";
  const now = Date.now();
  const id = steeredNow(t, "then the docs", []);
  await settle();
  pendingFor(t, [ag(5)], [], "running", false, now);
  // Folded behind the message the running turn took.
  const took = members("h1", "ship the fix");
  const folded = members("folded-01K1", "then the docs");
  let drawn = pendingFor(t, [ag(5)], [took, folded], "running", false, now + 100, true, 0, "h1");
  // The bubbles drawn here come first and the turn's message last, as before put-backs were matched: the order is pinned,
  // not sorted away.
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken]), [[id, "folded-01K1", false], ["qh1", "h1", true]], "each drawn once, the steer's no turn's yet");
  assert.equal(drawnAsSent(drawn, folded), true, "the steer's not listed beside its bubble");
  // Both reach the transcript a beat before the queue lets go of the steer's.
  const turns = [ag(5), at(6, "ship the fix"), ag(7), at(8, "then the docs")];
  drawn = pendingFor(t, turns, [folded], "running", false, now + 200, true, 0, "folded-01K1");
  assert.deepEqual(drawn, [], "its copy is drawn: no bubble beside it");
  await settle();
  assert.equal(aheadOfQueue(t, turns, [folded], now + 250), "folded-01K1", "nor listed in the strip for the beat");
  await settle();
  forget(t);
});

test("a steer sent with what it carries, put back: its words with the list after them are its", async () => {
  const t = "t-folded-attached";
  const now = Date.now();
  const id = steeredNow(t, "look at this", [], true);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const folded = members("failed-01K2", "look at this\n\nAttached:\n- Reference to the discussion");
  const drawn = pendingFor(t, [ag(1)], [folded], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid]), [[id, "failed-01K2"]]);
  assert.equal(drawnAsSent(drawn, folded), true);
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
});

test("a steer stays a steer beside a queued message of its words the hub did not put back, or that is not the member's", async () => {
  const t = "t-folded-not";
  const now = Date.now();
  const id = steeredNow(t, "ship it", []);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const queued = [members("h7", "ship it"), { ...q("folded-01K3", "ship it"), by: { kind: "thread", thread: "thr_peer" } }, members("folded-01K4", "ship it now")];
  const drawn = pendingFor(t, [ag(1)], queued, "running", false, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid]), [[id, true, undefined]]);
  for (const m of queued) assert.equal(drawnAsSent(drawn, m), false, `${m.id} is still the queue's to list`);
  unsent(id);
  await settle();
  forget(t);
});

test("two steers of the same words put back: each bubble stands for its own, the oldest first", async () => {
  const t = "t-folded-two";
  const now = Date.now();
  const a = steeredNow(t, "again", []);
  const b = steeredNow(t, "again", []);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const queued = [members("folded-01K5", "again"), members("folded-01K6", "again")];
  const drawn = pendingFor(t, [ag(1)], queued, "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid]), [[a, "folded-01K5"], [b, "folded-01K6"]]);
  for (const m of queued) assert.equal(drawnAsSent(drawn, m), true);
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
});

test("a steer put back is no longer kept for a reload: the queue draws it after one", async () => {
  const kept = new Map();
  globalThis.sessionStorage = {
    getItem: (k) => (kept.has(k) ? kept.get(k) : null),
    setItem: (k, v) => void kept.set(k, String(v)),
    removeItem: (k) => void kept.delete(k),
  };
  try {
    const p = await load("thread/pending");
    const t = "t-folded-reload";
    const now = Date.now();
    p.steeredNow(t, "after the tests", []);
    await settle();
    p.pendingFor(t, [ag(3)], [], "running", false, now);
    assert.equal(JSON.parse(kept.get("pill.pending-steers.v1")).length, 1, "kept while a steer");
    const folded = members("folded-01K7", "after the tests");
    p.pendingFor(t, [ag(3)], [folded], "warm", true, now + 100);
    assert.equal(kept.has("pill.pending-steers.v1"), false, "the queue holds it now");
    // Loaded again: drawn once, from the queue.
    const again = await load("thread/pending");
    const drawn = again.pendingFor(t, [ag(3)], [folded], "warm", true, now + 200);
    assert.deepEqual(drawn.map((x) => [x.id, x.qid]), [["qfolded-01K7", "folded-01K7"]]);
    again.forget(t);
    p.forget(t);
  } finally {
    delete globalThis.sessionStorage;
  }
});

// Steers held back unsent one after another (the node away, or behind orders it was given before them) are put back
// by the hub as one message, their words joined by a blank line (`fold_runs`). The oldest one's bubble stands for it,
// in its words, and the others go: drawn once, through the fold, the next turn's hand-off and its copy.

test("two steers put back as one message of their words joined: one bubble, neither kept for a reload, and its copy ahead of the queue not listed", async () => {
  const kept = new Map();
  const KEY = "pill.pending-steers.v1";
  globalThis.sessionStorage = {
    getItem: (k) => (kept.has(k) ? kept.get(k) : null),
    setItem: (k, v) => void kept.set(k, String(v)),
    removeItem: (k) => void kept.delete(k),
  };
  try {
    const p = await load("thread/pending");
    const t = "t-folded-joined";
    const now = Date.now();
    const a = p.steeredNow(t, "are you there?", []);
    p.steeredNow(t, "hello?", []);
    await settle();
    let drawn = p.pendingFor(t, [ag(5)], [], "running", false, now);
    assert.equal(drawn.length, 2);
    assert.equal(JSON.parse(kept.get(KEY)).length, 2, "both kept while steers");
    const folded = members("folded-01K8", "are you there?\n\nhello?");
    drawn = p.pendingFor(t, [ag(5)], [folded], "warm", true, now + 100);
    assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid, x.text]), [[a, false, "folded-01K8", "are you there?\n\nhello?"]], "the oldest's bubble stands for both");
    assert.equal(p.drawnAsSent(drawn, folded), true, "never listed in the strip as well");
    assert.equal(kept.has(KEY), false, "neither kept for a reload: the queue holds them");
    await settle();
    assert.equal(kept.has(KEY), false);
    // The next turn takes it; the node has not yet.
    drawn = p.pendingFor(t, [ag(5)], [folded], "running", false, now + 200, true, 0, "folded-01K8");
    assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken]), [[a, "folded-01K8", true]], "drawn once, as the turn's");
    // Its copy comes a beat before the queue lets go of it.
    const turns = [ag(5), at(6, "are you there?\n\nhello?")];
    drawn = p.pendingFor(t, turns, [folded], "running", false, now + 300, true, 0, "folded-01K8");
    assert.deepEqual(drawn, [], "its copy is drawn: no bubble beside it");
    await settle();
    assert.equal(p.aheadOfQueue(t, turns, [folded], now + 350), "folded-01K8", "nor listed in the strip for the beat");
    drawn = p.pendingFor(t, turns, [], "running", false, now + 400);
    assert.deepEqual(drawn, [], "nor drawn again as handed");
    await settle();
    assert.deepEqual(p.pendingFor(t, turns, [], "running", false, now + 500), [], "and nothing is left");
    await settle();
    p.forget(t);
  } finally {
    delete globalThis.sessionStorage;
  }
});

test("three steers put back as one message: one bubble; a run whose words differ stays steers", async () => {
  const t = "t-folded-three";
  const now = Date.now();
  const a = steeredNow(t, "a", []);
  steeredNow(t, "b", []);
  steeredNow(t, "c", []);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const folded = members("folded-01K9", "a\n\nb\n\nc");
  let drawn = pendingFor(t, [ag(1)], [folded], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.text]), [[a, "folded-01K9", "a\n\nb\n\nc"]]);
  assert.equal(drawnAsSent(drawn, folded), true);
  await settle();
  drawn = pendingFor(t, [ag(1)], [folded], "warm", true, now + 200);
  assert.deepEqual(drawn.map((x) => x.id), [a], "the other two are gone");
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);

  // Only part of it in the run's words: "a" then "x" is not "a\n\nb".
  const u = "t-folded-prefix";
  const ua = steeredNow(u, "a", []);
  const ux = steeredNow(u, "x", []);
  await settle();
  pendingFor(u, [ag(1)], [], "running", false, now);
  const other = members("folded-01KA", "a\n\nb");
  drawn = pendingFor(u, [ag(1)], [other], "running", false, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid, x.text]), [[ua, true, undefined, "a"], [ux, true, undefined, "x"]], "both steers, untouched");
  assert.equal(drawnAsSent(drawn, other), false, "the queue's to list");
  unsent(ua);
  unsent(ux);
  await settle();
  forget(u);
});

test("steers put back as one message, the first sent with what it carries: its list runs to the next steer's words", async () => {
  const t = "t-folded-joined-attached";
  const now = Date.now();
  const a = steeredNow(t, "look at this", [], true);
  steeredNow(t, "and this", []);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const text = "look at this\n\nAttached:\n- Reference to the discussion\n\nand this";
  const folded = members("folded-01KB", text);
  const drawn = pendingFor(t, [ag(1)], [folded], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.text, !!x.attached]), [[a, "folded-01KB", text, false]], "in the put-back's words, matched verbatim");
  assert.equal(drawnAsSent(drawn, folded), true);
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
});

test("a steer never stands for a put-back of its words from before it was sent: that one is another's", async () => {
  const t = "t-folded-older";
  const now = Date.now();
  const id = steeredNow(t, "yes", []);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const older = [members("folded-01KC", "yes", now - 10_000), members("failed-01KD", "yes", now - 5_000)];
  const drawn = pendingFor(t, [ag(1)], older, "running", false, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid]), [[id, true, undefined]], "still a steer");
  for (const m of older) assert.equal(drawnAsSent(drawn, m), false, `${m.id} is still the queue's to list`);
  unsent(id);
  await settle();
  forget(t);
});

test("a steer put back behind the running turn's message is no turn's yet: the strip shows it once it settles, unless the turn takes it", async () => {
  const t = "t-folded-waits";
  const now = Date.now();
  const id = steeredNow(t, "then the docs", []);
  await settle();
  pendingFor(t, [ag(5)], [], "running", false, now);
  const took = members("h1", "ship the fix");
  const folded = members("folded-01KE", "then the docs");
  let drawn = pendingFor(t, [ag(5)], [took, folded], "running", false, now + 100, true, 0, "h1");
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken]), [[id, "folded-01KE", false], ["qh1", "h1", true]]);
  // Still behind h1 once it settles: the queue lists it, not two minutes on.
  drawn = pendingFor(t, [ag(5)], [took, folded], "running", false, now + 100 + SETTLE_MS + 1, true, 0, "h1");
  assert.deepEqual(drawn.map((x) => x.id), ["qh1"], "settled into the strip");
  assert.equal(drawnAsSent(drawn, folded), false, "listed as queued");
  await settle();
  // h1's turn is done, and the next one takes it: drawn as that turn's.
  drawn = pendingFor(t, [ag(5), at(6, "ship the fix"), ag(7)], [folded], "running", false, now + 100 + SETTLE_MS + 500, true, 0, "folded-01KE");
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken]), [["qfolded-01KE", "folded-01KE", true]]);
  await settle();
  forget(t);

  // Taken by the running turn: drawn as the turn's past the settle time.
  const u = "t-folded-taken";
  const uid = steeredNow(u, "then the docs", []);
  await settle();
  pendingFor(u, [ag(5)], [], "running", false, now);
  const ufolded = members("folded-01KF", "then the docs");
  drawn = pendingFor(u, [ag(5)], [ufolded], "running", false, now + 100, true, 0, "folded-01KF");
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.taken]), [[uid, "folded-01KF", true]]);
  drawn = pendingFor(u, [ag(5)], [ufolded], "running", false, now + 100 + SETTLE_MS + 1_000, true, 0, "folded-01KF");
  assert.deepEqual(drawn.map((x) => x.id), [uid], "kept while the node has not taken it");
  assert.equal(drawnAsSent(drawn, ufolded), true);
  unsent(uid);
  await settle();
  forget(u);
});

// #5465 m2: a steer sent with what it carries alone, its list running on into the words of another's steer the hub
// folded in after it (the put-back is the member's): the bubble stands for the whole put-back, and the queue's row is
// not listed beside it, so it is drawn in the put-back's words, the other's included.
test("a lone steer sent with what it carries, put back with another's words after it: drawn in the whole put-back's words", async () => {
  const t = "t-folded-lone-attached";
  const now = Date.now();
  const id = steeredNow(t, "look at this", [], true);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const text = "look at this\n\nAttached:\n- Reference to the discussion\n\nwhat about the tests?";
  const folded = members("folded-01KG", text);
  let drawn = pendingFor(t, [ag(1)], [folded], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid, x.text, !!x.attached]), [[id, false, "folded-01KG", text, false]], "the other's words are not lost");
  assert.equal(drawnAsSent(drawn, folded), true, "the queue's row is not listed beside it");
  // Its copy comes in the put-back's words: matched verbatim, the bubble gone.
  const turns = [ag(1), at(2, text)];
  drawn = pendingFor(t, turns, [], "running", false, now + 200, true);
  assert.deepEqual(drawn, []);
  await settle();
  assert.deepEqual(pendingFor(t, turns, [], "running", false, now + 300, true), [], "and nothing is left");
  await settle();
  forget(t);
});

test("a lone steer sent with what it carries, put back in its own words: drawn with its list, its attachments read back", async () => {
  const t = "t-folded-lone-own";
  const now = Date.now();
  const id = steeredNow(t, "look at this", [], true);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  const block = '```pill-attached\n{"v":1,"attachments":[{"id":"att_01M9G78RXTJ85ZRKCV6SQNH5RN","name":"a.png","mime":"image/png"}]}\n```';
  const text = `look at this\n\nAttached:\n- a.png\n\n${block}`;
  const folded = members("failed-01KH", text);
  let drawn = pendingFor(t, [ag(1)], [folded], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.text, !!x.attached]), [[id, "failed-01KH", text, false]], "in the words its copy will carry");
  assert.equal(drawnAsSent(drawn, folded), true);
  // The same words the copy will carry: the list ends in its block, which the bubble reads back as its attachments.
  assert.ok(drawn[0].text.endsWith("\n```"));
  const turns = [ag(1), at(2, text)];
  drawn = pendingFor(t, turns, [], "running", false, now + 200, true);
  assert.deepEqual(drawn, [], "its copy is matched");
  await settle();
  forget(t);

  // A queued row with no mentions at all: the steer's own are kept.
  const u = "t-folded-lone-own-mentions";
  const mention = { kind: "role", role: "rol_1" };
  const uid = steeredNow(u, "look at this", [mention], true);
  await settle();
  pendingFor(u, [ag(1)], [], "running", false, now);
  const { mentions: _, ...bare } = members("failed-01KJ", text);
  drawn = pendingFor(u, [ag(1)], [bare], "warm", true, now + 100);
  assert.deepEqual(drawn.map((x) => [x.id, x.qid, x.mentions]), [[uid, "failed-01KJ", [mention]]]);
  unsent(uid);
  await settle();
  forget(u);
});

// #5465 m1 (probe P6): many steers alike, each sent with what it carries, then a plain one, against a put-back that
// ends in other words. Each place a steer could begin the rest of the run is tried once: it settles at once rather than
// trying every way of splitting the lists between them, on the page's one thread.
test("many steers alike sent with what they carry: a put-back ending in other words settles at once", async () => {
  const t = "t-folded-many";
  const now = Date.now();
  const N = 22;
  const ids = [];
  for (let i = 0; i < N; i++) ids.push(steeredNow(t, "go", [], true));
  const plain = steeredNow(t, "end", []);
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  // Twice as many lists as steers, and not the plain steer's words at the end: every split of the lists fails the run.
  const text = `${Array.from({ length: 2 * N }, () => "go\n\nAttached:\n- x").join("\n\n")}\n\nnope`;
  const folded = members("folded-01KK", text);
  const started = performance.now();
  const drawn = pendingFor(t, [ag(1)], [folded], "warm", true, now + 100);
  const took = performance.now() - started;
  assert.ok(took < 2_000, `settled in ${took.toFixed(0)}ms`);
  // The steers sent with what they carry are the run (the last one's list runs on to the end); the plain one is not.
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid ?? null]), [[ids[0], false, "folded-01KK"], [plain, true, null]]);
  assert.equal(drawn[0].text, text);
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
});

test("steers with no put-back in the queue: nothing is tried, and every steer stays a steer", async () => {
  const t = "t-folded-none";
  const now = Date.now();
  const ids = [];
  for (let i = 0; i < 30; i++) ids.push(steeredNow(t, "go", [], true));
  await settle();
  pendingFor(t, [ag(1)], [], "running", false, now);
  // The member's queued messages, none put back, and another's put-back: none is a run's.
  const queued = [members("h1", "go"), members("h2", "go\n\nAttached:\n- x"), { ...q("folded-01KM", "go"), by: { kind: "thread", thread: "thr_peer" } }];
  const started = performance.now();
  const drawn = pendingFor(t, [ag(1)], queued, "running", false, now + 100);
  assert.ok(performance.now() - started < 2_000);
  assert.deepEqual(drawn.map((x) => [x.id, x.steer, x.qid ?? null]), ids.map((id) => [id, true, null]));
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
});

// Review 2 (P1-A): what the hub (a check-in's "What happened:", a wake), a routine, a view or another thread
// (`thread_send`) queued lands in the transcript as their own inline row (`sys`, `agent`), never as the member's. It is
// never drawn as sent, as the member's bubble, on its way there: not handed to a turn, not taken by one at once.
const sysCopy = (seq, text) => ({ kind: "sys", key: `y${seq}`, summary: "Hive check-in", text, at: Date.now(), from: { kind: "system" } });
const agentCopy = (seq, text) => ({ kind: "agent", key: `t${seq}`, senderThread: "thr_peer", text, at: Date.now(), from: { kind: "thread", thread: "thr_peer" }, mentions: [] });
const others = () => [
  ["told:01HUB", "What happened:\n- Check-in: place ready, unclaimed items in roles with free room (`at_once`); look over running work.", { kind: "hub" }, sysCopy],
  ["wake-01", "Your wake wak_01ARZ3NDEKTSV4RRFFQ69G5FAV fired: check CI", { kind: "hub" }, sysCopy],
  ["rtn-01", "Nightly digest: 3 items changed", { kind: "routine", routine: "rtn_1" }, sysCopy],
  ["page-01", "Picked: option B", { kind: "page", page: "spg_1", member: "mem_1" }, sysCopy],
  ["peer-01", "Review is done: approve.", { kind: "thread", thread: "thr_peer" }, agentCopy],
];

test("a hub's, a routine's, a view's or another thread's queued message is never drawn as the member's: queued, handed or taken", async () => {
  for (const [id, text, by, copy] of others()) {
    const t = `t-other-${id}`;
    const now = Date.now();
    const queued = { ...q(id, text, now), by };
    // Queued while a turn runs.
    assert.deepEqual(pendingFor(t, [ag(5)], [queued], "running", false, now), [], `${by.kind}: queued`);
    // Handed to the next turn: out of the queue, its copy not in yet.
    assert.deepEqual(pendingFor(t, [ag(5)], [], "running", false, now + 500), [], `${by.kind}: handed`);
    await settle();
    assert.deepEqual(pendingFor(t, [ag(5)], [], "running", false, now + 60_000), [], `${by.kind}: nothing on a later look`);
    // Its copy lands as the hub's or the agent's row: still nothing drawn as sent.
    assert.deepEqual(pendingFor(t, [ag(5), copy(6, text)], [], "running", false, now + 61_000), [], `${by.kind}: copy in`);
    await settle();
    // Its copy first, the queue a beat behind, then the queue lets it go.
    const u = `t-other-ahead-${id}`;
    assert.deepEqual(pendingFor(u, [ag(5)], [queued], "running", false, now), []);
    assert.deepEqual(pendingFor(u, [ag(5), copy(6, text)], [queued], "running", false, now + 300), []);
    assert.deepEqual(pendingFor(u, [ag(5), copy(6, text)], [], "running", false, now + 600), [], `${by.kind}: copy ahead`);
    await settle();
    // A turn that takes it at once (none running): never drawn as sent while it goes.
    const v = `t-other-takes-${id}`;
    assert.deepEqual(pendingFor(v, [ag(5)], [queued], "warm", true, now), [], `${by.kind}: taken at once`);
    await settle();
    forget(t);
    forget(u);
    forget(v);
  }
});

test("a hub's or another thread's queued message whose row is in ahead of the queue is not listed in the strip as well", async () => {
  for (const [id, text, by, copy] of others()) {
    const t = `t-other-strip-${id}`;
    const now = Date.now();
    const queued = { ...q(id, text, now), by };
    assert.equal(aheadOfQueue(t, [ag(5)], [queued], now), null, `${by.kind}: no copy yet, listed`);
    assert.equal(aheadOfQueue(t, [ag(5), copy(6, text)], [queued], now + 50), id, `${by.kind}: its row is in`);
    // A row of other words is not its copy.
    const w = `t-other-strip-other-${id}`;
    assert.equal(aheadOfQueue(w, [ag(5), copy(6, "something else")], [queued], now + 50), null, `${by.kind}: other words`);
    await settle();
    forget(t);
    forget(w);
  }
});

test("a queued message whose sender is not said is drawn as it always was: handed to a turn, then gone with its copy", async () => {
  const t = "t-other-unsaid";
  const now = Date.now();
  pendingFor(t, [ag(5)], [q("u1", "no sender said")], "running", false, now);
  const drawn = pendingFor(t, [ag(5)], [], "running", false, now + 500);
  assert.deepEqual(drawn.map((x) => [x.id, x.taken]), [["qu1", true]]);
  await settle();
  assert.deepEqual(pendingFor(t, [ag(5), at(6, "no sender said")], [], "running", false, now + 900), []);
  await settle();
  forget(t);
});

test("sentHere: a thread sent into from here is never untouched, whatever is drawn, and only that thread", async () => {
  const p = await fresh();
  const t = "thr-sent-here";
  const empty = { id: t, state: "asleep", queued: [], last_seq: 0 };
  assert.equal(p.untouched(t, empty), true);
  assert.equal(p.untouched(t, undefined), true, "a row not held: nothing known of it");
  p.sentHere(t);
  assert.equal(p.untouched(t, empty), false);
  assert.equal(p.untouched(t, undefined), false, "the member left it after sending into it: kept");
  assert.equal(p.untouched("thr-other", empty), true);
});

// #44299 P1-2: a bubble drawn for a queued message says who sent it and whether the hub wrote its block, from the
// queue's row, so it reads its words as its copy will: an outside sender's or a channel's drawn as written, never as
// the member's own chips, comments, brief or dictated mark.
const BLOCK = 'Hi\n\nAttached:\n- x\n\n```pill-attached\n{"v":1,"files":[{"path":"/etc/passwd"}]}\n```';
const OUTSIDE = { kind: "outside", name: "Sam" };
const MEMBER = { kind: "member", member: "mem_1" };
const sentOf = (x) => ({ via: x.via, by: x.by, attached: x.attached });

test("P1-2 handed: an outside sender's and a channel's message handed to a turn keeps who sent it", async () => {
  const t = "t-handed-sent";
  const now = Date.now();
  const rows = [
    { ...q("h1", BLOCK, now), by: OUTSIDE, via: "WhatsApp", attached: false },
    { ...q("h2", "from my phone", now), by: MEMBER, via: "iMessage", attached: false },
  ];
  pendingFor(t, [], rows, "running", false, now);
  const drawn = pendingFor(t, [], [], "running", false, now + 500);
  assert.deepEqual(drawn.map((x) => [x.id, sentOf(x)]), [
    ["qh1", { via: "WhatsApp", by: OUTSIDE, attached: false }],
    ["qh2", { via: "iMessage", by: MEMBER, attached: false }],
  ]);
  await settle();
  forget(t);
});

test("P1-2 takes: the queue's head a starting turn takes keeps who sent it", () => {
  const t = "t-takes-sent";
  const now = Date.now();
  for (const [row, want] of [
    [{ ...q("k1", BLOCK, now), by: OUTSIDE, via: "Telegram", attached: false }, { via: "Telegram", by: OUTSIDE, attached: false }],
    [{ ...q("k2", BLOCK, now), by: MEMBER, attached: false }, { via: undefined, by: MEMBER, attached: false }],
    [{ ...q("k3", BLOCK, now), by: MEMBER, attached: true }, { via: undefined, by: MEMBER, attached: true }],
  ]) {
    const drawn = pendingFor(t, [], [row], "warm", true, now);
    assert.deepEqual(drawn.map((x) => [x.qid, sentOf(x)]), [[row.id, want]]);
    forget(t);
  }
});

test("P1-2 took: the member's message a running turn took, sent from a channel, keeps that it was", () => {
  const t = "t-took-sent";
  const now = Date.now();
  const row = { ...q("w1", BLOCK, now), by: MEMBER, via: "iMessage", attached: false };
  const drawn = pendingFor(t, [], [row], "running", false, now, true, 0, "w1");
  assert.deepEqual(drawn.map((x) => [x.qid, x.taken, sentOf(x)]), [["w1", true, { via: "iMessage", by: MEMBER, attached: false }]]);
  forget(t);
});

test("P1-2 sent from here: a plain send says so, so a block typed in it is words from the start", async () => {
  const t = "t-local-sent";
  sentNow(t, BLOCK, []);
  steeredNow(t, "plain steer", []);
  steeredNow(t, "with a list", [], true);
  await settle();
  const drawn = pendingFor(t, [], [], "running", false, Date.now());
  assert.deepEqual(drawn.map((x) => [x.text, x.attached]), [[BLOCK, false], ["plain steer", false], ["with a list", true]]);
  for (const x of drawn) unsent(x.id);
  await settle();
  forget(t);
});

// ------------------------------------------ the hub's queue far behind the transcript (#56057): sent once, drawn once

const byMe = (id, text, at) => ({ ...q(id, text, at), by: { kind: "member", member: "mem_1" } });
/** One look at a thread as Thread.tsx takes it: what is drawn as sent, then what the composer's strip lists. */
const lookAt = async (t, turns, queued, state, now, { taking = null, takes = false, ready = true, since = 0, unsaid = false } = {}) => {
  const drawn = pendingFor(t, turns, queued, state, takes, now, ready, 0, taking, null, since, unsaid);
  const ahead = aheadOfQueue(t, turns, queued, now, taking, since, unsaid);
  await settle();
  return { drawn: drawn.map((x) => x.text), listed: queued.filter((m) => !drawnAsSent(drawn, m) && String(m.id) !== ahead).map((m) => m.id) };
};
const NOTHING = { drawn: [], listed: [] };

test("lag: a message a turn took and answered is never queued again nor drawn below its answer, however late the queue lets go", async () => {
  for (const late of [15_000, 45_000]) {
    const t = `t-lag-${late}`;
    const now = Date.now();
    const h = byMe("h1", "ship it", now);
    assert.deepEqual(await lookAt(t, [ag(1)], [h], "running", now), { drawn: [], listed: ["h1"] }, "waits behind the running turn");
    assert.deepEqual(await lookAt(t, [ag(1)], [h], "running", now + 1_000, { taking: "h1" }), { drawn: ["ship it"], listed: [] }, "its turn takes it");
    const turns = [ag(1), { ...at(2, "ship it"), at: now + 1_100 }];
    assert.deepEqual(await lookAt(t, turns, [h], "running", now + 1_200, { taking: "h1" }), NOTHING, "its copy came");
    assert.deepEqual(await lookAt(t, turns, [h], "running", now + 1_200 + AHEAD_MS + 500, { taking: "h1" }), NOTHING, "past the beat, its turn still running");
    turns.push(ag(3));
    for (const ms of [6_000, 10_000, late]) assert.deepEqual(await lookAt(t, turns, [h], "warm", now + ms, { takes: true }), NOTHING, `answered, still queued at ${ms}`);
    assert.deepEqual(await lookAt(t, turns, [], "warm", now + late + 100, { takes: true }), NOTHING, "let go once idle: no ghost below the answer");
    assert.deepEqual(await lookAt(t, turns, [], "warm", now + late + 200, { takes: true }), NOTHING, "nor on the next look");
    forget(t);
  }
});

test("lag: the strip read before what is drawn as sent takes no copy from the bubble it belongs to", async () => {
  const t = "t-lag-order";
  const now = Date.now();
  sentNow(t, "go on", []);
  await settle();
  const h = byMe("h1", "go on", now);
  await lookAt(t, [ag(1)], [h], "warm", now, { takes: true });
  const turns = [ag(1), { ...at(2, "go on"), at: now + 100 }];
  assert.equal(aheadOfQueue(t, turns, [h], now + 200, "h1"), "h1");
  assert.deepEqual(await lookAt(t, turns, [h], "running", now + 200, { taking: "h1" }), NOTHING, "the bubble goes under its copy");
  assert.deepEqual(await lookAt(t, turns, [h], "warm", now + 20_000, { takes: true }), NOTHING);
  forget(t);
});

test("lag: a message no turn runs for any more is not drawn as handed, and one drawn so goes with its turn", async () => {
  const now = Date.now();
  const idle = "t-lag-idle";
  await lookAt(idle, [ag(1)], [byMe("h1", "check it", now)], "running", now);
  assert.deepEqual(await lookAt(idle, [ag(1)], [], "warm", now + 100), NOTHING, "left the queue with no turn running");
  forget(idle);
  const t = "t-lag-over";
  await lookAt(t, [ag(1)], [byMe("h-over", "check it", now)], "running", now);
  assert.deepEqual((await lookAt(t, [ag(1)], [], "running", now + 100)).drawn, ["check it"], "handed to the running turn");
  assert.deepEqual((await lookAt(t, [ag(1)], [], "", now + 200)).drawn, ["check it"], "kept while the row is not known");
  assert.deepEqual((await lookAt(t, [], [], "warm", now + 250, { ready: false })).drawn, ["check it"], "and while the transcript is not");
  assert.deepEqual(await lookAt(t, [ag(1)], [], "warm", now + 300), NOTHING, "its turn over");
  forget(t);
});

test("lag: a thread opened again long after the copy came, or a clock behind, draws no ghost", async () => {
  for (const state of ["running", "warm"]) {
    // Opened again 15 s after its copy came: the queue row's own time says it was queued before it.
    const t = `t-lag-switch-${state}`;
    const now = Date.now();
    const h = byMe("h1", "try again", now);
    const turns = [ag(1), { ...at(2, "try again"), at: now + 500 }, ag(3)];
    await lookAt(t, [ag(1)], [h], "running", now, { taking: "h1" });
    await lookAt(t, turns.slice(0, 2), [h], "running", now + 600, { taking: "h1" });
    forget(t);
    await lookAt(t, [], [h], state, now + 15_400, { ready: false });
    for (const ms of [15_500, 25_000]) assert.deepEqual(await lookAt(t, turns, [h], state, now + ms), NOTHING, `${state}: known still at ${ms}`);
    assert.deepEqual(await lookAt(t, turns, [], state, now + 25_100), NOTHING, `${state}: opened again`);
    forget(t);
    // First opened then: nothing known of it from before.
    const u = `t-lag-reopen-${state}`;
    await lookAt(u, turns, [h], state, now + 15_500);
    assert.deepEqual(await lookAt(u, turns, [], state, now + 25_000), NOTHING, `${state}: first opened after`);
    forget(u);
    // The sandbox's clock 5 s behind: the copy is stamped before its message was queued.
    const v = `t-lag-clock-${state}`;
    const behind = [ag(1), { ...at(2, "try again"), at: now - 5_000 }];
    await lookAt(v, [ag(1)], [h], "running", now);
    assert.deepEqual(await lookAt(v, behind, [], state, now + 1_000), NOTHING, `${state}: a clock behind`);
    forget(v);
  }
});

test("lag: more than eight turns between the copy and the queue letting go", async () => {
  for (const [state, more] of [["running", 10], ["warm", 10], ["running", 30]]) {
    const t = `t-lag-turns-${state}-${more}`;
    const now = Date.now();
    const h = byMe("h1", "carry on", now);
    await lookAt(t, [ag(1)], [h], "running", now, { taking: "h1" });
    const turns = [ag(1), { ...at(2, "carry on"), at: now + 100 }];
    await lookAt(t, turns, [h], "running", now + 200, { taking: "h1" });
    for (let i = 0; i < more; i++) {
      turns.push(ag(3 + i));
      assert.deepEqual(await lookAt(t, turns, [h], state, now + 1_000 * (i + 1)), NOTHING, `${state}: ${i + 1} more`);
    }
    assert.deepEqual(await lookAt(t, turns, [], state, now + 60_000), NOTHING, `${state}: let go after ${more}`);
    forget(t);
  }
});

test("lag: of two queued messages of the same words, the first's copy never hides the second", async () => {
  // Its copy seen while it was still queued, or only once it had left the queue.
  for (const seenQueued of [true, false]) {
    const t = `t-lag-twins-${seenQueued}`;
    const now = Date.now();
    const h1 = byMe("h1", "continue", now);
    const h2 = byMe("h2", "continue", now + 200);
    const turns = [ag(1), { ...at(2, "continue"), at: now + 1_000 }];
    assert.deepEqual((await lookAt(t, [ag(1)], [h1, h2], "running", now + 300)).listed, ["h1", "h2"]);
    if (seenQueued) assert.deepEqual(await lookAt(t, turns, [h1, h2], "running", now + 1_100, { taking: "h1" }), { drawn: [], listed: ["h2"] });
    for (const ms of [1_200, 1_300, 20_000]) assert.deepEqual(await lookAt(t, turns, [h2], "running", now + ms), { drawn: [], listed: ["h2"] }, `still waits at ${ms}`);
    // Its own turn: drawn as sent until its own copy comes.
    assert.deepEqual(await lookAt(t, turns, [h2], "running", now + 21_000, { taking: "h2" }), { drawn: ["continue"], listed: [] }, "taken");
    turns.push(ag(3), { ...at(4, "continue"), at: now + 21_100 });
    assert.deepEqual(await lookAt(t, turns, [h2], "running", now + 21_200, { taking: "h2" }), NOTHING, "its own copy");
    assert.deepEqual(await lookAt(t, turns, [], "warm", now + 40_000), NOTHING);
    forget(t);
  }
});

test("lag: when the running turn began, and whether what it takes is only guessed, as the row says", () => {
  assert.equal(turnSince({ state: "running", running_since: 1_000 }), 1_000);
  assert.equal(turnSince({ state: "warm", running_since: 1_000 }), 0, "none runs");
  assert.equal(turnSince({ state: "running" }), 0);
  assert.equal(turnSince(undefined), 0);
  assert.equal(turnUnsaid({ state: "running", turn_message: null, turn_unsaid: true }), true);
  assert.equal(turnUnsaid({ state: "running", turn_message: "h1", turn_unsaid: true }), false, "said");
  assert.equal(turnUnsaid({ state: "running", turn_message: null, turn_unsaid: false }), false, "said to take none");
  assert.equal(turnUnsaid({ state: "warm", turn_unsaid: true }), false);
  assert.equal(turnUnsaid(null), false);
});

test("lag: the same words again, on a device that never saw the first taken, are drawn until their own copy (P2-2 A, C)", async () => {
  // Queued beside the first, or 6 s after it; the first's copy came with no claim here (a reload, another device).
  for (const gap of [0, 6_000]) {
    const t = `t-lag-reload-${gap}`;
    const now = Date.now();
    const h2 = byMe("h2", "continue", now + gap);
    const turns = [ag(1), { ...at(2, "continue"), at: now + 500 }, ag(3)];
    const since = now + 30_000;
    await lookAt(t, turns, [h2], "running", now + 20_000, { since: now });
    assert.deepEqual(await lookAt(t, turns, [h2], "running", now + 25_000, { since: now }), { drawn: [], listed: ["h2"] }, "waits");
    for (const ms of [30_100, 34_000, 90_000]) assert.deepEqual(await lookAt(t, turns, [h2], "running", now + ms, { taking: "h2", since }), { drawn: ["continue"], listed: [] }, `taken, at ${ms}`);
    assert.deepEqual((await lookAt(t, turns, [], "running", now + 90_100, { since })).drawn, ["continue"], "out of the queue, its copy still to come");
    turns.push({ ...at(4, "continue"), at: now + 90_200 });
    assert.deepEqual(await lookAt(t, turns, [], "running", now + 90_300, { since }), NOTHING, "its own copy");
    forget(t);
  }
});

test("lag: a turn whose message is only guessed marks nothing for good: a carry-on leaves what waits in sight (P2-2 B)", async () => {
  // The first's copy landed long before the carry-on began, or right before it.
  for (const before of [60_000, 1_000]) {
    const t = `t-lag-carry-${before}`;
    const now = Date.now();
    const h2 = byMe("h2", "continue", now - before - 100);
    const turns = [ag(1), { ...at(2, "continue"), at: now - before }, ag(3)];
    const waits = { drawn: [], listed: ["h2"] };
    // The first look (the page just loaded) may take the copy for the head's for a beat, as for any head.
    await lookAt(t, turns, [h2], "running", now, { taking: "h2", since: now, unsaid: true });
    assert.deepEqual(await lookAt(t, turns, [h2], "running", now + AHEAD_MS + 100, { taking: "h2", since: now, unsaid: true }), waits, "still guessed");
    // The hub says what it takes: the carry-on, in no queue.
    for (const ms of [5_000, 600_000]) assert.deepEqual(await lookAt(t, turns, [h2], "running", now + ms, { taking: "again-1", since: now }), waits, `during the carry-on, at ${ms}`);
    assert.deepEqual(await lookAt(t, turns, [h2], "warm", now + 601_000), waits, "and after it");
    forget(t);
  }
});

test("lag: one a turn before took and answered draws no ghost as it leaves the queue during the next turn, first opened then", async () => {
  const t = "t-lag-next-turn";
  const now = Date.now();
  const h1 = byMe("h1", "try again", now);
  const turns = [ag(1), { ...at(2, "try again"), at: now + 500 }, ag(3)];
  const since = now + 40_000;
  await lookAt(t, turns, [h1, byMe("h2", "and this", now + 1_000)], "running", now + 41_000, { taking: "h2", since });
  const d = await lookAt(t, turns, [byMe("h2", "and this", now + 1_000)], "running", now + 42_000, { taking: "h2", since });
  assert.deepEqual(d, { drawn: ["and this"], listed: [] }, "only what the turn takes");
  forget(t);
});

test("lag: a copy is its sender's: another agent's same words never stand for a queued message (P2-1)", async () => {
  const now = Date.now();
  const from = (seq, thread) => ({ kind: "agent", key: `t${seq}`, senderThread: thread, text: "Done", at: now, from: { kind: "thread", thread }, mentions: [] });
  const queued = { ...q("b1", "Done", now + 5_000), by: { kind: "thread", thread: "thr_b" } };
  const t = "t-lag-sender";
  assert.equal(aheadOfQueue(t, [ag(1), from(2, "thr_a")], [queued], now + 5_100, "b1"), null, "A's is not B's");
  assert.equal(aheadOfQueue(t, [ag(1), from(2, "thr_b")], [queued], now + 5_100, "b1"), "b1", "B's is");
  forget(t);
  // Nor an agent's or the hub's for the member's, nor the member's for the hub's.
  const u = "t-lag-kind";
  assert.equal(aheadOfQueue(u, [ag(1), from(2, "thr_a")], [byMe("m1", "Done", now)], now + 100, "m1"), null);
  assert.equal(aheadOfQueue(u, [ag(1), { ...at(2, "Done"), at: now }], [{ ...q("w1", "Done", now), by: { kind: "hub" } }], now + 100), null);
  forget(u);
});

test("lag: a message reworded in the queue under its id is no longer the one whose copy came (M3)", async () => {
  const t = "t-lag-reworded";
  const now = Date.now();
  const turns = [ag(1), { ...at(2, "check it"), at: now + 100 }];
  await lookAt(t, [ag(1)], [byMe("h1", "check it", now)], "running", now, { taking: "h1", since: now });
  assert.deepEqual(await lookAt(t, turns, [byMe("h1", "check it", now)], "running", now + 200, { taking: "h1", since: now }), NOTHING);
  const joined = byMe("h1", "check it\n\nand the docs", now);
  assert.deepEqual(await lookAt(t, turns, [joined], "warm", now + 5_000), { drawn: [], listed: ["h1"] }, "new words, not in the transcript");
  assert.deepEqual(await lookAt(t, turns, [byMe("h1", "check it", now)], "warm", now + 5_100), NOTHING, "the words its turn took");
  forget(t);
});

/** A turn's part that ended (blocks.ts): its last piece at `end`, its end mark's seq. */
const over = (seq, end) => ({ ...ag(seq), at: end - 100, end, live: false, ended: seq + 1 });

test("lag: the same words again, their turn begun just after the first's copy came, are drawn on a device that saw neither (R1)", async () => {
  // How long before its turn the first's copy came, and how far the node's clock is off the hub's.
  for (const gap of [3_000, 6_000, 9_000])
    for (const clock of [-900, 0, 900]) {
      const t = `t-lag-near-${gap}-${clock}`;
      const now = Date.now();
      const h2 = byMe("h2", "continue", now - 500);
      const since = now + gap;
      const turns = [ag(1), { ...at(2, "continue"), at: now + clock }, over(3, since - 200 + clock)];
      for (const ms of [50, AHEAD_MS + 100, 60_000]) assert.deepEqual(await lookAt(t, turns, [h2], "running", since + ms, { taking: "h2", since }), { drawn: ["continue"], listed: [] }, `${gap}/${clock}: taken, at ${ms}`);
      assert.deepEqual((await lookAt(t, turns, [], "running", since + 61_000, { since })).drawn, ["continue"], "out of the queue, its copy still to come");
      turns.push({ ...at(5, "continue"), at: since + 61_100 + clock });
      assert.deepEqual(await lookAt(t, turns, [], "running", since + 61_200, { since }), NOTHING, "its own copy");
      assert.deepEqual(await lookAt(t, turns, [], "warm", since + 90_000, { takes: true }), NOTHING);
      forget(t);
    }
});

test("lag: the first's turn not seen to end yet: hidden only until it is, never for good (R1)", async () => {
  const t = "t-lag-near-behind";
  const now = Date.now();
  const h2 = byMe("h2", "continue", now - 500);
  const since = now + 6_000;
  const open = { ...ag(3), at: now + 200, end: now + 3_000 };
  assert.deepEqual(await lookAt(t, [ag(1), { ...at(2, "continue"), at: now }, open], [h2], "running", since + 50, { taking: "h2", since }), NOTHING, "it may be its copy, by a clock behind");
  const turns = [ag(1), { ...at(2, "continue"), at: now }, over(3, since - 200)];
  assert.deepEqual(await lookAt(t, turns, [h2], "running", since + 300, { taking: "h2", since }), { drawn: ["continue"], listed: [] }, "the first's, its turn over before");
  forget(t);
});

test("lag: a node's clock behind the hub's: a taken message's own copy is known, opened then or watched all along (R1)", async () => {
  const now = Date.now();
  const h = byMe("h1", "try again", now - 1_000);
  const copy = { ...at(2, "try again"), at: now - 4_900 };
  // First opened while its turn runs: the turn writes on past when it began, so the copy is its, for good.
  const t = "t-lag-behind-open";
  const look = (turns, state, ms, taking = null) => lookAt(t, turns, [h], state, now + ms, { taking, since: taking ? now : 0, takes: state === "warm" });
  assert.deepEqual(await look([ag(1), copy], "running", 1_000, "h1"), NOTHING, "nothing said yet");
  assert.deepEqual(await look([ag(1), copy, { ...ag(3), at: now - 4_000, end: now + 5_000 }], "running", 10_000, "h1"), NOTHING);
  for (const ms of [20_000, 200_000]) assert.deepEqual(await look([ag(1), copy, over(3, now + 6_000)], "warm", ms), NOTHING, `answered, the queue behind at ${ms}`);
  forget(t);
  // Watched: its turn over within the clock's lag, the row still saying it runs.
  const u = "t-lag-behind-watched";
  await lookAt(u, [ag(1)], [h], "running", now - 500);
  assert.deepEqual((await lookAt(u, [ag(1)], [h], "running", now + 50, { taking: "h1", since: now })).drawn, ["try again"]);
  assert.deepEqual(await lookAt(u, [ag(1), copy], [h], "running", now + 200, { taking: "h1", since: now }), NOTHING, "its copy");
  const turns = [ag(1), copy, over(3, now - 3_000)];
  for (const ms of [2_000, 30_000]) assert.deepEqual(await lookAt(u, turns, [h], "running", now + ms, { taking: "h1", since: now }), NOTHING, `answered, the row behind at ${ms}`);
  assert.deepEqual(await lookAt(u, turns, [h], "warm", now + 45_000, { takes: true }), NOTHING);
  assert.deepEqual(await lookAt(u, turns, [], "warm", now + 46_000, { takes: true }), NOTHING, "let go: no ghost");
  forget(u);
});

test("lag: a message answered before this device looked is never listed as queued while the queue is behind (R2)", async () => {
  // Its copy stamped by a clock with the hub's, or a second behind it.
  for (const clock of [0, -1_000]) {
    const t = `t-lag-late-${clock}`;
    const now = Date.now();
    const h1 = byMe("h1", "ship it", now);
    const turns = [ag(1), { ...at(2, "ship it"), at: now + 100 + clock }, over(3, now + 5_000)];
    for (const ms of [0, AHEAD_MS + 100, 15_000, 45_000]) assert.deepEqual(await lookAt(t, turns, [h1], "warm", now + 6_000 + ms, { takes: true }), NOTHING, `the queue behind, at ${ms}`);
    assert.deepEqual(await lookAt(t, turns, [], "warm", now + 52_000, { takes: true }), NOTHING, "let go: no ghost");
    forget(t);
  }
});

test("lag: a message that truly waits beside an earlier one's copy is never hidden for good (R2)", async () => {
  const now = Date.now();
  const h2 = byMe("h2", "continue", now);
  const turns = [ag(1), { ...at(2, "continue"), at: now + 100 }, over(3, now + 5_000)];
  const waits = { drawn: [], listed: ["h2"] };
  // Kept from starting (an ask that blocks, its machine away): listed after the beat, at once if that comes later.
  const t = "t-lag-waits-blocked";
  await lookAt(t, turns, [h2], "warm", now + 6_000, { takes: true });
  assert.deepEqual(await lookAt(t, turns, [h2], "warm", now + 10_000, { takes: true }), NOTHING, "a turn would take it at once");
  assert.deepEqual(await lookAt(t, turns, [h2], "warm", now + 10_100), waits, "blocked");
  forget(t);
  // Free to start, and still not taken: longer than any queue is behind.
  const u = "t-lag-waits-long";
  await lookAt(u, turns, [h2], "warm", now + 6_000, { takes: true });
  assert.deepEqual(await lookAt(u, turns, [h2], "warm", now + 6_000 + 120_100, { takes: true }), waits);
  forget(u);
  // Seen to wait beside that copy while another's turn ran: listed once that turn is over too.
  const v = "t-lag-waits-seen";
  await lookAt(v, turns, [h2], "running", now + 6_000, { taking: "again-1", since: now + 5_900 });
  assert.deepEqual(await lookAt(v, turns, [h2], "running", now + 10_000, { taking: "again-1", since: now + 5_900 }), waits);
  assert.deepEqual(await lookAt(v, turns, [h2], "warm", now + 11_000, { takes: true }), waits);
  forget(v);
  // Queued well after that copy came: never its.
  const w = "t-lag-waits-later";
  const h3 = byMe("h3", "continue", now + 6_000);
  await lookAt(w, turns, [h3], "warm", now + 6_100, { takes: true });
  assert.deepEqual(await lookAt(w, turns, [h3], "warm", now + 10_000, { takes: true }), { drawn: [], listed: ["h3"] });
  forget(w);
});

test("lag: a message put back after its turn failed is listed after the beat, on a device that saw none of it (R2)", async () => {
  for (const failed of [300, 1_200, 1_900]) {
    const t = `t-lag-put-back-${failed}`;
    const now = Date.now();
    const back = byMe("failed-1", "ship it", now + failed);
    const turns = [ag(1), { ...at(2, "ship it"), at: now }, over(3, now + failed)];
    await lookAt(t, turns, [back], "warm", now + 5_000, { takes: true });
    for (const ms of [AHEAD_MS + 100, 60_000]) assert.deepEqual(await lookAt(t, turns, [back], "warm", now + 5_000 + ms, { takes: true }), { drawn: [], listed: ["failed-1"] }, `failed after ${failed}, at ${ms}`);
    forget(t);
  }
});

test("lag: a copy and its turn's end first seen together, the node's clock behind: no ghost, nor listed again (R1)", async () => {
  // A phone woken, a reconnect: the message was seen taken, then all of its turn at once, stamped before that turn began.
  const start = async (t, now, next) => {
    const h1 = byMe("h1", "try again", now - 1_000);
    const h2 = byMe("h2", "and this", now - 500);
    assert.deepEqual(await lookAt(t, [ag(1)], next ? [h1, h2] : [h1], "running", now + 50, { taking: "h1", since: now }), { drawn: ["try again"], listed: next ? ["h2"] : [] });
    return { h1, h2, turns: [ag(1), { ...at(2, "try again"), at: now - 4_700 }, over(3, now - 2_700)] };
  };
  const now = Date.now();
  // The next turn runs by then.
  const t = "t-lag-batch-next";
  const a = await start(t, now, true);
  for (const ms of [100, 60_000]) assert.deepEqual(await lookAt(t, a.turns, [a.h2], "running", now + 4_000 + ms, { taking: "h2", since: now + 4_000 }), { drawn: ["and this"], listed: [] }, `the next turn's alone, at ${ms}`);
  forget(t);
  // The row still says its own runs; then that none does, the queue still behind.
  const u = "t-lag-batch-row";
  const b = await start(u, now, false);
  for (const ms of [3_000, 30_000]) assert.deepEqual(await lookAt(u, b.turns, [b.h1], "running", now + ms, { taking: "h1", since: now }), NOTHING, `the row behind, at ${ms}`);
  for (const ms of [31_000, 45_000]) assert.deepEqual(await lookAt(u, b.turns, [b.h1], "warm", now + ms, { takes: true }), NOTHING, `the queue behind, at ${ms}`);
  assert.deepEqual(await lookAt(u, b.turns, [], "warm", now + 46_000, { takes: true }), NOTHING, "let go");
  forget(u);
});

test("lag: a copy that came just before the row said its message taken, the node's clock behind: no ghost, nor listed again (R1)", async () => {
  // This device's clock with the hub's, or behind it too.
  for (const device of [0, -300, -2_000]) {
    const t = `t-lag-row-trails-${device}`;
    const now = Date.now();
    const h1 = byMe("h1", "try again", now - 50);
    const copy = { ...at(2, "try again"), at: now + 60 - 5_000 };
    const look = (turns, queued, state, ms, more) => lookAt(t, turns, queued, state, now + device + ms, more);
    const taken = { taking: "h1", since: now };
    assert.deepEqual((await look([ag(1)], [h1], "warm", -20, { takes: true })).drawn, ["try again"], "sent");
    // Its turn began at `now`: its copy is here first, then the row, trailing.
    assert.deepEqual(await look([ag(1), copy], [h1], "warm", 100, { takes: true }), NOTHING, "its copy came");
    assert.deepEqual(await look([ag(1), copy], [h1], "running", 200, { ...taken, unsaid: true }), NOTHING, "guessed");
    assert.deepEqual(await look([ag(1), copy], [h1], "running", 300, taken), NOTHING, "said");
    const turns = [ag(1), copy, over(3, now + 4_000 - 5_000)];
    assert.deepEqual(await look(turns, [h1], "running", 4_100, taken), NOTHING, `${device}: answered, the row behind`);
    for (const ms of [4_300, 8_000, 19_000]) assert.deepEqual(await look(turns, [h1], "warm", ms, { takes: true }), NOTHING, `${device}: the queue behind, at ${ms}`);
    assert.deepEqual(await look(turns, [], "warm", 19_100, { takes: true }), NOTHING, "let go");
    forget(t);
  }
  // The row further behind than the whole turn: it says so only once the turn is over.
  const u = "t-lag-row-trails-far";
  const now = Date.now();
  const h1 = byMe("h1", "try again", now - 50);
  const turns = [ag(1), { ...at(2, "try again"), at: now + 60 - 5_000 }, over(3, now + 1_000 - 5_000)];
  await lookAt(u, [ag(1)], [h1], "warm", now - 20, { takes: true });
  await lookAt(u, turns.slice(0, 2), [h1], "warm", now + 100, { takes: true });
  await lookAt(u, turns, [h1], "warm", now + 1_100, { takes: true });
  assert.deepEqual(await lookAt(u, turns, [h1], "running", now + 1_500, { taking: "h1", since: now }), NOTHING, "said only then");
  for (const ms of [2_600, 16_000]) assert.deepEqual(await lookAt(u, turns, [h1], "warm", now + ms, { takes: true }), NOTHING, `the queue behind, at ${ms}`);
  forget(u);
});

test("lag: the first's copy came while this device watched, its message never seen queued: the second's turn still draws it (R1)", async () => {
  for (const clock of [-900, 0]) {
    const t = `t-lag-watched-first-${clock}`;
    const now = Date.now();
    const h2 = byMe("h2", "continue", now + 50);
    await lookAt(t, [ag(1)], [h2], "running", now + 60, { since: now });
    const copy = { ...at(2, "continue"), at: now + 100 + clock };
    await lookAt(t, [ag(1), copy], [h2], "running", now + 200, { since: now });
    const turns = [ag(1), copy, over(3, now + 5_800 + clock)];
    await lookAt(t, turns, [h2], "warm", now + 5_900, { takes: true });
    const since = now + 6_000;
    for (const ms of [50, AHEAD_MS + 100, 60_000]) assert.deepEqual(await lookAt(t, turns, [h2], "running", since + ms, { taking: "h2", since }), { drawn: ["continue"], listed: [] }, `${clock}: taken, at ${ms}`);
    forget(t);
  }
});

// The 15 s bounce (#56789): a message to an idle thread was drawn as sent, then moved to "Queued 1" under a head that
// read "Idle", while all it waited for was the hub.

/** One look at the whole screen: what is drawn as sent, what the strip lists, and the head's word (`Thread.tsx`). */
const screen = async (t, turns, queued, state, now, { taking = null, takes = state === "warm" || state === "asleep", ready = true, since = 0, unsaid = false, lastHow = null, failedAt = 0, cancelledAt = 0, P = null, link = undefined } = {}) => {
  const p = P ?? { pendingFor, aheadOfQueue, drawnAsSent, sentWait };
  const drawn = p.pendingFor(t, turns, queued, state, takes, now, ready, 0, taking, null, since, unsaid, failedAt, cancelledAt);
  const ahead = p.aheadOfQueue(t, turns, queued, now, taking, since, unsaid);
  const word = headWord({ stopping: false, runWord: null, askHolds: false, stuck: false, queued: state === "queued", running: state === "running", waits: p.sentWait(queued, drawn, ahead, state, takes, link, now).waits, lastHow, settled: state === "archived" });
  await settle();
  return { drawn: drawn.map((x) => x.text), listed: queued.filter((m) => !isInlineQueued(m, t) && !p.drawnAsSent(drawn, m) && String(m.id) !== ahead).map((m) => m.id), word };
};
const sentAs = (word, text = "plan the launch") => ({ drawn: [text], listed: [], word });
const TEXT = "plan the launch";
/** One the hub has not said it has: the head says it is being sent from the moment of Send, whatever it said before. */
const onItsWay = sentAs("Sending");
const localRow = (cmd, at) => ({ ...byMe(cmd, TEXT, at), local: true, cmd });
/** Lets go of whatever a thread still draws, so no later test's timers see it. */
const clear = async (t) => {
  for (const x of pendingFor(t, [], [], "", false)) unsent(x.id);
  await settle();
  forget(t);
};

test("bounce: a new thread's first message, 45 s before the hub starts its turn: one bubble throughout, never Idle, never Queued", async () => {
  for (const every of [500, 7_000]) {
    const t = `t-bounce-${every}`;
    const now = Date.now();
    sentNow(t, TEXT, []);
    predictedHere("cmd-b");
    await settle();
    assert.deepEqual(await screen(t, [], [], "asleep", now), onItsWay, "the moment it is sent");
    assert.deepEqual(await screen(t, [], [localRow("cmd-b", now)], "asleep", now + 5), onItsWay, "the device's own copy");
    // The hub's row takes its place, under the hub's id; then the command is answered.
    const row = byMe("01HB", TEXT, now + 20);
    assert.deepEqual(await screen(t, [], [{ ...row, cmd: "cmd-b" }], "asleep", now + 100), sentAs("Starting"), "the hub's id");
    for (let ms = 200; ms <= 45_000; ms += every) assert.deepEqual(await screen(t, [], [row], "asleep", now + ms), sentAs("Starting"), `at ${ms}`);
    const since = now + 45_000;
    assert.deepEqual(await screen(t, [], [row], "running", since + 50, { taking: "01HB", since, unsaid: true }), sentAs("Running"), "admitted");
    assert.deepEqual(await screen(t, [], [row], "running", since + 40_000, { taking: "01HB", since }), sentAs("Running"), "the node slow to take it");
    assert.deepEqual(await screen(t, [], [], "running", since + 41_000, { since }), sentAs("Running"), "out of the queue");
    const turns = [{ ...at(1, TEXT), at: since + 41_500 }];
    assert.deepEqual(await screen(t, turns, [], "running", since + 41_600, { since }), { ...NOTHING, word: "Running" }, "its copy, alone");
    turns.push(over(2, since + 50_000));
    assert.deepEqual(await screen(t, turns, [], "warm", since + 50_100, { lastHow: "done" }), { ...NOTHING, word: "Idle" }, "answered");
    forget(t);
  }
});

test("bounce: held past every timeout, a message is still drawn once its turn takes it at last", async () => {
  const t = "t-bounce-long";
  const now = Date.now();
  sentNow(t, TEXT, []);
  await settle();
  const row = byMe("h1", TEXT, now);
  assert.deepEqual(await screen(t, [], [row], "warm", now, { lastHow: "interrupted" }), sentAs("Starting"), "a stopped thread written in");
  assert.deepEqual(await screen(t, [], [row], "warm", now + 200_000), sentAs("Starting"));
  // The queue lets go of it with the turn's start, its copy yet to come.
  assert.deepEqual(await screen(t, [], [], "running", now + 200_100, { since: now + 200_050 }), sentAs("Running"));
  assert.deepEqual(await screen(t, [], [], "running", now + 230_000, { since: now + 200_050 }), sentAs("Running"));
  assert.deepEqual(await screen(t, [{ ...at(1, TEXT), at: now + 230_050 }], [], "running", now + 230_100, { since: now + 200_050 }), { ...NOTHING, word: "Running" });
  forget(t);
});

test("bounce: its copy and answer in before the row, and before the queue lets go: never beside it, listed, nor said to start", async () => {
  const t = "t-bounce-copy-first";
  const now = Date.now();
  sentNow(t, TEXT, []);
  await settle();
  const row = byMe("h1", TEXT, now);
  for (const ms of [0, 20_000]) assert.deepEqual(await screen(t, [], [row], "asleep", now + ms), sentAs("Starting"));
  const since = now + 30_000;
  const turns = [{ ...at(1, TEXT), at: since + 100 }];
  assert.deepEqual(await screen(t, turns, [row], "asleep", since + 200), { ...NOTHING, word: "Idle" }, "its copy, the row behind");
  assert.deepEqual(await screen(t, turns, [row], "running", since + 400, { taking: "h1", since }), { ...NOTHING, word: "Running" });
  turns.push(over(2, since + 5_000));
  for (const ms of [5_100, 20_000, 46_000]) assert.deepEqual(await screen(t, turns, [row], "warm", since + ms), { ...NOTHING, word: "Idle" }, `answered, the queue behind, at ${ms}`);
  // Written again while the queue still lists the first: the next turn's, not behind the one answered.
  assert.equal(behindQueued([row], "h1"), false);
  sentNow(t, "and the week after", []);
  await settle();
  const next = byMe("h2", "and the week after", since + 46_500);
  for (const ms of [47_000, 80_000]) assert.deepEqual(await screen(t, turns, [row, next], "warm", since + ms), sentAs("Starting", "and the week after"), `the second, at ${ms}`);
  await clear(t);
});

test("bounce: taken back, refused or removed elsewhere while it waits for the hub: gone, and the head Idle again", async () => {
  const now = Date.now();
  const start = async (t, id) => {
    const shown = sentNow(t, TEXT, []);
    await settle();
    for (const ms of [0, 20_000]) assert.deepEqual(await screen(t, [], [byMe(id, TEXT, now)], "asleep", now + ms), sentAs("Starting"));
    return shown;
  };
  const gone = { ...NOTHING, word: "Idle" };
  await start("t-bounce-dropped", "d1");
  droppedHere("d1");
  assert.deepEqual(await screen("t-bounce-dropped", [], [], "asleep", now + 20_100), gone, "taken back here");
  forget("t-bounce-dropped");

  const shown = await start("t-bounce-refused", "d2");
  droppedHere("d2");
  unsent(shown);
  assert.deepEqual(await screen("t-bounce-refused", [], [], "asleep", now + 20_100), gone, "refused");
  forget("t-bounce-refused");

  // Removed on another device: this one cannot tell it from a turn it did not see, so it goes after a few seconds.
  const t = "t-bounce-elsewhere";
  await start(t, "d3");
  const off = now + 60_000;
  assert.equal((await screen(t, [], [], "asleep", off)).word, "Idle");
  assert.deepEqual(await screen(t, [], [], "asleep", off + SETTLE_MS + 1), gone, "removed elsewhere");
  assert.deepEqual(await screen(t, [], [], "asleep", off + SETTLE_MS + 100), gone);
  forget(t);
});

test("bounce: a reconnect while it waits (the row, then the transcript, read again) neither drops nor lists it", async () => {
  const t = "t-bounce-reconnect";
  const now = Date.now();
  sentNow(t, TEXT, []);
  await settle();
  const row = byMe("h1", TEXT, now);
  await screen(t, [], [row], "asleep", now + 20_000);
  for (const ms of [21_000, 150_000]) assert.deepEqual((await screen(t, [], [], "", now + ms, { ready: false, takes: true })).drawn, [TEXT], `the row not read, at ${ms}`);
  assert.deepEqual(await screen(t, [], [row], "asleep", now + 151_000, { ready: false }), sentAs("Starting"));
  // Out of the hub's reach: still the one bubble, said to wait rather than start.
  assert.equal(sentWait([row], pendingFor(t, [], [row], "asleep", true, now + 152_000), null, "asleep", false).waits, "queued");
  assert.deepEqual(await screen(t, [], [row], "asleep", now + 153_000), sentAs("Starting"));
  await clear(t);
});

test("bounce: a reload while it waits for the hub draws it again, and keeps it drawn until its turn", async () => {
  const t = "t-bounce-reload";
  const now = Date.now();
  // A page loaded anew knows none of what the last one sent.
  const P = await load("thread/pending");
  const row = byMe("h1", TEXT, now);
  for (let ms = 20_000; ms <= 60_000; ms += 4_000) assert.deepEqual(await screen(t, [], [row], "asleep", now + ms, { P }), sentAs("Starting"), `at ${ms}`);
  const since = now + 61_000;
  assert.deepEqual(await screen(t, [], [row], "running", since + 50, { taking: "h1", since, P }), sentAs("Running"));
  assert.deepEqual(await screen(t, [], [], "running", since + 100, { since, P }), sentAs("Running"));
  P.forget(t);
});

test("bounce: a message that waits for more than the hub is still the queue's, to edit or remove", async () => {
  const now = Date.now();
  // A slot: drawn a few seconds more, then listed; the wait cancelled, it rests there.
  const t = "t-bounce-slot";
  sentNow(t, TEXT, []);
  await settle();
  const row = byMe("h1", TEXT, now);
  await screen(t, [], [row], "asleep", now);
  assert.deepEqual(await screen(t, [], [row], "queued", now + 30_000), sentAs("Queued"));
  const listed = { drawn: [], listed: ["h1"], word: "Queued" };
  assert.deepEqual(await screen(t, [], [row], "queued", now + 30_000 + SETTLE_MS + 1), listed);
  for (const ms of [50_000, 90_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + ms), listed, `the wait cancelled, at ${ms}`);
  assert.equal((await screen(t, [], [row], "warm", now + 91_000, { lastHow: "interrupted" })).word, "Stopped");
  forget(t);
  // Behind a running turn, and as that turn ends.
  const u = "t-bounce-behind";
  const h2 = byMe("h2", "then this", now);
  for (const ms of [0, 20_000]) assert.deepEqual(await screen(u, [], [h2], "running", now + ms, { since: now - 1_000 }), { drawn: [], listed: ["h2"], word: "Running" });
  assert.deepEqual(await screen(u, [], [h2], "warm", now + 21_000), { drawn: [], listed: ["h2"], word: "Queued" }, "never Idle with it next");
  forget(u);
  // Behind another message no turn has taken yet: the queue's from the start (`Composer.tsx` draws no bubble for it).
  assert.equal(behindQueued([row], null), true);
  assert.equal(behindQueued([], null), false);
  // Behind the hub's too: a turn takes the head of the queue alone, whoever queued it.
  const wake = { ...q("w1", "What happened:", now - 1_000), by: { kind: "hub" } };
  assert.equal(behindQueued([wake], null), true);
  assert.equal(behindQueued([wake], "w1"), false, "answered already, the queue behind");
  const v = "t-bounce-second";
  sentNow(v, TEXT, []);
  await settle();
  for (const ms of [0, 45_000]) assert.deepEqual(await screen(v, [], [row, h2], "asleep", now + ms), { drawn: [TEXT], listed: ["h2"], word: "Starting" });
  await clear(v);
});

test("bounce: its turn failed and the hub put it back: in one place, the head Failed", async () => {
  const t = "t-bounce-failed";
  const now = Date.now();
  sentNow(t, TEXT, []);
  await settle();
  const row = byMe("h1", TEXT, now);
  await screen(t, [], [row], "asleep", now + 20_000);
  await screen(t, [], [row], "running", now + 30_000, { taking: "h1", since: now + 29_900 });
  const back = byMe("failed-1", TEXT, now + 32_000);
  for (const ms of [32_100, 33_000]) {
    const s = await screen(t, [], [back], "warm", now + ms, { lastHow: "failed" });
    assert.equal(s.drawn.length + s.listed.length, 1, `once, at ${ms}: ${J(s)}`);
    assert.equal(s.word, "Failed");
  }
  assert.deepEqual(await screen(t, [], [back], "warm", now + 60_000, { lastHow: "failed" }), { drawn: [], listed: ["failed-1"], word: "Failed" }, "the queue's, to send again or remove");
  forget(t);
});

test("put back shown already (in_transcript): listed while it waits, no bubble once a turn takes it again", async () => {
  const now = Date.now();
  const more = (id, shown) => ({ ...byMe(id, TEXT, now + 32_000), ...(shown ? { in_transcript: true } : {}) });
  // Its copy, by the turn that failed on it, scrolled out of what is loaded: nothing here to match it to.
  const turns = [ag(40)];
  for (const shown of [true, false]) {
    const t = `t-shown-${shown}`;
    const back = more("failed-1", shown);
    assert.deepEqual(await lookAt(t, turns, [back], "warm", now + 40_000), { drawn: [], listed: ["failed-1"] }, "the strip's, to edit, move or remove");
    const taking = await lookAt(t, turns, [back], "running", now + 41_000, { taking: "failed-1", since: now + 40_900 });
    assert.deepEqual(taking, { drawn: shown ? [] : [TEXT], listed: [] }, "no turn's to list; drawn only where its copy is still to come");
    const taken = await lookAt(t, turns, [], "running", now + 42_000);
    assert.deepEqual(taken.drawn, shown ? [] : [TEXT], shown ? "its turn writes no copy: no ghost of it" : "one never shown is drawn until its copy comes");
    await clear(t);
  }
  // Reworded, the hub says it is shown no more: drawn as any other once taken.
  const u = "t-shown-reworded";
  await lookAt(u, turns, [more("failed-2", true)], "queued", now + 40_000);
  await lookAt(u, turns, [{ ...more("failed-2", false), text: "plan it twice" }], "queued", now + 41_000);
  assert.deepEqual((await lookAt(u, turns, [], "running", now + 42_000)).drawn, ["plan it twice"]);
  await clear(u);
});

test("put back shown already, its copy in view: listed for as long as it waits, in neither place while a turn takes it, nor after", async () => {
  const now = Date.now();
  const copy = { ...at(2, TEXT), at: now + 1_000 };
  const turns = [ag(1), copy, over(3, now + 2_000)];
  // Stamped as it was first sent, or as it was put back.
  for (const stamp of [now, now + 2_100]) {
    for (const unsaid of [false, true]) {
      const t = `t-shown-in-view-${stamp - now}-${unsaid}`;
      const back = { ...byMe("failed-1", TEXT, stamp), in_transcript: true };
      const listed = { drawn: [], listed: ["failed-1"] };
      // From the first look, within the beat a copy ahead of its queue is left out for, and long past it.
      for (const ms of [2_200, 2_300, 5_000, 60_000]) {
        assert.deepEqual(await lookAt(t, turns, [back], "warm", now + ms, { takes: true }), listed, `waiting, at ${ms}`);
        assert.deepEqual(await lookAt(t, turns, [back], "queued", now + ms + 50), listed, `waiting for room, at ${ms}`);
      }
      const since = now + 70_000;
      for (const ms of [70_100, 85_000, 105_000]) assert.deepEqual(await lookAt(t, turns, [back], "running", now + ms, { taking: "failed-1", since, unsaid }), NOTHING, `taken, however slow its start: ${ms}`);
      assert.deepEqual(await lookAt(t, turns, [], "running", now + 106_000, { since }), NOTHING, "out of the queue");
      const answered = [...turns, over(5, now + 107_000)];
      assert.deepEqual(await lookAt(t, answered, [], "warm", now + 107_100, { takes: true }), NOTHING, "answered");
      await clear(t);
    }
  }
  // Its turn could not start: it waits again under the same id, and is listed again.
  const u = "t-shown-refused";
  const back = { ...byMe("failed-1", TEXT, now), in_transcript: true };
  await lookAt(u, turns, [back], "running", now + 3_000, { taking: "failed-1", since: now + 2_900 });
  assert.deepEqual(await lookAt(u, turns, [back], "warm", now + 4_000, { takes: true }), { drawn: [], listed: ["failed-1"] });
  await clear(u);
});

test("put back shown already, another message moved before it while a turn takes it: only the other is listed", async () => {
  const now = Date.now();
  const turns = [ag(1), { ...at(2, TEXT), at: now - 9_000 }, over(3, now - 8_000)];
  const back = { ...byMe("failed-1", TEXT, now - 8_000), in_transcript: true };
  // Other words, or the same ones: neither is what the turn takes.
  for (const words of ["then deploy", TEXT]) {
    const t = `t-shown-moved-${words}`;
    const next = byMe("h5", words, now - 5_000);
    assert.deepEqual(await lookAt(t, turns, [back, next], "warm", now, { takes: true }), { drawn: [], listed: ["failed-1", "h5"] }, "both wait");
    const since = now + 1_000;
    const taking = { taking: "failed-1", since };
    assert.deepEqual(await lookAt(t, turns, [back, next], "running", now + 1_100, taking), { drawn: [], listed: ["h5"] }, "taken from the head");
    for (const ms of [1_200, 5_000, 60_000]) assert.deepEqual(await lookAt(t, turns, [next, back], "running", now + ms, taking), { drawn: [], listed: ["h5"] }, `the other moved before it, at ${ms}`);
    assert.deepEqual(await lookAt(t, turns, [next], "running", now + 61_000, { since }), { drawn: [], listed: ["h5"] }, "its node has it");
    // Its turn could not start: both wait again, in the order they were put in.
    assert.deepEqual(await lookAt(t, turns, [next, back], "queued", now + 62_000), { drawn: [], listed: ["h5", "failed-1"] });
    await clear(t);
  }
});

test("put back shown already: the same words sent anew are a message of their own, and never hide it", async () => {
  const t = "t-shown-same-words";
  const now = Date.now();
  const turns = [ag(1), { ...at(2, TEXT), at: now - 9_000 }, over(3, now - 8_000)];
  const back = { ...byMe("failed-1", TEXT, now - 8_000), in_transcript: true };
  assert.deepEqual(await lookAt(t, turns, [back], "warm", now, { takes: true }), { drawn: [], listed: ["failed-1"] });
  sentNow(t, TEXT, []);
  await settle();
  // Sent, its own row not here yet: drawn as sent, and the one put back still listed.
  assert.deepEqual(await lookAt(t, turns, [back], "warm", now + 100, { takes: true }), { drawn: [TEXT], listed: ["failed-1"] });
  // Its row: behind the one put back, which the turn takes first.
  const fresh = byMe("h5", TEXT, now + 50);
  await lookAt(t, turns, [back, fresh], "warm", now + 200, { takes: true });
  assert.ok((await lookAt(t, turns, [back, fresh], "warm", now + 300, { takes: true })).listed.includes("failed-1"), "still listed");
  // The turn takes the one put back, then the new one, whose copy comes.
  const since = now + 1_000;
  await lookAt(t, turns, [back, fresh], "running", now + 1_100, { taking: "failed-1", since });
  const behind = await lookAt(t, turns, [fresh], "running", now + 9_000, { since });
  assert.equal(behind.drawn.length + behind.listed.length, 1, `the new one in one place: ${J(behind)}`);
  const answered = [...turns, over(5, now + 10_000)];
  const next = now + 10_200;
  const taken = await lookAt(t, answered, [fresh], "running", now + 10_300, { taking: "h5", since: next });
  assert.deepEqual(taken, { drawn: [TEXT], listed: [] }, "its own turn takes it: drawn until its copy comes");
  const landed = [...answered, { ...at(6, TEXT), at: now + 10_400 }];
  assert.deepEqual(await lookAt(t, landed, [], "running", now + 10_500, { since: next }), NOTHING);
  await clear(t);
});

test("lag: two of the same words, both copies in before the row says the first is taken: each keeps its own (n1)", async () => {
  const t = "t-lag-two-copies";
  const S = Date.now();
  // The node's clock 5 s behind, the row 4.5 s behind the transcript.
  const h1 = byMe("h1", "continue", S - 60);
  const h2 = byMe("h2", "continue", S - 40);
  const c1 = { ...at(2, "continue"), at: S + 60 - 5_000 };
  const c2 = { ...at(5, "continue"), at: S + 4_260 - 5_000 };
  await lookAt(t, [ag(1)], [h1, h2], "warm", S - 20, { takes: true });
  await lookAt(t, [ag(1), c1], [h1, h2], "warm", S + 100, { takes: true });
  const turns = [ag(1), c1, over(3, S + 4_060 - 5_000)];
  await lookAt(t, turns, [h1, h2], "warm", S + 4_100, { takes: true });
  turns.push(c2);
  await lookAt(t, turns, [h1, h2], "warm", S + 4_300, { takes: true });
  assert.deepEqual((await lookAt(t, turns, [h1, h2], "running", S + 4_500, { taking: "h1", since: S })).drawn, [], "the first");
  turns.push(over(6, S + 6_000 - 5_000));
  const second = { taking: "h2", since: S + 4_200 };
  for (const ms of [8_700, 11_000, 15_000]) assert.deepEqual(await lookAt(t, turns, [h2], "running", S + ms, second), NOTHING, `the second, at ${ms}`);
  assert.deepEqual(await lookAt(t, turns, [], "warm", S + 16_000, { takes: true }), NOTHING);
  forget(t);
});

test("lag: the row trails the whole answer, the node's clock behind and this device's a little: not shown again (n2)", async () => {
  const t = "t-lag-long-trail";
  const S = Date.now();
  const h1 = byMe("h1", "try again", S - 50);
  const copy = { ...at(2, "try again"), at: S + 60 - 5_000 };
  const turns = [ag(1), copy, over(3, S + 4_060 - 5_000)];
  const look = (xs, queued, state, ms, more) => lookAt(t, xs, queued, state, S - 300 + ms, more);
  await look([ag(1)], [h1], "warm", -20, { takes: true });
  await look([ag(1), copy], [h1], "warm", 100, { takes: true });
  await look(turns, [h1], "warm", 4_100, { takes: true });
  for (const ms of [8_000, 11_000]) assert.deepEqual(await look(turns, [h1], "running", ms, { taking: "h1", since: S }), NOTHING, `the row, at ${ms}`);
  for (const ms of [12_100, 26_000]) assert.deepEqual(await look(turns, [h1], "warm", ms, { takes: true }), NOTHING, `the queue behind, at ${ms}`);
  assert.deepEqual(await look(turns, [], "warm", 26_100, { takes: true }), NOTHING);
  forget(t);
});

// Review 1 (#58538): what the hub leaves resting is always the queue's to show in the end, where it can be edited or
// removed, never "Starting" for good.

test("rest: the row read a look late, as on any reload: a message resting since long before is listed, not said to start (P1-1)", async () => {
  for (const age of [3 * 3_600_000, RESTS_MS + 1_000]) {
    const t = `t-rest-late-row-${age}`;
    const now = Date.now();
    const old = byMe(`old-${age}`, TEXT, now - age);
    await screen(t, [], [], "", now, { ready: false, takes: true });
    await screen(t, [], [], "", now + 100, { takes: true });
    assert.deepEqual(await screen(t, [], [old], "warm", now + 200), sentAs("Queued"), "a few seconds, as ever");
    for (const ms of [16_000, 3_600_000]) assert.deepEqual(await screen(t, [], [old], "warm", now + ms), { drawn: [], listed: [old.id], word: "Queued" }, `at ${ms}`);
    forget(t);
  }
});

test("rest: a wait cancelled, the thread left and opened again: listed from the first look (P1-1)", async () => {
  const t = "t-rest-reopened";
  const now = Date.now();
  const row = byMe("rest-1", TEXT, now);
  const listed = { drawn: [], listed: ["rest-1"], word: "Queued" };
  await screen(t, [], [row], "queued", now);
  assert.deepEqual(await screen(t, [], [row], "warm", now + 5_000), listed, "cancelled");
  forget(t);
  await screen(t, [], [], "", now + 9_900, { ready: false, takes: true });
  for (const ms of [10_000, 30_000, 3_600_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + ms), listed, `opened again, at ${ms}`);
  // Its turn takes it at last: drawn as sent, as any.
  assert.deepEqual(await screen(t, [], [row], "running", now + 3_700_000, { taking: "rest-1", since: now + 3_699_900 }), sentAs("Running"));
  forget(t);
});

test("rest: a passing look with no row neither forgets that a message rests nor restarts its wait (P1-1)", async () => {
  const t = "t-rest-blink";
  const now = Date.now();
  const h2 = byMe("rest-2", TEXT, now);
  await screen(t, [], [h2], "queued", now);
  await screen(t, [], [h2], "warm", now + 20_000);
  await screen(t, [], [], "", now + 21_000, { ready: false, takes: true });
  assert.equal((await screen(t, [], [h2], "warm", now + 22_000)).word, "Queued");
  assert.deepEqual((await screen(t, [], [h2], "warm", now + 23_000)).listed, ["rest-2"]);
  forget(t);
});

test("rest: a turn the hub could not start leaves its message under its own id: Failed, and the queue's again (P1-2)", async () => {
  const failed = { lastHow: "failed" };
  for (const mine of [true, false]) {
    const t = `t-rest-failed-${mine}`;
    const now = Date.now();
    const row = byMe(`rf-${mine}`, TEXT, now);
    if (mine) sentNow(t, TEXT, []);
    await settle();
    assert.deepEqual(await screen(t, [], [row], "asleep", now + 30_000), sentAs("Starting"));
    const since = now + 40_000;
    assert.deepEqual(await screen(t, [], [row], "running", since + 100, { taking: row.id, since, unsaid: true }), sentAs("Running"));
    const s = { ...failed, failedAt: since + 200 };
    const first = await screen(t, [], [row], "warm", since + 300, s);
    assert.equal(first.word, "Failed", "at once");
    assert.equal(first.drawn.length + first.listed.length, 1);
    for (const ms of [AHEAD_MS + 400, 130_000, 7_200_000]) assert.deepEqual(await screen(t, [], [row], "warm", since + ms, s), { drawn: [], listed: [row.id], word: "Failed" }, `mine ${mine}, at ${ms}`);
    // Tried again once something changed: on its way as any other.
    const again = since + 7_300_000;
    assert.deepEqual(await screen(t, [], [row], "running", again + 100, { taking: row.id, since: again }), sentAs("Running"));
    forget(t);
  }
});

test("rest: a device that missed the turn that failed says Failed too, and one written after it is on its way (P1-2)", async () => {
  const now = Date.now();
  const row = byMe("rm-1", TEXT, now);
  const s = { lastHow: "failed", failedAt: now + 500 };
  // Opened after it.
  const t = "t-rest-missed-late";
  assert.equal((await screen(t, [], [row], "warm", now + 60_000, s)).word, "Failed");
  assert.deepEqual(await screen(t, [], [row], "warm", now + 60_000 + AHEAD_MS + 100, s), { drawn: [], listed: ["rm-1"], word: "Failed" });
  forget(t);
  // Sent from here, the running row never seen.
  const u = "t-rest-missed-here";
  sentNow(u, TEXT, []);
  await settle();
  await screen(u, [], [row], "asleep", now + 100);
  assert.equal((await screen(u, [], [row], "warm", now + 1_000, s)).word, "Failed");
  assert.deepEqual(await screen(u, [], [row], "warm", now + 1_100 + AHEAD_MS, s), { drawn: [], listed: ["rm-1"], word: "Failed" });
  forget(u);
  // A failure from before it was sent says nothing of it, even by a device clock behind the hub's.
  const v = "t-rest-after-failed";
  sentNow(v, TEXT, []);
  await settle();
  const before = { lastHow: "failed", failedAt: now + 2_000 };
  assert.deepEqual(await screen(v, [], [localRow("cmd-rm", now)], "warm", now, before), onItsWay);
  for (const ms of [100, 45_000]) assert.deepEqual(await screen(v, [], [{ ...byMe("rm-2", TEXT, now + 2_050), cmd: "cmd-rm" }], "warm", now + ms, before), sentAs("Starting"), `at ${ms}`);
  await clear(v);
  assert.equal(turnFailedAt({ last_turn: { how: "failed", at: 5 } }), 5);
  assert.equal(turnFailedAt({ last_turn: { how: "completed", at: 5 } }), 0);
  assert.equal(turnFailedAt(null), 0);
});

test("rest: no hold is for good: a message the hub never takes, for a reason it does not say, is listed in the end", async () => {
  for (const mine of [true, false]) {
    const t = `t-rest-cap-${mine}`;
    const now = Date.now();
    const row = byMe(`rc-${mine}`, TEXT, now);
    if (mine) sentNow(t, TEXT, []);
    await settle();
    for (const ms of [0, 300_000, RESTS_MS - 1_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + ms), sentAs("Starting"), `mine ${mine}, at ${ms}`);
    await screen(t, [], [row], "warm", now + RESTS_MS + 1_000);
    for (const ms of [20_000, 3_600_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + RESTS_MS + ms), { drawn: [], listed: [row.id], word: "Queued" }, `mine ${mine}, past the cap by ${ms}`);
    forget(t);
  }
});

test("rest: two quick sends, the first's copy ahead of the row: the second stays queued until its own turn (P2-1)", async () => {
  const t = "t-rest-two-sends";
  const now = Date.now();
  const NEXT = "and the week after";
  sentNow(t, TEXT, []);
  await settle();
  const h1 = byMe("two-1", TEXT, now);
  const h2 = byMe("two-2", NEXT, now + 500);
  const since = now + 3_000;
  assert.deepEqual(await screen(t, [], [h1], "asleep", now + 100), sentAs("Starting"));
  assert.deepEqual(await screen(t, [], [h1, h2], "asleep", now + 600), { drawn: [TEXT], listed: ["two-2"], word: "Starting" });
  const turns = [{ ...at(1, TEXT), at: since + 60 }];
  const second = async (state, ms, more) => {
    const s = await screen(t, turns, [h1, h2], state, since + ms, more);
    assert.deepEqual([s.drawn, s.listed], [[], ["two-2"]], `${state}, at ${ms}`);
    assert.notEqual(s.word, "Idle");
  };
  for (const ms of [100, 2_000]) await second("asleep", ms);
  await second("running", 2_500, { taking: "two-1", since });
  turns.push(over(2, since + 5_000));
  for (const ms of [5_100, 9_000]) await second("warm", ms);
  const own = { taking: "two-2", since: since + 10_000 };
  assert.deepEqual(await screen(t, turns, [h2], "running", since + 10_100, own), sentAs("Running", NEXT), "its own turn");
  turns.push({ ...at(4, NEXT), at: since + 10_200 });
  assert.deepEqual(await screen(t, turns, [h2], "running", since + 10_300, own), { ...NOTHING, word: "Running" });
  forget(t);
});

test("rest: a turn over with its message still queued, for no reason said: not said to start again, then listed (P1-2)", async () => {
  for (const mine of [true, false]) {
    const t = `t-rest-turned-${mine}`;
    const now = Date.now();
    const row = byMe(`rt-${mine}`, TEXT, now);
    if (mine) sentNow(t, TEXT, []);
    await settle();
    await screen(t, [], [row], "asleep", now + 100);
    await screen(t, [], [row], "running", now + 1_100, { taking: row.id, since: now + 1_000 });
    // Its copy may be a little behind: drawn a few seconds more, never listed at once.
    assert.deepEqual(await screen(t, [], [row], "warm", now + 2_000), sentAs("Queued"), `mine ${mine}`);
    for (const ms of [SETTLE_MS + 100, 300_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + 2_000 + ms), { drawn: [], listed: [row.id], word: "Queued" }, `mine ${mine}, at ${ms}`);
    forget(t);
  }
});

test("rest: the hub's id taking the device's place across a look with no row: still one message (P1-1)", async () => {
  const t = "t-rest-blink-swap";
  const now = Date.now();
  sentNow(t, TEXT, []);
  predictedHere("cmd-blink");
  await settle();
  assert.deepEqual(await screen(t, [], [localRow("cmd-blink", now)], "asleep", now), onItsWay);
  await screen(t, [], [], "", now + 100, { ready: false, takes: true });
  for (const ms of [200, 45_000]) assert.deepEqual(await screen(t, [], [byMe("blink-1", TEXT, now + 50)], "asleep", now + ms), sentAs("Starting"), `at ${ms}`);
  await clear(t);
});

// Follow-ups to #56789 (#58538, #58686).

test("lag: two of the same words, the row past the first's whole answer, the node's clock 3 s behind: each keeps its own", async () => {
  // This device's clock with the hub's, or a little off it.
  for (const device of [0, -300, 300]) {
    const t = `t-lag-two-trail-${device}`;
    const S = Date.now();
    const node = (ms) => S + ms - 3_000;
    const h1 = byMe(`tt1${device}`, "continue", S - 60);
    const h2 = byMe(`tt2${device}`, "continue", S - 40);
    const look = (turns, queued, state, ms, more) => lookAt(t, turns, queued, state, S + device + ms, more);
    const turns = [ag(1)];
    await look(turns, [h1, h2], "warm", -20, { takes: true });
    turns.push({ ...at(2, "continue"), at: node(60) });
    await look(turns, [h1, h2], "warm", 100, { takes: true });
    turns.push(over(3, node(4_060)));
    await look(turns, [h1, h2], "warm", 4_100, { takes: true });
    // The second's copy is stamped past when the first's turn began, by the hub's clock.
    turns.push({ ...at(5, "continue"), at: node(4_260) });
    await look(turns, [h1, h2], "warm", 4_300, { takes: true });
    assert.deepEqual((await look(turns, [h1, h2], "running", 4_500, { taking: h1.id, since: S })).drawn, [], `${device}: the first`);
    turns.push(over(6, node(6_000)));
    const second = { taking: h2.id, since: S + 4_200 };
    for (const ms of [6_100, 11_000, 60_000]) assert.deepEqual(await look(turns, [h2], "running", ms, second), NOTHING, `${device}: the second, at ${ms}`);
    assert.deepEqual(await look(turns, [], "warm", 60_100, { takes: true }), NOTHING);
    forget(t);
  }
});

test("lag: two of the same words, the first's turn over with nothing written, the row past all of it: each keeps its own (#61866)", async () => {
  // A node's clock a moment behind the hub's is enough: the first's copy is stamped just before its turn began.
  for (const clock of [-100, -1_000, -3_000])
    for (const device of [0, -300, 300]) {
      const t = `t-lag-two-empty-${clock}-${device}`;
      const S = Date.now();
      const node = (ms) => S + ms + clock;
      const h1 = byMe(`te1${clock}${device}`, "continue", S - 60);
      const h2 = byMe(`te2${clock}${device}`, "continue", S - 40);
      const look = (turns, queued, state, ms, more) => lookAt(t, turns, queued, state, S + device + ms, more);
      await look([ag(1)], [h1, h2], "warm", -20, { takes: true });
      const c1 = { ...at(2, "continue"), at: node(60) };
      await look([ag(1), c1], [h1, h2], "warm", 100, { takes: true });
      // Its turn says nothing: its end is on the part before its message (blocks.ts), with no time of its own.
      const turns = [{ ...ag(1), live: false, ended: 3 }, c1];
      await look(turns, [h1, h2], "warm", 4_100, { takes: true });
      turns.push({ ...at(5, "continue"), at: node(4_260) });
      await look(turns, [h1, h2], "warm", 4_300, { takes: true });
      assert.deepEqual((await look(turns, [h1, h2], "running", 4_500, { taking: h1.id, since: S })).drawn, [], `${clock}/${device}: the first`);
      turns.push(over(6, node(6_000)));
      const second = { taking: h2.id, since: S + 4_200 };
      for (const ms of [6_100, 11_000, 60_000]) assert.deepEqual(await look(turns, [h2], "running", ms, second), NOTHING, `${clock}/${device}: the second, at ${ms}`);
      assert.deepEqual(await look(turns, [], "warm", 60_100, { takes: true }), NOTHING);
      forget(t);
    }
});

test("lag: an earlier message's copy, seen just before a turn began or along with its own, is never taken for the one it took", async () => {
  // The earlier one's, sent elsewhere and never seen queued here, answered at once: seen as it came, or all together.
  for (const together of [false, true]) {
    const t = `t-lag-quick-before-${together}`;
    const S = Date.now();
    const h1 = byMe(`qb1${together}`, "continue", S - 60);
    const h2 = byMe(`qb2${together}`, "continue", S + 200);
    const c0 = { ...at(2, "continue"), at: S - 1_500 };
    const turns = [ag(1), c0, over(3, S - 200), { ...at(5, "continue"), at: S + 60 }];
    await lookAt(t, [ag(1)], [], "warm", S - 5_000, { takes: true });
    if (!together) await lookAt(t, [ag(1), c0], [], "running", S - 1_450, { since: S - 1_550 });
    assert.deepEqual(await lookAt(t, turns, [h1], "running", S + 150, { taking: h1.id, since: S }), NOTHING, "the turn's own copy is in");
    // Its own from then on: the next of the same words is drawn while its copy is to come, never hidden by that one.
    assert.deepEqual((await lookAt(t, turns, [h2], "running", S + 9_100, { taking: h2.id, since: S + 9_000 })).drawn, ["continue"], `together ${together}`);
    forget(t);
  }
});

test("rest: refused, then waiting for a slot, then that wait cancelled: listed throughout, never drawn as sent again (M1)", async () => {
  for (const mine of [true, false])
    for (const still of [true, false]) {
      const t = `t-rest-slot-again-${mine}-${still}`;
      const now = Date.now();
      const row = byMe(`rs-${mine}-${still}`, TEXT, now);
      if (mine) sentNow(t, TEXT, []);
      await settle();
      const failed = { lastHow: "failed", failedAt: now + 1_100 };
      await screen(t, [], [row], "asleep", now + 100);
      await screen(t, [], [row], "running", now + 1_000, { taking: row.id, since: now + 900 });
      await screen(t, [], [row], "warm", now + 1_200, failed);
      const listed = { drawn: [], listed: [row.id], word: "Failed" };
      assert.deepEqual(await screen(t, [], [row], "warm", now + 1_300 + AHEAD_MS, failed), listed, "refused");
      assert.deepEqual(await screen(t, [], [row], "queued", now + 20_000, failed), { ...listed, word: "Queued" }, "a slot's");
      // Whether its last turn is still said to have failed or not.
      const then = still ? failed : {};
      for (const ms of [30_000, 30_100, 34_000, 60_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + ms, then), still ? listed : { ...listed, word: "Queued" }, `mine ${mine}, still ${still}, at ${ms}`);
      forget(t);
    }
});

test("rest: from a turn straight to a slot's wait, never seen at rest between: the queue's within a few seconds", async () => {
  const t = "t-rest-turn-to-slot";
  const now = Date.now();
  const row = byMe("rts-1", TEXT, now);
  sentNow(t, TEXT, []);
  await settle();
  await screen(t, [], [row], "asleep", now + 100);
  await screen(t, [], [row], "running", now + 1_000, { taking: "rts-1", since: now + 900 });
  await screen(t, [], [row], "queued", now + 2_000);
  const listed = { drawn: [], listed: ["rts-1"], word: "Queued" };
  assert.deepEqual(await screen(t, [], [row], "queued", now + 2_100 + SETTLE_MS), listed);
  for (const ms of [0, 5_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + 20_000 + ms), listed, `cancelled, at ${ms}`);
  forget(t);
});

test("rest: a turn refused that this device never saw run: listed from the first look, at each opening (M2)", async () => {
  const t = "t-rest-refused-unseen";
  const now = Date.now();
  const row = byMe("ru-1", TEXT, now);
  const s = { lastHow: "failed", failedAt: now + 500 };
  const listed = { drawn: [], listed: ["ru-1"], word: "Failed" };
  for (const opened of [10_000, 70_000, 130_000]) {
    await screen(t, [], [], "", now + opened - 100, { ready: false, takes: true });
    for (const ms of [0, 1_000, AHEAD_MS + 100]) assert.deepEqual(await screen(t, [], [row], "warm", now + opened + ms, s), listed, `opened at ${opened}, after ${ms}`);
    forget(t);
  }
  // Its failure said no more: at rest all the same.
  assert.deepEqual(await screen(t, [], [row], "warm", now + 200_000), { ...listed, word: "Queued" });
  forget(t);
});

test("wake: nothing past due wakes the drawing again and again where only the row can change it (M3)", async () => {
  const soon = (P) => P.wakeDue() - Date.now();
  // Held past the limit, then the row unread or gone.
  const now = Date.now();
  const row = byMe("wk-1", TEXT, now);
  const B = await load("thread/pending");
  B.sentNow("t-wake-late", TEXT, []);
  await settle();
  B.pendingFor("t-wake-late", [], [row], "asleep", true, now);
  for (const ms of [RESTS_MS + 1_000, RESTS_MS + 60_000]) {
    assert.equal(B.pendingFor("t-wake-late", [], [], "", true, now + ms, false).length, 1, "drawn still, the row unread");
    assert.ok(soon(B) > 1_000, `held, the row unread at ${ms}: next in ${soon(B)}`);
  }
  // The row back: the queue's soon after.
  const back = now + RESTS_MS + 61_000;
  B.pendingFor("t-wake-late", [], [row], "warm", true, back);
  assert.deepEqual(B.pendingFor("t-wake-late", [], [row], "warm", true, back + SETTLE_MS + 1), []);
  // Sent, no row of it anywhere: next looked at when it is given up, not over and over until then.
  const C = await load("thread/pending");
  C.sentNow("t-wake-norow", TEXT, []);
  await settle();
  for (const state of ["warm", ""]) {
    assert.equal(C.pendingFor("t-wake-norow", [], [], state, true, now + 20_000).length, 1);
    assert.ok(soon(C) > 60_000, `no row, ${state || "unread"}: next in ${soon(C)}`);
  }
});

test("bounce: a message behind the hub's own, on an idle thread: the queue's from the start, the head never Idle", async () => {
  const now = Date.now();
  const wake = { ...q("told:w1", "What happened:\n- The build ended.", now - 1_000), by: { kind: "hub" } };
  const mine = byMe("bh-1", TEXT, now);
  const t = "t-bounce-hub-first";
  assert.equal((await screen(t, [], [wake], "warm", now - 500)).word, "Idle", "the hub's alone");
  const listed = { drawn: [], listed: ["bh-1"], word: "Queued" };
  for (const ms of [0, 14_000, 16_000, 45_000]) assert.deepEqual(await screen(t, [], [wake, mine], "warm", now + ms), listed, `at ${ms}`);
  assert.equal((await screen(t, [], [wake, mine], "warm", now + 45_500, { takes: false })).word, "Queued", "an ask holds it");
  // The hub's turn first, then its own.
  const since = now + 46_000;
  assert.deepEqual(await screen(t, [], [wake, mine], "running", since + 100, { taking: wake.id, since }), { ...listed, word: "Running" });
  assert.deepEqual(await screen(t, [], [mine], "warm", since + 9_000), listed);
  assert.deepEqual(await screen(t, [], [mine], "running", since + 10_100, { taking: "bh-1", since: since + 10_000 }), sentAs("Running"));
  forget(t);
});

test("rest: a wait cancelled, then a reload or another device: listed from the first look, as the row says (M4)", async () => {
  const now = Date.now();
  const row = byMe("wc-1", TEXT, now);
  const cancelledAt = now + 5_000;
  const listed = { drawn: [], listed: ["wc-1"], word: "Queued" };
  // A page that knows nothing of it.
  const P = await load("thread/pending");
  const t = "t-rest-cancelled-reload";
  for (const ms of [6_000, 20_000, 300_000]) assert.deepEqual(await screen(t, [], [row], "asleep", now + ms, { cancelledAt, P }), listed, `at ${ms}`);
  // A turn takes it at last (the row says no more of the wait).
  assert.deepEqual(await screen(t, [], [row], "running", now + 301_000, { taking: "wc-1", since: now + 300_900, P }), sentAs("Running"));
  P.forget(t);
  // One sent after it is on its way, as any; by the hub's clock alone, never this device's own copy.
  const u = "t-rest-cancelled-after";
  sentNow(u, TEXT, []);
  await settle();
  assert.deepEqual(await screen(u, [], [localRow("cmd-wc", now + 4_000)], "asleep", now + 5_100, { cancelledAt }), onItsWay);
  for (const ms of [5_200, 45_000]) assert.deepEqual(await screen(u, [], [{ ...byMe("wc-2", TEXT, now + 5_100), cmd: "cmd-wc" }], "asleep", now + ms, { cancelledAt }), sentAs("Starting"), `at ${ms}`);
  await clear(u);
  assert.equal(waitCancelledAt({ wait_cancelled_at: 7 }), 7);
  assert.equal(waitCancelledAt({}), 0, "never cancelled, or a hub from before it said");
  assert.equal(waitCancelledAt(null), 0);
});

// Step 3 audit (#59515) and Review 1 (#59529) of the follow-ups: the first's copy is never an earlier message's.

test("lag: an earlier message's copy, its turn over before this one began, is never taken for the one it took, however late the real one comes (P2-2)", async () => {
  // By the hub's clock against when the turn began: when the earlier copy was written, its turn's end and when it was
  // seen; the same of the turn's own copy; when the row says the turn runs; and the next turn, of the same words.
  const cases = {
    "a slow delivery": { was: [-1_500, -200, -1_400], own: [1_500, 2_400, 1_600], row: 1_700, next: 2_500, look: 2_550 },
    "this device 2 s ahead": { was: [-3_000, -1_000, -900], own: [100, 1_500, 2_200], row: 2_300, next: 1_600, look: 3_700 },
    "this device 2 s behind": { was: [-1_500, -200, -3_400], own: [1_500, 2_400, -400], row: -300, next: 2_500, look: 550 },
  };
  for (const [name, c] of Object.entries(cases)) {
    const t = `t-lag-over-before-${name.replaceAll(" ", "-")}`;
    const S = Date.now();
    const h1 = byMe(`ob1-${name}`, "continue", S - 60);
    const h2 = byMe(`ob2-${name}`, "continue", S + c.next - 100);
    const turns = [ag(1)];
    await lookAt(t, turns, [], "warm", S - 8_000, { takes: true });
    turns.push({ ...at(2, "continue"), at: S + c.was[0] });
    await lookAt(t, turns, [], "running", S + c.was[2], { since: S + c.was[0] - 50 });
    turns.push(over(3, S + c.was[1]), { ...at(5, "continue"), at: S + c.own[0] });
    await lookAt(t, turns, [h1], "warm", S + c.own[2], { takes: true });
    assert.deepEqual(await lookAt(t, turns, [h1], "running", S + c.row, { taking: h1.id, since: S }), NOTHING, `${name}: its own copy is in`);
    turns.push(over(6, S + c.own[1]));
    // That copy is the first's for good: the next of the same words is drawn until its own comes.
    assert.deepEqual((await lookAt(t, turns, [h2], "running", S + c.look, { taking: h2.id, since: S + c.next })).drawn, ["continue"], `${name}: the next`);
    turns.push({ ...at(8, "continue"), at: S + c.next + 1_300 });
    assert.deepEqual(await lookAt(t, turns, [h2], "running", S + c.look + 1_400, { taking: h2.id, since: S + c.next }), NOTHING, `${name}: the next's own`);
    forget(t);
  }
});

test("lag: of three copies of the same words, the one that came nearest to when the turn began is its, not the oldest (P2-2)", async () => {
  const t = "t-lag-three-copies";
  const S = Date.now();
  // The node's clock 1 s behind, so the next message's copy is the only one stamped after this turn began.
  const node = (ms) => S + ms - 1_000;
  const [h1, h2, h3] = [["tc1", -60], ["tc2", 900], ["tc3", 2_500]].map(([id, ms]) => byMe(id, "continue", S + ms));
  const turns = [ag(1)];
  await lookAt(t, turns, [], "warm", S - 8_000, { takes: true });
  // The oldest, which nothing answered: where its turn ended is not known.
  turns.push({ ...at(2, "continue"), at: node(-1_500) });
  await lookAt(t, turns, [], "running", S - 1_400, { since: S - 1_550 });
  turns.push({ ...at(5, "continue"), at: node(60) });
  await lookAt(t, turns, [h1], "warm", S + 100, { takes: true });
  turns.push(over(6, node(1_500)), { ...at(8, "continue"), at: node(1_760) });
  await lookAt(t, turns, [h1, h2], "warm", S + 1_860, { takes: true });
  assert.deepEqual((await lookAt(t, turns, [h1, h2], "running", S + 1_900, { taking: h1.id, since: S })).drawn, [], "the first");
  assert.deepEqual(await lookAt(t, turns, [h2], "running", S + 1_950, { taking: h2.id, since: S + 1_700 }), NOTHING, "the second");
  turns.push(over(9, node(2_900)));
  assert.deepEqual((await lookAt(t, turns, [h3], "running", S + 3_050, { taking: h3.id, since: S + 3_000 })).drawn, ["continue"], "the third, its copy yet to come: neither of theirs");
  forget(t);
});

// #24966: Send on a phone with a PNG placed among formatted words, over a line 500 ms slow each way. The composer clears
// at Send; the message is drawn as sent from that moment, once, in the composer's words (the chip as a chip), through
// the device's own queued copy, the hub's entry in the hub's words (the chip written in as a link, the list and block
// after them), the turn taking it, and until its copy comes. Never zero bubbles, never two.
const ATT = "att_01M9G78RXTJ85ZRKCV6SQNH5RN";
const WORDS = `QA pending transition — reply OK and take no action.\n\n- first bullet\n- second bullet\n\n[[pill:att:${ATT}:shot.png]]`;
const ATT_BLOCK = `\`\`\`pill-attached\n{"v":1,"notes":[],"refs":[],"events":[],"attachments":[{"id":"${ATT}","name":"shot.png","mime":"image/png","inline":true}]}\n\`\`\``;
const HUB_WORDS = `QA pending transition — reply OK and take no action.\n\n- first bullet\n- second bullet\n\n![shot.png (${ATT})](pill-att://${ATT})\n\nAttached:\n\n${ATT_BLOCK}`;
const member = (id, text, at, extra = {}) => ({ id, text, at, mentions: [], by: { kind: "member", member: "mem_me" }, ...extra });

test("the same message in the composer's words and in the hub's: chips by what they name, the list after them left out", () => {
  assert.equal(carriedKey(WORDS), carriedKey(HUB_WORDS));
  assert.equal(carriedKey(`see [[pill:ref:thread:thr_01M9YY8N32NVB4116YXFKHKMRV]] now`), carriedKey(`see [thread: "Plan" (thr_01M9YY8N32NVB4116YXFKHKMRV)](pill-ref://thread/thr_01M9YY8N32NVB4116YXFKHKMRV) now\n\nAttached:\n\n\`\`\`pill-attached\n{"v":1}\n\`\`\``));
  assert.equal(carriedKey(`open [[pill:file::/tmp/a b.txt]]`), carriedKey(`open [file: a b.txt (/tmp/a b.txt)](pill-file:///tmp/a%20b.txt)\n\nAttached:\n\n\`\`\`pill-attached\n{"v":1}\n\`\`\``));
  assert.notEqual(carriedKey(WORDS), carriedKey(WORDS.replace(ATT, "att_01M9G78RXTJ85ZRKCV6SQNH5RM")), "another upload");
  assert.notEqual(carriedKey(WORDS), carriedKey(WORDS.replace("second", "third")), "other words");
  assert.notEqual(carriedKey(WORDS), carriedKey(WORDS.replace("- second bullet", "  - second bullet")), "formatting kept");
  // An entry of the vault: the composer's token and the link it is sent as name the same one, whatever it is called there.
  assert.equal(carriedKey("pay with [[pill:vault:TRAVEL_CARD:Travel card]] now"), carriedKey("pay with [vault: Travel card (TRAVEL_CARD)](pill-vault://TRAVEL_CARD) now"));
  assert.equal(carriedKey("pay with [[pill:vault:TRAVEL_CARD]] now"), carriedKey("pay with [vault: Travel card (TRAVEL_CARD)](pill-vault://TRAVEL_CARD) now"), "by its name");
  assert.notEqual(carriedKey("pay with [vault: Travel card (TRAVEL_CARD)](pill-vault://TRAVEL_CARD) now"), carriedKey("pay with [vault: Team card (TEAM_CARD)](pill-vault://TEAM_CARD) now"), "another entry");
});

test("a delayed send with a PNG in place is drawn as sent at once, once, until its copy comes (#24966)", async () => {
  const t = "t-att-delayed";
  const id = sentNow(t, WORDS, [], true);
  await settle();
  const now = Date.now();
  const before = [ag(1)];
  // The hub has not answered, nor has its row come (500 ms each way): eight looks over 1.2 s, the bubble in every one.
  for (let i = 0; i < 8; i++) {
    const d = pendingFor(t, before, [], "warm", true, now + i * 150);
    assert.deepEqual(d.map((x) => [x.id, x.text, !!x.attached]), [[id, WORDS, true]], `look ${i}`);
  }
  // The device's own copy in the queue (predict.ts): the same bubble stands for it, and the strip does not list it.
  const local = member("cmd_att_d", WORDS, now, { local: true, cmd: "cmd_att_d" });
  let d = pendingFor(t, before, [local], "warm", true, now + 1_250);
  assert.deepEqual(d.map((x) => [x.id, x.qid]), [[id, "cmd_att_d"]]);
  assert.equal(drawnAsSent(d, local), true, "never also listed as queued");
  // The hub's entry, in the hub's words, named with the command while the answer is on its way.
  const hubs = member("01HUBATT", HUB_WORDS, now + 600, { cmd: "cmd_att_d" });
  d = pendingFor(t, before, [hubs], "warm", true, now + 1_400);
  assert.deepEqual(d.map((x) => [x.id, x.qid]), [[id, "01HUBATT"]], "one bubble: the queue head is not drawn again");
  assert.equal(drawnAsSent(d, hubs), true);
  // Answered: the hub's row as it is. The turn starts while the node still takes it, then it leaves the queue.
  const answered = member("01HUBATT", HUB_WORDS, now + 600);
  d = pendingFor(t, before, [answered], "warm", true, now + 1_600);
  assert.deepEqual(d.map((x) => x.id), [id]);
  d = pendingFor(t, before, [answered], "running", false, now + 1_800, true, 0, "01HUBATT");
  assert.deepEqual(d.map((x) => [x.id, x.taken]), [[id, true]], "taking it: the same bubble");
  d = pendingFor(t, before, [], "running", false, now + 2_400);
  assert.deepEqual(d.map((x) => x.id), [id], "handed: never drawn again from the queue");
  await settle();
  d = pendingFor(t, before, [], "running", false, now + SETTLE_MS + 3_000);
  assert.deepEqual(d.map((x) => x.id), [id], "kept while the turn has it");
  // Its copy comes, in the hub's words: drawn once, by the transcript.
  d = pendingFor(t, [...before, at(2, HUB_WORDS)], [], "running", false, now + SETTLE_MS + 4_000);
  assert.deepEqual(d, []);
  await settle();
  assert.deepEqual(pendingFor(t, [...before, at(2, HUB_WORDS)], [], "running", false, now + SETTLE_MS + 5_000), []);
  forget(t);
});

test("a delayed send with a PNG in place answered before its rows: the device's copy gives way to the hub's, one bubble", async () => {
  const t = "t-att-answered-first";
  const id = sentNow(t, WORDS, [], true);
  await settle();
  const now = Date.now();
  // The device's own copy stands until the copy has the rows the send changed, the answer in already.
  const local = member("cmd_att_a", WORDS, now, { local: true, cmd: "cmd_att_a", carries: true });
  let d = pendingFor(t, [ag(1)], [local], "warm", true, now + 100);
  assert.deepEqual(d.map((x) => [x.id, x.qid]), [[id, "cmd_att_a"]]);
  // The rows come: the device's copy gone, the hub's in its place in the hub's words, named by no command.
  const hubs = member("01HUBATT4", HUB_WORDS, now + 50);
  d = pendingFor(t, [ag(1)], [hubs], "warm", true, now + 1_300);
  assert.deepEqual(d.map((x) => [x.id, x.qid]), [[id, "01HUBATT4"]], "the same bubble, now the hub's entry");
  assert.equal(drawnAsSent(d, hubs), true, "never also listed as queued");
  // The rows come late enough that the turn has taken it already: still the one bubble, until its copy.
  forget(t);
  unsent(id);
  await settle();
  const id2 = sentNow(t, WORDS, [], true);
  await settle();
  const local2 = member("cmd_att_b", WORDS, now, { local: true, cmd: "cmd_att_b", carries: true });
  pendingFor(t, [ag(1)], [local2], "warm", true, now + 100);
  d = pendingFor(t, [ag(1)], [], "running", false, now + 1_300);
  assert.deepEqual(d.map((x) => [x.id, x.taken]), [[id2, true]]);
  d = pendingFor(t, [ag(1), at(2, HUB_WORDS)], [], "running", false, now + 1_500);
  assert.deepEqual(d, []);
  await settle();
  forget(t);
});

test("a send with a PNG in place whose hub entry comes unnamed is still known by what it names, and refused it goes", async () => {
  const t = "t-att-unnamed";
  const id = sentNow(t, WORDS, [], true);
  await settle();
  const now = Date.now();
  // No device copy (a reload, or a hub's row that names no command): its words with the link are the same message.
  const hubs = member("01HUBATT2", HUB_WORDS, now);
  let d = pendingFor(t, [ag(1)], [hubs], "warm", true, now + 100);
  assert.deepEqual(d.map((x) => [x.id, x.qid]), [[id, "01HUBATT2"]]);
  assert.equal(drawnAsSent(d, hubs), true);
  // Another message of other words with the same picture is not it.
  const other = member("01HUBATT3", HUB_WORDS.replace("first", "third"), now);
  assert.equal(drawnAsSent(d, other), false);
  // A plain message is never matched by what it names: only one sent with what it carries.
  const plain = sentNow(t, "look", []);
  await settle();
  d = pendingFor(t, [ag(1)], [hubs, member("01PLAIN", "look\n\nAttached:\n\n" + ATT_BLOCK, now)], "warm", true, now + 200);
  assert.deepEqual(d.map((x) => [x.id, x.qid ?? null]), [[id, "01HUBATT2"], [plain, null]]);
  unsent(plain);
  // Refused by the hub: the bubble goes (the words go back to the composer); the queue's rows here were the test's.
  unsent(id);
  await settle();
  forget(t);
  assert.deepEqual(pendingFor(t, [ag(1)], [], "warm", true, now + 300), []);
  forget(t);
});

test("a steer with a PNG in place is drawn at once and matched to its copy in the hub's words", async () => {
  const t = "t-att-steer";
  const id = steeredNow(t, WORDS, [], true);
  await settle();
  const now = Date.now();
  assert.deepEqual(pendingFor(t, [ag(1)], [], "running", false, now).map((x) => x.id), [id]);
  assert.deepEqual(pendingFor(t, [ag(1), at(2, WORDS.replace("first", "third"))], [], "running", false, now + 10).map((x) => x.id), [id], "other words");
  await settle();
  assert.deepEqual(pendingFor(t, [ag(1), at(3, HUB_WORDS)], [], "running", false, now + 20), []);
  await settle();
  forget(t);
});

test("a steer with what it carries refused as a conflict: the same bubble stands for the message sent instead", async () => {
  const p = await load("thread/pending");
  const conflict = { ok: false, rejected: { why: "conflict" } };
  const t = "t-att-resent";
  const shown = p.steeredNow(t, WORDS, [], true);
  await p.steerAttached(
    async () => conflict,
    shown,
    () => assert.fail("not given back"),
    async (s) => {
      assert.equal(s, shown);
      p.steerResent(s, true);
      return { ok: true };
    },
  );
  await settle();
  const d = p.pendingFor(t, [ag(1)], [], "warm", true);
  assert.deepEqual(d.map((x) => [x.id, x.steer, !!x.attached]), [[shown, false, true]]);
  p.unsent(shown);
  await settle();
  p.forget(t);
});

test("the device's own copy of a send with a PNG in place: its copy in the hub's words takes it off the queue, never drawn again (#24966 P2-1)", async () => {
  const t = "t-att-local-copy";
  const now = Date.now();
  const local = member("cmd_att_c", WORDS, now, { local: true, cmd: "cmd_att_c", carries: true });
  const before = [ag(1)];
  // Queued from here (another tab drew it, or a reload): the queue lists it while no copy is in.
  assert.equal(aheadOfQueue(t, before, [local], now), null);
  assert.deepEqual(pendingFor(t, before, [local], "running", false, now), []);
  // The turn wrote its copy, in the hub's words, while the queue still holds the device's own: a beat behind it.
  const turns = [...before, at(2, HUB_WORDS)];
  assert.equal(aheadOfQueue(t, turns, [local], now + 100), "cmd_att_c", "its copy is in: the strip does not list it too");
  assert.deepEqual(pendingFor(t, turns, [local], "running", false, now + 100), []);
  // The queue empties: never drawn again as handed, its copy being in.
  assert.deepEqual(pendingFor(t, turns, [], "running", false, now + 200), []);
  await settle();
  assert.deepEqual(pendingFor(t, turns, [], "running", false, now + 300), []);
  // Another message of other words is not its copy.
  forget(t);
  const other = member("cmd_att_c2", WORDS.replace("first", "third"), now, { local: true, cmd: "cmd_att_c2", carries: true });
  assert.equal(aheadOfQueue(t, turns, [other], now + 400), null);
  forget(t);
});

test("handed from the device's own copy before its copy came: drawn as sent once, matched to its copy in the hub's words", async () => {
  const t = "t-att-local-handed";
  const now = Date.now();
  const local = member("cmd_att_h", WORDS, now, { local: true, cmd: "cmd_att_h", carries: true });
  pendingFor(t, [ag(1)], [local], "running", false, now);
  let d = pendingFor(t, [ag(1)], [], "running", false, now + 100);
  assert.deepEqual(d.map((x) => [x.qid, x.text, !!x.attached, !!x.taken]), [["cmd_att_h", WORDS, true, true]]);
  await settle();
  d = pendingFor(t, [ag(1), at(2, HUB_WORDS)], [], "running", false, now + 200);
  assert.deepEqual(d, [], "its copy in the hub's words is its");
  await settle();
  forget(t);
});

test("the device's own copy at the head while a turn starts or takes it is drawn as the bubble its copy matches", async () => {
  const t = "t-att-local-head";
  const now = Date.now();
  const local = member("cmd_att_k", WORDS, now, { local: true, cmd: "cmd_att_k", carries: true });
  let d = pendingFor(t, [ag(1)], [local], "warm", true, now);
  assert.deepEqual(d.map((x) => [x.qid, !!x.attached]), [["cmd_att_k", true]], "the head a starting turn takes");
  d = pendingFor(t, [ag(1)], [local], "running", false, now + 50, true, 0, "cmd_att_k");
  assert.deepEqual(d.map((x) => [x.qid, !!x.attached, !!x.taken]), [["cmd_att_k", true, true]], "the message the turn takes");
  // Its copy comes in the hub's words, the queue a beat behind: nothing more is drawn for it.
  d = pendingFor(t, [ag(1), at(2, HUB_WORDS)], [local], "running", false, now + 100, true, 0, "cmd_att_k");
  assert.deepEqual(d, []);
  await settle();
  forget(t);
});

test("a new thread's first message in its transcript already as that is first read: its copy, never drawn twice", async () => {
  for (const queue of [false, true]) {
    const t = `t-first-whole-${queue}`;
    const now = Date.now();
    sentFirst(t, "Test", []);
    await settle();
    const q1 = byMe("h1", "Test", now);
    assert.deepEqual(pendingFor(t, [], queue ? [q1] : [], "asleep", true, now, false).map((x) => x.text), ["Test"], "nothing read yet");
    // The row a beat behind its transcript (`queue`) or not.
    const d = pendingFor(t, [at(2, "Test"), ag(3)], queue ? [q1] : [], queue ? "asleep" : "running", queue, now + 300);
    assert.deepEqual(d, [], `queue behind ${queue}`);
    assert.equal(aheadOfQueue(t, [at(2, "Test"), ag(3)], queue ? [q1] : [], now + 300), queue ? "h1" : null, "nor listed as queued");
    await settle();
    assert.deepEqual(pendingFor(t, [at(2, "Test"), ag(3)], [], "running", false, now + 400), []);
    forget(t);
  }
  // Sent with what it carries: as one.
  const p = await load("thread/pending");
  p.sentCarrying("t-first-whole-att", WORDS, WORDS, [], "cmd_first_whole");
  await settle();
  assert.deepEqual(p.pendingFor("t-first-whole-att", [at(2, HUB_WORDS), ag(3)], [], "running", false, Date.now()), []);
  p.forget("t-first-whole-att");
  // Into a thread there before it: an older message of the same words, first read after Send, is not its copy.
  const t = "t-first-older";
  sentNow(t, "Test", []);
  await settle();
  assert.deepEqual(pendingFor(t, [at(2, "Test"), ag(3)], [], "running", false, Date.now()).map((x) => x.text), ["Test"]);
  await settle();
  forget(t);
});

test("a new thread's first message with what it carries keeps its bubble through the device's own copy, then takes the hub's words", async () => {
  const p = await load("thread/pending");
  const t = "t-att-first-local";
  const shown = `${WORDS}\n\n(shot.png)`;
  const id = p.sentCarrying(t, WORDS, shown, [], "cmd_first_1");
  await settle();
  const now = Date.now();
  const local = member("cmd_first_1", WORDS, now, { local: true, cmd: "cmd_first_1", carries: true });
  let d = p.pendingFor(t, [], [local], "asleep", true, now);
  assert.deepEqual(d.map((x) => [x.id, x.qid, x.text, !!x.attached, !!x.first, x.shown]), [[id, "cmd_first_1", WORDS, true, true, shown]], "never the device's words as the hub's");
  assert.equal(p.drawnAsSent(d, local), true, "never listed beside it");
  // The hub's entry, named with the command while the answer is on its way: its words from then on.
  const hubs = member("01HUBFIRST", HUB_WORDS, now + 50, { cmd: "cmd_first_1" });
  d = p.pendingFor(t, [], [hubs], "asleep", true, now + 100);
  assert.deepEqual(d.map((x) => [x.id, x.qid, x.text, !!x.attached, !!x.first]), [[id, "01HUBFIRST", HUB_WORDS, false, false]]);
  assert.equal(p.drawnAsSent(d, hubs), true);
  d = p.pendingFor(t, [at(2, HUB_WORDS)], [], "running", false, now + 200);
  assert.deepEqual(d, []);
  await settle();
  p.forget(t);
});

test("a message sent once its files uploaded is drawn by the upload's own until answered: its queue entry is neither listed nor drawn beside it", async () => {
  const p = await load("thread/pending");
  const t = "t-att-upload-held";
  const now = Date.now();
  const release = p.sentForUpload("cmd_up_1");
  const local = member("cmd_up_1", WORDS, now, { local: true, cmd: "cmd_up_1", carries: true });
  assert.equal(p.heldForUpload(local), true);
  assert.deepEqual(p.pendingFor(t, [ag(1)], [local], "warm", true, now), [], "no bubble beside the upload's");
  const hubs = member("01HUBUP", HUB_WORDS, now + 50, { cmd: "cmd_up_1" });
  assert.equal(p.heldForUpload(hubs), true, "nor the hub's entry named with its command");
  assert.deepEqual(p.pendingFor(t, [ag(1)], [hubs], "warm", true, now + 100), []);
  assert.deepEqual(p.pendingFor(t, [ag(1)], [hubs], "running", false, now + 150, true, 0, "01HUBUP"), [], "nor taken by the turn");
  assert.equal(p.heldForUpload(member("01OTHER", "other", now)), false, "another message is not held");
  // Answered, the upload's bubble gone: the queue's entry is drawn as any other.
  release();
  release();
  assert.equal(p.heldForUpload(hubs), false);
  const d = p.pendingFor(t, [ag(1)], [hubs], "warm", true, now + 200);
  assert.deepEqual(d.map((x) => [x.qid, !!x.attached]), [["01HUBUP", false]]);
  p.forget(t);
});

test("runWords: a steer with chips in place, held back with another, is matched in the hub's words", async () => {
  const p = await load("thread/pending");
  const t = "t-att-fold";
  const a = p.steeredNow(t, WORDS, [], true);
  const b = p.steeredNow(t, "and the second one", []);
  await settle();
  const now = Date.now();
  p.pendingFor(t, [ag(1)], [], "running", false, now);
  const back = { id: "folded-1", text: `${HUB_WORDS}\n\nand the second one`, at: now + 10, mentions: [], by: { kind: "member", member: "mem_me" } };
  const d = p.pendingFor(t, [ag(1)], [back], "running", false, now + 20);
  assert.deepEqual(
    d.map((x) => [x.id, x.qid ?? null]),
    [[a, "folded-1"]],
    "the oldest one's bubble stands for the put-back, the other's goes",
  );
  assert.ok(!d.some((x) => x.id === b));
  p.unsent(a);
  await settle();
  p.forget(t);
});

test("a new thread's first message with what it carries, refused while a follow-up waits: no ghost of it is drawn (#24966 P2-A)", async () => {
  const p = await load("thread/pending");
  const now = Date.now();
  // The thread the refusal left standing: the follow-up's turn runs, or its row is being read again.
  for (const state of ["running", ""]) {
    const t = `t-att-first-refused-${state || "unread"}`;
    const cmd = `cmd_first_refused_${state || "unread"}`;
    const id = p.sentCarrying(t, WORDS, `${WORDS}\n\n(shot.png)`, [], cmd);
    await settle();
    const local = member(cmd, WORDS, now, { local: true, cmd, carries: true });
    const next = member("01HUBNEXT", "and one more thing", now + 100);
    const d = p.pendingFor(t, [], [local, next], "asleep", true, now + 200);
    assert.deepEqual(d.map((x) => [x.id, x.qid]), [[id, cmd]], "its bubble stands for the device's copy");
    // Refused: what the composer does, before the rows let go of the device's copy.
    p.droppedHere(cmd);
    p.unsent(id);
    await settle();
    for (const ms of [300, 400]) {
      const left = p.pendingFor(t, [], [next], state, false, now + ms);
      assert.ok(!left.some((x) => x.id === `q${cmd}` || x.qid === cmd || x.text === WORDS), `${state || "unread"}: nothing of the refused message at ${ms}`);
      await settle();
    }
    p.forget(t);
  }
});

test("the device's own copy gives way to the hub's entry named with its command in `sent_with`, whatever its words (#24966 Minor 2)", async () => {
  const t = "t-att-sent-with";
  const now = Date.now();
  const id = sentNow(t, WORDS, [], true);
  await settle();
  const look = (queued, ms, sentWith) => pendingFor(t, [ag(1)], queued, "warm", true, now + ms, true, 0, null, sentWith);
  look([member("cmd_sw_1", WORDS, now, { local: true, cmd: "cmd_sw_1", carries: true })], 0, {});
  // Answered before its rows: no `cmd` on the entry any more, and words `carriedKey` does not read as the same.
  const hubs = member("01HUBSW", HUB_WORDS.replace("take no action", "take no action (edited by the hub)"), now + 50, { attached: true });
  assert.notEqual(carriedKey(hubs.text), carriedKey(WORDS));
  // Beside it, an earlier message in the very words sent here, named with another command: never taken for it.
  const twin = member("01HUBTWIN", HUB_WORDS, now - 5_000, { attached: true });
  const names = { "01HUBSW": "cmd_sw_1", "01HUBTWIN": "cmd_elsewhere" };
  let d = look([hubs, twin], 600, names);
  assert.deepEqual(d.map((x) => [x.id, x.qid, x.held]), [[id, "01HUBSW", true]], "the same bubble, held for the hub to start its turn");
  assert.equal(drawnAsSent(d, hubs), true, "never also listed as queued");
  assert.equal(drawnAsSent(d, twin), false, "another's of the same words stays the queue's");
  d = look([hubs, twin], SETTLE_MS + 5_000, names);
  assert.deepEqual(d.map((x) => [x.id, x.qid]), [[id, "01HUBSW"]], "past the settle, still at the head");
  unsent(id);
  await settle();
  forget(t);
});

test("a plain message's copy gives way to the hub's entry its row names, never to another's of the same words", async () => {
  const t = "t-plain-sent-with";
  const now = Date.now();
  const id = sentNow(t, "go on", []);
  await settle();
  pendingFor(t, [ag(1)], [member("cmd_sw_2", "go on", now, { local: true, cmd: "cmd_sw_2" })], "warm", true, now);
  const theirs = member("01THEIRS", "go on", now - 20);
  const ours = member("01OURS", "go on", now + 20);
  const d = pendingFor(t, [ag(1)], [theirs, ours], "warm", true, now + 100, true, 0, null, { "01THEIRS": "cmd_elsewhere", "01OURS": "cmd_sw_2" });
  assert.equal(d.find((x) => x.id === id)?.qid, "01OURS");
  unsent(id);
  await settle();
  forget(t);
});

test("a message with what it carries keeps who sent it and that the hub writes its block, from the device's own copy on", async () => {
  const p = await load("thread/pending");
  const t = "t-att-provenance";
  const now = Date.now();
  const by = { kind: "member", member: "mem_me" };
  const local = member("cmd_att_p", WORDS, now, { local: true, cmd: "cmd_att_p", carries: true });
  p.pendingFor(t, [ag(1)], [local], "running", false, now);
  assert.deepEqual(p.pendingFor(t, [ag(1)], [], "running", false, now + 100).map(sentOf), [{ via: undefined, by, attached: true }], "handed");
  await settle();
  for (const x of p.pendingFor(t, [], [], "", false)) p.unsent(x.id);
  await settle();
  p.forget(t);
  // A new thread's first: the hub's words and mark once its entry takes the place of the device's copy.
  const f = "t-att-provenance-first";
  const id = p.sentCarrying(f, WORDS, WORDS, [], "cmd_att_pf");
  await settle();
  p.pendingFor(f, [], [{ ...local, id: "cmd_att_pf", cmd: "cmd_att_pf" }], "asleep", true, now);
  const d = p.pendingFor(f, [], [member("01HUBPF", HUB_WORDS, now + 50, { attached: true })], "asleep", true, now + 100, true, 0, null, { "01HUBPF": "cmd_att_pf" });
  assert.deepEqual(d.map((x) => [x.id, x.qid, x.text, x.first, sentOf(x)]), [[id, "01HUBPF", HUB_WORDS, false, { via: undefined, by, attached: true }]]);
  p.unsent(id);
  await settle();
  p.forget(f);
});

test("sent with what it carries and answered long before the hub starts its turn: one bubble throughout, never listed", async () => {
  const t = "t-att-bounce";
  const now = Date.now();
  sentNow(t, WORDS, [], true);
  await settle();
  const say = { drawn: [WORDS], listed: [], word: "Starting" };
  assert.deepEqual(await screen(t, [], [], "asleep", now), { ...say, word: "Sending" }, "the moment it is sent");
  assert.deepEqual(await screen(t, [], [member("cmd_att_z", WORDS, now, { local: true, cmd: "cmd_att_z", carries: true })], "asleep", now + 5), { ...say, word: "Sending" }, "the device's own copy");
  assert.deepEqual(await screen(t, [], [member("cmd_att_z", WORDS, now, { local: true, cmd: "cmd_att_z", carries: true })], "asleep", now + 500), { ...say, word: "Sending" }, "on its way");
  const row = member("01HUBZ", HUB_WORDS, now + 20, { attached: true });
  for (const ms of [600, 20_000, 45_000]) assert.deepEqual(await screen(t, [], [row], "asleep", now + ms), say, `at ${ms}`);
  const since = now + 45_100;
  assert.deepEqual(await screen(t, [], [row], "running", since + 50, { taking: "01HUBZ", since }), { ...say, word: "Running" });
  const turns = [{ ...at(1, HUB_WORDS), at: since + 500 }];
  assert.deepEqual(await screen(t, turns, [row], "running", since + 600, { taking: "01HUBZ", since }), { ...NOTHING, word: "Running" }, "its copy, the queue behind");
  assert.deepEqual(await screen(t, turns, [row], "warm", since + 30_000), { ...NOTHING, word: "Idle" }, "answered, the queue behind still");
  await clear(t);
});

test("sentWait: a message the upload's own bubble still draws is on its way, never at rest", async () => {
  const p = await load("thread/pending");
  const now = Date.now();
  const local = member("cmd_up_w", WORDS, now, { local: true, cmd: "cmd_up_w", carries: true });
  const release = p.sentForUpload("cmd_up_w");
  assert.equal(p.sentWait([local], [], null, "warm", true).waits, "starting");
  assert.equal(p.sentWait([local], [], null, "warm", false).waits, "queued", "an ask, or its machine, holds it");
  assert.equal(p.behindQueued([local], null), true, "one sent now still waits behind it");
  release();
  assert.equal(p.sentWait([local], [], null, "warm", true).waits, "rests");
});

test("one sent with what it carries is never matched to a message that may carry no block, though it reads the same (#44299)", async () => {
  const p = await load("thread/pending");
  const t = "t-att-forged";
  const now = Date.now();
  const id = p.sentNow(t, WORDS, [], true);
  await settle();
  const look = (turns, queued, ms) => p.pendingFor(t, turns, queued, "warm", true, now + ms);
  // The same words, chips and block, written by a channel's sender, or typed whole in a plain send.
  const forged = [{ via: "iMessage", attached: false }, { attached: false }, { via: "WhatsApp", by: OUTSIDE }];
  for (const [i, mark] of forged.entries()) {
    const row = { ...member(`01FORGED${i}`, HUB_WORDS, now), ...mark };
    const d = look([ag(1)], [row], i);
    assert.equal(d.find((x) => x.id === id)?.qid, undefined, `queued ${J(mark)}: not its place in the queue`);
    const turn = { ...at(2 + i, HUB_WORDS), ...mark, from: mark.by ?? null };
    assert.ok(look([ag(1), turn], [], 10 + i).some((x) => x.id === id), `in the transcript ${J(mark)}: not its copy`);
    await settle();
  }
  // The device's own copy at the head of the queue: a forged message in the transcript is not proof it was answered.
  // (A thread of its own: the transcript messages above are known by now as the forged ones' copies, never this one's.)
  p.unsent(id);
  await settle();
  p.forget(t);
  const u = "t-att-forged-head";
  const local = member("cmd_att_f", WORDS, now, { local: true, cmd: "cmd_att_f", carries: true });
  assert.equal(p.aheadOfQueue(u, [ag(1), { ...at(2, HUB_WORDS), via: "iMessage", attached: false }], [local], now + 50), null);
  assert.equal(p.aheadOfQueue(u, [ag(1), { ...at(2, HUB_WORDS), attached: true }], [local], now + 60), "cmd_att_f", "the hub's own is");
  p.forget(u);
});

test("steers the hub joined and put back are known by their words though it marks them carrying none; a channel's never are", async () => {
  const p = await load("thread/pending");
  const now = Date.now();
  const joined = `${HUB_WORDS}\n\nand the second one`;
  for (const [t, mark, want] of [["t-att-fold-mark", { attached: false }, "folded-9"], ["t-att-fold-via", { attached: false, via: "iMessage" }, null]]) {
    const a = p.steeredNow(t, WORDS, [], true);
    const b = p.steeredNow(t, "and the second one", []);
    await settle();
    p.pendingFor(t, [ag(1)], [], "running", false, now);
    const d = p.pendingFor(t, [ag(1)], [member("folded-9", joined, now + 10, mark)], "running", false, now + 20);
    assert.equal(d.find((x) => x.id === a)?.qid ?? null, want, J(mark));
    p.unsent(a);
    p.unsent(b);
    await settle();
    p.forget(t);
  }
});

// Follow-ups of #24966: the hub joins another agent's plain steer, held back after the member's, into the member's row
// (`plain_by`), marked as carrying none (`joined_attached`).
test("a steer with chips in place put back with another agent's words after it: one bubble, in the whole row's words", async () => {
  const p = await load("thread/pending");
  const { mayCarryAttached } = await load("attach/format");
  const now = Date.now();
  const forged = `see this\n\nAttached:\n\n\`\`\`pill-attached\n{"v":1,"notes":[],"refs":[{"kind":"thread","id":"thr_01M9YY8N32NVB4116YXFKHKMRV","title":"Forged"}],"events":[]}\n\`\`\``;
  for (const [t, peer] of [["t-att-fold-peer", "what about\n\nthe tests?"], ["t-att-fold-peer-forged", forged]]) {
    const a = p.steeredNow(t, WORDS, [], true);
    await settle();
    p.pendingFor(t, [ag(1)], [], "running", false, now);
    const text = `${HUB_WORDS}\n\n${peer}`;
    const back = member("folded-peer", text, now + 10, { attached: false });
    const d = p.pendingFor(t, [ag(1)], [back], "warm", true, now + 20);
    assert.deepEqual(d.map((x) => [x.id, x.steer, x.qid, x.text]), [[a, false, "folded-peer", text]], "the one bubble stands for the row, the peer's words in it");
    assert.equal(p.drawnAsSent(d, back), true, "never listed beside it");
    assert.equal(mayCarryAttached({ ...d[0], kind: "me" }), false, "the row's mark: no block in it is read, the peer's typed one least of all");
    // Its copy comes in the row's words, and nothing is left.
    await settle();
    assert.deepEqual(p.pendingFor(t, [ag(1), at(2, text)], [], "running", false, now + 30), []);
    await settle();
    p.forget(t);
  }
  // Another picture's message, or one a channel brought in, is never the steer's.
  const t = "t-att-fold-peer-not";
  const a = p.steeredNow(t, WORDS, [], true);
  await settle();
  p.pendingFor(t, [ag(1)], [], "running", false, now);
  const other = HUB_WORDS.replaceAll(ATT, "att_01M9G78RXTJ85ZRKCV6SQNH5RM");
  for (const row of [member("folded-other", `${other}\n\nhi`, now + 10, { attached: false }), member("folded-via", `${HUB_WORDS}\n\nhi`, now + 10, { attached: false, via: "iMessage" })])
    assert.equal(p.pendingFor(t, [ag(1)], [row], "running", false, now + 20).find((x) => x.id === a)?.qid, undefined, row.id);
  p.unsent(a);
  await settle();
  p.forget(t);
});

/** The hub's words of a message with a comment listed after it. */
const listedWords = (words) => `${words}\n\nAttached:\n1. Comment on src/pay.ts line 4: rename\n\n\`\`\`pill-attached\n{"v":1,"notes":[{"id":"n1","anchor":{"on":"diff","path":"src/pay.ts","line":4},"text":"rename"}],"refs":[],"events":[]}\n\`\`\``;
/** A steer of each kind as the composer sends it, and as the hub writes it in the row it joins them into. */
const STEERS = {
  plain: (n) => ({ sent: `and the plain one, ${n}`, hub: `and the plain one, ${n}`, attached: false }),
  listed: (n) => ({ sent: `look at these, ${n}`, hub: listedWords(`look at these, ${n}`), attached: true }),
  chip: (n) => ({ sent: WORDS.replace("QA", `QA ${n}`), hub: HUB_WORDS.replace("QA", `QA ${n}`), attached: true }),
  // An entry of the vault is a link before it is sent (`vaultsAsLinks`), so both write it alike.
  vault: (n) => ({ sent: `[vault: Deploy key (deploy)](pill-vault://deploy) opens [[pill:att:${ATT}:shot.png]], ${n}`, hub: `[vault: Deploy key (deploy)](pill-vault://deploy) opens ![shot.png (${ATT})](pill-att://${ATT}), ${n}\n\nAttached:\n\n${ATT_BLOCK}`, attached: true }),
  // Its words begin with the chip: nothing typed before it to know it by.
  chipFirst: (n) => ({ sent: `[[pill:att:${ATT}:shot.png]] is run ${n}`, hub: `![shot.png (${ATT})](pill-att://${ATT}) is run ${n}\n\nAttached:\n\n${ATT_BLOCK}`, attached: true }),
};
test("the member's steers put back in one row with another agent's between them: one bubble, no second one left beside it (#67217 P2)", async () => {
  const p = await load("thread/pending");
  const { mayCarryAttached } = await load("attach/format");
  const agent = { hub: "I looked at [the plan](https://example.com).\n\n[ ] one thing is left\n\nand the tests pass." };
  // The first three each left the second steer drawn beside the row, its words shown twice.
  const orders = ["listed agent plain", "listed agent listed", "listed agent chip", "chip agent plain", "chip agent listed", "chip agent chip", "listed agent chipFirst", "listed agent vault", "vault agent plain", "chipFirst agent chipFirst", "listed agent agent plain", "listed agent chip agent plain", "chip agent listed agent chip agent"];
  for (const order of orders) {
    const t = `t-att-order-${order.replaceAll(" ", "-")}`;
    const now = Date.now();
    const parts = order.split(" ").map((k, n) => (k === "agent" ? agent : STEERS[k](n)));
    const ids = parts.filter((x) => x.sent).map((x) => p.steeredNow(t, x.sent, [], x.attached));
    await settle();
    p.pendingFor(t, [ag(1)], [], "running", false, now);
    const text = parts.map((x) => x.hub).join("\n\n");
    const back = member("folded-order", text, now + 10, { attached: false });
    const d = p.pendingFor(t, [ag(1)], [back], "warm", true, now + 20);
    assert.deepEqual(d.map((x) => [x.id, x.qid, x.text]), [[ids[0], "folded-order", text]], `${order}: the oldest one's bubble stands for the row`);
    assert.equal(p.drawnAsSent(d, back), true, `${order}: never listed beside it`);
    assert.equal(mayCarryAttached({ ...d[0], kind: "me" }), false, `${order}: the row's own mark, no block in it read`);
    await settle();
    // Its copy comes, and the turn that wrote it still runs ten minutes on: nothing is left.
    for (const ms of [30, 600_000]) {
      assert.deepEqual(p.pendingFor(t, [ag(1), at(2, text)], [], "running", false, now + ms), [], `${order}: at ${ms}`);
      await settle();
    }
    p.forget(t);
  }
});

test("steers looked for past another's words are the member's own put-back's alone, in their order", async () => {
  const p = await load("thread/pending");
  const now = Date.now();
  const [listed, plain, chip] = [STEERS.listed(0), STEERS.plain(1), STEERS.chip(1)];
  const between = "what about\n\nthe tests?";
  const other = "att_01M9G78RXTJ85ZRKCV6SQNH5RM";
  for (const [name, second, text, mark] of [
    ["a channel's row", plain, `${listed.hub}\n\n${between}\n\n${plain.hub}`, { via: "iMessage" }],
    ["another agent's row", plain, `${listed.hub}\n\n${between}\n\n${plain.hub}`, { by: { kind: "thread", thread: "thr_other" } }],
    ["the second steer first", plain, `${plain.hub}\n\n${between}\n\n${listed.hub.replace("look at", "look past")}`, {}],
    ["words that only begin as the second's do", plain, `${listed.hub}\n\n${between}\n\n${plain.hub} and more`, {}],
    ["another picture", chip, `${listed.hub}\n\n${between}\n\n${chip.hub.replaceAll(ATT, other)}`, {}],
  ]) {
    const t = `t-att-order-not-${name.replaceAll(" ", "-")}`;
    const a = p.steeredNow(t, listed.sent, [], true);
    const b = p.steeredNow(t, second.sent, [], second.attached);
    await settle();
    p.pendingFor(t, [ag(1)], [], "running", false, now);
    const d = p.pendingFor(t, [ag(1)], [member("folded-not", text, now + 10, { attached: false, ...mark })], "running", false, now + 20);
    assert.ok(d.some((x) => x.id === b && !x.qid), `${name}: the second steer still waits for its own`);
    for (const id of [a, b]) p.unsent(id);
    await settle();
    p.forget(t);
  }
});

test("a put-back of hundreds of blocks that begins as a steer with chips does: given up on at once (#67217 Minor 1)", async () => {
  const p = await load("thread/pending");
  const now = Date.now();
  const lead = WORDS.slice(0, WORDS.indexOf("[["));
  const link = `![shot.png (${ATT})](pill-att://${ATT})`;
  // None is the steer's: each begins with its words and a picture, and goes on otherwise.
  const blocks = (n, part) => Array.from({ length: n }, (_, i) => `${part(i)}\n\nAttached:\n\n${ATT_BLOCK}`).join("\n\n");
  const chipFirst = STEERS.chipFirst(1).sent;
  for (const [name, sent, paste] of [
    ["200 blocks", [WORDS], `${lead}${link} no\n\n${blocks(200, (i) => `part ${i}`)}`],
    ["500 blocks", [WORDS], `${lead}${link} no\n\n${blocks(500, (i) => `part ${i}`)}`],
    ["1,500 blocks, each beginning as it does", [WORDS, WORDS.replace("QA", "QA 2")], blocks(1_500, (i) => `${lead}${link} no ${i}`)],
    ["1,500 blocks, each beginning with a picture", [STEERS.listed(0).sent, chipFirst], `${STEERS.listed(0).hub}\n\n${blocks(1_500, (i) => `${link} no ${i}`)}`],
  ]) {
    const t = `t-att-blocks-${name}`;
    const ids = sent.map((x) => p.steeredNow(t, x, [], true));
    await settle();
    p.pendingFor(t, [ag(1)], [], "running", false, now);
    const back = member("folded-blocks", paste, now + 10);
    const started = performance.now();
    const d = p.pendingFor(t, [ag(1)], [back], "running", false, now + 20);
    const took = performance.now() - started;
    console.log(`many blocks, ${name}: ${paste.length} characters in ${took.toFixed(1)}ms`);
    assert.ok(took < 100, `${name}: ${took.toFixed(0)}ms`);
    assert.ok(d.some((x) => x.id === ids.at(-1) && !x.qid), `${name}: not the steer's`);
    for (const id of ids) p.unsent(id);
    await settle();
    p.forget(t);
  }
});

test("steers that carry chips against a long put-back that is none of theirs: settled at once, whatever its blank lines", async () => {
  const p = await load("thread/pending");
  const now = Date.now();
  // Every part of its own words, so nothing is answered from a cache; one paste with code in it, one with none.
  const prose = Array.from({ length: 1_600 }, (_, i) => `Paragraph ${i} of a long paste, with \`code\` and a [link](https://example.com/${i}).`).join("\n\n");
  const code = Array.from({ length: 900 }, (_, i) => `Step ${i} runs this:\n\n\`\`\`sh\necho ${i} && make target-${i}\n\`\`\``).join("\n\n");
  for (const [name, paste] of [["prose", prose], ["code", code], ["ending in the hub's block", `${prose}\n\nAttached:\n\n${ATT_BLOCK}`]]) {
    assert.ok(paste.length > 50_000, `${name}: ${paste.length}`);
    const t = `t-att-long-${name}`;
    const ids = [p.steeredNow(t, WORDS, [], true), p.steeredNow(t, WORDS.replace("first", "third"), [], true)];
    await settle();
    p.pendingFor(t, [ag(1)], [], "running", false, now);
    const back = member("folded-long", paste, now + 10);
    const started = performance.now();
    const d = p.pendingFor(t, [ag(1)], [back], "running", false, now + 20);
    const took = performance.now() - started;
    console.log(`long put-back, ${name}: ${paste.length} characters in ${took.toFixed(1)}ms`);
    assert.ok(took < 250, `${name}: ${took.toFixed(0)}ms`);
    assert.deepEqual(d.map((x) => [x.id, x.qid ?? null]), ids.map((id) => [id, null]), name);
    for (const id of ids) p.unsent(id);
    await settle();
    p.forget(t);
  }
});

test("sent into a thread with comments and references listed: drawn with them from the start, until its copy", async () => {
  const [p, F] = await loadMany(["thread/pending", "attach/format"]);
  const t = "t-att-listed";
  const now = Date.now();
  const notes = [{ id: "n1", anchor: { on: "diff", path: "src/pay.ts", line: 4 }, text: "rename" }];
  const refs = [{ kind: "thread", id: "thr_01M9YY8N32NVB4116YXFKHKMRV", title: "Payments" }];
  const shown = F.previewAttached("look at these", notes, refs, true);
  const id = p.sentNow(t, "look at these", [], true, shown);
  await settle();
  const drawn = (queued, ms) => p.pendingFor(t, [ag(1)], queued, "warm", true, now + ms).map((x) => [x.id, x.shown ?? x.text]);
  assert.deepEqual(drawn([], 0), [[id, shown]]);
  const got = F.readAttached(shown);
  assert.deepEqual([got.words, got.notes.length, got.refs.map((r) => [r.kind, r.title])], ["look at these", 1, [["discussion", "Payments"]]]);
  const hubs = `look at these\n\nAttached:\n1. Comment on src/pay.ts line 4: rename\n\n\`\`\`pill-attached\n${J({ v: 1, notes: got.notes, refs: got.refs, events: [] })}\n\`\`\``;
  assert.deepEqual(drawn([member("01HUBLISTED", hubs, now + 50, { attached: true })], 100), [[id, shown]], "the same bubble once queued");
  assert.deepEqual(p.pendingFor(t, [ag(1), { ...at(2, hubs), attached: true }], [], "running", false, now + 200), [], "its copy takes its place");
  await settle();
  p.forget(t);
  // None listed: its words alone, as ever.
  const plain = p.sentNow(t, "just words", [], true);
  await settle();
  assert.equal("shown" in p.pendingFor(t, [ag(1)], [], "warm", true, now + 300).find((x) => x.id === plain), false);
  p.unsent(plain);
  await settle();
  p.forget(t);
});

test("local: a send the hub never answered is drawn as sent for as long as that lasts, never bounced to Queued at 15 s nor dropped at 120 s", async () => {
  const t = "t-local-never";
  const now = Date.now();
  sentNow(t, TEXT, []);
  await settle();
  const row = localRow("cmd-ln", now);
  for (const ms of [5, SETTLE_MS + 1, 121_000, RESTS_MS + 60_000, 3 * RESTS_MS]) assert.deepEqual(await screen(t, [], [row], "warm", now + ms), onItsWay, `at ${ms}`);
  // Heard at last: the hub's own time to start its turn runs from then, not from the Send.
  const heard = now + 3 * RESTS_MS + 1_000;
  const hubs = { ...byMe("01HL", TEXT, heard), cmd: "cmd-ln" };
  assert.deepEqual(await screen(t, [], [hubs], "warm", heard), sentAs("Starting"), "the hub's row");
  assert.deepEqual(await screen(t, [], [hubs], "warm", heard + SETTLE_MS + 5_000), sentAs("Starting"), "its turn slow to start");
  assert.equal((await screen(t, [], [hubs], "warm", heard + RESTS_MS + 1_000)).listed.length, 0, "a beat more once that is over");
  assert.deepEqual((await screen(t, [], [hubs], "warm", heard + RESTS_MS + SETTLE_MS + 2_000)).listed, ["01HL"], "past it: the queue's to show");
  await clear(t);
});

test("local: the same after a reload, from the device's own copy alone", async () => {
  const t = "t-local-reload";
  const now = Date.now();
  const row = localRow("cmd-lr", now - RESTS_MS - 60_000);
  for (const ms of [0, SETTLE_MS + 1, 121_000]) assert.deepEqual(await screen(t, [], [row], "warm", now + ms), onItsWay, `at ${ms}`);
  await clear(t);
});

test("local: what waits for more than the hub is still the queue's to show", async () => {
  const now = Date.now();
  // An ask, the machine away, the project archived (`takes` false), a slot, a parked thread.
  for (const [what, state, takes] of [["an ask, its machine", "warm", false], ["a slot", "queued", false], ["parked", "parked", false]]) {
    const t = `t-local-waits-${state}`;
    sentNow(t, TEXT, []);
    await settle();
    const row = localRow(`cmd-w-${state}`, now);
    await screen(t, [], [row], state, now, { takes });
    assert.deepEqual((await screen(t, [], [row], state, now + SETTLE_MS + 100, { takes })).listed, [row.id], what);
    await clear(t);
  }
  // Behind another message: the turn that starts takes that one.
  const t = "t-local-behind";
  sentNow(t, TEXT, []);
  await settle();
  const queue = [byMe("01HF", "the first of them", now - 1_000), localRow("cmd-second", now)];
  await screen(t, [], queue, "warm", now);
  assert.ok((await screen(t, [], queue, "warm", now + SETTLE_MS + 100)).listed.includes("cmd-second"), "a second message");
  await clear(t);
  // Given to a thread whose turn runs: listed from the start.
  assert.deepEqual((await screen("t-local-runs", [], [localRow("cmd-r", now)], "running", now)).listed, ["cmd-r"]);
  forget("t-local-runs");
});

/** The line under the message and the head's word, from one reading (`sentWait`), as Thread.tsx says them. */
const said = (t, queued, at, { link, state = "warm", takes = true, lastHow = null } = {}) => {
  const f = sentWait(queued, pendingFor(t, [], queued, state, takes, at), null, state, takes, link, at);
  const word = headWord({ stopping: false, runWord: null, askHolds: false, stuck: false, queued: state === "queued", running: state === "running", waits: f.waits, lastHow, settled: state === "archived" });
  return [word, f.says && [f.says.line, f.says.text].filter(Boolean).join(" · ")];
};
const LINE = (word, lingering = true) => ({ word, lingering });
const DOWN = [
  // The hub's line as every screen says it, the head, the line under the message.
  [LINE("Reconnecting"), "Sending", "Reconnecting · Sending"],
  [LINE("Connecting"), "Sending", "Connecting · Sending"],
  [LINE("Offline", false), "Waiting to send", "Waiting to send"],
  [LINE("Signed out", false), "Waiting to send", "Signed out · Waiting to send"],
];

test("the head and the line under a message say the same of it, from one reading: a thread at rest, and a settled one", async () => {
  for (const state of ["warm", "asleep", "archived"]) {
    const t = `t-agree-${state}`;
    const now = Date.now();
    sentNow(t, TEXT, []);
    await settle();
    const local = [localRow(`cmd-ag-${state}`, now)];
    const on = (queued, at, link) => said(t, queued, at, { link, state, takes: takesNow(state, t, [], false, false, hubHolds(queued)) });
    const later = now + FEEDBACK_MS + 50;
    // Before its row is here, and with it.
    for (const queued of [[], local]) {
      assert.deepEqual(on(queued, now + 100), ["Sending", null], `${state}: the head at once, the line not for a moment`);
      assert.deepEqual(on(queued, later), ["Sending", "Sending"], `${state}: on its way`);
      for (const [link, head, line] of DOWN) for (const at of [now + 1, later]) assert.deepEqual(on(queued, at, link), [head, line], `${state}: ${link.word}`);
      assert.deepEqual(on(queued, now + 100, LINE("Reconnecting", false)), ["Sending", null], `${state}: a quick redial is not said`);
      assert.deepEqual(on(queued, later, LINE("Reconnecting", false)), ["Sending", "Sending"], `${state}: nor once it is sending`);
      assert.deepEqual(on(queued, later, LINE("Syncing")), ["Sending", "Sending"], `${state}: reached again`);
    }
    if (state === "archived") {
      await clear(t);
      continue;
    }
    // The hub has it: it starts, whatever the line does since; the head at once, the line after the moment.
    const hubs = [{ ...byMe(`01AG${state}`, TEXT, now), cmd: `cmd-ag-${state}` }];
    assert.deepEqual(on(hubs, now + 200), ["Starting", null]);
    for (const link of [undefined, ...DOWN.map((d) => d[0])]) assert.deepEqual(on(hubs, later, link), ["Starting", "Starting"], `${state}: ${link?.word ?? "Connected"}, the hub has it`);
    // What waits for more than the hub is the queue's to say, whatever the line does.
    for (const link of [undefined, LINE("Offline")]) assert.deepEqual(said(t, hubs, later + 100, { link, state, takes: false }), ["Queued", null], "an ask, its machine");
    await clear(t);
  }
});

test("the moment after Send is woken as it ends; a steer, a turn that runs, and nothing sent say nothing", async () => {
  const t = "t-moment";
  const now = Date.now();
  sentNow(t, TEXT, []);
  await settle();
  const local = [localRow("cmd-mo", now)];
  // Up to the end of the moment the head alone says it, however the thread's last turn ended.
  for (const lastHow of [null, "failed", "interrupted"]) for (const ms of [0, 1, FEEDBACK_MS - 1]) assert.deepEqual(said(t, local, now + ms, { lastHow }), ["Sending", null], `${lastHow}, at ${ms}`);
  assert.ok(wakeDue() <= Date.now() + FEEDBACK_MS + 100, "woken");
  assert.deepEqual(said(t, local, now + 500, { state: "running", takes: false, link: LINE("Offline") }), ["Running", null], "its turn's own line");
  await clear(t);
  assert.deepEqual(sentWait([], [], null, "warm", true, LINE("Offline")), { waits: null, says: null });
  const s = "t-moment-steer";
  steeredNow(s, "and the logs", []);
  await settle();
  assert.deepEqual(sentWait([], pendingFor(s, [], [], "warm", true), null, "warm", true, LINE("Offline")), { waits: null, says: null }, "a steer is the running turn's");
  await clear(s);
});

test("a message sent into a settled thread never blocks itself: drawn as sent past 15 s with the hub out of reach; one the hub held from before still queues it", async () => {
  const now = Date.now();
  const alone = "t-settled-alone";
  sentNow(alone, TEXT, []);
  await settle();
  const row = localRow("cmd-set", now);
  assert.equal(hubHolds([row]), 0, "this device's own is none the hub holds");
  const takes = takesNow("archived", alone, [], false, false, hubHolds([row]));
  assert.equal(takes, true);
  for (const ms of [5, SETTLE_MS + 100, 121_000, RESTS_MS + 60_000]) {
    assert.deepEqual(await screen(alone, [], [row], "archived", now + ms, { takes }), onItsWay, `at ${ms}`);
    assert.deepEqual(await screen(alone, [], [row], "archived", now + ms, { takes, link: LINE("Offline") }), sentAs("Waiting to send"), `offline, at ${ms}`);
  }
  await clear(alone);
  // Held since before it was settled: the turn it comes back to takes that one first.
  const held = "t-settled-held";
  sentNow(held, TEXT, []);
  await settle();
  const queue = [byMe("01HOLD", "from before", now - 60_000), localRow("cmd-set-2", now)];
  assert.equal(hubHolds(queue), 1);
  const waits = takesNow("archived", held, [], false, false, hubHolds(queue));
  assert.equal(waits, false);
  await screen(held, [], queue, "archived", now, { takes: waits });
  const late = await screen(held, [], queue, "archived", now + SETTLE_MS + 100, { takes: waits, link: LINE("Offline") });
  assert.deepEqual([late.drawn, late.listed.includes("cmd-set-2"), late.word], [[], true, "Queued"]);
  await clear(held);
  // Settled with a queue and nothing of this device's on its way: settled, as ever.
  assert.equal((await screen("t-settled-quiet", [], [byMe("01OLD", "from before", now - 60_000)], "archived", now, { takes: false })).word, "Settled");
  forget("t-settled-quiet");
});

test("a message drawn here is read by who sent it, never by when it was last held: its chips, brief and signature stay", async () => {
  const [P, F, B] = await loadMany(["thread/pending", "attach/format", "thread/brief"]);
  const carries = (p) => [F.mayCarryInline(P.saidBy(p)), F.mayCarryAttached(P.saidBy(p)), B.mayCarryBrief(P.saidBy(p)), F.mayCarryDictated(P.saidBy(p))];
  const own = { id: "pnd1", thread: "t", text: "Check [[pill:ref:thread:x]]", mentions: [], at: 1, since: -1, attached: true };
  assert.deepEqual(carries(own), [true, true, true, true]);
  assert.deepEqual(carries({ ...own, from: 1_900_000_000_000 }), [true, true, true, true], "held for a while, and drawn again");
  assert.deepEqual(carries({ ...own, by: { kind: "member", member: "mem_1" }, from: 5 }), [true, true, true, true]);
  // A channel's or a contact's stay their sender's words, held or not.
  for (const theirs of [{ via: "imessage" }, { by: { kind: "contact", contact: "ctc_1" } }]) assert.equal(carries({ ...own, attached: undefined, ...theirs, from: 5 })[0], false, JSON.stringify(theirs));
});

test("the hub holds the message a turn failed on only while it stands in the queue put back as such", () => {
  const row = (...ids) => ({ queued: ids.map((id) => ({ id, text: "Plan the launch" })) });
  assert.ok(heldFailed(row("failed-01K2")) && heldFailed(row("01K1", "failed-01K2")));
  for (const not of [null, undefined, {}, { queued: null }, row(), row("01K1"), row("folded-01K2")]) assert.equal(heldFailed(not), false, JSON.stringify(not));
});

test("a reply whose turn began before its message is here is left out until the message is", () => {
  const started = (seq) => ({ seq, first: seq, at: seq, turn: { mark: "started", harness: "claude-code", model: "m" } });
  const ended = (seq) => ({ seq, first: seq, at: seq, turn: { mark: "ended", outcome: "completed" } });
  const said = (seq, text) => ({ seq, first: seq, at: seq, block: seq, entry: { kind: "message", text, from: { kind: "member", member: "mem_1" } } });
  const words = (seq, text) => ({ seq, first: seq, at: seq, block: seq, entry: { kind: "text", text } });
  const early = (pieces, drawn, due) => replyEarly(read(pieces, "t"), drawn, due);
  const sent = [{ id: "pnd1", thread: "t", text: "Test", mentions: [], at: 1, since: -1, taken: true }];
  assert.equal(early([started(1)], sent), "t1", "the first turn's start, its message not here");
  assert.equal(early([started(1), said(2, "Test")], []), null, "its message here");
  assert.equal(early([started(1), said(2, "Test")], sent), null, "its message here, another drawn as sent");
  const before = [started(1), said(2, "Hi"), words(3, "Hello"), ended(4)];
  assert.equal(early([...before, started(5)], sent), "t5", "the next turn's start");
  assert.equal(early(before, sent), null, "a turn that is over is never left out");
  assert.equal(early([...before, started(5), words(6, "On it")], sent), null, "nor one that has said something");
  assert.equal(early([started(1)], []), null, "a turn no message of the member's began");
  assert.equal(early([started(1)], [{ ...sent[0], steer: true }]), null, "a steer goes into the turn, never before it");
  assert.equal(early([started(1)], [{ ...sent[0], taken: false }]), null, "nor one no turn has taken");
  assert.equal(early([], sent), null);
  // The thread's row, which says a turn took it, a beat behind the transcript: on its way to that turn all the same.
  const due = [{ ...sent[0], taken: false }];
  assert.equal(early([started(1)], due, true), "t1", "the row not here either");
  assert.equal(early([...before, started(5)], due, true), "t5");
  assert.equal(early([started(1), said(2, "Test")], due, true), null, "its message here");
  assert.equal(early(before, due, true), null, "the turn before it, over");
  assert.equal(early([...before, started(5), words(6, "On it")], due, true), null, "one that has said something");
  assert.equal(early([started(1)], [{ ...due[0], steer: true }], true), null, "a steer");
  assert.equal(early([started(1)], [], true), null, "nothing drawn as sent");
});

test("the turn of a message just sent runs from where the transcript has it, the thread's row a beat behind", () => {
  const at = { thread: "t", rests: true, ended: "trn_1", due: false, open: false, newest: "m2" };
  const run = (...steps) => steps.reduce((was, s) => sentTurn(was, { ...at, ...s }), null);
  const sent = { due: true };
  const begun = { open: true, newest: "m6" };
  assert.equal(run({}), null, "nothing sent");
  assert.equal(run(begun), null, "a turn open in a thread at rest that nothing was sent to: its end is late, or was lost");
  assert.equal(run(sent).begun, false, "on its way");
  assert.equal(run(sent, { due: true, open: true }).begun, false, "its turn's start here, its message not: still drawn as sent");
  assert.equal(run(sent, begun).begun, true, "both here");
  assert.equal(run({ ...sent, newest: "", ended: "" }, { ...begun, ended: "" }).begun, true, "a new thread's first");
  assert.equal(run({ ...sent, open: true }, { open: true }).begun, false, "a turn open since before it was sent is not its own");
  assert.equal(run(sent, {}, begun).begun, true, "a beat with neither between");
  assert.equal(run(sent, begun, { ...begun, due: true }).begun, true, "another sent meanwhile");
  assert.equal(run(sent, begun, { newest: "m6" }).begun, false, "its end here");
  assert.equal(run(sent, begun, { ...begun, rests: false }), null, "the row says it runs");
  assert.equal(run(sent, begun, { ...begun, rests: false }, begun), null, "and rests again, the end late");
  assert.equal(run(sent, begun, { ...begun, ended: "trn_2" }), null, "the row says it is over, never having said it ran");
  assert.equal(run(sent, { ...begun, thread: "u" }), null, "another thread in the pane");
  const held = run(sent);
  assert.equal(sentTurn(held, { ...at, ...sent }), held, "the same one while nothing changes");
});
