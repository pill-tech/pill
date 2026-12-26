// The form's schedule (`runs/schedule.ts`): a time as it is typed, the days as presets, the next runs of a draft in the
// workspace's zone, how many a day, and a daily limit that would cut the schedule short. Pure: no page, no hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const C = await load("runs/schedule");
const T = await load("runs/target");
const draft = (over = {}) => ({ ...T.draftOf(null), ...over });
const iso = (ms) => new Date(ms).toISOString().slice(0, 16);

test("a time as a person types it", () => {
  const read = (t) => { const m = C.typedTime(t); return m === null ? null : C.hhmm(m); };
  for (const [t, want] of [["9", "09:00"], ["9:30", "09:30"], ["930", "09:30"], ["09.30", "09:30"], ["9pm", "21:00"], ["12am", "00:00"], ["12 pm", "12:00"], ["23:59", "23:59"]]) assert.equal(read(t), want, t);
  for (const t of ["", "soon", "24:00", "9:75", "13pm", "0am"]) assert.equal(read(t), null, t);
});

test("the pills: one a time, and the next one offered is an hour on, never one that is there", () => {
  assert.deepEqual(C.timeFields("09:00, 13:30"), ["09:00", "13:30"]);
  assert.deepEqual(C.timeFields(""), [""]);
  assert.equal(C.nextTime(["09:00", "13:30"]), "14:30");
  assert.equal(C.nextTime(["23:30"]), "00:30");
  assert.equal(C.nextTime([""]), "09:00");
  assert.equal(C.nextTime(["23:00", "00:00", "01:00"]), "02:00", "past those there are");
});

test("every hour taken: the next free minute, and none once the day is full; it always answers", () => {
  const hours = Array.from({ length: 24 }, (_, h) => C.hhmm(h * 60));
  assert.equal(C.nextTime(hours), "23:01");
  assert.equal(C.nextTime([...hours, "23:01"]), "00:01");
  assert.equal(C.nextTime(hours.slice(0, 23)), "23:00");
  assert.equal(C.nextTime(Array.from({ length: 24 * 60 }, (_, m) => C.hhmm(m))), null);
});

test("a time is saved as its field reads it, left or not", () => {
  assert.deepEqual(T.timesOf("9"), [540]);
  assert.deepEqual(T.timesOf("9pm, 9, 930"), [540, 570, 1260]);
  assert.deepEqual(T.timesOf("9 pm and 13:30"), [810, 1260]);
  assert.deepEqual(T.timesOf("9:00 13:30"), [540, 810]);
  for (const t of ["", " , ", "soon", "9, soon", "24:00"]) assert.equal(T.timesOf(t), null, t);
  const d = draft({ name: "R", says: "Go.", times: "9" });
  assert.deepEqual(T.refusals(d).filter((x) => x.field === "times"), []);
  assert.deepEqual(T.draftArgs(d, { kind: "turn" }, {}).when, { kind: "at", at: { times: [540], days: [] } });
});

test("days: a preset each way, all seven kept as none, the last one never let go", () => {
  assert.deepEqual([[], ["mon", "tue", "wed", "thu", "fri"], ["sun", "sat"], ["mon"]].map(C.presetOf), ["every", "weekdays", "weekends", "custom"]);
  assert.deepEqual(C.pressDay([], "sun"), ["mon", "tue", "wed", "thu", "fri", "sat"]);
  assert.deepEqual(C.pressDay(["mon", "tue", "wed", "thu", "fri", "sat"], "sun"), []);
  assert.deepEqual(C.pressDay(["mon"], "mon"), ["mon"]);
});

test("the next runs: the days it runs, each time once, in the workspace's zone", () => {
  const now = Date.parse("2026-12-23T07:30:00Z"); // a Wednesday
  const d = draft({ times: "09:00, 8:00", days: ["mon", "tue", "wed", "thu", "fri"] });
  assert.deepEqual(C.nextRuns(d, now, "UTC").map(iso), ["2026-12-23T08:00", "2026-12-23T09:00", "2026-12-24T08:00"]);
  // 09:00 in Dubai is 05:00 UTC: today's has gone by.
  assert.deepEqual(C.nextRuns(draft({ times: "09:00" }), now, "Asia/Dubai").map(iso), ["2026-12-24T05:00", "2026-12-25T05:00", "2026-12-26T05:00"]);
  // Weekdays over a weekend.
  assert.deepEqual(C.nextRuns(d, Date.parse("2026-12-25T10:00:00Z"), "UTC", 1).map(iso), ["2026-12-28T08:00"]);
  // The clocks go forward in Paris on 28 March 2027: nine is nine on both sides.
  assert.deepEqual(C.nextRuns(draft({ times: "09:00" }), Date.parse("2027-03-27T09:00:00Z"), "Europe/Paris", 2).map(iso), ["2027-03-28T07:00", "2027-03-29T07:00"]);
  // Once a week: three, the first a week off where today's has gone by.
  assert.deepEqual(C.nextRuns(draft({ times: "07:00", days: ["wed"] }), now, "UTC").map(iso), ["2026-12-30T07:00", "2027-01-06T07:00", "2027-01-13T07:00"]);
  assert.deepEqual(C.nextRuns(draft({ runs: "every", every: "6 hours" }), now, "UTC", 2).map(iso), ["2026-12-23T13:30", "2026-12-23T19:30"]);
  for (const over of [{ runs: "manual" }, { starts: "event" }, { runs: "every", every: "soon" }, { times: "" }]) assert.deepEqual(C.nextRuns(draft(over), now, "UTC"), []);
});

test("the next runs as they are said: set times in the zone they are read in, none until it is known; an interval on this device's clock", () => {
  const tz = process.env.TZ;
  process.env.TZ = "America/New_York";
  try {
    const now = Date.parse("2026-12-23T10:00:00Z"); // 05:00 here, a Wednesday
    const nine = draft({ times: "09:00" });
    assert.deepEqual(C.nextSaid(nine, "UTC", now), ["Tomorrow 09:00", "Fri 09:00", "Sat 09:00"], "today's has gone by there, though not here");
    assert.deepEqual(C.nextSaid(nine, "America/Los_Angeles", now)[0], "09:00");
    assert.deepEqual(C.nextSaid(nine, "", now), [], "not said on this device's clock instead");
    const six = draft({ runs: "every", every: "6 hours" });
    for (const zone of ["", "Europe/London"]) assert.deepEqual(C.nextSaid(six, zone, now), ["11:00", "17:00", "23:00"]);
  } finally {
    if (tz === undefined) delete process.env.TZ;
    else process.env.TZ = tz;
  }
});

test("a change of hour: a time it skips does not run that day, one it says twice runs the first time, as the hub has it", () => {
  const runs = (times, from, zone, n, days = []) => C.nextRuns(draft({ times, days }), Date.parse(from), zone, n).map(iso);
  // Berlin, 28 March 2027: 02:00 to 03:00 is not there.
  assert.deepEqual(runs("02:30", "2027-03-27T00:00:00Z", "Europe/Berlin", 3), ["2027-03-27T01:30", "2027-03-29T00:30", "2027-03-30T00:30"]);
  // The hub's own case (record/src/zone.rs): a weekly one goes on the week after.
  assert.deepEqual(runs("02:30", "2027-03-21T02:00:00Z", "Europe/Berlin", 3, ["sun"]), ["2027-04-04T00:30", "2027-04-11T00:30", "2027-04-18T00:30"]);
  // New York, west of UTC: 14 March 2027.
  assert.deepEqual(runs("02:30, 03:30", "2027-03-14T05:00:00Z", "America/New_York", 2), ["2027-03-14T07:30", "2027-03-15T06:30"]);
  // Berlin, 31 October 2027: 02:30 comes twice.
  assert.deepEqual(runs("02:30", "2027-10-30T12:00:00Z", "Europe/Berlin", 2), ["2027-10-31T00:30", "2027-11-01T01:30"]);
});

test("a copy is offered only of what the form holds", () => {
  const r = (over) => ({ when: { kind: "every", interval: 60_000 }, does: { kind: "turn", text: "Go." }, ...over });
  const script = { kind: "inline", interpreter: "bash", content: "true" };
  for (const ok of [r(), r({ when: { kind: "watch", script, env_keys: ["A"] } }), r({ gate: { script, env_secrets: {} }, does: { kind: "script", script } }), r({ when: { kind: "on", event: "item.filed" } })]) assert.equal(T.formHolds(ok), true, JSON.stringify(ok));
  const named = { GH_TOKEN: "github-token" };
  for (const no of [
    r({ when: { kind: "integration_trigger", integration_id: "github", profile_id: "work", trigger_id: "prs.opened" } }),
    r({ when: { kind: "later" } }),
    r({ gate: { script, integration_poll: { integration_id: "github" } } }),
    r({ gate: { script, env_secrets: named } }),
    r({ when: { kind: "watch", script, env_secrets: named } }),
    r({ does: { kind: "script", script, env_secrets: named } }),
  ]) assert.equal(T.formHolds(no), false, JSON.stringify(no));
});

test("a copy keeps the routine's note, which the form has no field for; a new one has none", () => {
  const r = { name: "Morning sum", note: "Asked for by Sam.\nKeep it short.", when: { kind: "every", interval: 60_000 }, does: { kind: "turn", text: "Go." }, settings: { ends: { kind: "never" } } };
  const args = T.draftArgs({ ...T.draftOf(r), name: "Morning sum copy" }, { kind: "turn", text: "" }, r.settings, r);
  const scope = { kind: "workspace" };
  const made = T.createArgs(args, scope, r.note);
  assert.deepEqual([made.scope, made.name, made.note, made.when, made.does.text], [scope, "Morning sum copy", r.note, r.when, "Go."]);
  assert.equal("gate" in made, false, "no check, none sent");
  for (const none of [undefined, "", "  \n"]) assert.equal("note" in T.createArgs(args, scope, none), false);
});

test("runs a day, and a limit that would cut them short", () => {
  assert.equal(C.runsADay(draft({ times: "09:00, 13:30" })), 2);
  assert.equal(C.runsADay(draft({ runs: "every", every: "15 minutes" })), 96);
  assert.equal(C.runsADay(draft({ runs: "every", every: "1 day" })), 1);
  for (const every of ["7 days", "36 hours"]) assert.equal(C.runsADay(draft({ runs: "every", every })), null, `${every}: not every day`);
  assert.equal(C.runsADay(draft({ starts: "event" })), null);
  // A new routine's own limit is 24: every 15 minutes is four times that.
  assert.deepEqual(C.overLimit(draft({ runs: "every", every: "15 minutes" })), { runs: 96, limit: 24 });
  assert.equal(C.overLimit(draft({ runs: "every", every: "1 hour" })), null);
  assert.equal(C.overLimit(draft({ runs: "every", every: "15 minutes", perDay: "" })), null, "no limit");
  assert.equal(C.overLimit(draft({ runs: "every", every: "15 minutes", check: true })), null, "a run its check skips does not count");
});

test("the usual intervals each read as the field takes them", () => {
  for (const [text] of C.INTERVALS) assert.equal(C.intervalOf(text), text);
  assert.equal(C.intervalOf("60 min"), "1 hour");
  assert.equal(C.intervalOf("20 minutes"), "");
});
