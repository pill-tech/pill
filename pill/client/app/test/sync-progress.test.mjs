// The line and its catch-up in words, with no page (`src/shell/link.ts`): the progress read from the sync client's
// `Status.sync` when it gives one and made from any client's status when it does not, the health mark's word and its
// calm note (never a fault's while it connects or syncs), and when the first sync's screen covers the app (only a
// newly paired device, until its first screen has come) or the rest goes on behind it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const l = await load("shell/link");

const SYNC = (over = {}) => ({
  phase: "history",
  initial: true,
  rows: 4200,
  totalRows: 10175,
  partRows: 900,
  partTotalRows: 9000,
  partsDone: 2,
  partsTotal: 4,
  wireBytes: 123456,
  startedAt: 1797090000000,
  viaRelay: false,
  ...over,
});

test("linkWord: connecting before the first catch-up, syncing while one runs, reconnecting after", () => {
  // The words an older status gives keep their meaning.
  assert.equal(l.linkWord({ line: "open" }, false, true), "Connected");
  assert.equal(l.linkWord({ line: "dialling" }, false, true), "Reconnecting");
  assert.equal(l.linkWord(null, false, true), "Reconnecting");
  // Open with the catch-up running: syncing, never a silent Connected.
  assert.equal(l.linkWord({ line: "open", caughtUp: false, first: false }, false, true), "Syncing");
  assert.equal(l.linkWord({ line: "open", caughtUp: false, first: true }, false, true), "Syncing");
  assert.equal(l.linkWord({ line: "open", caughtUp: true, first: true }, false, true), "Connected");
  // Dialling a hub this screen never had the copy of: connecting; once it had it (or the line was open), reconnecting.
  assert.equal(l.linkWord({ line: "dialling", caughtUp: false, first: false }, false, true), "Connecting");
  assert.equal(l.linkWord({ line: "offline", caughtUp: false, first: false }, false, true), "Connecting");
  assert.equal(l.linkWord({ line: "dialling", caughtUp: false, first: false }, false, true, true), "Reconnecting");
  assert.equal(l.linkWord({ line: "dialling", caughtUp: true, first: true }, false, true), "Reconnecting");
  assert.equal(l.linkWord({ line: "dialling", caughtUp: false, first: true }, false, true), "Reconnecting");
  // Down a while, no network, stopped or signed out win over all of it.
  assert.equal(l.linkWord({ line: "dialling", caughtUp: false, first: false }, true, true), "Offline");
  assert.equal(l.linkWord({ line: "dialling", caughtUp: false, first: false }, false, false), "Offline");
  assert.equal(l.linkWord({ line: "stopped", caughtUp: false, first: false }, false, true), "Offline");
  assert.equal(l.linkWord({ line: "open", caughtUp: false, signedOut: "revoked" }, false, true), "Signed out");
});

test("lineFault: connecting and reconnecting are well, syncing leaves it to the hub's health row", () => {
  assert.equal(l.lineFault("Connecting"), "");
  assert.equal(l.lineFault("Reconnecting"), "");
  assert.equal(l.lineFault("Syncing"), null);
  assert.equal(l.lineFault("Connected"), null);
  assert.equal(l.lineFault("Offline"), "Hub offline");
  assert.equal(l.lineFault("Signed out"), "Signed out");
});

test("lineNote: calm words beside the health mark, with how far when the hub said how much", () => {
  assert.equal(l.lineNote("Connecting"), "Connecting");
  assert.equal(l.lineNote("Reconnecting"), "Reconnecting");
  assert.equal(l.lineNote("Syncing", SYNC()), "Syncing 41%");
  assert.equal(l.lineNote("Syncing", SYNC({ totalRows: null })), "Syncing");
  assert.equal(l.lineNote("Syncing"), "Syncing");
  for (const w of ["Connected", "Offline", "Signed out"]) assert.equal(l.lineNote(w, SYNC()), null, w);
});

test("syncProgressOf: the sync client's own progress, read as it is and kept to its shape", () => {
  const got = l.syncProgressOf({ line: "open", first: true, caughtUp: false, rev: 0, ready: true, sync: SYNC() });
  assert.deepEqual(got, SYNC());
  // Junk counts are read as none; a route on pill.link says so.
  const odd = l.syncProgressOf({ line: "open", activeRouteKind: "relay", sync: SYNC({ rows: -3, totalRows: 0, partTotalRows: Number.NaN, startedAt: "x" }) });
  assert.equal(odd.rows, 0);
  assert.equal(odd.totalRows, null);
  assert.equal(odd.partTotalRows, null);
  assert.equal(odd.startedAt, null);
  assert.equal(odd.viaRelay, false, "the sync client's own word on the route stands");
  assert.equal(l.syncProgressOf({ line: "dialling", sync: SYNC({ phase: "connecting", viaRelay: false }) }, { relay: true }).viaRelay, true);
  // Signed out is offline whatever the progress said.
  assert.equal(l.syncProgressOf({ line: "open", signedOut: "revoked", sync: SYNC() }).phase, "offline");
  // A phase it does not know: made from the status instead.
  assert.equal(l.syncProgressOf({ line: "open", first: false, caughtUp: false, rev: 0, ready: true, sync: { phase: "warp" } }).phase, "core");
});

test("syncProgressOf: an older client's status, made into progress with no counts", () => {
  const fresh = { ready: true, rev: 0, caughtUp: false, first: false };
  const at = (s, seen) => l.syncProgressOf(s, seen);
  assert.equal(at(null).phase, "connecting");
  assert.equal(at(null).initial, false, "nothing known: never covers the app");
  assert.deepEqual(
    at({ ...fresh, line: "dialling" }),
    { phase: "connecting", initial: true, rows: 0, totalRows: null, partRows: 0, partTotalRows: null, partsDone: 0, partsTotal: 4, wireBytes: 0, startedAt: null, viaRelay: false },
  );
  assert.equal(at({ ...fresh, line: "dialling" }, { opened: true }).phase, "reconnecting");
  assert.equal(at({ ...fresh, line: "open" }).phase, "core");
  assert.equal(at({ ...fresh, line: "open", first: true }).phase, "history");
  assert.equal(at({ ...fresh, line: "open", first: true }).partsDone, 2);
  assert.equal(at({ ...fresh, line: "open", first: true, caughtUp: true, rev: 9 }).phase, "ready");
  assert.equal(at({ ...fresh, line: "dialling", first: true }).phase, "reconnecting");
  assert.equal(at({ ...fresh, line: "stopped" }).phase, "offline");
  assert.equal(at({ ...fresh, line: "open", signedOut: "revoked" }).phase, "offline");
  // A device holding a copy (a revision), or one whose copy is not read yet, is not a first sync.
  assert.equal(at({ ...fresh, line: "open", rev: 41 }).initial, false);
  assert.equal(at({ ...fresh, line: "open", ready: false }).initial, false);
  assert.equal(at({ ...fresh, line: "open", caughtUp: true }).initial, false);
  // The way: the route the line is on when the client says it, else how the device was paired.
  assert.equal(at({ ...fresh, line: "dialling" }, { relay: true }).viaRelay, true);
  assert.equal(at({ ...fresh, line: "open", activeRouteKind: "relay" }).viaRelay, true);
  assert.equal(at({ ...fresh, line: "open", activeRouteKind: "lan" }, { relay: true }).viaRelay, false);
});

test("how far, in words: a percent, a count of a total, or nothing before the first rows", () => {
  assert.equal(l.syncPercent(SYNC()), 41);
  assert.equal(l.syncPercent(SYNC({ rows: 10175 })), 99, "never 100 before it is done");
  assert.equal(l.syncPercent(SYNC({ rows: 20000 })), 99);
  assert.equal(l.syncPercent(SYNC({ phase: "ready" })), 100);
  assert.equal(l.syncPercent(SYNC({ totalRows: null })), null);
  assert.equal(l.syncCount(SYNC({ rows: 1420 })), "1,420 of 10,175 synced");
  assert.equal(l.syncCount(SYNC({ rows: 1420, totalRows: null })), "1,420 synced");
  assert.equal(l.syncCount(SYNC({ rows: 0 })), "");
  assert.equal(l.syncCount(SYNC({ rows: 12000 })), "10,175 of 10,175 synced");
  assert.equal(l.syncShort(SYNC({ rows: 6512 })), "64%");
  assert.equal(l.syncShort(SYNC({ rows: 4200, totalRows: null })), "4,200");
  assert.equal(l.syncShort(SYNC({ rows: 0, totalRows: null })), "");
});

test("the first sync's screen: its heading and the line under it", () => {
  assert.equal(l.syncStage(SYNC({ phase: "connecting" }), false), "Connecting");
  assert.equal(l.syncStage(SYNC({ phase: "reconnecting" }), false), "Connecting");
  assert.equal(l.syncStage(SYNC({ phase: "core" }), false), "Syncing workspace");
  assert.equal(l.syncStage(SYNC({ phase: "first" }), false), "Syncing threads");
  assert.equal(l.syncStage(SYNC({ phase: "offline" }), false), "Can't reach your Pill");
  assert.equal(l.syncStage(SYNC({ phase: "connecting" }), true), "Can't reach your Pill");
  assert.equal(l.syncStage(SYNC({ phase: "connecting" }), true, false, "Studio Mac"), "Can't reach Studio Mac");
  assert.equal(l.syncStage(SYNC({ phase: "connecting" }), true, true, "Studio Mac"), "Updating Pill");
  const none = { rows: 0, totalRows: null };
  assert.equal(l.syncDetail(SYNC({ phase: "connecting", ...none }), false), "");
  assert.equal(l.syncDetail(SYNC({ phase: "connecting", ...none, viaRelay: true }), false), "Via pill.link");
  assert.equal(l.syncDetail(SYNC({ phase: "connecting", ...none, viaRelay: true }), true), "Taking longer than usual");
  assert.equal(l.syncDetail(SYNC({ phase: "core", rows: 1420 }), true), "1,420 of 10,175 synced");
  assert.equal(l.syncDetail(SYNC({ phase: "core", ...none, viaRelay: true }), false), "", "the route is said while connecting only");
  // No mid-dot, no jargon: Pill's words only.
  for (const w of [l.syncStage(SYNC(), false), l.syncDetail(SYNC({ phase: "connecting", viaRelay: true, rows: 0 }), true)]) assert.doesNotMatch(w, /[·•]|catch.?up|rev|frame/i);
});

test("the Hub row's lines: progress while syncing, the route while not settled", () => {
  assert.deepEqual(l.hubLines("Syncing", SYNC({ rows: 1420 })), ["1,420 of 10,175 synced"]);
  assert.deepEqual(l.hubLines("Syncing", SYNC({ rows: 1420, viaRelay: true })), ["1,420 of 10,175 synced", "Via pill.link"]);
  assert.deepEqual(l.hubLines("Reconnecting", SYNC({ viaRelay: true })), ["Via pill.link"]);
  assert.deepEqual(l.hubLines("Connecting", SYNC({ rows: 0 })), []);
  assert.deepEqual(l.hubLines("Connected", SYNC({ viaRelay: true })), []);
  assert.deepEqual(l.hubLines("Syncing", null), []);
});

/** The latches after a run of statuses, and the first sync's screen and background strip after each. */
function walk(statuses) {
  let l = l0.NO_LATCHES;
  return statuses.map((st) => {
    l = l0.nextLatches(l, st);
    const p = { ...l0.syncProgressOf(st), initial: l0.firstSyncRuns(l) };
    return { l, gate: l0.showsFirstSync(p, st, l), bg: l0.showsBackgroundSync(p, st, l, { down: false, catching: true }), known: l0.workspaceKnown(l) };
  });
}
const l0 = l;
const fresh = { ready: true, rev: 0, caughtUp: false, first: false };

test("latches: decided once from the first status read from the device, never taken back", () => {
  assert.deepEqual(l.nextLatches(l.NO_LATCHES, null), l.NO_LATCHES);
  // Not read from the device yet: not decided.
  assert.equal(l.nextLatches(l.NO_LATCHES, { ...fresh, ready: false }).startedEmpty, null);
  assert.equal(l.nextLatches(l.NO_LATCHES, { ...fresh, line: "dialling" }).startedEmpty, true);
  assert.equal(l.nextLatches(l.NO_LATCHES, { ...fresh, rev: 41 }).startedEmpty, false);
  // The sync client's own word is asked too, when it gives one.
  assert.equal(l.nextLatches(l.NO_LATCHES, { ...fresh, sync: SYNC({ initial: false }) }).startedEmpty, false);
  assert.equal(l.nextLatches(l.NO_LATCHES, { ...fresh, sync: SYNC({ initial: true }) }).startedEmpty, true);
  // Held a copy: a collection sent whole later (its revision back to 0) never makes it new.
  const held = l.nextLatches(l.NO_LATCHES, { ...fresh, rev: 41, line: "dialling" });
  assert.equal(l.nextLatches(held, { ...fresh, line: "open" }).startedEmpty, false);
  // First and caught up, once seen, stay seen; nothing changed gives the same object.
  const seen = l.nextLatches(l.nextLatches(l.NO_LATCHES, fresh), { ...fresh, first: true });
  assert.deepEqual(seen, { startedEmpty: true, hadWholeCopy: false, firstSeen: true, caughtUpOnce: false });
  assert.equal(l.nextLatches(seen, { ...fresh, line: "open" }), seen);
  assert.equal(l.nextLatches(seen, { ...fresh, line: "open", caughtUp: true, first: true, rev: 9 }).caughtUpOnce, true);
});

test("a reload part way through a first sync: no first sync's screen, and no workspace known until caught up", () => {
  // The sync client says it is no first sync (part of a copy kept), with no whole copy (rev 0) yet.
  const mid = { ...fresh, line: "open", first: true, sync: SYNC({ phase: "history", initial: false }) };
  const [a, b, c] = walk([
    { ...fresh, first: true, sync: SYNC({ phase: "connecting", initial: false }) },
    mid,
    { ...mid, caughtUp: true, rev: 12 },
  ]);
  assert.deepEqual(a.l, { startedEmpty: false, hadWholeCopy: false, firstSeen: true, caughtUpOnce: false });
  assert.deepEqual([a.gate, b.gate, c.gate], [false, false, false]);
  assert.deepEqual([a.known, b.known, c.known], [false, false, true], "Set up Pill waits for the whole catch-up");
});

test("a first sync: covered until its first screen, then the rest behind the app, Home decided once caught up", () => {
  const [dial, core, first, done] = walk([
    { ...fresh, line: "dialling" },
    { ...fresh, line: "open" },
    { ...fresh, line: "open", first: true },
    { ...fresh, line: "open", first: true, caughtUp: true, rev: 9 },
  ]);
  assert.deepEqual([dial.gate, core.gate, first.gate, done.gate], [true, true, false, false]);
  assert.deepEqual([dial.bg, core.bg, first.bg, done.bg], [false, false, true, false]);
  // "Set up Pill" and the welcome wait for the whole catch-up: the first screen at Home holds no thread.
  assert.deepEqual([dial.known, core.known, first.known, done.known], [false, false, false, true]);
});

test("a reconnect mid-history never covers the app again, and still says the history syncs", () => {
  const steps = walk([
    { ...fresh, line: "open" },
    { ...fresh, line: "open", first: true },
    // The line drops; the welcome after it starts a catch-up again: first and caughtUp false, rev still 0.
    { ...fresh, line: "dialling", first: true },
    { ...fresh, line: "open", first: false, caughtUp: false, rev: 0 },
    { ...fresh, line: "open", first: true },
  ]);
  assert.deepEqual(steps.map((x) => x.gate), [true, false, false, false, false]);
  assert.deepEqual(steps.slice(1).map((x) => x.bg), [true, true, true, true]);
  assert.ok(steps.every((x) => !x.known), "Set up Pill never shows before the first whole catch-up");
});

test("a device holding a copy never gets the first sync's screen, even when a collection comes whole", () => {
  const steps = walk([
    { ready: true, rev: 41, line: "dialling", caughtUp: false, first: false },
    { ready: true, rev: 0, line: "open", caughtUp: false, first: false },
    { ready: true, rev: 0, line: "open", caughtUp: false, first: true },
    { ready: true, rev: 99, line: "open", caughtUp: true, first: true },
  ]);
  assert.ok(steps.every((x) => !x.gate), JSON.stringify(steps));
  // Its Home is decided from its copy at once.
  assert.ok(steps.every((x) => x.known));
  // Catching up again: said behind the app (once it takes a while, `catching`), as "Syncing", not as a first sync.
  assert.deepEqual(steps.map((x) => x.bg), [false, true, true, false]);
});

test("the first sync covers the app only on a newly paired device, and only until its first screen came", () => {
  const p = (over) => SYNC({ phase: "core", ...over });
  const s = { first: false, caughtUp: false };
  const L = { startedEmpty: true, firstSeen: false, caughtUpOnce: false };
  assert.equal(l.showsFirstSync(p({ phase: "connecting" }), s, L), true);
  assert.equal(l.showsFirstSync(p({ phase: "core" }), s, L), true);
  assert.equal(l.showsFirstSync(p({ phase: "first" }), s, L), true);
  assert.equal(l.showsFirstSync(p({ phase: "offline" }), s, L), true, "can't reach: said on the same screen, with a way to try again");
  // Updating: still covered, its words the screen's to say (`syncStage`), never "can't reach".
  assert.equal(l.showsFirstSync(p({ phase: "connecting" }), { ...s, updating: { to: "1.2" } }, L), true);
  // A device holding a copy, or not yet known to be new, is never held up.
  assert.equal(l.showsFirstSync(p(), s, { ...L, startedEmpty: false }), false);
  assert.equal(l.showsFirstSync(p(), s, { ...L, startedEmpty: null }), false);
  // The first screen came once: never covered again, whatever the status says now.
  assert.equal(l.showsFirstSync(p({ phase: "reconnecting" }), s, { ...L, firstSeen: true }), false);
  assert.equal(l.showsFirstSync(p({ phase: "history" }), s, L), false);
  assert.equal(l.showsFirstSync(p({ phase: "ready" }), s, L), false);
  assert.equal(l.showsFirstSync(p(), { ...s, caughtUp: true }, L), false);
  // Signed out, or a hub whose key changed: their own words, not this screen.
  assert.equal(l.showsFirstSync(p(), { ...s, signedOut: "revoked" }, L), false);
  assert.equal(l.showsFirstSync(p(), { ...s, hubKeyChanged: { was: "hpk_a", now: "hpk_b" } }, L), false);
});

test("the rest of the sync behind the app: never while the hub is out of reach or updating", () => {
  const L = { startedEmpty: true, firstSeen: true, caughtUpOnce: false };
  const s = { first: true, caughtUp: false, line: "open" };
  const go = { down: false, catching: false };
  assert.equal(l.showsBackgroundSync(SYNC(), s, L, go), true);
  assert.equal(l.showsBackgroundSync(SYNC({ phase: "reconnecting" }), { ...s, line: "dialling" }, L, go), true);
  assert.equal(l.showsBackgroundSync(SYNC(), s, L, { ...go, down: true }), false, "Hub offline in the foot, Syncing in the strip");
  assert.equal(l.showsBackgroundSync(SYNC(), { ...s, updating: { to: "1.2" } }, L, go), false);
  assert.equal(l.showsBackgroundSync(SYNC(), { ...s, caughtUp: true }, L, go), false);
  assert.equal(l.showsBackgroundSync(SYNC({ phase: "offline" }), s, L, go), false);
  assert.equal(l.showsBackgroundSync(SYNC(), { ...s, signedOut: "revoked" }, L, go), false);
  assert.equal(l.showsBackgroundSync(SYNC(), s, { ...L, firstSeen: false }, go), false, "before the first screen: the first sync's screen says it");
  // A device holding a copy: only once its catch-up has taken a while, and only with the line open.
  const held = { startedEmpty: false, firstSeen: true, caughtUpOnce: true };
  assert.equal(l.showsBackgroundSync(SYNC({ initial: false }), s, held, go), false);
  assert.equal(l.showsBackgroundSync(SYNC({ initial: false }), s, held, { ...go, catching: true }), true);
  assert.equal(l.showsBackgroundSync(SYNC({ initial: false }), { ...s, line: "dialling" }, held, { ...go, catching: true }), false);
});

test("updating: the first sync's screen says so, never that the hub can't be reached", () => {
  assert.equal(l.syncStage(SYNC({ phase: "connecting" }), true, true), "Updating Pill");
  assert.equal(l.syncStage(SYNC({ phase: "offline" }), false, true), "Updating Pill");
});
