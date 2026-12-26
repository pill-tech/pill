// Routines, from the wire to words (src/runs/words.ts): one test for each row of each of the chapter's tables
// (notes/spec/routines.md, Wire, tables 1 to 7; spec 7.11), with the spec's two changes (a clock keeps two digits for
// the hour, ruling 40; a measured time is `dur()` with "under 1 s", ruling 27). "The gate" in the hub's words reads
// "the check" (A10, G23). The watcher states are main's `RoutineWatchStatus`, `waiting { node, reason }` among them;
// "Watcher failed" reads `backoff` and `crashed`, never a run's error stage. Last, a guard: nothing any function returns,
// for any routine or run here or any broken value, says "undefined", "null", "NaN", "[object" or is a bare dash.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const W = await load("runs/words");

// ---------------------------------------------------------------------------------------------- samples

const NOW = new Date(2026, 11, 13, 10, 0, 0).getTime();
const today = (h, m) => new Date(2026, 11, 13, h, m, 0).getTime();
const MACHINES = { n_sam: "Sam's Mac Studio", n_build: "Build box", n_mbp: "Sam's MacBook Pro" };
const names = {
  project: (id) => ({ p_atlas: "Atlas" })[id],
  machine: (id) => MACHINES[id],
  place: (id) => ({ pl_home: "Home" })[id],
  role: (id) => ({ ro_work: "Workhorse" })[id],
  now: NOW,
};
const WS = { kind: "workspace" };
const ATLAS = { kind: "project", project: "p_atlas" };
const routine = (over = {}) => ({ id: "r1", scope: WS, name: "Morning brief", state: "on", when: { kind: "manual" }, does: { kind: "turn", text: "Brief me" }, settings: { ends: { kind: "never" } }, runs: 0, ...over });
const inline = (content, interpreter = "/bin/bash") => ({ kind: "inline", interpreter, content });
const run = (over = {}) => ({ id: "u1", routine: "r1", started: today(9, 0), ended: today(9, 0) + 2100, summary: "", ...over });

// ------------------------------------------------------------------------------------------- safe values

test("put: a value is drawn as text, and a missing one as the fallback, never as the raw value", () => {
  assert.equal(W.put("  Atlas "), "Atlas");
  assert.equal(W.put(5000), "5,000");
  assert.equal(W.put(0), "0");
  for (const v of [undefined, null, Number.NaN, Infinity, {}, [], true, "", "  ", "undefined", "null", "NaN", "[object Object]", "-", "\u2014", "\u2013", "\u00b7"]) {
    assert.equal(W.put(v), "", `put(${String(v)})`);
    assert.equal(W.put(v, "Nothing"), "Nothing");
  }
  assert.equal(W.put("None"), "None", "a real word is kept");
  assert.equal(W.put("a - b"), "a - b", "a dash inside a sentence is not a bare dash");
});

test("fact and facts: a row whose value is not set is left out", () => {
  assert.deepEqual(W.fact("In the state", "open"), { label: "In the state", value: "open" });
  assert.equal(W.fact("In the state", undefined), null);
  assert.equal(W.fact("In the state", null), null);
  assert.deepEqual(W.fact("Waits", "5 seconds", "help"), { label: "Waits", value: "5 seconds", help: "help" });
  assert.deepEqual(W.fact("Waits", "5 seconds", null), { label: "Waits", value: "5 seconds" });
  assert.deepEqual(W.facts(W.fact("A", "x"), null, undefined, false, W.fact("B", Number.NaN)), [{ label: "A", value: "x" }]);
});

test("times: a set length in words, a measured time as dur() with under 1 s, a clock with two digits", () => {
  assert.equal(W.span(5000), "5 seconds");
  assert.equal(W.span(1000), "1 second");
  assert.equal(W.span(60_000), "1 minute");
  assert.equal(W.span(90 * 60_000), "1 hour and 30 minutes");
  assert.equal(W.span(6 * 3_600_000), "6 hours");
  assert.equal(W.span(2 * 86_400_000), "2 days");
  assert.equal(W.span(192_000), "3 minutes and 12 seconds");
  assert.equal(W.span(61_000), "1 minute and 1 second");
  assert.equal(W.span(90_000), "1 minute and 30 seconds");
  assert.equal(W.span(150_000), "2 minutes and 30 seconds");
  assert.equal(W.span(5_430_000), "1 hour, 30 minutes and 30 seconds");
  assert.equal(W.span(25 * 3_600_000), "1 day and 1 hour");
  assert.equal(W.span(400), "1 second", "a set length under a second is 1 second");
  for (const ms of [61_000, 90_000, 150_000, 5_430_000, 192_000]) assert.doesNotMatch(W.span(ms), /\b(?:min|s|h)\b/, "never abbreviated (ruling 27)");
  assert.equal(W.span(null), "");
  assert.equal(W.took(400), "under 1 s");
  assert.equal(W.took(2100), "2 s");
  assert.equal(W.took(192_000), "3 min");
  assert.equal(W.took(0), "", "the 0 the wire defaults to is no measure");
  assert.equal(W.took(undefined), "");
  assert.equal(W.clock(9 * 60), "09:00");
  assert.equal(W.clock(13 * 60 + 30), "13:30");
  assert.equal(W.clock(24 * 60), "");
  assert.equal(W.at(today(9, 12), NOW), "09:12");
  assert.equal(W.at(new Date(2026, 11, 7, 9, 5).getTime(), NOW), "7 Dec, 09:05");
  assert.equal(W.at(0, NOW), "");
});

// ------------------------------------------------------------------------------------------- 1. trigger

test("table 1, at: days and times as one sentence, two-digit hours", () => {
  const at = (times, days) => W.trigger(routine({ when: { kind: "at", at: { times, days } } }), names);
  assert.equal(at([540], ["mon", "tue", "wed", "thu", "fri"]), "Every weekday at 09:00");
  assert.equal(at([540, 810], ["mon", "thu"]), "Every Monday and Thursday at 09:00 and 13:30");
  assert.equal(at([540], []), "Every day at 09:00");
  assert.equal(at([540], ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]), "Every day at 09:00");
  assert.equal(at([1200], ["sat", "sun"]), "Every weekend at 20:00");
  assert.equal(at([540], ["mon", "wed", "fri"]), "Every Monday, Wednesday and Friday at 09:00");
  assert.equal(at([810, 540, 810], []), "Every day at 09:00 and 13:30", "times sorted, each once");
  assert.equal(at([540, null, 1440, 540.5], []), "Every day at 09:00", "a time that is not one is left out");
  assert.equal(W.triggerKind(routine({ when: { kind: "at", at: { times: [540], days: [] } } })), "Schedule");
});

test("table 1, every: Every 15 minutes, Every hour, Every 6 hours", () => {
  const every = (ms) => W.trigger(routine({ when: { kind: "every", interval: ms } }), names);
  assert.equal(every(15 * 60_000), "Every 15 minutes");
  assert.equal(every(3_600_000), "Every hour");
  assert.equal(every(6 * 3_600_000), "Every 6 hours");
  assert.equal(every(86_400_000), "Every day");
  assert.equal(every(undefined), "Every so often");
  assert.equal(every(60_000), "Every minute");
  assert.equal(every(1000), "Every second");
  assert.equal(every(61_000), "Every 1 minute and 1 second");
  assert.equal(every(90_000), "Every 1 minute and 30 seconds");
  assert.equal(every(150_000), "Every 2 minutes and 30 seconds");
  assert.equal(every(5_430_000), "Every 1 hour, 30 minutes and 30 seconds");
});

test("table 1, manual: Only when you run it", () => {
  assert.equal(W.trigger(routine({ when: { kind: "manual" } }), names), "Only when you run it");
});

test("table 1, on: When a task is filed, in the project only for a project's routine", () => {
  assert.equal(W.trigger(routine({ when: { kind: "on", event: "item.filed" } }), names), "When a task is filed");
  assert.equal(W.trigger(routine({ scope: ATLAS, when: { kind: "on", event: "item.filed" } }), names), "When a task is filed in Atlas");
  assert.equal(W.triggerKind(routine({ when: { kind: "on", event: "item.filed" } })), "On an event");
});

test("table 1, watch: Watching with a program on the machine", () => {
  const r = routine({ when: { kind: "watch", script: inline("tail -f x"), runs_on: { kind: "node", node: "n_sam" } } });
  assert.equal(W.trigger(r, names), "Watching with a program on Sam's Mac Studio");
  assert.equal(W.triggerKind(r), "Watch");
});

test("table 1: a kind this client does not know has no sentence, never a guess", () => {
  assert.equal(W.trigger(routine({ when: { kind: "lunar" } }), names), "");
});

// ------------------------------------------------------------------------------------------ 2. events

test("table 2, events: the four names, as they happen and as they happened", () => {
  const rows = [
    ["item.filed", "a task is filed", "A task was filed"],
    ["item.closed", "a task is closed", "A task was closed"],
    ["thread.created", "a thread is started", "A thread was started"],
    ["page.written", "a wiki doc is written", "A wiki doc was written"],
  ];
  for (const [wire, now, past] of rows) {
    assert.equal(W.eventWords(wire), now);
    assert.equal(W.eventPast(wire), past);
  }
  assert.equal(W.eventWords("ask.answered"), "something happens", "an unknown event is never its wire name");
  assert.equal(W.eventPast("ask.answered"), "Something happened");
});

test("table 2, filter.labels and filter.state: With every label (chips) and In the state", () => {
  const f = W.filterFacts({ kind: "on", event: "item.closed", filter: { labels: ["bug", "p1"], state: "done" } });
  assert.deepEqual(f.labels, ["bug", "p1"]);
  assert.deepEqual(f.facts.find((x) => x.label === "In the state"), { label: "In the state", value: "done" });
  const none = W.filterFacts({ kind: "on", event: "item.closed" });
  assert.deepEqual(none.labels, []);
  assert.equal(none.facts.find((x) => x.label === "In the state"), undefined, "a filter not set is left out");
});

test("table 2, filter.actor_kind: Done by, Anyone with none", () => {
  assert.equal(W.doneBy("member"), "A person in the workspace");
  assert.equal(W.doneBy("thread"), "An agent");
  assert.equal(W.doneBy("hub"), "Pill itself");
  assert.equal(W.doneBy("outside"), "Someone outside");
  assert.equal(W.doneBy(undefined), "Anyone");
  const f = W.filterFacts({ kind: "on", event: "item.closed" });
  assert.deepEqual(f.facts, [{ label: "Done by", value: "Anyone" }]);
});

test("table 2, filter.channel: From the channel, left out with none", () => {
  const f = W.filterFacts({ kind: "on", event: "item.filed", filter: { channel: "Telegram" } });
  assert.deepEqual(f.facts.find((x) => x.label === "From the channel"), { label: "From the channel", value: "Telegram" });
  assert.equal(W.filterFacts({ kind: "on", event: "item.filed", filter: {} }).facts.find((x) => x.label === "From the channel"), undefined);
});

test("table 2, debounce_ms: 5 seconds after the first event when left out; a watcher waits after a line", () => {
  assert.equal(W.waits({ kind: "on", event: "item.filed" }).value, "5 seconds after the first event.");
  assert.equal(W.waits({ kind: "on", event: "item.filed", debounce_ms: 60_000 }).value, "1 minute after the first event.");
  assert.equal(W.waits({ kind: "watch", debounce_ms: 2000 }).value, "2 seconds after the first line.");
});

test("table 2, coalesce: joins the same run, or is dropped", () => {
  assert.equal(W.waits({ kind: "on", coalesce: true }).help, "What arrives meanwhile joins the same run.");
  assert.equal(W.waits({ kind: "on" }).help, "What arrives meanwhile joins the same run.", "the wire's default is true");
  assert.equal(W.waits({ kind: "on", coalesce: false }).help, "What arrives meanwhile is dropped.");
});

// ---------------------------------------------------------------------------------------- 3. programs

test("table 3, inline: Kind Script, Written in, the caption 'bash, 84 lines'", () => {
  const text = Array.from({ length: 84 }, (_, i) => `echo ${i}`).join("\n") + "\n";
  const p = W.program(inline(text));
  assert.equal(p.kind, "Script");
  assert.deepEqual(p.facts, [{ label: "Written in", value: "bash" }]);
  assert.equal(p.caption, "bash, 84 lines");
  assert.equal(p.text, text);
  assert.equal(W.program(inline("echo hi", "python3")).caption, "python3, 1 line");
});

test("table 3, argv: Kind Program, Program, Arguments, Folder; no shell, N arguments, one per line", () => {
  const p = W.program({ kind: "argv", program: "/usr/bin/rsync", args: ["-a", "src/", "dst/"] });
  assert.equal(p.kind, "Program");
  assert.deepEqual(p.facts, [
    { label: "Program", value: "/usr/bin/rsync" },
    { label: "Arguments", value: "3 arguments" },
    { label: "Folder", value: "The routine's own folder" },
  ]);
  assert.equal(p.caption, "No shell, 3 arguments, one per line");
  assert.equal(p.card, "Program, no shell, 3 arguments, one per line");
  assert.equal(p.text, "-a\nsrc/\ndst/");
  const one = W.program({ kind: "argv", program: "/bin/date", cwd: "/tmp" });
  assert.equal(one.caption, "No shell, no arguments");
  assert.deepEqual(one.facts.find((f) => f.label === "Folder"), { label: "Folder", value: "/tmp" });
});

test("table 3, runs_on project_default: any machine that serves the project or the workspace", () => {
  assert.equal(W.runsOn(undefined, routine(), names), "Any machine that serves the workspace");
  assert.equal(W.runsOn({ kind: "project_default" }, routine({ scope: ATLAS }), names), "Any machine that serves Atlas");
});

test("table 3, runs_on node: the machine's name, or a machine that is no longer here", () => {
  assert.equal(W.runsOn({ kind: "node", node: "n_sam" }, routine(), names), "Sam's Mac Studio");
  assert.equal(W.runsOn({ kind: "node", node: "n_gone" }, routine(), names), "A machine that is no longer here");
});

test("table 3, runs_on kind: Any Mac, Any Linux machine, Any Windows machine", () => {
  assert.equal(W.runsOn({ kind: "kind", node_kind: "mac" }, routine(), names), "Any Mac");
  assert.equal(W.runsOn({ kind: "kind", node_kind: "linux" }, routine(), names), "Any Linux machine");
  assert.equal(W.runsOn({ kind: "kind", node_kind: "windows" }, routine(), names), "Any Windows machine");
  // As the hub's `of_kind` reads a kind: `any` or nothing is every machine, `osx` is a Mac, case aside.
  assert.equal(W.runsOn({ kind: "kind", node_kind: "any" }, routine(), names), "Any machine");
  assert.equal(W.runsOn({ kind: "kind", node_kind: "" }, routine(), names), "Any machine");
  assert.equal(W.runsOn({ kind: "kind" }, routine(), names), "Any machine");
  assert.equal(W.runsOn({ kind: "kind", node_kind: "osx" }, routine(), names), "Any Mac");
  assert.equal(W.runsOn({ kind: "kind", node_kind: "macOS" }, routine(), names), "Any Mac");
  assert.equal(W.runsOn({ kind: "kind", node_kind: "arm64" }, routine(), names), "Any arm64 machine");
  assert.equal(W.trigger(routine({ when: { kind: "watch", script: inline("x"), runs_on: { kind: "kind", node_kind: "any" } } }), names), "Watching with a program on any machine");
});

test("table 3, runs_on place: Any machine at the place's name", () => {
  assert.equal(W.runsOn({ kind: "place", place: "pl_home" }, routine(), names), "Any machine at Home");
  assert.equal(W.runsOn({ kind: "place", place: "pl_gone" }, routine(), names), "Any machine at a place that is no longer here");
});

test("table 3, env_keys: the names, never values; No secrets with none", () => {
  assert.deepEqual(W.canRead(["DEPLOY_TOKEN", "API_KEY"]), { names: ["DEPLOY_TOKEN", "API_KEY"], value: "Names only, never values" });
  assert.deepEqual(W.canRead(undefined), { names: [], value: "No secrets" });
});

test("table 3, timeout_ms: Stops after, 30 seconds for a check and 60 for a script when left out", () => {
  assert.equal(W.stopsAfter(undefined, "check"), "30 seconds");
  assert.equal(W.stopsAfter(undefined, "script"), "1 minute");
  assert.equal(W.stopsAfter(45_000, "script"), "45 seconds");
});

test("table 3, gate.mode output and exit_code: the page's sentence and the form's choice", () => {
  assert.deepEqual(W.goesAhead("output"), { sentence: "Goes ahead when the check prints something. Skips when it prints nothing.", form: "It prints something" });
  assert.deepEqual(W.goesAhead(undefined), W.goesAhead("output"), "output is the wire's default");
  assert.deepEqual(W.goesAhead("exit_code"), { sentence: "Goes ahead when the check exits with 0. Skips when it exits with 1.", form: "It exits with 0" });
});

test("table 3, skips_today: N runs, no tokens used; None", () => {
  assert.equal(W.skippedToday(9), "9 runs, no tokens used");
  assert.equal(W.skippedToday(1), "1 run, no tokens used");
  assert.equal(W.skippedToday(0), "None");
  assert.equal(W.skippedToday(undefined), "None");
});

// -------------------------------------------------------------------------------------------- 4. does

test("table 4, turn: Wakes Hive in Atlas; Wakes the assistant; Who, Goes to, Place", () => {
  assert.equal(W.does(routine({ scope: ATLAS }), names), "Wakes Hive in Atlas");
  assert.equal(W.does(routine(), names), "Wakes the assistant");
  assert.equal(W.does(routine({ does: { kind: "turn", text: "x", role: "ro_work" } }), names), "Wakes Workhorse");
  const gone = routine({ does: { kind: "turn", text: "x", role: "ro_gone" } });
  assert.equal(W.who(gone, names), "a role that is no longer here", "a role that is gone is never taken for the assistant");
  assert.equal(W.does(gone, names), "Wakes a role that is no longer here");
  assert.equal(W.who(routine({ scope: ATLAS }), names), "Hive");
});

test("table 4, script: Runs a script on the machine", () => {
  const r = routine({ does: { kind: "script", script: inline("x"), runs_on: { kind: "node", node: "n_sam" } } });
  assert.equal(W.does(r, names), "Runs a script on Sam's Mac Studio");
});

test("table 4, a check and a script on the same machine: one sentence", () => {
  const on = { kind: "node", node: "n_sam" };
  const r = routine({ gate: { script: inline("x"), runs_on: on }, does: { kind: "script", script: inline("y"), runs_on: on } });
  assert.equal(W.does(r, names), "Runs a check, then a script, on Sam's Mac Studio");
  const apart = routine({ gate: { script: inline("x"), runs_on: { kind: "node", node: "n_build" } }, does: { kind: "script", script: inline("y"), runs_on: on } });
  assert.equal(W.does(apart, names), "Runs a check on Build box, then runs a script on Sam's Mac Studio");
});

test("table 4, a check then a wake: the program first, the agent second", () => {
  const r = routine({ scope: ATLAS, gate: { script: inline("x"), runs_on: { kind: "node", node: "n_build" } } });
  assert.equal(W.does(r, names), "Runs a check on Build box, then wakes Hive in Atlas");
  assert.deepEqual(W.doesParts(r, names), ["Runs a check on Build box", "Wakes Hive in Atlas"]);
});

test("table 4, file and check: Files tasks from what it reads; Reports the check <name>", () => {
  assert.equal(W.does(routine({ does: { kind: "file" } }), names), "Files tasks from what it reads");
  assert.equal(W.does(routine({ does: { kind: "check", name: "ci-green" } }), names), "Reports the check ci-green");
});

test("table 4, on_error: Wakes a new thread / its thread with these words, or Wakes nobody", () => {
  assert.deepEqual(W.ifItFails({ kind: "script", on_error: { prompt: "Look at the logs" } }), { value: "Wakes a new thread with these words:", says: "Look at the logs" });
  assert.deepEqual(W.ifItFails({ kind: "script", on_error: { prompt: "Look", thread: "t1" } }), { value: "Wakes its thread with these words:", says: "Look" });
  assert.deepEqual(W.ifItFails({ kind: "script" }), { value: "Wakes nobody", says: "" });
});

test("table 4, to: the six places a run goes", () => {
  const rows = [
    ["new_thread", "A new thread each run"],
    ["same_thread", "The same thread each run"],
    ["thread", "One thread"],
    ["new_task", "A new task each run"],
    ["same_task", "The same task each run"],
    ["task", "One task"],
  ];
  for (const [kind, words] of rows) assert.equal(W.goesTo({ kind: "turn", text: "x", to: { kind } }), words);
  assert.equal(W.goesTo({ kind: "turn", text: "x" }), "A new thread each run", "left out is a new thread");
  assert.equal(W.goesTo({ kind: "turn", text: "x", thread: "t1" }), "One thread", "the older way of naming a thread");
  assert.equal(W.goesTo({ kind: "script" }), "");
});

test("table 4, settings.target: Place is the usual place, a machine, a cloud sandbox or a virtual machine", () => {
  const p = (target, scope = WS) => W.placeWords(routine({ scope, settings: { ends: { kind: "never" }, ...(target ? { target } : {}) } }), names);
  assert.equal(p(undefined), "The usual place");
  assert.equal(p(undefined, ATLAS), "The usual place for Atlas");
  assert.equal(p("node:n_sam"), "Sam's Mac Studio");
  assert.equal(p("node:n_gone"), "A machine that is no longer here");
  assert.equal(p("sandbox:sbx_1"), "A cloud sandbox");
  assert.equal(p("sandbox:auto"), "A cloud sandbox");
  assert.equal(p("vm:n_build"), "A virtual machine on Build box");
  const pinned = (place, target) => W.placeWords(routine({ scope: ATLAS, settings: { ends: { kind: "never" }, place, ...(target ? { target } : {}) } }), names);
  assert.equal(pinned("pl_home"), "Home", "the place the routine is pinned to");
  assert.equal(pinned("pl_gone"), "A place that is no longer here");
  assert.equal(pinned("pl_home", "node:n_sam"), "Sam's Mac Studio", "a target, when set, is where it starts");
});

test("table 4, limits: Runs a day, Runs in all (left out with no cap), Runs so far", () => {
  const r = routine({ runs: 126, settings: { ends: { kind: "never" }, limits: { per_day: 24, cap: 5000 } } });
  assert.deepEqual(W.limits(r, NOW), [
    { label: "Runs a day", value: "Up to 24" },
    { label: "Runs in all", value: "Up to 5,000" },
    { label: "Runs so far", value: "126" },
    { label: "Ends", value: "Never" },
  ]);
  assert.deepEqual(W.limits(routine(), NOW), [
    { label: "Runs a day", value: "No limit" },
    { label: "Runs so far", value: "None yet" },
    { label: "Ends", value: "Never" },
  ]);
  assert.equal(W.ends({ kind: "after", runs: 500 }), "After 500 runs");
  assert.equal(W.ends({ kind: "on", date: new Date(2027, 0, 7).getTime() }, NOW), "On 7 Jan 2027");
  assert.equal(W.ends({ kind: "never" }), "Never", "as the shipped page says it");
  assert.equal(W.ends(undefined), "");
});

test("table 4, settings.quiet: 22:00 to 07:00, and a run inside waits for the end", () => {
  assert.deepEqual(W.quietHours({ from: 22 * 60, to: 7 * 60 }), { value: "22:00 to 07:00", help: "A run that falls inside waits for the end." });
  assert.equal(W.quietHours(undefined), null);
});

test("the sections' empty lines", () => {
  assert.equal(W.noCheck(routine()), "No check. Every trigger starts a run.");
  assert.equal(W.noCheck(routine({ gate: { script: inline("x") } })), null);
  assert.equal(W.noScript(routine()), "No script. This routine only wakes an agent.");
  assert.equal(W.noScript(routine({ does: { kind: "script", script: inline("x") } })), null);
  assert.deepEqual(W.noWake(routine({ does: { kind: "script", script: inline("x") } })), ["Nobody. This routine only runs its script."]);
  assert.deepEqual(W.noWake(routine({ does: { kind: "script", script: inline("x"), on_error: { prompt: "Fix" } } })), ["Nobody, unless the script fails.", 'Then an agent is woken with the words under "If it fails".']);
  assert.equal(W.noWake(routine()), null);
});

test("the routine's state beside its name: Off, Testing, nothing when on", () => {
  assert.equal(W.stateWord(routine({ state: "off" })), "Off");
  assert.equal(W.stateWord(routine({ state: "test" })), "Testing");
  assert.equal(W.stateWord(routine({ state: "on" })), "");
});

// ------------------------------------------------------------------------------------- 5. the watcher

const watching = (status, over = {}) => routine({ when: { kind: "watch", script: inline("x") }, watch: { status, consecutive_failures: 0, updated_at: NOW }, ...over });

test("table 5, stopped: Stopped; The routine is off when it is off", () => {
  assert.deepEqual(W.health(watching({ state: "stopped" }), names), { state: "stopped", icon: "stop", word: "Stopped", detail: "" });
  assert.equal(W.health(watching({ state: "stopped" }, { state: "off" }), names).detail, "The routine is off");
  assert.equal(W.health(routine({ when: { kind: "watch", script: inline("x") } }), names).word, "Stopped", "a watcher with no status yet");
  assert.equal(W.health(routine(), names), null, "no watcher, no health line");
});

test("table 5, starting { node }: Starting, on the machine", () => {
  assert.deepEqual(W.health(watching({ state: "starting", node: "n_mbp" }), names), { state: "starting", icon: "power", word: "Starting", detail: "on Sam's MacBook Pro" });
  assert.equal(W.health(watching({ state: "starting" }), names).detail, "", "main's node is optional");
});

test("table 5, running { node, started_at }: Running, since 09:12", () => {
  assert.deepEqual(W.health(watching({ state: "running", node: "n_sam", started_at: today(9, 12) }), names), { state: "running", icon: "pulse", word: "Running", detail: "since 09:12" });
});

test("table 5, waiting { node, reason }: Waiting, the reason as the hub wrote it", () => {
  const h = W.health(watching({ state: "waiting", node: "n_sam", reason: "Sam's Mac Studio is offline" }), names);
  assert.deepEqual(h, { state: "waiting", icon: "pause", word: "Waiting", detail: "Sam's Mac Studio is offline" });
  assert.equal(W.health(watching({ state: "waiting", reason: "no node that may run it is connected" }), names).detail, "No node that may run it is connected", "node left out, as main allows");
  assert.equal(h.failed, undefined, "waiting is no failure");
});

test("table 5, backoff { node, attempt, next_retry_at, last_error }: Retrying, in 40 seconds, try 3; Watcher failed", () => {
  const h = W.health(watching({ state: "backoff", node: "n_sam", attempt: 3, next_retry_at: NOW + 40_000, last_error: "exit status 1" }), names);
  assert.equal(h.word, "Retrying");
  assert.equal(h.icon, "loop");
  assert.equal(h.detail, "in 40 seconds, try 3");
  assert.equal(h.long, "It stopped and will start again by itself. Each wait is twice the last, up to 5 minutes.");
  assert.equal(h.error, "exit status 1");
  assert.equal(h.failed, "Watcher failed");
  assert.equal(h.fault, undefined, "only a crashed watcher takes the fault colour");
  assert.equal(W.health(watching({ state: "backoff", node: "n_sam", attempt: 1, next_retry_at: NOW - 5, last_error: "" }), names).detail, "now, try 1");
});

test("table 5, crashed { consecutive_failures, last_error }: Crashed in the fault colour; Watcher failed", () => {
  const h = W.health(watching({ state: "crashed", consecutive_failures: 5, last_error: "segfault" }), names);
  assert.equal(h.word, "Crashed");
  assert.equal(h.icon, "fault");
  assert.equal(h.fault, true);
  assert.equal(h.detail, "Fix the cause, then turn it off and on");
  assert.equal(h.long, "It failed 5 times in a row and stopped trying. Fix the cause, then turn the routine off and on to start it again.");
  assert.equal(h.error, "segfault");
  assert.equal(h.failed, "Watcher failed");
});

test("table 5, a node that parked its watcher: the record keeps it as crashed, which reads the same", () => {
  // `failed { parked: true }` is the node's report, never a status: the record sets `crashed` at once, after one failure.
  const h = W.health(watching({ state: "crashed", consecutive_failures: 1, last_error: "gave up after repeated crashes" }), names);
  assert.equal(h.word, "Crashed");
  assert.equal(h.long, "It failed and stopped trying. Fix the cause, then turn the routine off and on to start it again.");
  assert.equal(W.health(watching({ state: "parked" }), names), null, "a state main does not have is not guessed at");
});

// ------------------------------------------------------------------------------------------ 6. outcomes

test("table 6, running: Running now; the check, the script or now by the routine's stage", () => {
  const going = (stage) => W.outcome(run({ ended: null }), routine({ running: { run: "u1", started: NOW, ...(stage ? { stage } : {}) } }), names);
  assert.deepEqual(going("gate"), { short: "Running now", line: "Running the check", detail: "", icon: "running" });
  assert.equal(going("script").line, "Running the script");
  assert.equal(going(undefined).line, "Running now");
});

test("table 6, triggered: Went ahead; Woke Hive for a wake, with the run's summary", () => {
  const o = W.outcome(run({ outcome: { kind: "triggered" }, result: "ok", summary: "Filed 2 tasks" }), routine({ scope: ATLAS }), names);
  assert.deepEqual(o, { short: "Went ahead", line: "Woke Hive", detail: "Filed 2 tasks", icon: "done" });
  assert.equal(W.outcome(run({ outcome: { kind: "triggered" } }), routine({ does: { kind: "file" } }), names).line, "Went ahead");
  // A wake whose runs go to a task: the line is what the hub did with the task, in its summary (`to_task`, all five).
  const toTask = (kind) => routine({ scope: ATLAS, does: { kind: "turn", text: "x", to: { kind } } });
  assert.deepEqual(W.outcome(run({ outcome: { kind: "triggered" }, summary: "Filed Morning brief" }), toTask("new_task"), names), { short: "Went ahead", line: "Filed Morning brief", detail: "", icon: "done" });
  const said = [
    ["new_task", "Filed Morning brief"],
    ["same_task", "Reopened Fix the build"],
    ["same_task", "Fix the build is still open, so it was left as it is"],
    ["task", "Fix the build has run as often as it may: asked to run it once more"],
    ["new_task", "Added to Fix the build, which was already open"],
  ];
  for (const [kind, summary] of said) assert.equal(W.outcome(run({ outcome: { kind: "triggered" }, summary }), toTask(kind), names).line, summary, summary);
  assert.equal(W.outcome(run({ outcome: { kind: "triggered" } }), toTask("task"), names).line, "Went ahead", "no summary: nothing is claimed");
});

test("table 6, skipped { reason, gate_ms }: Skipped: nothing new; the check said no; No tokens used", () => {
  const o = W.outcome(run({ outcome: { kind: "skipped", reason: "nothing new", gate_ms: 400 }, result: "skipped" }), routine(), names);
  assert.deepEqual(o, { short: "Skipped", line: "Skipped: nothing new", detail: "No tokens used", icon: "skipped" });
  assert.equal(W.outcome(run({ outcome: { kind: "skipped", gate_ms: 400 } }), routine(), names).line, "Skipped: the check said no");
  // The reason is the check's own (its JSON `reason` or the first line it printed), never the hub's: word for word.
  const skip = (reason) => W.outcome(run({ outcome: { kind: "skipped", reason, gate_ms: 400 }, result: "skipped" }), routine(), names).line;
  assert.equal(skip("Gate B12 unchanged"), "Skipped: Gate B12 unchanged");
  assert.equal(skip("Gate.io API returned nothing new"), "Skipped: Gate.io API returned nothing new");
  assert.equal(skip("the gate is closed"), "Skipped: the gate is closed");
  assert.equal(skip("GitHub has no new PRs"), "Skipped: GitHub has no new PRs");
  assert.equal(skip("Nothing new"), "Skipped: Nothing new");
});

test("table 6, script_ok { duration_ms, summary }: Finished; Script finished with the summary", () => {
  assert.deepEqual(W.outcome(run({ outcome: { kind: "script_ok", duration_ms: 2100, summary: "Synced 14 files" } }), routine(), names), { short: "Finished", line: "Script finished", detail: "Synced 14 files", icon: "done" });
});

test("table 6, error at the gate: Check failed, the first line with the gate read as the check", () => {
  const o = W.outcome(run({ outcome: { kind: "error", stage: "gate", message: "the gate exited with code 2\nstderr: boom" }, result: "failed" }), routine(), names);
  assert.equal(o.short, "Failed");
  assert.equal(o.line, "Check failed");
  assert.equal(o.detail, "The check exited with code 2");
  assert.equal(o.next, "The check went wrong, so nothing ran. Fix the check, then run the routine again.");
  assert.equal(o.fault, true);
});

test("table 6, an error keeps what the program printed word for word; only the hub's own words change", () => {
  const gate = run({ outcome: { kind: "error", stage: "gate", message: "the gate exited with code 1: unknown feature gate: Foo" }, result: "failed", error: "its gate failed: the gate exited with code 1: unknown feature gate: Foo" });
  assert.equal(W.outcome(gate, routine(), names).detail, "The check exited with code 1: unknown feature gate: Foo");
  assert.equal(W.runError(gate), "The check exited with code 1: unknown feature gate: Foo");
  const script = run({ outcome: { kind: "error", stage: "script", message: "its script exited with code 1: Gate.io API 503\nretry the gate later" }, result: "failed" });
  assert.equal(W.outcome(script, routine(), names).detail, "Its script exited with code 1: Gate.io API 503");
  assert.equal(W.runError(script), "Its script exited with code 1: Gate.io API 503\nretry the gate later");
  const noOutcome = run({ result: "failed", error: "its gate failed: the gate timed out: Gate.io gate still shut" });
  assert.equal(W.runError(noOutcome), "Its check failed: the check timed out: Gate.io gate still shut");
});

test("table 6, error in the script: Script failed", () => {
  const o = W.outcome(run({ outcome: { kind: "error", stage: "script", message: "exit 1" } }), routine(), names);
  assert.equal(o.line, "Script failed");
  assert.equal(o.next, "The script stopped with an error. Fix it, then run the routine again.");
});

test("table 6, a run its machine failed (`infra`): Interrupted, no fault, nothing to fix", () => {
  for (const [stage, message] of [
    ["script", "its script failed: its node disconnected while it was running"],
    ["gate", "its integration call did not run: Build box is away"],
  ]) {
    const o = W.outcome(run({ outcome: { kind: "error", stage, message }, result: "failed", infra: true, error: message }), routine(), names);
    assert.equal(o.short, "Interrupted", stage);
    assert.equal(o.line, "Interrupted", stage);
    assert.equal(o.fault, false, stage);
    assert.equal(o.icon, "missed", stage);
    assert.equal(o.next, undefined, `${stage}: its error is said under it, no next step`);
    assert.ok(o.detail.length > 0, stage);
    for (const said of [o.short, o.line, o.detail]) {
      assert.ok(!said.includes("Script failed") && !said.includes("Check failed") && !said.includes("Fix it, then run the routine again"), said);
    }
  }
  // A failed run with no outcome kept, `infra`: the same, its error as the detail.
  const bare = W.outcome(run({ result: "failed", infra: true, error: "its gate had nowhere to run: Build box is updating" }), routine(), names);
  assert.equal(bare.short, "Interrupted");
  assert.equal(bare.fault, false);
  assert.ok(bare.detail.includes("Build box is updating"), bare.detail);
  assert.equal(bare.next, undefined, "bare: no next step");
  // Off now: the same, no next step either.
  const off = W.outcome(run({ outcome: { kind: "error", stage: "script", message: "x" }, result: "failed", infra: true }), routine({ state: "off" }), names);
  assert.equal(off.short, "Interrupted");
  assert.equal(off.next, undefined, "off: no next step");
  // A run opened: no next step line, its error still in its facts.
  const opened = W.runDetail(run({ outcome: { kind: "error", stage: "script", message: "its script had nowhere to run: Home server is not connected" }, result: "failed", infra: true, error: "its script had nowhere to run: Home server is not connected" }), routine(), names);
  assert.ok(!opened.next, `opened: no next step (got ${JSON.stringify(opened.next)})`);
  assert.deepEqual(opened.blocks.map((b) => b.label), ["Error"]);
  // `lastRun` reads it as no fault.
  assert.deepEqual(W.lastRun(routine(), [run({ outcome: { kind: "error", stage: "script", message: "x" }, result: "failed", infra: true })], names), { word: "Interrupted", started: today(9, 0), fault: false });
});

test("table 6, a failed run without `infra` (or `infra: false`) reads exactly as before", () => {
  for (const infra of [undefined, false, null]) {
    const extra = infra === undefined ? {} : { infra };
    const script = W.outcome(run({ outcome: { kind: "error", stage: "script", message: "exit 1" }, result: "failed", ...extra }), routine(), names);
    assert.deepEqual([script.short, script.line, script.fault, script.icon], ["Failed", "Script failed", true, "failed"], String(infra));
    assert.equal(script.next, "The script stopped with an error. Fix it, then run the routine again.");
    const gate = W.outcome(run({ outcome: { kind: "error", stage: "gate", message: "exit 2" }, result: "failed", ...extra }), routine(), names);
    assert.deepEqual([gate.short, gate.line, gate.fault, gate.icon], ["Failed", "Check failed", true, "failed"], String(infra));
    const dispatch = W.outcome(run({ outcome: { kind: "error", stage: "dispatch", message: "x" }, result: "failed", ...extra }), routine(), names);
    assert.deepEqual([dispatch.line, dispatch.fault, dispatch.icon], ["Could not start", true, "failed"], String(infra));
    const bare = W.outcome(run({ result: "failed", error: "boom", ...extra }), routine(), names);
    assert.deepEqual([bare.short, bare.line, bare.fault, bare.icon], ["Failed", "Failed", true, "failed"], String(infra));
  }
});

test("failingRuns: a run its machine failed neither counts, breaks the row, nor gives its time or error", () => {
  const infra = run({ id: "i1", started: today(9, 30), result: "failed", infra: true, error: "its node disconnected" });
  const fail1 = run({ id: "f1", started: today(9, 20), result: "failed", error: "exit 1: repository is locked" });
  const fail2 = run({ id: "f2", started: today(9, 10), result: "failed", error: "exit 1: older" });
  const ok = run({ id: "o1", started: today(9, 0), result: "ok" });
  assert.equal(W.failingRuns([infra]), null, "only its machine's: nothing failing");
  assert.deepEqual(W.failingRuns([infra, fail1, ok]), { n: 1, since: fail1.started, error: fail1.error });
  assert.deepEqual(W.failingRuns([fail1, infra, fail2, ok]), { n: 2, since: fail2.started, error: fail1.error });
  assert.equal(W.failingRuns([ok, fail1]), null, "the newest went well");
  assert.equal(W.failingRuns([]), null);
  assert.deepEqual(W.failingRuns([fail1, infra, fail2, ok], 1), { n: 1, since: fail1.started, error: fail1.error }, "the newest one alone");
  // A run still going is passed over, as before; the summary stands in for a missing error.
  const going = run({ id: "g1", ended: null, started: today(9, 40) });
  const quiet = run({ id: "q1", started: today(9, 25), result: "failed", error: null, summary: "Its script exited with code 2" });
  assert.deepEqual(W.failingRuns([going, quiet, ok]), { n: 1, since: quiet.started, error: "Its script exited with code 2" });
});

test("table 6, error at dispatch: Could not start", () => {
  const o = W.outcome(run({ outcome: { kind: "error", stage: "dispatch", message: "its gate may no longer run there: Build box is offline" } }), routine(), names);
  assert.equal(o.line, "Could not start");
  assert.equal(o.detail, "Its check may no longer run there: Build box is offline");
  assert.equal(o.next, "Nothing could take the run. Check that the machine is connected, then run the routine again.");
});

test("table 6, error.stage watch is never 'Watcher failed' (G23): it reads as a plain failure", () => {
  const o = W.outcome(run({ outcome: { kind: "error", stage: "watch", message: "x" } }), routine(), names);
  assert.equal(o.short, "Failed");
  assert.equal(o.line, "Failed");
  assert.notEqual(o.line, "Watcher failed");
  assert.equal(o.next, undefined);
});

test("table 6, result missed: Missed and the reason; it runs again at its next time", () => {
  // `run_missed`: the reason is in `error`.
  const o = W.outcome(run({ result: "missed", error: "The hub was paused" }), routine(), names);
  assert.deepEqual(o, { short: "Missed", line: "Missed: the hub was paused", detail: "", next: "It runs again at its next time.", icon: "missed" });
  assert.equal(W.outcome(run({ result: "missed" }), routine(), names).line, "Missed");
  assert.equal(W.outcome(run({ result: "missed", error: "GitHub was down" }), routine(), names).line, "Missed: GitHub was down", "a name keeps its capitals");
});

test("table 6, missed by a limit or by being turned off: the reason from the summary, and no next time for a routine now off", () => {
  // `log_run`: a limit reached, the reason in `summary`, no error.
  const day = W.outcome(run({ result: "missed", summary: "It reached its 24 wakes a day and waits for the day to move on" }), routine(), names);
  assert.deepEqual(day, { short: "Missed", line: "Missed: it reached its 24 wakes a day and waits for the day to move on", detail: "", next: "It runs again at its next time.", icon: "missed" });
  const cap = W.outcome(run({ result: "missed", summary: "It made the 500 runs it was given in all and turned off" }), routine({ state: "off" }), names);
  assert.deepEqual(cap, { short: "Missed", line: "Missed: it made the 500 runs it was given in all and turned off", detail: "", icon: "missed" });
  // `abandon`: turned off while its check ran, the reason in `summary` and in the outcome's message.
  const why = "It was turned off while its gate ran: nothing more was done";
  const off = W.outcome(run({ result: "missed", summary: why, outcome: { kind: "error", stage: "dispatch", message: why } }), routine({ state: "off" }), names);
  assert.deepEqual(off, { short: "Missed", line: "Missed: it was turned off while its check ran: nothing more was done", detail: "", icon: "missed" });
  assert.equal(W.outcome(run({ result: "missed", outcome: { kind: "error", stage: "dispatch", message: "Its project was paused while its gate ran: nothing more was done" } }), routine({ state: "off" }), names).line, "Missed: its project was paused while its check ran: nothing more was done");
});

test("table 6, result test: Tested; Test: nothing was run", () => {
  // Main's summary: what it would have run, with the program's hash. Table 6 gives a test no detail.
  const o = W.outcome(run({ result: "test", summary: "A test run: it would have run its gate first, a bash script of 84 bytes, sha256 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08" }), routine(), names);
  assert.deepEqual(o, { short: "Tested", line: "Test: nothing was run", detail: "", icon: "tested" });
});

test("table 6, no outcome, ended: Finished, the summary or Finished", () => {
  assert.deepEqual(W.outcome(run({ result: "ok", summary: "Read 3 emails" }), routine(), names), { short: "Finished", line: "Read 3 emails", detail: "", icon: "done" });
  assert.equal(W.outcome(run({ result: "ok" }), routine(), names).line, "Finished");
  assert.equal(W.outcome(run({ result: "failed", error: "the gate timed out" }), routine(), names).detail, "The check timed out");
});

test("the list's last run: Running now, Not run yet, or the newest ended run's word", () => {
  assert.deepEqual(W.lastRun(routine({ running: { run: "u9", started: NOW } }), [], names), { word: "Running now", started: NOW, fault: false });
  assert.deepEqual(W.lastRun(routine(), [], names), { word: "Not run yet", started: null, fault: false });
  const runs = [run({ id: "u3", ended: null }), run({ id: "u2", outcome: { kind: "error", stage: "script", message: "x" } }), run({ id: "u1", result: "ok" })];
  assert.deepEqual(W.lastRun(routine(), runs, names), { word: "Failed", started: today(9, 0), fault: true });
});

// --------------------------------------------------------------------------------- 7. what set it off

test("table 7, asked: You, with Run now", () => {
  assert.equal(W.setOffBy(run({ asked: true }), routine()), "You, with Run now");
});

test("table 7, no trigger on a schedule: The schedule", () => {
  assert.equal(W.setOffBy(run(), routine({ when: { kind: "every", interval: 900_000 } })), "The schedule");
  assert.equal(W.setOffBy(run(), routine({ when: { kind: "at", at: { times: [540], days: [] } } })), "The schedule");
  assert.equal(W.setOffBy(run(), routine({ when: { kind: "manual" } })), "", "nothing to say, so the row is left out");
});

test("table 7, trigger.event watch: The watcher", () => {
  assert.equal(W.setOffBy(run({ trigger: { event: "watch" } }), routine()), "The watcher");
});

test("table 7, trigger.event item.closed and the like: A task was closed", () => {
  assert.equal(W.setOffBy(run({ trigger: { event: "item.closed" } }), routine()), "A task was closed");
  assert.equal(W.setOffBy(run({ trigger: { event: "ask.answered" } }), routine()), "Something happened");
});

test("table 7, trigger.coalesced: N events in one run; a watcher's N lines", () => {
  assert.equal(W.setOffBy(run({ trigger: { event: "item.closed", coalesced: 3 } }), routine()), "A task was closed, 4 events in one run");
  assert.equal(W.setOffBy(run({ trigger: { event: "watch", coalesced: 3 } }), routine()), "The watcher, 4 lines in one run");
});

test("table 7, trigger.payloads and dropped: Event carried / Watcher printed, captioned", () => {
  assert.deepEqual(W.carried(run({ trigger: { event: "item.filed", payloads: ["a", "b", "c", "d"], coalesced: 5, dropped: 2 } })), { label: "Event carried", text: "a\nb\nc\nd", caption: "6 events in this run, 2 not kept" });
  assert.deepEqual(W.carried(run({ trigger: { event: "watch", payloads: ["new.txt"] } })), { label: "Watcher printed", text: "new.txt", caption: "1 line in this run" });
  assert.equal(W.carried(run({ trigger: { event: "watch" } })), null);
  // The watcher's own text, word for word: nothing trimmed, no line dropped, so the lines match the count.
  assert.deepEqual(W.carried(run({ trigger: { event: "watch", payloads: ["  indented", "null", "---", "ok"], coalesced: 3 } })), { label: "Watcher printed", text: "  indented\nnull\n---\nok", caption: "4 lines in this run" });
  assert.deepEqual(W.carried(run({ trigger: { event: "watch", payloads: ["-"] } })), { label: "Watcher printed", text: "-", caption: "1 line in this run" });
  assert.equal(W.carried(run({ trigger: { event: "item.filed", payloads: [""] } })), null, "a blank payload carried nothing");
  assert.equal(W.carried(run({ trigger: { event: "watch", payloads: ["  ", "\n"] } })), null);
  assert.deepEqual(W.carried(run({ trigger: { event: "item.filed", payloads: ["NaN", 3, null, "undefined"] } })).text, "NaN\nundefined", "only what is not text is left out");
  assert.equal(W.carried(run()), null);
});

test("table 7, gate_output: Check output with the block; Nothing with a check that printed nothing", () => {
  const gated = routine({ gate: { script: inline("x") } });
  assert.deepEqual(W.checkOutput(run({ gate_output: "3 new files\n", outcome: { kind: "triggered" } }), gated), { text: "3 new files" });
  assert.deepEqual(W.checkOutput(run({ outcome: { kind: "triggered" } }), gated), { value: "Nothing" });
  assert.equal(W.checkOutput(run({ outcome: { kind: "skipped", gate_ms: 400 }, result: "skipped" }), gated), null, "a skip keeps no output on the wire: the row is left out, never a guess");
  assert.equal(W.checkOutput(run({ outcome: { kind: "error", stage: "gate", message: "x" } }), gated), null, "a failed run shows its error instead");
  assert.equal(W.checkOutput(run({ outcome: { kind: "triggered" } }), routine()), null, "no check, no row");
});

test("table 7, durations: Check took, Script took, Took, by what the wire measured", () => {
  assert.deepEqual(W.tookFact(run({ outcome: { kind: "skipped", gate_ms: 400 } })), { label: "Check took", value: "under 1 s" });
  assert.deepEqual(W.tookFact(run({ outcome: { kind: "script_ok", duration_ms: 2100 } })), { label: "Script took", value: "2 s" });
  assert.deepEqual(W.tookFact(run({ ended: today(9, 0) + 192_000 })), { label: "Took", value: "3 min" });
  assert.equal(W.tookFact(run({ outcome: { kind: "skipped", gate_ms: 0 } })), null, "no measure, no row");
});

test("a run's detail rows, in order; Tokens for a skipped run only", () => {
  const r = routine({ when: { kind: "every", interval: 900_000 } });
  assert.deepEqual(W.runFacts(run({ outcome: { kind: "skipped", gate_ms: 400 } }), r, NOW), [
    { label: "Started", value: "09:00" },
    { label: "Check took", value: "under 1 s" },
    { label: "Tokens", value: "None used" },
    { label: "Set off by", value: "The schedule" },
  ]);
  assert.deepEqual(W.runFacts(run({ asked: true, result: "ok" }), r, NOW).map((f) => f.label), ["Started", "Took", "Set off by"]);
});

test("the error block: the hub's whole message, the gate read as the check", () => {
  assert.equal(W.runError(run({ outcome: { kind: "error", stage: "gate", message: "the gate exited with code 2\nline two" } })), "The check exited with code 2\nline two");
  assert.equal(W.runError(run({ result: "ok" })), "");
});

test("the ledger's foot: 10 of 126 runs, or Not run yet", () => {
  assert.equal(W.ledgerCount(10, 126), "10 of 126 runs");
  assert.equal(W.ledgerCount(20, 12), "12 of 12 runs");
  assert.equal(W.ledgerCount(10, 1), "1 of 1 run");
  assert.equal(W.ledgerCount(10, 0), "Not run yet");
});

// ------------------------------------------------------------------------------------- the hub's words

test("the hub's 'gate' reads 'check' in the hub's own templates, and nowhere else", () => {
  // Each of main's templates that a run carries (record/src/reduce/routine.rs, proto routine_script.rs, hub routines.rs).
  const rows = [
    ["the gate timed out", "The check timed out"],
    ["the gate was ended by a signal", "The check was ended by a signal"],
    ["the gate exited with code 2", "The check exited with code 2"],
    ["the gate exited with code -1", "The check exited with code -1"],
    ["its gate failed: boom", "Its check failed: boom"],
    ["its gate failed: the gate exited with code 1: retry the gate", "Its check failed: the check exited with code 1: retry the gate"],
    ["its gate may no longer run there: Build box is offline", "Its check may no longer run there: Build box is offline"],
    ["cut after 10 minutes waiting on its gate", "Cut after 10 minutes waiting on its check"],
    ["the run was cut: it waited too long on its gate", "The run was cut: it waited too long on its check"],
    ["It was turned off while its gate ran: nothing more was done", "It was turned off while its check ran: nothing more was done"],
    ["Skipped: its gate found nothing to do", "Skipped: its check found nothing to do"],
    ["A test run: it would have run its gate first, a bash script of 84 bytes", "A test run: it would have run its check first, a bash script of 84 bytes"],
    ["it has no gate to run", "It has no check to run"],
    ["a routine set off by events runs at most once in its debounce", "A routine set off by events runs at most once in the time it waits"],
    // `fail()` in hub/src/routines.rs, each built from `what(stage)` = "its gate".
    ["its gate never ran: Build box is offline", "Its check never ran: Build box is offline"],
    ["its gate waited too long to start", "Its check waited too long to start"],
    ["its gate cannot run on that node: it is not connected", "Its check cannot run on that node: it is not connected"],
    ["its gate may not run there: DEPLOY_TOKEN is not set there", "Its check may not run there: DEPLOY_TOKEN is not set there"],
    ["its gate was not run: Build box is full", "Its check was not run: Build box is full"],
    ["the hub restarted while its gate was running: it is not run again", "The hub restarted while its check was running: it is not run again"],
    ["the hub restarted while its gate was running, and its node never said how it ended: it is not run again", "The hub restarted while its check was running, and its node never said how it ended: it is not run again"],
    ["its gate had nowhere to run: no machine that serves Atlas is connected", "Its check had nowhere to run: no machine that serves Atlas is connected"],
    // The record's prefix around them, and the hub's own "cancelled: " and "its gate failed: " (a run that ran late).
    ["its gate failed: its gate never ran: Build box is offline", "Its check failed: its check never ran: Build box is offline"],
    ["its gate failed: its node disconnected while it was running", "Its check failed: its node disconnected while it was running"],
    ["cancelled: the hub restarted while its gate was running: it is not run again", "Cancelled: the hub restarted while its check was running: it is not run again"],
  ];
  for (const [hub, shown] of rows) assert.equal(W.hubText(hub), shown, hub);
  // What follows a template is the program's own text, and anything else is not the hub's template: both kept.
  assert.equal(W.hubText("the gate exited with code 1: unknown feature gate: Foo"), "The check exited with code 1: unknown feature gate: Foo");
  assert.equal(W.hubText("the gate timed out: Gate.io gate still shut"), "The check timed out: Gate.io gate still shut");
  assert.equal(W.hubText("its script exited with code 1: Gate.io API 503"), "Its script exited with code 1: Gate.io API 503");
  assert.equal(W.hubText("Gate.io API 503"), "Gate.io API 503");
  assert.equal(W.hubText("unknown feature gate: Foo"), "Unknown feature gate: Foo");
  assert.equal(W.hubText("its gate never ran: the gate on Gate.io is shut"), "Its check never ran: the gate on Gate.io is shut", "only the head words are the hub's");
  assert.equal(W.hubText("the gateway is down: gate 3"), "The gateway is down: gate 3", "a head word matches whole");
  assert.equal(W.hubText("cut after 10 minutes waiting on its gate, then more"), "Cut after 10 minutes waiting on its gate, then more");
  assert.equal(W.hubText("a gate's timeout and its script's together are at most 570000 ms"), "A gate's timeout and its script's together are at most 570000 ms", "a command's refusal is no run's message");
  assert.equal(W.hubText("Gate said no: the gate is shut"), "Gate said no: the gate is shut", "not the hub's head words");
  assert.equal(W.hubText("the gateway is down"), "The gateway is down");
  assert.equal(W.hubText(undefined), "");
  assert.equal(W.firstLine("\n  \nthe gate timed out\nmore"), "The check timed out");
});

// ------------------------------------------------------------------------------------------- the guard

test("guard: no output says undefined, null, NaN or [object, is a bare dash, or uses an em dash, en dash or middot", () => {
  const BAD = /\bundefined\b|\bnull\b|\bNaN\b|\[object|[\u2013\u2014\u00b7]/;
  const BARE = /^\s*[-\u2010-\u2015\u00b7\u2022]+\s*$/;
  const seen = [];
  const walk = (v, where) => {
    if (typeof v === "string") seen.push([v, where]);
    else if (typeof v === "number") assert.ok(Number.isFinite(v), `${where}: a number that is not one`);
    else if (Array.isArray(v)) v.forEach((x, i) => walk(x, `${where}[${i}]`));
    else if (v && typeof v === "object") for (const [k, x] of Object.entries(v)) walk(x, `${where}.${k}`);
  };
  const broken = [undefined, null, Number.NaN, {}, [], "", "null", "undefined", "-", 0, { kind: null }, { kind: "x", at: null }];
  const routines = [
    routine(),
    routine({ scope: ATLAS, state: "off" }),
    routine({ scope: { kind: "project", project: "p_gone" } }),
    routine({ when: { kind: "at", at: { times: [540, null, Number.NaN], days: ["mon", null] } } }),
    routine({ when: { kind: "every", interval: Number.NaN } }),
    routine({ when: { kind: "on", event: null, filter: { labels: [null, "x"], state: null, actor_kind: null, channel: null } } }),
    routine({ when: { kind: "watch", script: { kind: "argv", program: null, args: [null] }, runs_on: { kind: "node", node: null } } }),
    routine({ gate: { script: inline(null, null), runs_on: { kind: "kind", node_kind: null }, timeout_ms: null, mode: null, env_keys: [null] }, does: { kind: "script", script: { kind: "argv" }, runs_on: { kind: "place", place: null }, on_error: { prompt: null } } }),
    routine({ does: { kind: "turn", text: null, role: "ro_gone", to: { kind: null } }, settings: { target: "vm:", limits: { per_day: null, cap: Number.NaN }, ends: { kind: "on", date: null }, quiet: { from: null, to: 60 }, look_back: null } }),
    routine({ does: { kind: "check", name: null } }),
    routine({ when: null, does: null, settings: null, scope: null, runs: Number.NaN }),
    ...[
      { state: "stopped" },
      { state: "starting", node: "n_gone" },
      { state: "running", node: "n_sam", started_at: null },
      { state: "waiting", reason: null },
      { state: "waiting", node: "n_sam", reason: "undefined" },
      { state: "backoff", attempt: null, next_retry_at: Number.NaN, last_error: null },
      { state: "crashed", consecutive_failures: null, last_error: "null" },
      null,
    ].map((status) => watching(status)),
  ];
  const runs = [
    run(),
    run({ outcome: { kind: "error", stage: "script", message: "x" }, result: "failed", infra: true }),
    run({ result: "failed", infra: true, error: null }),
    run({ ended: null, started: null }),
    run({ summary: null, error: null, result: null }),
    run({ result: "missed", error: "null" }),
    run({ result: "failed", error: undefined }),
    run({ result: "test", summary: undefined }),
    run({ outcome: { kind: "skipped", reason: null, gate_ms: Number.NaN } }),
    run({ outcome: { kind: "script_ok", summary: null, duration_ms: null } }),
    run({ outcome: { kind: "error", stage: null, message: null } }),
    run({ outcome: { kind: "error", stage: "watch", message: "[object Object]" } }),
    run({ outcome: { kind: "triggered" }, trigger: { event: null, payloads: [null, "a"], coalesced: Number.NaN, dropped: null } }),
    run({ asked: true, gate_output: null }),
    run({ outcome: null, trigger: null, ended: Number.NaN }),
  ];
  for (const [i, r] of routines.entries()) {
    const at_ = `routine ${i}`;
    for (const n of [names, {}]) {
      walk(W.trigger(r, n), `${at_} trigger`);
      walk(W.triggerKind(r), `${at_} kind`);
      walk(W.does(r, n), `${at_} does`);
      walk(W.doesParts(r, n), `${at_} doesParts`);
      walk(W.who(r, n), `${at_} who`);
      walk(W.placeWords(r, n), `${at_} place`);
      walk(W.health(r, n), `${at_} health`);
      walk(W.projectOf(r, n), `${at_} project`);
      walk(W.runsOn(r.when?.runs_on, r, n), `${at_} runsOn`);
      walk(W.runsOn(r.gate?.runs_on, r, n), `${at_} gate runsOn`);
      walk(W.lastRun(r, runs, n), `${at_} last`);
      for (const [j, u] of runs.entries()) {
        walk(W.outcome(u, r, n), `${at_} run ${j} outcome`);
        walk(W.setOffBy(u, r), `${at_} run ${j} set off`);
        walk(W.checkOutput(u, r), `${at_} run ${j} check output`);
        walk(W.runFacts(u, r, NOW), `${at_} run ${j} facts`);
      }
    }
    walk(W.limits(r, NOW), `${at_} limits`);
    walk(W.stateWord(r), `${at_} state`);
    walk(W.noCheck(r), `${at_} noCheck`);
    walk(W.noScript(r), `${at_} noScript`);
    walk(W.noWake(r), `${at_} noWake`);
    walk(W.goesTo(r.does), `${at_} goesTo`);
    walk(W.ifItFails(r.does), `${at_} ifItFails`);
    walk(W.waits(r.when), `${at_} waits`);
    walk(W.filterFacts(r.when), `${at_} filter`);
    walk(W.program(r.gate?.script), `${at_} gate program`);
    walk(W.program(r.when?.script), `${at_} watch program`);
    walk(W.canRead(r.gate?.env_keys), `${at_} canRead`);
    walk(W.stopsAfter(r.gate?.timeout_ms, "check"), `${at_} stops`);
    walk(W.goesAhead(r.gate?.mode), `${at_} mode`);
    walk(W.quietHours(r.settings?.quiet), `${at_} quiet`);
    walk(W.ends(r.settings?.ends, NOW), `${at_} ends`);
  }
  for (const [j, u] of runs.entries()) {
    const c = W.carried(u);
    if (c) assert.equal(c.text, (u.trigger?.payloads ?? []).filter((x) => typeof x === "string").join("\n"), `run ${j}: the payloads word for word`);
    walk(c && { label: c.label, caption: c.caption }, `run ${j} carried`);
    walk(W.tookFact(u), `run ${j} took`);
    walk(W.runError(u), `run ${j} error`);
  }
  for (const b of broken) {
    const r = routine({ when: b, does: b, settings: b, scope: b, watch: b, running: b, gate: b && typeof b === "object" ? b : undefined });
    const u = run({ outcome: b, trigger: b, result: b, ended: b, started: b, summary: b, error: b, gate_output: b });
    for (const [name, f] of Object.entries(W)) {
      if (typeof f !== "function") continue;
      walk(f(b, b, b), `${name}(${String(b)})`);
    }
    walk(W.outcome(u, r, {}), `broken outcome ${String(b)}`);
    walk(W.health(r, {}), `broken health ${String(b)}`);
    walk(W.trigger(r, {}), `broken trigger ${String(b)}`);
    walk(W.does(r, {}), `broken does ${String(b)}`);
    walk(W.runFacts(u, r, NOW), `broken facts ${String(b)}`);
    walk(W.lastRun(r, [u], {}), `broken last ${String(b)}`);
    walk(W.ledgerCount(b, b), `broken ledger ${String(b)}`);
    walk(W.count(b, "run"), `broken count ${String(b)}`);
  }
  assert.ok(seen.length > 500, `the guard read ${seen.length} strings`);
  for (const [text, where] of seen) {
    assert.ok(!BAD.test(text), `${where}: ${JSON.stringify(text)}`);
    assert.ok(!BARE.test(text), `${where}: a bare dash`);
  }
});

test("plain prose: the module's own words name Pill, never pill.dev, and no wire name reaches a sentence", () => {
  assert.equal(W.doneBy("hub"), "Pill itself");
  const words = [
    ...Object.values(W.ACTORS),
    ...Object.values(W.GOES_TO),
    ...Object.values(W.EVENTS).flat(),
    ...Object.values(W.STAGES).flatMap((s) => [s.line, s.next]),
  ];
  for (const w of words) {
    assert.doesNotMatch(w, /pill\.dev|_|\b(?:gate|dispatch|triggered|script_ok|backoff|exit_code|project_default)\b/, w);
    assert.doesNotMatch(w, /[\u2013\u2014\u00b7]/, w);
  }
});
