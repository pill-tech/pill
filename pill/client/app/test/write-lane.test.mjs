// One thing's writes in one lane (src/settings/writeLane.ts, #20397 Review 1 P2-2), with no page: a fake hub that
// applies each write at the next revision and refuses one sent against a row it has moved past ("Changed elsewhere"),
// and a device copy whose echoes land when the test says, after the answers (as the sync delivers them).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");

const lane = await load("settings/writeLane");

/** A hub at `rev`, and the device's copy of one row, whose echo lands only when `land()` is called. */
function world(rev = 10, value = {}) {
  const hub = { rev, value: { ...value }, sent: [], inflight: 0, most: 0 };
  const row = { id: "plc_1", rev, value: { ...value } };
  /** A place.update: refused when sent against a row the hub has moved past; else applied at the next revision. */
  const act = async (change, against) => {
    hub.inflight++;
    hub.most = Math.max(hub.most, hub.inflight);
    await new Promise((r) => setTimeout(r, 2));
    hub.sent.push({ change, expect: against ? Number(against.rev) : null });
    hub.inflight--;
    if (against && Number(against.rev) !== hub.rev) return { ok: false, rev: 0 };
    hub.rev += 1;
    hub.value = { ...hub.value, ...change };
    return { ok: true, rev: hub.rev };
  };
  /** The row as the hub had it at `at` reaches the device (an echo). */
  const land = (at, value = hub.value) => Object.assign(row, { rev: at, value: { ...value } });
  return { hub, row, act, land };
}

test("place writes: inside their own echo window they go without expect, and expect comes back once the row has caught up", async () => {
  lane.resetLanes();
  const { hub, row, act, land } = world(10);
  const key = lane.placeLane("plc_1");
  const read = () => row;
  // 1: the row holds everything (nothing written yet): sent against it, applied at 11.
  assert.deepEqual(await lane.writeRow(key, read, { a: 1 }, act), { ok: true, rev: 11 });
  // 2: the row is still at 10 (its echo has not come): no expect, applied at 12.
  assert.deepEqual(await lane.writeRow(key, read, { b: 1 }, act), { ok: true, rev: 12 });
  // Write 1's echo lands (11) before write 2's: the row is still behind the lane's last write (12).
  land(11);
  // 3: still no expect. Sent against 11 it would be refused (the hub is at 12): the old "Changed elsewhere".
  assert.deepEqual(await lane.writeRow(key, read, { c: 1 }, act), { ok: true, rev: 13 });
  // Write 3's echo lands: the row holds every write of the lane, so expect comes back.
  land(13);
  assert.deepEqual(await lane.writeRow(key, read, { d: 1 }, act), { ok: true, rev: 14 });
  assert.deepEqual(hub.sent.map((s) => s.expect), [10, null, null, 13]);
  assert.deepEqual(hub.value, { a: 1, b: 1, c: 1, d: 1 });
  // A change made elsewhere since the row caught up is still refused: expect does its job.
  land(14);
  hub.rev = 15;
  assert.deepEqual(await lane.writeRow(key, read, { e: 1 }, act), { ok: false, rev: 0 });
  assert.equal(hub.sent.at(-1).expect, 14);
});

test("place writes from several rows at once go one at a time, in the order made, each read when it goes", async () => {
  lane.resetLanes();
  const { hub, row, act, land } = world(20);
  const key = lane.placeLane("plc_1");
  // Three rows changed in the same moment (none awaited), and a wait that reads the place as it is when it goes.
  const runs = [
    lane.writeRow(key, () => row, { when_full: { then: "queue" } }, act),
    lane.writeRow(key, () => row, { updates: "never" }, act),
    lane.writeRow(key, () => row, (r) => (r.value?.blocked ? null : { at_once: 3 }), act),
  ];
  const out = await Promise.all(runs);
  assert.equal(hub.most, 1, "never two writes of one place out at once");
  assert.deepEqual(out.map((o) => o?.ok), [true, true, true]);
  assert.deepEqual(hub.sent.map((s) => Object.keys(s.change)[0]), ["when_full", "updates", "at_once"]);
  assert.deepEqual(hub.sent.map((s) => s.expect), [20, null, null], "only the first, while no echo was due, carried expect");
  // A change read as nothing (null) sends nothing and answers null.
  land(23);
  assert.equal(await lane.writeRow(key, () => ({ ...row, value: { blocked: true } }), (r) => (r.value.blocked ? null : { x: 1 }), act), null);
  assert.equal(hub.sent.length, 3);
});

test("a reach written whole: changes A, B, C in quick succession, A's echo landing before B's, keep all three (B never undone)", async () => {
  lane.resetLanes();
  const start = { projects: "all", threads: "all_outside", lines: [] };
  const { hub, row, land } = world(30, start);
  const key = lane.placeLane("plc_1");
  const writer = lane.wholeWriter(key, () => row.rev, () => row.value);
  /** reach.set: replaces the reach whole; never sent against a row. */
  const send = async (v) => {
    await new Promise((r) => setTimeout(r, 2));
    hub.rev += 1;
    hub.value = { ...v };
    return { ok: true, rev: hub.rev, out: true };
  };
  assert.equal(await writer.write((f) => ({ ...f, projects: "none" }), send), true); // A, applied at 31
  assert.equal(await writer.write((f) => ({ ...f, threads: "none" }), send), true); // B, built on A (the row is at 30)
  land(31, { ...start, projects: "none" }); // A's echo, before B's
  assert.equal(await writer.write((f) => ({ ...f, lines: ["iMessage"] }), send), true); // C, built on B, not on the row's A
  assert.deepEqual(hub.value, { projects: "none", threads: "none", lines: ["iMessage"] }, "C built on the row (A only) would undo B");
  // Once the row has caught up (C's echo), a change is built on the row again: one made elsewhere is kept.
  land(33, { projects: "none", threads: "none", lines: ["iMessage", "Telegram"] });
  assert.deepEqual(writer.now(), { projects: "none", threads: "none", lines: ["iMessage", "Telegram"] });
  // The reach and the place's other rows share one lane: a Work change right after it goes without expect until the
  // row holds the reach's revision.
  assert.equal(await writer.write((f) => ({ ...f, threads: "all_outside" }), send), true); // applied at 34
  const sent = [];
  await lane.writeRow(key, () => row, { updates: "never" }, async (c, against) => (sent.push(against ? Number(against.rev) : null), { ok: true, rev: 35 }));
  assert.deepEqual(sent, [null]);
});

test("a write that did not hold (refused, or held for a question) is never built on, and its value is never read in the row's stead", async () => {
  lane.resetLanes();
  const { row } = world(40, { threads: "all_outside" });
  const writer = lane.wholeWriter("reach:x", () => row.rev, () => row.value);
  assert.equal(await writer.write((f) => ({ ...f, threads: "none" }), async () => ({ ok: false, rev: 0, out: "Refused" })), "Refused");
  assert.deepEqual(writer.now(), { threads: "all_outside" });
  // A value sent and held (When full), read in the row's stead only until the row reaches its revision.
  const then = lane.sentValue();
  then.held(42, "queue");
  assert.equal(then.read(41, "queue_then_next"), "queue");
  assert.equal(then.read(42, "queue_then_next"), "queue_then_next");
  then.held(0, "next");
  assert.equal(then.read(41, "queue_then_next"), "queue_then_next", "an unknown revision holds nothing");
});

test("a wait stepped while a When full change is out reads that change once it holds: it sends nothing, and When full stays as chosen (#20397 R2 P2)", async () => {
  lane.resetLanes();
  const { hub, row } = world(50, { when_full: { then: "queue_then_next", minutes: 10 } });
  const key = lane.placeLane("plc_1");
  const then = lane.sentValue();
  const thenOf = (r) => then.read(Number(r.rev), r.value?.when_full?.then ?? "queue");
  // The hub applies a place.update at the next revision; the device's copy (`row`) stays at 50: no echo comes here.
  const act = async (change) => {
    await new Promise((r) => setTimeout(r, 5));
    hub.rev += 1;
    hub.value = { ...hub.value, ...change };
    hub.sent.push(change);
    return { ok: true, rev: hub.rev };
  };
  // When full to Queue, recorded inside the lane as soon as it holds (writeRow's onHeld), as PlaceWork's setThen does.
  const choice = lane.writeRow(key, () => row, { when_full: { then: "queue" } }, act, (rev) => then.held(rev, "queue"));
  // A wait stepped before that answer: queued behind it, read when it goes. Still "Queue, then next place" on the row.
  const wait = lane.writeRow(key, () => row, (r) => (thenOf(r) === "queue_then_next" ? { when_full: { then: "queue_then_next", minutes: 11 } } : null), act);
  assert.deepEqual(await choice, { ok: true, rev: 51 });
  assert.equal(await wait, null, "the wait read the old choice and set Queue, then next place back");
  assert.deepEqual(hub.value.when_full, { then: "queue" });
  assert.equal(hub.sent.length, 1);
});

// ------------------------------------------------------------------ a new session (#23132 N3) and Unbind once (N2)

test("a new session (another hub, the copy gone back): expect comes back for a row below the lane's old mark", async () => {
  lane.resetLanes();
  const { hub, row, act, land } = world(50);
  const key = lane.placeLane("plc_1");
  const read = () => row;
  // Two writes, their echoes not yet in: the lane's mark is 52, the row at 50.
  await lane.writeRow(key, read, { a: 1 }, act);
  await lane.writeRow(key, read, { b: 1 }, act);
  assert.deepEqual(hub.sent.map((s) => s.expect), [50, null]);
  // The hub is restored to an older revision, and the copy caught up again from it: row and hub at 20.
  hub.rev = 20;
  land(20, { a: 0 });
  // Without a new session, the row (20) reads as behind the lane's own writes (52): sent with no expect at all.
  await lane.writeRow(key, read, { c: 1 }, act);
  assert.equal(hub.sent.at(-1).expect, null, "the old mark skips expect");
  // A new session: the next write goes against the row again (21, the hub's after c), and a change made elsewhere is refused.
  lane.resetWriteLanes();
  land(21);
  assert.deepEqual(await lane.writeRow(key, read, { d: 1 }, act), { ok: true, rev: 22 });
  assert.equal(hub.sent.at(-1).expect, 21);
  land(22);
  hub.rev = 23; // changed elsewhere
  assert.deepEqual(await lane.writeRow(key, read, { e: 1 }, act), { ok: false, rev: 0 });
  assert.equal(hub.sent.at(-1).expect, 22, "expect does its job again");
});

test("a reset keeps the writes still out in order, and one out across it marks nothing (nor tells onHeld)", async () => {
  lane.resetLanes();
  const { hub, row, act, land } = world(60);
  const key = lane.placeLane("plc_1");
  const told = [];
  let open;
  const gate = new Promise((r) => (open = r));
  let out = 0;
  // The first write is out (sent, not answered) until the gate opens.
  const first = lane.writeRow(key, () => row, { a: 1 }, async (c, against) => (out++, await gate, act(c, against)), (rev) => told.push(rev));
  const second = lane.writeRow(key, () => row, { b: 1 }, act, (rev) => told.push(rev));
  while (!out) await Promise.resolve();
  lane.resetWriteLanes();
  open();
  const [a, b] = await Promise.all([first, second]);
  assert.equal(hub.most, 1, "never two writes of one place out at once, across a reset");
  assert.deepEqual(hub.sent.map((s) => Object.keys(s.change)[0]), ["a", "b"], "in the order made");
  assert.deepEqual(a, { ok: true, rev: 61 });
  // a's answer (out across the reset) marked nothing: b went against the row (60), strictly, and was refused rather
  // than sent with no expect. Nothing is skipped; at worst the member is told to try again.
  assert.deepEqual(told, []);
  assert.deepEqual(b, { ok: false, rev: 0 });
  assert.deepEqual(hub.sent.map((s) => s.expect), [60, 60]);
  // a's echo lands: the next write goes against it and holds, and its mark is the new session's.
  land(61);
  assert.deepEqual(await lane.writeRow(key, () => row, { c: 1 }, act, (rev) => told.push(rev)), { ok: true, rev: 62 });
  assert.deepEqual(told, [62]);
  assert.equal(hub.sent.at(-1).expect, 61);
  assert.equal(lane.caughtUp(key, 61), false, "the new session's mark holds");
});

test("a reset forgets the values a writer holds in the row's stead (a reach, a When full)", async () => {
  lane.resetLanes();
  const { row } = world(70, { threads: "all_outside" });
  const writer = lane.wholeWriter("reach:x", () => row.rev, () => row.value);
  await writer.write((f) => ({ ...f, threads: "none" }), async () => ({ ok: true, rev: 90, out: true }));
  assert.deepEqual(writer.now(), { threads: "none" }, "held until the row reaches 90");
  const then = lane.sentValue();
  then.held(90, "queue");
  assert.equal(then.read(70, "queue_then_next"), "queue");
  lane.resetWriteLanes();
  assert.deepEqual(writer.now(), { threads: "all_outside" }, "the row's own, after a reset");
  assert.equal(then.read(70, "queue_then_next"), "queue_then_next");
  // Held again in the new session: read in the row's stead again.
  then.held(72, "next");
  assert.equal(then.read(71, "queue"), "next");
  // A whole value sent across a reset is never held.
  let go;
  const out = writer.write((f) => ({ ...f, lines: ["x"] }), () => new Promise((r) => (go = r)));
  await new Promise((r) => setTimeout(r, 0));
  lane.resetWriteLanes();
  go({ ok: true, rev: 95, out: true });
  assert.equal(await out, true);
  assert.deepEqual(writer.now(), { threads: "all_outside" });
});

test("a session starts again on another hub, a sign-out, or the copy's revision gone back; never on the same hub going on", () => {
  const fresh = lane.sessionWatch();
  // A status as the engine says it: `caughtUp`, and its catch-up's phase ("ready" once none is going).
  const ready = { caughtUp: true, sync: { phase: "ready" } };
  assert.equal(fresh({ rev: 0, hubKey: null, caughtUp: false }), false, "before the first welcome");
  assert.equal(fresh({ rev: 100, hubKey: null, caughtUp: false }), false, "the copy read from the device");
  assert.equal(fresh({ rev: 100, hubKey: "hpk_a", ...ready }), false, "the hub's key learned, caught up");
  assert.equal(fresh({ rev: 140, hubKey: "hpk_a", ...ready }), false, "caught up");
  assert.equal(fresh({ rev: 140, ...ready }), false, "a status that does not say the key");
  assert.equal(fresh({ rev: 30, hubKey: "hpk_a", ...ready }), true, "the copy went back (a hub restored, caught up from it)");
  assert.equal(fresh({ rev: 35, hubKey: "hpk_a", ...ready }), false);
  assert.equal(fresh({ rev: 40, hubKey: "hpk_b", ...ready }), true, "another hub");
  assert.equal(fresh({ rev: 40, hubKey: "hpk_b", signedOut: "revoked" }), true, "signed out");
  assert.equal(fresh({ rev: 40, hubKey: "hpk_b", signedOut: "revoked" }), false, "said once");
  // A status that says no phase (an older engine's) is read by `caughtUp` alone.
  const old = lane.sessionWatch();
  assert.equal(old({ rev: 50, caughtUp: true }), false);
  assert.equal(old({ rev: 0, caughtUp: false }), false, "not caught up: its revision is not compared");
  assert.equal(old({ rev: 20, caughtUp: true }), true, "caught up below where it was");
});

test("a new session says whether it is the same hub's copy gone back, and passes it on", async () => {
  const fresh = lane.sessionWatch();
  const at = (rev, hubKey, more) => ({ rev, hubKey, caughtUp: true, sync: { phase: "ready" }, ...more });
  const back = (s) => (assert.equal(fresh(s), true), fresh.wentBack());
  fresh(at(100, "hpk_a"));
  assert.equal(back(at(40, "hpk_a")), true, "the same hub, restored");
  assert.equal(back(at(30, "hpk_b")), false, "another hub, settled at once");
  assert.equal(back(at(20, "hpk_b")), true, "then that one restored");
  assert.equal(back(at(10, "hpk_b", { signedOut: "revoked" })), false, "signed out, whatever its revision");
});

test("another hub starts one session, not a second when its first settled revision is below the last hub's (#24080 n3)", () => {
  const fresh = lane.sessionWatch();
  let resets = 0;
  const watch = (s) => void (fresh(s) && resets++);
  const at = (rev, hubKey, caughtUp, phase) => ({ rev, hubKey, caughtUp, sync: { phase } });
  watch(at(500, "hpk_a", true, "ready"));
  assert.equal(resets, 0);
  // The device moves to another hub: its key is said while the copy is still the last hub's (caught up as of before,
  // the line not open yet: `caughtUp` true, phase "offline" | "reconnecting"), before its own catch-up settles. A
  // switch is read by its key alone, whatever the status's shape.
  watch(at(500, "hpk_b", true, "reconnecting"));
  assert.equal(resets, 1, "another hub: a new session");
  // Its welcome (not caught up, a catch-up begun) says the same key: no second session.
  watch(at(500, "hpk_b", false, "core"));
  assert.equal(resets, 1, "the same hub's welcome");
  watch(at(0, "hpk_b", false, "first"));
  // Its first settled revision is below the last hub's (500): counted from its own start, no second session.
  watch(at(40, "hpk_b", true, "ready"));
  assert.equal(resets, 1, "exactly one reset for the hub switch");
  watch(at(45, "hpk_b", true, "ready"));
  assert.equal(resets, 1);
  // From then on, the new hub's own revisions are compared: one gone back below its own is a new session again.
  watch(at(20, "hpk_b", true, "ready"));
  assert.equal(resets, 2, "the new hub restored");
  // A hub switch that is settled at once still starts one session, and the next settled status below nothing.
  watch(at(10, "hpk_c", true, "ready"));
  assert.equal(resets, 3);
  watch(at(11, "hpk_c", true, "ready"));
  assert.equal(resets, 3);
});

test("a routine catch-up on the same hub (a collection sent whole, its revision 0 while it streams) starts no session (#23779 Minor 4)", async () => {
  lane.resetLanes();
  const fresh = lane.sessionWatch();
  const at = (rev, caughtUp, phase) => ({ rev, hubKey: "hpk_a", caughtUp, sync: { phase } });
  assert.equal(fresh(at(200, true, "ready")), false);
  // A reach held in the row's stead (a wholeWriter's, applied at 205), the row still at 200.
  const row = { id: "plc_1", rev: 200, value: { threads: "all_outside" } };
  const key = lane.placeLane("plc_1");
  const writer = lane.wholeWriter(key, () => row.rev, () => row.value);
  await writer.write((f) => ({ ...f, threads: "none" }), async () => ({ ok: true, rev: 205, out: true }));
  const watch = (s) => (fresh(s) ? (lane.resetWriteLanes(), true) : false);
  // The line drops and comes back: a welcome (not caught up), then a catch-up that sends the threads whole (`reset`):
  // the copy's revision reads 0 while it streams, its parts said as they end.
  assert.equal(watch(at(200, true, "reconnecting")), false, "the line gone");
  assert.equal(watch(at(200, false, "core")), false, "welcomed, a catch-up follows");
  assert.equal(watch(at(0, false, "first")), false, "a collection sent whole: 0 while it streams");
  assert.equal(watch(at(0, false, "history")), false);
  // A catch-up again on a line already caught up (`behind`): `caughtUp` stays while it streams.
  assert.equal(watch(at(0, true, "history")), false, "behind: caught up as of before, the copy catching");
  assert.equal(watch(at(207, true, "ready")), false, "caught up past where it was");
  assert.deepEqual(writer.now(), { threads: "none" }, "the reach held in the row's stead is kept");
  assert.equal(lane.caughtUp(key, 204), false, "the lane's mark is kept");
  // A hub restored: the catch-up ends below where the copy was. A new session: the held reach goes, expect comes back.
  assert.equal(watch(at(0, false, "core")), false);
  assert.equal(watch(at(150, true, "ready")), true, "caught up below where it was: a restore");
  assert.deepEqual(writer.now(), { threads: "all_outside" });
  assert.equal(lane.caughtUp(key, 150), true);
});

test("sync.ts starts the lanes' session with each line, and watches each status for a new one (#23132 N3, #23779 Minor 1)", () => {
  const src = readFileSync(resolve(SRC, "sync.ts"), "utf8");
  const start = src.slice(src.indexOf("export async function start("), src.indexOf("\n}\n", src.indexOf("export async function start(")));
  assert.ok(start.length > 300, "start()");
  assert.match(src, /^import \{ resetWriteLanes, sessionWatch \} from "\.\/settings\/writeLane";$/m);
  // Both before the line starts: the marks of a line before are never read against this one's.
  const reset = start.indexOf("resetWriteLanes();");
  const watch = start.indexOf("const fresh = sessionWatch();");
  const begun = start.indexOf("pill = await Pill.start(");
  assert.ok(reset >= 0 && watch > reset && begun > watch, "resetWriteLanes() and sessionWatch() come before Pill.start");
  // The first status is watched (its key, its revision learned), and every one after through the same watch.
  // (Pill.start's options may span lines, and what the line is given may be set before the page's status: the order holds.)
  assert.match(start, /pill = await Pill\.start\(\{[\s\S]*?\}\);\s*fresh\(pill\.status\);/);
  const first = start.indexOf("fresh(pill.status);");
  const shown = start.indexOf("setStatus(pill.status);");
  const each = start.indexOf("pill.onStatus(");
  assert.ok(first > begun && shown > first && each > shown, "the first status watched, then shown, then every one after");
  assert.match(start, /pill\.onStatus\(\(s\) => \{\s*if \(fresh\(s\)\) resetWriteLanes\(fresh\.wentBack\(\)\);\s*setStatus\(s\);/);
  // Watched before any early return in the handler (a changed hub key returns early), so no status goes unwatched.
  const handler = start.slice(each);
  const seen = handler.indexOf("if (fresh(s)) resetWriteLanes(fresh.wentBack());");
  const early = handler.indexOf("if (s.hubKeyChanged)");
  assert.ok(seen >= 0 && (early < 0 || seen < early), "each status watched before the hub-key early return");
  assert.equal((start.match(/sessionWatch\(\)/g) ?? []).length, 1, "one watch per line");
  assert.equal((src.match(/resetWriteLanes\((?:fresh\.wentBack\(\))?\)/g) ?? []).length, 2, "reset when a line starts and when its status says so, nowhere else");
});

test("a count's steps: a saved value among those stepped keeps the latest shown while one is out; any other shows (#23779 Minor 3)", () => {
  // As HeldCount reads them: `shown` is kept while `keeps(saved, was)`, else the saved value shows. Each saved value
  // here is one that moved (`was` never the same), so only the steps out decide (#24366 m-A: `holds` retired).
  const s = lane.heldSteps();
  assert.equal("holds" in s, false, "one way to ask: keeps");
  const held = (saved) => s.keeps(saved, undefined);
  assert.equal(held(4), false, "none out: the row says what is saved");
  // Places: 2, then 3 pressed before 2 answers. The hub answers each before its echo comes.
  s.sent(2);
  s.sent(3);
  s.answered(); // 2 held
  assert.equal(held(2), true, "2's echo while 3 is out: a step's own, 3 stays shown");
  assert.equal(held(7), false, "a value set elsewhere while 3 is out: shown at once");
  s.answered(); // 3 held
  assert.equal(held(3), false, "none out: the echo says what is saved");
  // 2 -> 3 -> 2: the second 2 is kept while the 3 between is still out (never dropped by the first 2's answer).
  s.sent(2);
  s.sent(3);
  s.sent(2);
  s.answered();
  assert.equal(held(2), true);
  assert.equal(held(3), true);
  s.answered();
  assert.equal(held(3), true, "3's echo while the last 2 is out: 2 stays shown");
  s.answered();
  assert.equal(held(2), false);
  // Sandboxes: each write reads the page again before it answers. A change made elsewhere in that same read shows.
  s.sent(5);
  assert.equal(held(5), true, "the read again says the step: kept");
  assert.equal(held(9), false, "the read again says another number: shown, not hidden while the step is out");
  s.answered();
  // An answer with none out (a stray) never goes below none.
  s.answered();
  s.sent(1);
  assert.equal(held(1), true);
  s.answered();
  assert.equal(held(1), false);
});

test("a count saved as no number (NaN) and read again keeps a step still out shown, never flickering NaN (#24080 m2)", () => {
  // As HeldCount's effect reads them: `shown` is cleared unless `keeps(saved, was)`.
  const s = lane.heldSteps();
  // Wait, seconds saved as no number (Sandboxes' overflow_wait_s); 30 typed, its write still out.
  s.sent(30);
  assert.equal(s.keeps(NaN, NaN), true, "NaN read again (another field's echo, a poll) is no move: 30 stays shown");
  assert.equal(s.keeps(NaN, NaN), true, "and again");
  assert.equal(s.keeps(30, NaN), true, "30's echo: a step's own, kept");
  assert.equal(s.keeps(12, NaN), false, "a value set elsewhere: shown at once");
  s.answered();
  // None out: only a value that moved is read; one that did not keeps what is shown (nothing, by then).
  assert.equal(s.keeps(30, 30), true);
  assert.equal(s.keeps(NaN, NaN), true);
  assert.equal(s.keeps(NaN, 30), false, "moved to no number: the saved value shows");
  assert.equal(s.keeps(30, undefined), false, "the first read");
  // 0 and -0 are not the same value to Object.is: a count never steps to -0 (LCount's set() clamps with
  // `Math.max(min, ...)`, `min >= 0`, which gives +0 for a -0 that `Math.round` can make), so a saved -0 read after 0
  // is read as a move, harmless (the saved value shows).
  assert.equal(s.keeps(-0, 0), false);
});

test("Unbind pressed twice while another write of the place holds the lane: one forced reach.set (#23132 N2)", async () => {
  lane.resetLanes();
  const { row } = world(80, { threads: "all_outside" });
  const key = lane.placeLane("plc_1");
  const sent = [];
  // A Work change out on the place: the lane is held until it answers.
  let free;
  const work = lane.inLane(key, () => new Promise((r) => (free = r)));
  const writer = lane.wholeWriter(key, () => row.rev, () => row.value);
  const held = { next: { threads: "none" } };
  const busy = [];
  // As useReachEdit's unbind: the question's yes, forced, through the place's lane.
  const unbind = lane.oncePending(
    () => writer.write(held.next, async (v) => (sent.push({ reach: v, force: true }), { ok: true, rev: 82, out: true })),
    (out) => busy.push(out),
  );
  const one = unbind();
  const two = unbind(); // the second press, before the first has left the lane
  assert.ok(one instanceof Promise);
  assert.equal(two, null, "the second press sends nothing");
  assert.deepEqual(busy, [true], "busy from the press, not only once the write leaves the lane");
  while (!free) await Promise.resolve();
  assert.deepEqual(sent, [], "still waiting behind the Work change");
  assert.equal(unbind(), null, "a third press, while it waits, sends nothing either");
  free({ ok: true, rev: 81 });
  await work;
  assert.equal(await one, true);
  assert.deepEqual(sent, [{ reach: { threads: "none" }, force: true }], "exactly one forced reach.set");
  assert.deepEqual(busy, [true, false]);
  // Once answered, the yes may go again (a question asked again).
  const again = unbind();
  assert.ok(again instanceof Promise);
  await again;
  assert.equal(sent.length, 2);
  // A press whose write throws lets go too.
  const failing = lane.oncePending(() => {
    throw new Error("no line");
  });
  await assert.rejects(failing(), /no line/);
  const retried = failing();
  assert.ok(retried instanceof Promise, "released after a throw");
  await assert.rejects(retried, /no line/);
});
