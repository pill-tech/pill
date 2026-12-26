// How a routine stands (`runs/standing.ts`): the group it is listed in and why, when it runs and what it does as short
// tokens, its last and next run, and its runs by day. Pure: no page, no hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const S = await load("runs/standing");

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
// Wednesday 23 December 2026, 14:00 by this machine's clock.
const NOW = new Date(2026, 11, 23, 14, 0).getTime();
const WS = { kind: "workspace" };
const PRJ = { kind: "project", project: "p1" };
const routine = (over = {}) => ({ id: "r1", scope: PRJ, name: "Check", state: "on", when: { kind: "every", interval: HOUR }, does: { kind: "turn", text: "Go", to: { kind: "new_thread" } }, runs: 3, ...over });
const run = (result, ago, over = {}) => ({ id: `run_${ago}`, routine: "r1", started: NOW - ago, ended: NOW - ago + 1000, result, ...over });
const failed = (ago, over = {}) => run("failed", ago, { error: "the gate exited with code 2: no", outcome: { kind: "error", stage: "gate", message: "the gate exited with code 2: no" }, ...over });
const ok = (ago, over = {}) => run("ok", ago, { outcome: { kind: "triggered" }, ...over });
const skipped = (ago) => run("skipped", ago, { outcome: { kind: "skipped", gate_ms: 5 } });
const names = { now: NOW, machine: (id) => (id === "n1" ? "Build box" : undefined), role: (id) => (id === "rol" ? "Tester" : undefined) };

test("standing: on, paused by hand, failing, stopped by the hub, on test, waiting, a crashed watcher", () => {
  const at = (r, runs = []) => { const s = S.standing(r, runs, names); return [s.group, s.trouble, s.word, s.detail, s.fault]; };
  assert.deepEqual(at(routine(), [ok(HOUR)]), ["on", null, "On", "", false]);
  assert.deepEqual(at(routine({ state: "off" }), [ok(HOUR)]), ["paused", null, "Paused", "", false]);
  assert.deepEqual(at(routine(), [failed(HOUR), ok(2 * HOUR)]), ["attention", "failing", "Failed", "", true]);
  assert.deepEqual(at(routine({ failures: 2 }), [failed(HOUR), failed(2 * HOUR), ok(3 * HOUR)]), ["attention", "failing", "Failed", "2 in a row", true]);
  assert.deepEqual(at(routine({ state: "off", failures: 3 }), [failed(HOUR), failed(2 * HOUR), failed(3 * HOUR)]), ["attention", "stopped", "Stopped", "3 in a row", true]);
  // Paused by hand after one failure: a person did that, and knows.
  assert.deepEqual(at(routine({ state: "off", failures: 1 }), [failed(HOUR)]), ["paused", null, "Paused", "", false]);
  // Stopped, resumed (which clears the hub's count and not its runs), then paused by hand: a pause, whatever ran before.
  const three = [failed(HOUR), failed(2 * HOUR), failed(3 * HOUR)];
  assert.deepEqual(at(routine({ state: "off", failures: 0 }), three), ["paused", null, "Paused", "", false]);
  assert.deepEqual(at(routine({ state: "off" }), three), ["paused", null, "Paused", "", false]);
  // Stopped with its runs not read yet: said all the same.
  assert.deepEqual(at(routine({ state: "off", failures: 3 })), ["attention", "stopped", "Stopped", "3 in a row", true]);
  assert.deepEqual(at(routine({ state: "test" }), [ok(HOUR)]), ["attention", "testing", "On test", "Runs only logged", false]);
  assert.deepEqual(at(routine({ held: { since: NOW - HOUR, on: [] }, waits_on: [{ on: { of: { kind: "connection", connection: "c" } } }] }), [ok(DAY)]), ["attention", "held", "Waiting", "Connection", false]);
  assert.equal(S.standing(routine({ held: { since: NOW - HOUR, released: NOW } }), [], names).group, "on", "a hold let go holds nothing");
  const crashed = routine({ when: { kind: "watch" }, watch: { status: { state: "crashed", consecutive_failures: 5, last_error: "gone" } } });
  assert.deepEqual(at(crashed), ["attention", "crashed", "Crashed", "5 in a row", true]);
  assert.equal(S.standing(crashed, [], names).error, "gone");
});

test("standing: a test run between failures never makes a failing routine read as well; the error is a person's words", () => {
  const s = S.standing(routine({ failures: 2 }), [run("test", MIN), failed(HOUR), failed(2 * HOUR)], names);
  assert.equal(s.trouble, "failing");
  assert.equal(s.error, "The check exited with code 2: no");
  assert.equal(s.since, NOW - 2 * HOUR);
});

test("standing: resumed after the hub stopped it, a routine still says it failed, and counts only what the hub counts since", () => {
  const facts = (r, runs) => { const s = S.standing(r, runs, names); return [s.word, s.group, ...S.troubleFacts(r, s, NOW)]; };
  const three = [failed(HOUR), failed(2 * HOUR), failed(3 * HOUR), ok(4 * HOUR)];
  assert.deepEqual(facts(routine({ state: "off", failures: 3 }), three), ["Stopped", "attention", "3 in a row", "Since 11:00"]);
  // Turned on again: the hub's count is back to 0 and its runs are as they were.
  assert.deepEqual(facts(routine({ failures: 0 }), three), ["Failed", "attention", "Since 11:00"]);
  assert.equal(S.lastCell(routine({ failures: 0 }), three, () => "1 h ago", names).sub, "1 h ago", "nor in the list");
  // Failing again from there: one, then two in a row, each since the first the hub counts.
  assert.deepEqual(facts(routine({ failures: 1 }), [failed(10 * MIN), ...three]), ["Failed", "attention", "Since 13:50", "Stops at 3"]);
  assert.deepEqual(facts(routine({ failures: 2 }), [failed(10 * MIN), failed(30 * MIN), ...three]), ["Failed", "attention", "2 in a row", "Since 13:30", "Stops at 3"]);
  // Its older runs no longer kept: the hub's count stands.
  assert.deepEqual(facts(routine({ failures: 2 }), [failed(HOUR)]), ["Failed", "attention", "2 in a row", "Since 13:00", "Stops at 3"]);
  // Only a failing routine is on its way to a stop.
  assert.deepEqual(facts(routine({ state: "test", failures: 2 }), three), ["On test", "attention", "Runs only logged"]);
});

test("whose a routine is: its project by name, never Home for want of the name", () => {
  const n = { project: (id) => (id === "p1" ? "Cobalt" : undefined) };
  assert.equal(S.whose(routine(), n), "Cobalt");
  assert.equal(S.whose(routine(), { project: () => undefined }), "Project");
  assert.equal(S.whose(routine(), {}), "Project");
  assert.equal(S.whose(routine({ scope: WS }), n), "Home");
});

test("cadence: the fewest words that say when", () => {
  const at = (times, days) => S.cadence(routine({ when: { kind: "at", at: { times, days } } }));
  assert.equal(at([540], []), "Every day 09:00");
  assert.equal(at([540, 810], ["mon", "tue", "wed", "thu", "fri"]), "Weekdays 09:00, 13:30");
  assert.equal(at([540], ["sun", "sat"]), "Weekends 09:00");
  assert.equal(at([540], ["thu", "mon"]), "Mon, Thu 09:00");
  assert.equal(at([1, 2, 3, 4, 5], []), "Every day 00:01, 00:02, 00:03 +2");
  const every = (interval) => S.cadence(routine({ when: { kind: "every", interval } }));
  assert.deepEqual([15 * MIN, HOUR, 90 * MIN, 6 * HOUR, DAY, 7 * DAY].map(every), ["Every 15 min", "Every 1 h", "Every 1 h 30 min", "Every 6 h", "Every 24 h", "Every 7 d"]);
  assert.equal(S.cadence(routine({ when: { kind: "manual" } })), "By hand");
  assert.equal(S.cadence(routine({ when: { kind: "watch" } })), "Watcher");
  assert.equal(S.cadence(routine({ when: { kind: "on", event: "item.filed" } })), "Task filed");
  // An integration's event, either way the wire has it: named by its own ids, never "Schedule".
  assert.equal(S.cadence(routine({ when: { kind: "integration_trigger", integration_id: "github", trigger_id: "prs.opened" } })), "Github prs opened");
  assert.equal(S.cadence(routine({ when: { kind: "on", event: "integration.linear.issue_created" } })), "Linear issue created");
  assert.equal(S.kindOf(routine({ when: { kind: "integration_trigger" } })), "event");
  assert.equal(S.cadence(routine({ when: { kind: "later" } })), "", "a kind this client does not know: nothing, never a guess");
});

test("steps and where they land: the check, the script, who is woken", () => {
  const words = (r) => S.steps(r, names).map((s) => s.word);
  assert.deepEqual(words(routine()), ["Hive"]);
  assert.deepEqual(words(routine({ scope: WS })), ["Assistant"]);
  assert.deepEqual(words(routine({ gate: {}, does: { kind: "turn", role: "rol" } })), ["Check", "Tester"]);
  assert.deepEqual(words(routine({ gate: {}, does: { kind: "script" } })), ["Check", "Script"]);
  assert.equal(S.lands(routine(), names), "New discussion");
  assert.equal(S.lands(routine({ scope: WS }), names), "New thread");
  assert.equal(S.lands(routine({ does: { kind: "turn", thread: "t" } }), names), "One discussion", "the older named thread");
  assert.equal(S.lands(routine({ does: { kind: "script", runs_on: { kind: "node", node: "n1" } } }), names), "Build box");
  assert.equal(S.lands(routine({ does: { kind: "script" } }), names), "Any machine");
});

test("the next run: a time and how far off, or what it waits for", () => {
  const cell = (over) => { const c = S.nextCell(routine(over), names); return [c.word, c.sub]; };
  assert.deepEqual(cell({ next_at: NOW + 25 * MIN }), ["14:25", "in 25 min"]);
  assert.deepEqual(cell({ next_at: NOW + 19 * HOUR }), ["Tomorrow 09:00", "in 19 h"]);
  assert.deepEqual(cell({ next_at: NOW + 2 * DAY }), ["Fri 14:00", "in 2 d"]);
  assert.deepEqual(cell({ next_at: NOW + 13 * DAY }), ["5 Jan 2027 14:00", "in 13 d"]);
  assert.deepEqual(cell({ next_at: NOW - 5 }), ["Now", ""]);
  assert.deepEqual(cell({ last_started: NOW - 20 * MIN }), ["14:40", "in 40 min"], "an interval goes on from its last start");
  assert.deepEqual(cell({ next_at: NOW + HOUR, limited: NOW - MIN, last_started: NOW - HOUR }), ["15:00", "Daily limit reached"]);
  assert.deepEqual(cell({ next_at: NOW + HOUR, limited: NOW - HOUR, last_started: NOW - MIN }), ["15:00", "in 1 h"], "it has run since");
  assert.deepEqual(cell({ state: "off" }), ["None", ""]);
  assert.deepEqual(cell({ state: "test", next_at: NOW + HOUR }), ["On test", "Runs only logged"]);
  assert.deepEqual(cell({ when: { kind: "manual" } }), ["None", ""]);
  assert.deepEqual(cell({ when: { kind: "on" } }), ["On event", ""]);
});

test("the band of a routine on test: when it next runs, as a test; never the words of the panel over it again", () => {
  const band = (over) => { const c = S.bandNext(routine({ state: "test", ...over }), names); return [c.word, c.sub]; };
  assert.deepEqual(band({ next_at: NOW + 25 * MIN }), ["14:25", "As a test"]);
  assert.deepEqual(band({ when: { kind: "manual" } }), ["None", ""]);
  assert.deepEqual(band({ when: { kind: "on" } }), ["On event", ""]);
  // On test its program is stopped, whatever its health said last.
  assert.deepEqual(band({ when: { kind: "watch" }, watch: { status: { state: "running" } } }), ["None", "Watcher stopped"]);
  const on = routine({ next_at: NOW + 25 * MIN });
  assert.deepEqual(S.bandNext(on, names), S.nextCell(on, names), "any other as the list has it");
});

test("the last run: its word and when; a fault says how many in a row", () => {
  const ago = (ms) => `${Math.round((NOW - ms) / HOUR)} h ago`;
  const cell = (r, runs) => { const c = S.lastCell(r, runs, ago, names); return [c.word, c.sub, !!c.fault]; };
  assert.deepEqual(cell(routine(), [ok(2 * HOUR)]), ["Went ahead", "2 h ago", false]);
  assert.deepEqual(cell(routine({ failures: 2 }), [failed(HOUR), failed(2 * HOUR)]), ["Failed", "2 in a row \u00b7 1 h ago", true]);
  assert.deepEqual(cell(routine(), []), ["Not run yet", "", false]);
});

test("the thread a run woke: made as the run ended, by its id's own time; none for a test, a skip or a failure", () => {
  // Made at NOW: the first ten letters are the time.
  const id = (at) => { let t = ""; for (let i = 0, x = at; i < 10; i++, x = Math.floor(x / 32)) t = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"[x % 32] + t; return `thr_${t}${"0".repeat(16)}`; };
  assert.equal(S.madeAt(id(NOW)), NOW);
  assert.equal(S.madeAt("thr_nope"), 0);
  const threads = [id(NOW), id(NOW - HOUR + 30_000), id(NOW - 2 * HOUR)];
  // A check that took half a minute: its thread was made as it ended.
  assert.equal(S.wokeOf(ok(HOUR, { ended: NOW - HOUR + 30_000 }), threads), threads[1]);
  assert.equal(S.wokeOf(ok(2 * HOUR), threads), threads[2]);
  assert.equal(S.wokeOf(ok(3 * HOUR), threads), null);
  for (const r of [ok(2 * HOUR, { result: "test" }), skipped(2 * HOUR), failed(2 * HOUR), ok(2 * HOUR, { ended: null })]) assert.equal(S.wokeOf(r, threads), null);
  assert.equal(S.since(NOW - DAY, NOW), "Since yesterday 14:00");
});

test("the groups: a fixed order, a fault first, then the soonest, then by name; an empty one is left out", () => {
  const of = (name, over, runs = []) => { const r = routine({ id: name, ...over }); return { r, name, s: S.standing(r, runs, names) }; };
  const all = [of("Zed", { next_at: NOW + HOUR }), of("Hand", { when: { kind: "manual" } }), of("Ada", { next_at: NOW + 2 * HOUR }), of("Test", { state: "test" }), of("Bad", { failures: 1 }, [failed(HOUR)]), of("Off", { state: "off" })];
  assert.deepEqual(S.grouped(all).map((g) => [g.title, g.rows.map((x) => x.name)]), [["Needs attention", ["Bad", "Test"]], ["On", ["Zed", "Ada", "Hand"]], ["Paused", ["Off"]]]);
  assert.deepEqual(S.grouped(all.slice(0, 1)).map((g) => g.key), ["on"]);
});

test("runs by day: today, yesterday, the date; three skips in a row fold, two do not", () => {
  const days = S.runDays([skipped(MIN), skipped(20 * MIN), skipped(40 * MIN), ok(HOUR), skipped(2 * HOUR), skipped(3 * HOUR), failed(DAY), ok(5 * DAY)], NOW);
  assert.deepEqual(days.map((d) => [d.title, d.entries.map((e) => (e.kind === "skips" ? `${e.runs.length} skips` : e.run.result))]), [["Today", ["3 skips", "ok", "skipped", "skipped"]], ["Yesterday", ["failed"]], ["Fri 18 Dec", ["ok"]]]);
});

test("the tally: what went wrong first, a run still going left out", () => {
  const t = S.tally([{ ...ok(0), ended: null }, ok(HOUR), ok(2 * HOUR), failed(3 * HOUR), skipped(4 * HOUR)], routine(), names);
  assert.deepEqual(t.map((x) => `${x.n} ${x.word}`), ["1 failed", "2 finished", "1 skipped"]);
  assert.deepEqual([S.tallyLabel(2), S.tallyLabel(10)], ["Last 2 runs", "Last 10 runs"]);
});

test("no token says undefined, null, NaN or a bare dash, whatever the wire leaves out", () => {
  for (const r of [{}, { when: {} }, { when: { kind: "at" } }, { when: { kind: "every" } }, { state: "on", does: { kind: "turn" } }, { state: "test", watch: {} }, { held: {}, waits_on: [{}] }]) {
    const s = S.standing(r, [{}], {});
    const said = [s.word, s.detail, s.error, S.cadence(r), S.lands(r), S.nextCell(r).word, S.nextCell(r).sub, ...S.steps(r).map((x) => x.word)];
    for (const w of said) assert.doesNotMatch(String(w), /undefined|null|NaN|\[object|^[-\u2013\u2014\u00b7]$/, `${JSON.stringify(r)}: ${said.join("|")}`);
  }
});
