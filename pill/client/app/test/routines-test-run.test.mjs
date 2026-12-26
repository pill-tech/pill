// One test run of a routine (`runs/testRun.ts`) against a stand-in for the hub that keeps to its rules: a command meant
// for another revision is refused with the routine as it is; a run asked of a routine on test is a test, of any other a
// real one. Whatever comes between the three commands, no real run is ever started, and nobody else's change is undone.
// Pure: no page. The same on the real hub is in routines-safety-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const T = await load("runs/testRun");
const NOW = 1_800_000_000_000;
const MIN = 60_000;
const DAY = 24 * 60 * MIN;

/** The hub: one routine, what ran of it, and what it was sent. `between[name]` happens just before `name` arrives, `after[name]` just after; `lose` names the commands whose answer is lost, `cut` those that never arrive. */
function hub(over = {}, { between = {}, after = {}, lose = [], cut = [], refuse = {}, online = true } = {}) {
  let rev = 40;
  const h = { row: { id: "r1", name: "R", state: "on", when: { kind: "every", interval: DAY }, does: { kind: "turn" }, next_at: NOW + DAY, rev, ...over }, runs: [], sent: [], now: NOW };
  h.change = (patch) => void (h.row = { ...h.row, ...patch, rev: (rev += 7) });
  const to = { "routine.test": "test", "routine.turn_on": "on", "routine.turn_off": "off" };
  const take = (name, expect) => {
    // Another row of the hub's changes: its revision is never the routine's own.
    rev += 3;
    if (expect.rev !== h.row?.rev) return { ok: false, reason: "a row moved on", rejected: { why: "expect", current: [{ row: { kind: "routine", id: "r1" }, rev: h.row?.rev ?? 0, now: h.row ? { kind: "routine", row: h.row } : null }] } };
    if (refuse[name]) return { ok: false, reason: refuse[name], rejected: { why: "conflict" } };
    if (to[name]) {
      if (h.row.state === to[name]) return { ok: true, rev, output: { kind: "skipped" } };
      h.change({ state: to[name] });
    } else {
      h.runs.push(h.row.state === "test" ? "test" : "real");
      h.change({ last_started: h.now });
    }
    return { ok: true, rev: h.row.rev, output: { kind: "done" } };
  };
  h.send = (name, args, { expect }) => {
    assert.deepEqual([args, expect.length, expect[0].row], [{ routine: "r1" }, 1, { kind: "routine", id: "r1" }], "every command says which routine, at which revision");
    h.sent.push(name.replace("routine.", ""));
    return {
      answer: (async () => {
        if (cut.includes(name)) throw new Error("the line dropped");
        const first = between[name];
        delete between[name];
        first?.(h);
        const a = take(name, expect[0]);
        after[name]?.(h);
        if (lose.includes(name)) throw new Error("the line dropped");
        return { id: "c", ...a };
      })(),
    };
  };
  h.go = (stay = false, seen = h.row) => T.testRun(seen, stay, { send: h.send, online: () => online, once: (r) => r.does.kind === "turn", now: () => h.now });
  return h;
}

test("on, paused, on test already, left on test: one test run, and each as it was or as asked", async () => {
  for (const [over, stay, sent, state] of [
    [{}, false, ["test", "run_now", "turn_on"], "on"],
    [{ state: "off", next_at: null }, false, ["test", "run_now", "turn_off"], "off"],
    [{}, true, ["test", "run_now"], "test"],
    [{ state: "test" }, false, ["run_now"], "test"],
  ]) {
    const h = hub(over);
    assert.equal(await h.go(stay), "");
    assert.deepEqual([h.sent, h.runs, h.row.state], [sent, ["test"], state]);
  }
});

test("with no line nothing is sent, so nothing waits on the device to be sent later", async () => {
  const h = hub({}, { online: false });
  assert.equal(await h.go(), T.OFFLINE);
  assert.deepEqual([h.sent, h.row.state], [[], "on"]);
});

test("resumed, paused or removed elsewhere before the run: no real run, and theirs stands", async () => {
  for (const [was, theirs] of [["on", "on"], ["on", "off"], ["off", "on"], ["off", "off"]]) {
    const h = hub({ state: was, next_at: null }, { between: { "routine.run_now": (x) => x.change({ state: theirs }) } });
    assert.equal(await h.go(), T.CHANGED);
    assert.deepEqual([h.runs, h.row.state], [[], theirs], `${was}, then ${theirs}`);
  }
  const gone = hub({}, { between: { "routine.run_now": (x) => void (x.row = null) } });
  assert.equal(await gone.go(), T.CHANGED);
  assert.deepEqual(gone.runs, []);
});

test("changed elsewhere after the run: theirs is never undone", async () => {
  const h = hub({}, { between: { "routine.turn_on": (x) => x.change({ state: "off" }) } });
  assert.equal(await h.go(), "");
  assert.deepEqual([h.runs, h.row.state], [["test"], "off"]);
});

test("shown on here and paused elsewhere a moment before: not tested, and not resumed", async () => {
  const h = hub();
  const seen = h.row;
  h.change({ state: "off" });
  assert.equal(await h.go(false, seen), T.CHANGED);
  assert.deepEqual([h.sent, h.runs, h.row.state], [["test"], [], "off"]);
});

test("a change that leaves it as it stands (an event joined its next run) stops nothing, and it is still put back", async () => {
  const touch = (x) => x.change({ skips_today: 1 });
  const h = hub({}, { between: { "routine.test": touch, "routine.run_now": touch, "routine.turn_on": touch } });
  assert.equal(await h.go(), "");
  assert.deepEqual([h.runs, h.row.state], [["test"], "on"]);
});

test("changed into one that cannot be tested once: left alone", async () => {
  const h = hub({}, { between: { "routine.test": (x) => x.change({ does: { kind: "check" } }) } });
  assert.equal(await h.go(), T.CHANGED);
  assert.deepEqual([h.runs, h.row.state], [[], "on"]);
});

test("the hub will not put it on test: its words, and nothing sent after", async () => {
  const h = hub({}, { refuse: { "routine.test": "no machine serves it" } });
  assert.match(await h.go(), /no machine serves it/i);
  assert.deepEqual([h.sent, h.row.state], [["test"], "on"]);
});

test("a run refused, or any answer lost: put back all the same; what could not be put back is said", async () => {
  const refused = hub({}, { refuse: { "routine.run_now": "a routine runs at most once a minute" } });
  assert.match(await refused.go(), /once a minute/);
  assert.equal(refused.row.state, "on");
  for (const [how, runs] of [[{ lose: ["routine.test"] }, []], [{ cut: ["routine.test"] }, []], [{ lose: ["routine.run_now"] }, ["test"]], [{ cut: ["routine.run_now"] }, []]]) {
    for (const state of ["on", "off"]) {
      const h = hub({ state, next_at: null }, how);
      assert.equal(await h.go(), "Not tested");
      assert.deepEqual([h.runs, h.row.state], [runs, state], JSON.stringify(how));
    }
  }
  const on = hub({}, { cut: ["routine.turn_on"] });
  assert.match(await on.go(), /Resume it/);
  const off = hub({ state: "off", next_at: null }, { cut: ["routine.turn_off"] });
  assert.match(await off.go(), /Pause it/);
});

test("its next run under a minute off: refused, as the hub would miss that run for the test's sake", async () => {
  for (const [next, said] of [[1, T.STARTING], [30_000, T.STARTING], [59_999, T.STARTING], [2 * MIN, ""]]) {
    const h = hub({ when: { kind: "at", at: { times: [540] } }, next_at: NOW + next });
    assert.equal(await h.go(), said, `${next} ms`);
    assert.equal(h.sent.length, said ? 0 : 3);
  }
  // A long interval would only start over, but its run was due; one of a minute is never further off.
  assert.equal(T.heldUp({ state: "on", when: { kind: "every", interval: DAY }, next_at: NOW + 30_000 }, NOW), T.STARTING);
  assert.equal(T.heldUp({ state: "on", when: { kind: "every", interval: MIN }, next_at: NOW + 30_000 }, NOW), "");
  // Events folded into its next run would be the test's.
  assert.equal(T.heldUp({ state: "on", when: { kind: "on", event: "item.filed" }, pending: { event: "item.filed" }, next_at: NOW + 10 * MIN }, NOW), T.GATHERING);
  // Paused, nothing is due.
  assert.equal(T.heldUp({ state: "off", next_at: NOW + 1 }, NOW), "");
});

test("a slow line: its next run has come near by the time it is on test, so it is put back and not run", async () => {
  const h = hub({ when: { kind: "at", at: { times: [540] } }, next_at: NOW + 90_000 }, { after: { "routine.test": (x) => void (x.now += 40_000) } });
  assert.equal(await h.go(), T.STARTING);
  assert.deepEqual([h.sent, h.runs, h.row.state], [["test", "turn_on"], [], "on"]);
});

test("the sheet's table: what differs, why two next runs do, and the same rows with Stay on test on", () => {
  const at = (h, m) => new Date(2026, 11, 23, h, m).getTime();
  const now = at(14, 2);
  const every = { state: "on", scope: { kind: "project", project: "p1" }, when: { kind: "every", interval: 15 * MIN }, gate: {}, does: { kind: "turn", to: { kind: "new_thread" } }, next_at: at(14, 10) };
  const rows = (r, stay) => T.compared(r, stay, {}, now).map((x) => [x.label, x.run, x.test]);
  assert.deepEqual(rows(every, false), [["Wakes Hive", "Yes", "No"], ["Runs programs", "Yes", "No"], ["Logged as", "Run", "Test"], ["Every 15 min", "Goes on", "Starts over"], ["Next run", "14:10", "14:17"]]);
  assert.deepEqual(rows(every, true).at(-1), ["Next run", "14:10", "Also a test"]);
  assert.deepEqual(rows(every, true).map((x) => x[0]), rows(every, false).map((x) => x[0]), "nothing moves as it is pressed");
  // A time of day is what it was, tested or run: one time, said the same, and no reason to give.
  const daily = { ...every, gate: null, when: { kind: "at", at: { times: [960], days: [] } }, next_at: at(16, 0) };
  assert.deepEqual(rows(daily, false).slice(-2), [["Logged as", "Run", "Test"], ["Next run", "16:00", "16:00"]]);
  assert.deepEqual(rows(daily, true).at(-1), ["Next run", "16:00", "Also a test"]);
  // Paused, it has no next run either way.
  assert.deepEqual(rows({ ...every, state: "off", next_at: null }, false).at(-1), ["Logged as", "Run", "Test"]);
});
