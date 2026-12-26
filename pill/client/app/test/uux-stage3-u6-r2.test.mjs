// Unified Web UX, Wave U6-R2 (UNIFIED_SPEC 7.11 and section 9: Routines 2 to 5, 7 and N6). The list, a routine's page,
// the runs ledger, the form with each refusal at its field, and the review step whose "Approve and turn on" is what
// sends `routine.create`. The pure rules are run here (`runs/words`, `runs/target`, `asks/sweepApprove`); what only a
// page shows is checked in the source and the stylesheet. No browser, no hub: CI's browser-free selection runs it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { classify } from "../tools/list-unit-tests.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => readFileSync(resolve(SRC, p), "utf8");

const W = await load("runs/words");
const T = await load("runs/target");
const S = await load("asks/sweepApprove");
const ST = await load("runs/standing");

// The screens in one text: the shell, a routine's page and the form, then the list, the ledger and the shared acts.
const RUNS = ["Runs", "RoutineList", "RunLedger", "RoutineActs", "SchedulePicker"].map((f) => read(`runs/${f}.tsx`)).join("\n");
const PARTS = read("runs/RoutineParts.tsx");
const CSS = read("runs/runs2.css");

// ---------------------------------------------------------------------------------------------- samples

const NOW = new Date(2026, 11, 13, 10, 0, 0).getTime();
const today = (h, m) => new Date(2026, 11, 13, h, m, 0).getTime();
const names = {
  project: (id) => ({ p_atlas: "Atlas" })[id],
  machine: (id) => ({ n_sam: "Sam's Mac Studio", n_build: "Build box" })[id],
  place: (id) => ({ pl_home: "Home" })[id],
  role: (id) => ({ ro_work: "Workhorse" })[id],
  connection: (id) => ({ c_gh: "GitHub" })[id],
  now: NOW,
};
const WS = { kind: "workspace" };
const ATLAS = { kind: "project", project: "p_atlas" };
const inline = (content, interpreter = "/bin/bash") => ({ kind: "inline", interpreter, content });
const SCRIPT = Array.from({ length: 84 }, (_, i) => `echo ${i + 1}`).join("\n");
const routine = (over = {}) => ({ id: "r1", scope: WS, name: "Morning brief", state: "on", when: { kind: "manual" }, does: { kind: "turn", text: "Brief me" }, settings: { ends: { kind: "never" } }, runs: 0, ...over });
const run = (over = {}) => ({ id: "u1", routine: "r1", started: today(9, 0), ended: today(9, 0) + 2100, summary: "", ...over });

/** A routine with every fact the shipped page showed set. */
const shipped = routine({
  name: "Daily digest",
  reads: { connection: "c_gh", what: "issues" },
  when: { kind: "at", at: { times: [540], days: ["mon", "tue", "wed", "thu", "fri"] } },
  next_at: today(9, 0) + 86_400_000,
  does: { kind: "turn", text: "Sum up the night.", to: { kind: "new_thread" }, model: "claude-opus-5-5", effort: "high" },
  settings: { look_back: 3_600_000, quiet: { from: 1320, to: 420 }, ends: { kind: "after", runs: 30 }, limits: { per_day: 4, cap: 500 } },
  runs: 126,
});
/** A watching routine that runs a check and a script, its watcher crashed. */
const watching = routine({
  name: "Sort downloads",
  scope: ATLAS,
  when: { kind: "watch", script: { kind: "argv", program: "/usr/bin/fswatch", args: ["-0", "~/Downloads"] }, runs_on: { kind: "node", node: "n_sam" }, debounce_ms: 5000 },
  watch: { status: { state: "crashed", consecutive_failures: 5, last_error: "fswatch: not found" } },
  gate: { script: inline("test -s \"$1\""), runs_on: { kind: "node", node: "n_sam" }, env_keys: ["DEPLOY_TOKEN"], mode: "exit_code" },
  does: { kind: "script", script: inline(SCRIPT), runs_on: { kind: "node", node: "n_sam" }, timeout_ms: 120_000, on_error: { prompt: "It failed: look." } },
  skips_today: 9,
});
const JUNK = /\bundefined\b|\bnull\b|\bNaN\b|\[object/;
const labels = (sec) => sec.rows.map((r) => r.label);

// ------------------------------------------------------------------------------------ Routines 2: the parts

test("Routines 2: the health line is an icon and a word, the fault colour on one of them only", () => {
  assert.match(PARTS, /export function HealthLine/);
  assert.match(PARTS, /<Ic i=\{HEALTH_ICON\[props\.health\.icon\]\}/, "an icon, always");
  assert.match(PARTS, /class="rt-hl-w"[\s\S]*?\{props\.health\.word\}/, "and a word, always");
  assert.match(PARTS, /data-fault=\{fault\(\) \? on\(\) : undefined\}/, "one place for the fault: the icon or the word");
  for (const icon of ["stop", "power", "pulse", "pause", "loop", "fault"]) assert.ok(PARTS.includes(`${icon}: "i-`), `an icon for ${icon}`);
  assert.doesNotMatch(CSS, /border-radius:\s*50%/, "never a dot");
  // The stylesheet colours exactly one of the two.
  assert.match(CSS, /\.rt-hl\[data-fault="icon"\] > \.rt-hl-i[\s\S]*?color: var\(--u-fault\)/);
  assert.match(CSS, /\.rt-pane \[data-fault="word"\] \{\s*color: var\(--u-fault\)/);
});

test("Routines 2: the labelled picker row puts a refusal in the hint's place and the program in the kit's code block", () => {
  assert.match(PARTS, /export function PickRow/);
  assert.match(PARTS, /data-state=\{props\.error \? "error" : undefined\}/);
  assert.match(PARTS, /const said = \(\) => props\.error \|\| props\.hint/, "the refusal takes the hint's place");
  assert.match(PARTS, /import \{ Code \} from "\.\.\/kit\/Code"/, "K1, the kit's code block");
  assert.match(PARTS, /compact/, "compact: 8 lines past 12");
  assert.ok(!/from "\.\.\/kit\/[^"]+";/.test(RUNS.replace(/from "\.\.\/kit\/(Page|PhoneFoot|Button|States|Field|Menu|ContextMenu|Sheet|Row|Toast|say)";/g, "")), "the kit is only read, never changed");
});

// ------------------------------------------------------------------------------------- Routines 3: the list

test("Routines 3: a row reads name, when, what it does, last run and next run, in that order, as one link; its menu beside it", () => {
  const r = listRow(watching, [run({ outcome: { kind: "error", stage: "script", message: "exit 1" }, result: "failed" })]);
  assert.equal(r.name, "Sort downloads");
  assert.equal(r.trigger, "Watching with a program on Sam's Mac Studio");
  assert.equal(r.does, "Runs a check, then a script, on Sam's Mac Studio");
  assert.equal(r.health.word, "Crashed");
  assert.equal(r.last.word, "Failed");
  assert.equal(r.last.fault, false, "the crashed watcher's icon is the row's one fault mark");
  assert.deepEqual(r.end, { word: "Crashed", fault: true });
  // The desktop row: one <a> holding its cells in that order.
  const row = RUNS.slice(RUNS.indexOf('<a class="rt-row"') + 2, RUNS.indexOf("</a>", RUNS.indexOf('<a class="rt-row"')));
  const order = ["rt-c1", "cadence(r())", "rt-c2", "<Steps", "lands(r()", "rt-c3", "last().word", "rt-c4", "next().word", "rt-c5", "end().word"].map((k) => row.indexOf(k));
  assert.ok(order.every((x, i) => x > 0 && (i === 0 || x > order[i - 1])), `cells in order: ${order}`);
  assert.equal((row.match(/<a /g) ?? []).length, 0, "no link inside the link");
  assert.doesNotMatch(row, /<button|<Menu/, "nothing else to press in the row");
  assert.match(RUNS, /<\/a>\s*<span class="rt-m">\s*<Menu label=\{`Actions for \$\{x\(\)\.name\}`\}/, "its menu is the row's sibling");
});

test("Routines 3: the end word is the one that most needs saying, a fault in the fault colour", () => {
  const listRowOf = (r, runs = []) => W.endWord(r, runs, names);
  assert.deepEqual(listRowOf(routine({ state: "off" })), { word: "Off", fault: false });
  assert.deepEqual(listRowOf(routine({ state: "test" })), { word: "Testing", fault: false });
  assert.deepEqual(listRowOf(routine(), [run({ result: "failed", error: "boom" })]), { word: "Failed", fault: true });
  assert.deepEqual(listRowOf(routine()), { word: "Not run yet", fault: false });
  assert.deepEqual(listRowOf(routine({ when: { kind: "watch", script: inline("x") }, watch: { status: { state: "running", started_at: today(8, 0) } } })), { word: "Running", fault: false });
  // A failed run with a healthy watcher: the word of the failed run is the fault.
  const r = W.listRow(routine({ when: { kind: "watch", script: inline("x") }, watch: { status: { state: "running" } } }), [run({ result: "failed" })], names);
  assert.equal(r.last.fault, true);
  assert.equal(r.health.fault, undefined);
});

function listRow(r, runs) {
  return W.listRow(r, runs, names);
}

test("Routines 3: the list takes the wide column, 48px rows that fold at 960 and 680 of pane, a phone row of 56", () => {
  assert.match(RUNS, /title="Routines"[\s\S]{0,80}layout="wide"/);
  assert.match(CSS, /grid-template-columns: 18px minmax\(0, 5fr\) minmax\(0, 4fr\) minmax\(0, 3fr\) minmax\(0, 3fr\)/);
  assert.match(CSS, /\.rt-row \{[^}]*min-height: var\(--u-row-2\)/, "48 on the desktop (--u-row-2), 56 on the phone");
  assert.match(CSS, /container: rt \/ inline-size/, "the pane is the measure, never the window");
  assert.match(CSS, /@container rt \(max-width: 959\.98px\)[\s\S]*?\.rt-row > \.rt-c2 \{\s*display: none/, "what it does goes first");
  assert.match(CSS, /@container rt \(max-width: 679\.98px\)[\s\S]*?\.rt-row > :is\(\.rt-c3, \.rt-c4\) \{\s*display: none/, "then one thing at its end");
  assert.doesNotMatch(CSS, /@media[^{]*width/, "no window-width query");
  // The phone: the same row, folded; the name in the bar with no large title, the bar ends in a "New routine" icon.
  assert.match(CSS, /html\[data-u-at="phone"\] \{\s*\.rt-head,\s*\.rt-row > :is\(\.rt-c2, \.rt-c3, \.rt-c4\) \{\s*display: none/);
  assert.match(RUNS, /<IconBtn icon="i-plus" label="New routine"/);
  assert.match(RUNS, /<Btn icon="i-plus" onClick=\{props\.make\}>New routine<\/Btn>/, "the bar's action is flat, as every screen's is");
  assert.doesNotMatch(RUNS, /class="mh"|class="pgh"|u-large/, "no large title");
  // The head row is hidden from a screen reader.
  assert.match(RUNS, /<div class="rt-head" aria-hidden="true">\s*<span \/>\s*<span>Routine<\/span>\s*<span>Does<\/span>\s*<span>Last run<\/span>\s*<span>Next run<\/span>/);
});

test("Routines 3: loading, empty and failed", () => {
  assert.match(RUNS, /<Skeleton lines=\{6\} \/>/);
  assert.match(RUNS, /title="No routines yet"/);
  assert.match(RUNS, /text="A routine does something for you at set times, when something happens, or when a watcher sees a change\."/);
  assert.match(RUNS, /<Fail text="Routines did not load\. Check the connection and try again\." onRetry=/);
  assert.match(RUNS, /title="Routine not found" text="It may have been removed\."[\s\S]{0,80}Back to Routines/);
});

// -------------------------------------------------------------------------------------- Routines 4: the page

test("Routines 4: the sections, in order, beside the runs on a wide pane", () => {
  const secs = W.pageSections(shipped, names);
  assert.deepEqual(secs.map((s) => s.title), ["Trigger", "Check first", "Script", "Wakes", "Limits"]);
  assert.match(RUNS, /<Page title=\{str\(props\.r\.name\) \|\| "Routine"\} layout="wide"/);
  // Runs and Setup: both at 920 of pane, one at a time under it, by the choice over them.
  assert.match(CSS, /@container rt \(min-width: 920px\) \{\s*\.rt-tabs \{\s*display: none/);
  assert.match(CSS, /\.rt-cols\[data-tab="runs"\] > \.rt-col-setup,\s*\.rt-cols\[data-tab="setup"\] > \.rt-col-runs \{\s*display: none/);
  // The shipped threads are under the ledger, headed "Threads".
  assert.match(RUNS, /<h2 id=\{ids\.runs\}>Runs<\/h2>\s*<Ledger[\s\S]*?<RunThreads[^>]*heading/);
  assert.match(RUNS, /<h3 class="rt-th-h">Threads<\/h3>/);
});

test("Routines 4: every fact the shipped page showed is still there (point F)", () => {
  const secs = W.pageSections(shipped, { ...names, goesTo: () => "A new thread" });
  const [trigger, , , wakes, limits] = secs;
  // Shipped: When, Next, Model, Effort, Looks back, Quiet, Ends, Reads, Goes to, the note, Test only, the threads.
  assert.deepEqual(labels(trigger), ["Kind", "Reads", "Looks back", "Runs", "Next", "Quiet hours"]);
  assert.equal(trigger.rows[1].value.text, "GitHub");
  assert.equal(trigger.rows[2].value.text, "1 hour");
  assert.equal(trigger.rows[3].value.text, "Every weekday at 09:00", "When, as a sentence");
  assert.equal(trigger.rows[4].value.text, "14 Dec, 09:00");
  assert.equal(trigger.rows[5].value.text, "22:00 to 07:00");
  assert.deepEqual(labels(wakes), ["Who", "Goes to", "Place", "Model", "Effort", "Says"]);
  assert.equal(wakes.rows[3].value.text, "claude-opus-5-5");
  assert.equal(wakes.rows[4].value.text, "High");
  assert.equal(wakes.rows[5].value.text, "Sum up the night.");
  assert.deepEqual(labels(limits), ["Runs a day", "Runs in all", "Runs so far", "Ends"]);
  assert.equal(limits.rows[3].value.text, "After 30 runs");
  // The note, "On test" (the shipped "Test only") and the threads are the screen's; the next run is its band's.
  assert.match(RUNS, /<p class="rt-note">\{str\(props\.r\.note\)\}<\/p>/);
  assert.equal(ST.standing(routine({ state: "test" }), [], names).word, "On test");
  assert.match(RUNS, /<dt>Next run<\/dt>/);
  assert.match(RUNS, /<h2 id=\{ids\.says\}>Instructions<\/h2>/, "what it is told, first and by its own name");
  assert.match(RUNS, /<RunThreads routine=\{id\(\)\}/);
  // Goes to opens a thread it names.
  const named = W.pageSections(routine({ does: { kind: "turn", text: "Go", to: { kind: "thread", thread: "t_journal" } } }), { ...names, goesTo: () => "Journal" });
  assert.deepEqual(named[3].rows.find((r) => r.label === "Goes to").value, { kind: "text", text: "Journal", open: { thread: "t_journal" } });
  // A task in an outcome put off for later says "Later" beside it, as the pickers do; in an open one, nothing.
  const filing = routine({ does: { kind: "turn", text: "Go", to: { kind: "new_task", outcome: "o_offline" } } });
  const goes = (tag) => W.pageSections(filing, { ...names, goesTo: () => "A new task in Offline mode", goesToTag: () => tag });
  assert.deepEqual(goes("Later")[3].rows.find((r) => r.label === "Goes to").value, { kind: "text", text: "A new task in Offline mode", tag: "Later" });
  assert.deepEqual(goes("")[3].rows.find((r) => r.label === "Goes to").value, { kind: "text", text: "A new task in Offline mode" });
  assert.match(W.pageText(goes("Later")), /Later/);
  assert.match(RUNS, /tag: \(\) => \(outcome_\(\)\?\.state === "later" \? "Later" : ""\)/);
  assert.match(RUNS, /goesToTag: goes\.tag/);
  assert.match(PARTS, /<span class="u-sr">, <\/span> <Chip class="rt-tag">\{tag\(\)\}<\/Chip>/, "the kit's chip, set apart for a screen reader");
  // The chip is held to the value's last word, so it never wraps onto a line by itself.
  assert.deepEqual(W.beforeLastWord("A new task in Offline mode"), ["A new task in Offline ", "mode"]);
  assert.deepEqual(W.beforeLastWord("Offline"), ["", "Offline"]);
  assert.deepEqual(W.beforeLastWord(""), ["", ""]);
  // Written without spaces, it has a last word all the same; one too long for a phone's line wraps as it will.
  const [before, last] = W.beforeLastWord("オフラインモードを全拠点で使えるようにする");
  assert.ok(before && last && last.length <= 4, `${before}|${last}`);
  assert.deepEqual(W.beforeLastWord(`Move ${"x".repeat(40)}`), [`Move ${"x".repeat(40)}`, ""]);
  // It keeps its marks: the cut is only where a line may break, never before a mark alone (WebKit then overflows).
  for (const [before, last] of [
    ["تحسين الأداء ", "العام؟"],
    ["تحسين الأداء ", "(العام)"],
    ["کارکردگی بہتر ", "کریں۔"],
    ["שיפור הביצועים ", "עכשיו!"],
    ["Rethink the onboarding ", "tour!"],
    ["", "する。"],
    ["Ship the cafe\u0301 ", "re\u0301sume\u0301"],
    // A no-break space is no place to break: the word before it comes too.
    ["Prêt pour ", "demain\u00a0!"],
    ["Prêt pour ", "demain\u202f!"],
  ])
    assert.deepEqual(W.beforeLastWord(before + last), [before, last]);
  assert.deepEqual(W.beforeLastWord("Read https://example.com/notes/offline"), ["Read https://example.com/notes/offline", ""], "a long address is not held");
  for (const none of [undefined, null, "   "]) assert.equal(W.beforeLastWord(none).join("").trim(), "");
});

test("Routines 4: a watching routine, its check and its script, every block on its row", () => {
  const [trigger, check, script, wakes, limits] = W.pageSections(watching, names);
  assert.deepEqual(labels(trigger), ["Kind", "Watcher", "Last error", "Watches", "Runs on", "Can read", "Waits", "Folder", "Program"]);
  const h = trigger.rows[1];
  assert.equal(h.value.kind, "health");
  assert.equal(h.value.crashed, true, "crashed: the page offers Turn off and on");
  assert.match(h.help, /failed 5 times in a row/);
  assert.equal(trigger.rows[2].value.text, "fswatch: not found");
  assert.equal(trigger.rows[8].value.text, "/usr/bin/fswatch\n-0\n~/Downloads", "a program over its path and arguments");
  assert.deepEqual(labels(check), ["Goes ahead when", "Runs on", "Can read", "Stops after", "Skipped today", "Written in"]);
  assert.deepEqual([check.rows[0].value.text, check.rows[0].help], ["It exits with 0", "Skips when it exits with 1"], "its label is not said again");
  assert.deepEqual(check.rows[2].value, { kind: "keys", names: ["DEPLOY_TOKEN"], text: "Names only, never values" });
  assert.equal(check.rows[4].value.text, "9 runs, no tokens used");
  assert.deepEqual(labels(script), ["Runs on", "Can read", "Stops after", "If it fails", "Written in"]);
  assert.equal(script.rows[0].value.icon, "laptop", "a program runs on a machine");
  assert.equal(script.rows[2].value.text, "2 minutes");
  assert.equal(script.rows[3].value.kind, "quote");
  assert.equal(script.rows[4].value.caption, "bash, 84 lines");
  assert.equal(script.rows[4].value.copy, "Copy the script");
  assert.ok(!labels(script).includes("Script"), "a program's row is never named Script");
  assert.deepEqual(wakes.rows, []);
  assert.deepEqual(wakes.none, ["Nobody, unless the script fails.", 'Then an agent is woken with the words under "If it fails".']);
  assert.deepEqual(labels(limits), ["Runs a day", "Runs so far", "Ends"]);
  assert.match(RUNS, /restart=\{\(\) => void restart\(\)\}/);
  assert.match(RUNS, /Restart watcher/, "one press, over the page");
});

test("Routines 4: an unset value is a word or its row is left out, never a dash", () => {
  const bare = routine({ when: { kind: "on", event: "item.closed" }, does: { kind: "turn", text: "" }, settings: {} });
  const secs = W.pageSections(bare, names);
  assert.deepEqual(labels(secs[0]), ["Kind", "When", "Done by", "Waits"], "each unset filter left out; Done by reads Anyone");
  assert.equal(secs[0].rows[2].value.text, "Anyone");
  assert.deepEqual(secs[1].none, ["No check. Every trigger starts a run."]);
  assert.deepEqual(secs[2].none, ["No script. This routine only wakes an agent."]);
  assert.equal(secs[3].rows.find((r) => r.label === "Place").value.text, "The usual place");
  assert.ok(!labels(secs[3]).includes("Says"), "nothing said: the row is left out");
  assert.deepEqual(labels(secs[4]), ["Runs a day", "Runs so far"]);
  assert.equal(secs[4].rows[0].value.text, "No limit");
  // Every routine here, and broken ones, read without a missing value or a dash anywhere.
  const broken = [
    shipped,
    watching,
    bare,
    routine({ when: null, does: null, settings: null, gate: null, watch: null }),
    routine({ when: { kind: "every", interval: Number.NaN }, settings: { quiet: { from: null, to: undefined }, ends: { kind: "on", date: "x" }, limits: { per_day: null } } }),
    routine({ when: { kind: "watch", script: { kind: "argv", program: null, args: [null, {}] } }, does: { kind: "script", script: { kind: "inline", interpreter: null, content: null } } }),
    routine({ when: { kind: "nope" }, reads: { connection: "gone" }, does: { kind: "turn", text: "-", model: "null", effort: "undefined", to: { kind: "task", item: "i" } } }),
  ];
  for (const r of broken) {
    const t = W.pageText(W.pageSections(r, names));
    assert.doesNotMatch(t, JUNK, `${r.name}: ${t.match(JUNK)?.[0]}`);
    for (const line of t.split("\n")) assert.doesNotMatch(line.trim(), /^[-‐-―·]+$/, `${r.name}: a bare dash`);
    for (const s of W.pageSections(r, names)) for (const row of s.rows) if (row.value.kind === "text") assert.ok(row.value.text.trim(), `${s.title} ${row.label}: drawn empty`);
  }
  assert.doesNotMatch(RUNS, /[>"]\s*[—–]\s*[<"]|>\s*-\s*</, "no dash drawn for a value in the screen's source");
});

test("Routines 4: Test run (asks first, and puts it back), Remove routine (asks first), Run now while a run is going", () => {
  assert.match(RUNS, /\{ value: "test", label: "Test run"/);
  assert.match(RUNS, /\{ value: "stay", label: "Test without running"/, "what a hub that offers no Test run has, and a routine its reader runs");
  assert.match(RUNS, /\{ value: "remove", label: "Remove routine", icon: "i-trash", danger: true \}/);
  // On test, one run, and back as it was: never left on test unasked, whatever the run answered.
  // What each answer leads to is run in routines-test-run.test.mjs, and on a real hub in routines-safety-browser.test.mjs.
  assert.match(RUNS.slice(RUNS.indexOf("function TestSheet(")), /await testRun\(r, stay\(\), \{ send, once: testsOnce, online: \(\) => status\(\)\?\.line === "open" \}\)/);
  const test = read("runs/testRun.ts");
  const order = ['send("routine.test"', 'send("routine.run_now"', 'if (stay || was === "test") return why;', 'send(was === "off" ? "routine.turn_off" : "routine.turn_on"'].map((k) => test.indexOf(k));
  assert.ok(order.every((x, i) => x > 0 && (i === 0 || x > order[i - 1])), `${order}`);
  assert.match(test, /\{ expect: \[\{ row: \{ kind: "routine", id: routine \}, rev \}\] \}/, "each for the routine as it was seen");
  assert.match(RUNS, /rm\.act\("routine\.remove", \{ routine: str\(r\(\)\.id\) \}\)/);
  assert.match(RUNS, /<Confirm[\s\S]*?title="Remove routine\?"[\s\S]*?ok="Remove routine"/, "remove asks first (ruling 19)");
  assert.match(RUNS, /aria-disabled=\{props\.r\.running \|\| run\.busy\(\) \? "true" : undefined\}[^>]*aria-describedby=\{props\.r\.running \? busyId : undefined\}/);
  assert.match(RUNS, /toast\("A run is going\. Run it again when that one ends\."\)/);
  assert.match(RUNS, /setSaid\(v \? "Resumed" : "Paused"\)/);
  assert.match(RUNS, /<Live text=\{said\(\)\} \/>/, "said in a polite live region");
  const going = W.outcome({ id: "u9", ended: null }, routine({ running: { run: "u9", stage: "gate" } }), names);
  assert.equal(going.line, "Running the check");
  // A block goes under its name under 560px of pane.
  assert.match(CSS, /@container rt \(max-width: 559\.98px\)[\s\S]*?\.u-facts > \.long \{\s*grid-template-columns: minmax\(0, 1fr\)/);
});

// ---------------------------------------------------------------------------------------- Routines 5: the runs

test("Routines 5: ten rows at a time, '10 of 126 runs' and 'Show 10 more'", () => {
  assert.equal(W.LEDGER_PAGE, 10);
  assert.equal(W.SHOW_MORE, "Show 10 more");
  assert.equal(W.ledgerCount(10, W.ledgerTotal(shipped, 11)), "10 of 126 runs");
  assert.equal(W.ledgerTotal(routine({ runs: 3 }), 12), 12, "missed and test runs count once held");
  assert.equal(W.ledgerCount(0, 0), "Not run yet");
  assert.match(RUNS, /limit: n\(\)/);
  assert.match(RUNS, /useRunsOf\(\(\) => str\(props\.r\.id\), \(\) => shown\(\) \+ 1\)/, "one more than shown, to know there are more");
  assert.match(RUNS, /setShown\(shown\(\) \+ LEDGER_PAGE\)/);
  assert.match(RUNS, /requestAnimationFrame\(\(\) => moreBtn\?\.focus\(\)\)/, "after Show 10 more the focus stays on the button");
});

test("Routines 5: a run opens in place on the desktop and keeps the focus; the phone pushes its own screen", () => {
  assert.match(RUNS, /<button type="button" class="rt-run" data-k=\{id\(\)\} aria-expanded=\{props\.open \? "true" : "false"\} aria-controls=\{props\.open \? did\(\) : undefined\}/);
  assert.match(RUNS, /The opened row keeps the focus[\s\S]*?\.focus\(\)/);
  assert.match(RUNS, /onClick=\{\(\) => props\.push\(id\(\)\)\}/);
  assert.match(RUNS, /title="Run not found" text="Old runs are not kept for ever\."/);
  assert.match(CSS, /grid-template-columns: var\(--rt-when\) minmax\(0, 1fr\) minmax\(0, auto\) 16px/);
  // Under its day a run says its clock alone.
  assert.match(CSS, /--rt-when: 44px/);
  assert.match(RUNS, /<h3 class="rt-day-h">\{d\(\)\.title\}<\/h3>/);
  assert.match(CSS, /@container rt \(max-width: 559\.98px\)[\s\S]*?grid-template-columns: var\(--rt-when\) minmax\(0, 1fr\) 16px[\s\S]*?\.rt-rs \{\s*display: none/);
  // Watcher history (Routines 6) stays out until the hub serves it (G24).
  assert.doesNotMatch(RUNS, /Watcher history/);
});

test("Routines 5 (#32564 alignment): the ledger, its run and the list keep the column's edges; an error wraps", () => {
  // A row's words on the column's edges, its box 12 outside them; a run opened adds no inset of its own.
  assert.match(CSS, /\.rt-run \{[^}]*width: calc\(100% \+ 24px\);[^}]*margin-inline: -12px;[^}]*padding: calc\(\(var\(--u-row\) - 20px\) \/ 2\) 12px;/);
  assert.match(CSS, /\.rt-led \.rt-det \{\s*padding: 4px 0 16px;/);
  assert.doesNotMatch(CSS, /\.rt-more > \.rt-q:first-child/);
  // The list's head and rules on the column's edges, its row's box alone 12 outside them; the board's hairline not twice.
  assert.match(CSS, /\.rt-list > li \+ li::before \{\s*content: none;/);
  assert.match(CSS, /html\[data-u-at="desk"\] \.rt-li \{\s*margin-inline: -12px;/);
  assert.match(CSS, /html\[data-u-at="desk"\] :is\(\.rt-row, \.rt-run, \.rt-threads \.rtr\) \{\s*outline-offset: -2px;/);
  // What a run came to is on its own line at every width, and the next step keeps the outcome's line in a narrow pane.
  assert.match(CSS, /\.rt-ro > \.rt-q \{\s*display: block;/);
  // The run's screen: icon and title on one line, what it came to under them on the page's edge.
  assert.match(RUNS, /<div class="rt-lead">\s*<div class="rt-lead-h" data-fault=\{x\(\)\.fault \? "icon" : undefined\}>\s*<Ic [^>]*\/>\s*<h2>\{x\(\)\.line\}<\/h2>\s*<\/div>\s*\{\/\*[^*]*\*\/\}\s*<Show when=\{x\(\)\.detail && !runError\(run\(\)!\)\}>\s*<p class="rt-q">/);
  // Said once: a run opened (or the phone's run screen) leaves its error to the Error block below it.
  assert.match(RUNS, /<Show when=\{o\(\)\.detail && !props\.within && !\(props\.open && runError\(x\(\)\)\)\}>\s*<span class="rt-q">/);
  // A run's Error is words: it wraps on the block's width, never scrolls sideways.
  assert.match(RUNS, /<Block [^>]*wrap=\{x\(\)\.label === "Error"\} \/>/);
});

test("Routines 5: a run's detail: the next step, the facts, then the blocks", () => {
  const r = routine({ gate: { script: inline("x") } });
  const failed = W.runDetail(run({ outcome: { kind: "error", stage: "gate", message: "the gate exited with code 2: no such file" }, result: "failed" }), r, names);
  assert.equal(failed.next, "The check went wrong, so nothing ran. Fix the check, then run the routine again.");
  assert.deepEqual(failed.facts.map((f) => f.label), ["Started", "Took"]);
  assert.deepEqual(failed.blocks.map((b) => b.label), ["Error"]);
  assert.match(failed.blocks[0].text, /^The check exited with code 2: no such file$/, "the hub's gate reads the check");
  const skipped = W.runDetail(run({ outcome: { kind: "skipped", reason: "nothing new", gate_ms: 400 }, result: "skipped" }), r, names);
  assert.equal(skipped.next, "");
  assert.deepEqual(skipped.facts.map((f) => [f.label, f.value]), [["Started", "09:00"], ["Check took", "under 1 s"], ["Tokens", "None used"]]);
  const watched = W.runDetail(run({ outcome: { kind: "triggered" }, gate_output: "", trigger: { event: "watch", payloads: ["a.pdf", "b.pdf"], coalesced: 1 } }), r, names);
  assert.deepEqual(watched.blocks.map((b) => b.label), ["Check output", "Watcher printed"]);
  assert.equal(watched.blocks[0].value, "Nothing");
  assert.equal(watched.blocks[1].caption, "2 lines in this run");
});

// ----------------------------------------------------------------------------------------- Routines 7: the form

const draft = (over = {}) => ({ ...T.draftOf(null), name: "Sort", says: "Look.", ...over });
const prog = (over = {}) => ({ ...T.blankProg(), content: "echo hi", ...over });
const fields = (d, ctx) => T.refusals(d, ctx).map((r) => r.field);
const said = (d, field, ctx) => T.refusals(d, ctx).find((r) => r.field === field)?.text;

test("Routines 7: a new routine's draft is clean; its refusals come in the form's order", () => {
  assert.deepEqual(T.refusals(draft()), []);
  const bad = draft({ name: " ", times: "soon", says: "", wake: true, perDay: "0" });
  assert.deepEqual(fields(bad), ["name", "times", "says", "perDay"]);
  assert.equal(T.toFix(4), "4 things to fix before this can be saved");
  assert.equal(T.toFix(1), "1 thing to fix before this can be saved");
});

test("Routines 7: every refusal of the chapter, at its field, in its words", () => {
  assert.equal(said(draft({ name: "" }), "name"), "Give the routine a name");
  assert.equal(said(draft({ times: "25:00" }), "times"), "Write the times like 9:00 or 13:30");
  assert.equal(said(draft({ times: "" }), "times"), "Write the times like 9:00 or 13:30");
  assert.equal(said(draft({ runs: "every", every: "30 seconds" }), "every"), "A routine runs once a minute at most. Write it like 15 minutes or 6 hours");
  assert.equal(said(draft({ runs: "every", every: "soon" }), "every"), "A routine runs once a minute at most. Write it like 15 minutes or 6 hours");
  assert.equal(said(draft({ starts: "event", wait: "0" }), "wait"), "Wait from 1 second to 1 hour");
  assert.equal(said(draft({ starts: "event", wait: "3601" }), "wait"), "Wait from 1 second to 1 hour");
  assert.equal(said(draft({ starts: "event", labels: Array.from({ length: 17 }, (_, i) => `l${i}`).join(", ") }), "labels"), "16 labels at most");
  for (const slot of ["watcher", "check", "script"]) {
    const on = slot === "watcher" ? { starts: "watch", watcher: prog({ content: "" }) } : slot === "check" ? { check: true, gate: prog({ content: "" }) } : { script: true, prog: prog({ content: " " }) };
    assert.equal(said(draft(on), `${slot}.content`), `Write the ${slot}`);
  }
  assert.equal(said(draft({ script: true, prog: prog({ content: "x".repeat(65_536 + 1_204) }) }), "script.content"), "The script is 1,204 bytes too long. 65,536 at most");
  for (const program of ["", " /bin/x", "bin/x", `/${"x".repeat(1024)}`]) assert.equal(said(draft({ script: true, prog: prog({ kind: "argv", program }) }), "script.program"), "Give the program’s full path, with no spaces around it");
  assert.equal(said(draft({ script: true, prog: prog({ kind: "argv", program: "/bin/x", args: Array.from({ length: 65 }, (_, i) => `a${i}`).join("\n") }) }), "script.args"), "A program takes 64 arguments at most");
  assert.equal(said(draft({ check: true, gate: prog({ canRead: Array.from({ length: 33 }, (_, i) => `K${i}`).join(" ") }) }), "check.canRead"), "A program can read 32 secrets at most");
  assert.equal(said(draft({ check: true, gate: prog({ canRead: "9LIVES" }) }), "check.canRead"), "9LIVES is not a name: use letters, digits and _, not starting with a digit. Name a secret, never give its value");
  assert.equal(said(draft({ check: true, gate: prog({ canRead: "PILL_ROUTINE_ID" }) }), "check.canRead"), "PILL_ROUTINE_ID: names starting with PILL_ are set by pill.dev itself");
  for (const k of ["PATH", "LD_PRELOAD", "BASH_ENV", "DYLD_X", "PYTHONPATH"]) assert.equal(said(draft({ check: true, gate: prog({ canRead: k }) }), "check.canRead"), `${k} changes what a shell or loader runs, so a program is never given it`);
  assert.equal(said(draft({ check: true, gate: prog({ canRead: "A_TOKEN, A_TOKEN" }) }), "check.canRead"), "A_TOKEN is named twice");
  assert.equal(said(draft({ check: true, gate: prog({ stopAfter: "301" }) }), "check.stopAfter"), "Stop the check after 1 to 300 seconds");
  assert.equal(said(draft({ script: true, prog: prog({ stopAfter: "571" }) }), "script.stopAfter"), "Stop the script after 1 to 570 seconds");
  assert.equal(said(draft({ check: true, gate: prog({ stopAfter: "300" }), script: true, prog: prog({ stopAfter: "300" }) }), "foot"), "The check and the script together may take 570 seconds at most");
  assert.equal(said(draft({ script: false, wake: false }), "does"), "Choose what it does: a script, an agent, or both");
  assert.equal(said(draft({ says: "" }), "says"), "Say what the agent should do");
  assert.equal(said(draft({ script: true, prog: prog(), wake: true, says: "" }), "says"), "Say what the agent should do", "a script's wake on failure needs its words too");
  assert.equal(said(draft({ perDay: "0" }), "perDay"), "A limit is 1 at least");
  assert.equal(said(draft(), "target", { target: { kind: "thread" }, inProject: true }), "Choose a discussion");
  assert.equal(said(draft(), "target", { target: { kind: "task" }, inProject: true }), "Choose a task");
  // A limit is never printed in a hint: only the refusals above carry a number.
  const form = RUNS.slice(RUNS.indexOf("function RoutineForm"));
  // The form and its field components (the program editor and the waits hold most of its hints).
  const fieldsAndForm = RUNS.slice(RUNS.indexOf("// ---- The form's fields"), RUNS.indexOf("function Review("));
  const hints = [...(fieldsAndForm.match(/hint="[^"]*"/g) ?? []), ...(fieldsAndForm.match(/hint=\{`[^`]*`\}/g) ?? []), T.CHECK_HINT];
  assert.ok(hints.length >= 11, `the form's hints are read: ${hints.length}`);
  for (const hint of hints) assert.doesNotMatch(hint, /\b(16|32|64|300|570|1,?024|65,?536|3,?600|100,?000)\b/, hint);
});

test("Routines 7: a refused save moves the focus to the first refused field and says why", () => {
  assert.match(RUNS, /const list = found\(\);\s*if \(list\.length\) \{\s*setTried\(true\);\s*focusFirst\(list\);\s*return;/);
  assert.match(RUNS, /querySelector<HTMLElement>\(`\[data-field="\$\{CSS\.escape\(x\.field\)\}"\]`\)/);
  assert.match(RUNS, /compareDocumentPosition/, "the first as the form draws them");
  assert.match(RUNS, /aria-invalid=\{invalid\(error\(\)\)\}/, "each refused field says so");
  assert.match(RUNS, /toFix\(shownRefusals\(\)\.length\)/, "the foot counts them");
  assert.match(RUNS, /useAct\(r \? "Not saved" : "Not made", \(reason\) => hubText\(reason\)\)/, "an unforeseen refusal, word for word");
  // Every field the refusals name is drawn with that key.
  for (const key of ["name", "times", "every", "wait", "labels", "says", "perDay", "does", "target"]) assert.ok(RUNS.includes(`"${key}"`), key);
  for (const key of ["content", "program", "args", "canRead", "stopAfter"]) assert.ok(RUNS.includes(`fid={f("${key}")}`), key);
});

test("Routines 7: the form's words, buttons and the draft to the wire and back", () => {
  assert.equal(T.saveLabel(draft(), false), "Make routine");
  assert.equal(T.saveLabel(draft({ check: true, script: true }), false), "Review 2 programs");
  assert.equal(T.saveLabel(draft({ starts: "watch" }), false), "Review 1 program");
  assert.equal(T.saveLabel(draft({ script: true }), true), "Save");
  assert.equal(T.doesLine(draft({ script: true, wake: true })), "With both on, the agent is woken only if the script fails.");
  assert.equal(T.doesLine(draft({ script: true, wake: false })), "Runs the script and wakes nobody.");
  assert.equal(T.doesLine(draft()), "Wakes the agent on every run.");
  assert.equal(T.everyMs("15 minutes"), 900_000);
  assert.equal(T.everyMs("1 hour and 30 minutes"), 5_400_000);
  assert.equal(T.everyMs("6 h"), 21_600_000);
  assert.equal(T.everyText(5_400_000), "1 hour and 30 minutes");
  assert.deepEqual(T.timesOf("13:30, 9:00, 9:00"), [540, 810]);
  // A watching routine with a check and a script, to the wire and back again, unchanged.
  const d = T.draftOf(watching);
  assert.equal(d.starts, "watch");
  assert.equal(d.watcher.kind, "argv");
  assert.equal(d.mode, "exit_code");
  assert.equal(d.prog.stopAfter, "120");
  assert.equal(d.says, "It failed: look.");
  const a = T.draftArgs(d, {}, watching.settings, watching);
  assert.deepEqual(a.when, { kind: "watch", script: { kind: "argv", program: "/usr/bin/fswatch", args: ["-0", "~/Downloads"] }, runs_on: { kind: "node", node: "n_sam" }, debounce_ms: 5000, coalesce: true });
  assert.deepEqual(a.gate, { script: inline('test -s "$1"'), runs_on: { kind: "node", node: "n_sam" }, env_keys: ["DEPLOY_TOKEN"], mode: "exit_code" });
  assert.deepEqual(a.does, { kind: "script", script: inline(SCRIPT), runs_on: { kind: "node", node: "n_sam" }, timeout_ms: 120_000, on_error: { prompt: "It failed: look." } });
  const s = T.draftArgs(T.draftOf(shipped), { kind: "turn", to: { kind: "new_thread" }, model: "m" }, shipped.settings, shipped);
  assert.deepEqual(s.when, { kind: "at", at: { times: [540], days: ["mon", "tue", "wed", "thu", "fri"] } });
  assert.deepEqual(s.does, { kind: "turn", to: { kind: "new_thread" }, model: "m", text: "Sum up the night." });
  assert.equal(s.gate, null, "a change with no check clears it");
  assert.deepEqual(s.settings.limits, { per_day: 4, cap: 500 }, "the cap kept, the day's limit as typed");
});

// ------------------------------------------------------------------------------------------- N6: the review step

test("N6: a new routine with programs is shown in the script approval card before routine.create is sent", () => {
  // The card is N4's, read from asks/ReviewBlocks.tsx.
  assert.match(RUNS, /import \{ ScriptCard, usePlaces \} from "\.\.\/asks\/ReviewBlocks";/);
  // The form's save goes to the review first: nothing is sent for a new routine with programs.
  const save = RUNS.slice(RUNS.indexOf("const save = async (resume = false) => {"), RUNS.indexOf("const ctx: FormCtx"));
  assert.ok(save.indexOf("setReviewing(true)") > 0 && save.indexOf("setReviewing(true)") < save.indexOf('act("routine.create"'), "the review step comes before any create");
  assert.match(save, /if \(!r && draftSlots\(d\(\)\)\.length\) return void setReviewing\(true\);/);
  // The review: Approve is on from the start (reading is never required), and is what sends routine.create.
  const review = RUNS.slice(RUNS.indexOf("function Review("), RUNS.indexOf("// Routines 3, the list"));
  assert.match(review, /if \(busy\(\)\) return;\s*const ok = await act\("routine\.create", routine\(\)\)/);
  assert.match(review, /aria-disabled=\{busy\(\) \? "true" : undefined\}[^>]*>\s*Approve and turn on/, "only off while sending");
  for (const gone of ["readingReason", "notRead", "setRead", "reasonId", "<Live text={said()} />"]) assert.ok(!review.includes(gone), gone);
  assert.match(review, /<p class="rt-note">Runs on your machines as soon as the routine is on\.<\/p>/);
  assert.match(review, /<ScriptCard routine=\{routine\(\)\} programs=\{programs\(\)\}/);
  assert.match(CSS, /\.rt-foot:not\(\.rt-foot-flow\)/, "the review's foot never covers the last line being read");
  // The same programs the card shows, from the draft as it would be sent.
  const d = T.draftOf(watching);
  const a = T.draftArgs(d, {}, {}, null);
  const programs = S.programsOf({ when: a.when, gate: a.gate, does: a.does });
  assert.deepEqual(programs.map((p) => p.slot), ["watcher", "check", "script"]);
  assert.ok(!("readingReason" in S), "no reading rule");
  assert.equal(T.REVIEW_NEXT, "This routine runs programs on your machines. Next you review and approve it before anything runs.");
});

// --------------------------------------------------------------------------------------------------- the scope

test("the wave stays in its files: runs2.css is imported by Runs.tsx, the kit and the asks are only read", () => {
  assert.match(RUNS, /import "\.\/runs2\.css";/);
  assert.ok(!/from "\.\.\/(App|main|route)"/.test(PARTS));
  // The shared exports other screens read are still there.
  for (const name of ["RunThreads", "ownsThreads", "runsOf", "failing", "when", "Runs"]) assert.match(RUNS, new RegExp(`export (function|const) ${name}\\b`), name);
});

// ------------------------------------------------------------------------------------ Step 4: the fix round

test("P1-1: every field of the form is a component whose value is a lazy prop, never a helper an effect calls again", async () => {
  // The form's source: fields are elements of components, never calls of helpers that return JSX.
  const form = RUNS.slice(RUNS.indexOf("function RoutineForm"), RUNS.indexOf("function Review("));
  assert.doesNotMatch(form, /\{\s*(text|pick|seg|editor|waitRows|sec)\(/, "no field drawn by a helper call");
  assert.doesNotMatch(form, /const (text|pick|seg|editor|waitRows|sec) = /, "no helper that returns a field");
  for (const c of ["TextField", "PickField", "SegField", "ProgEditor", "WaitRows", "FormSec"]) {
    assert.match(RUNS, new RegExp(`function ${c}\\b`), `${c} is a component`);
    assert.match(form, new RegExp(`<${c} `), `${c} is used in the form`);
  }
  assert.match(RUNS, /value=\{props\.value\}/, "a field reads its value from its props, where it is drawn");
  // Compiled as the build compiles it: each field is made once by createComponent with `value` as a getter, and no
  // insert re-runs a call that would make the field again on every keystroke.
  const { createRequire } = await import("node:module");
  const require = createRequire(import.meta.url);
  const { transform } = require("@solidjs/compiler");
  const out = transform(read("runs/Runs.tsx"), { filename: "Runs.tsx", generate: "dom" }).code;
  const compiled = out.slice(out.indexOf("function RoutineForm"), out.indexOf("function Review("));
  assert.ok(compiled.length > 1000, "the form is in the compiled output");
  assert.doesNotMatch(compiled, /=>\s*(text|pick|seg|editor|waitRows|sec)\(/, "no insert calls a field helper again");
  // Review 2, Minor 2: nor a getter's body (`get children() { return pick(...) }`).
  assert.doesNotMatch(compiled, /return\s+(text|pick|seg|editor|waitRows|sec)\(/, "no getter returns a field helper's call");
  const made = compiled.match(/createComponent\((TextField|PickField|SegField|ProgEditor|WaitRows),\s*\{/g) ?? [];
  assert.ok(made.length >= 20, `the form's fields are components: ${made.length}`);
  const valued = (compiled.match(/createComponent\((TextField|PickField|SegField),\s*\{/g) ?? []).length;
  const getters = (compiled.match(/get value\(\)/g) ?? []).length;
  assert.ok(valued >= 15 && getters >= valued, `their values are getters: ${getters} for ${valued} fields`);
  // The field itself writes its value onto the one input it made (an effect on the element, not a new element).
  const field = out.slice(out.indexOf("function TextField"), out.indexOf("function PickField"));
  assert.match(field, /props\.value/);
});

test("P2-1: a second press of the saving button while the first is out sends nothing", () => {
  const save = RUNS.slice(RUNS.indexOf("const save = async (resume = false) => {"), RUNS.indexOf("const ctx: FormCtx"));
  assert.match(save, /^const save = async \(resume = false\) => \{\s*\/\/[^\n]*\n\s*if \(busy\(\)\) return;/);
  assert.match(RUNS, /const remove = async \(\) => \{\s*if \(rm\.busy\(\)\) return;/);
  assert.match(RUNS, /const restart = async \(\) => \{\s*if \(act\.busy\(\)\) return;/);
});

test("P2-2: a workspace wake keeps the role it wakes through a change", () => {
  const was = routine({ does: { kind: "turn", text: "Go", role: "ro_work", to: { kind: "new_thread" } } });
  const turn = T.turnOf({ kind: "new_thread" }, { model: "m", harness: "h", effort: "high" }, was, false);
  assert.deepEqual(turn, { kind: "turn", text: "", to: { kind: "new_thread" }, model: "m", harness: "h", effort: "high", role: "ro_work" });
  const a = T.draftArgs(T.draftOf(was), turn, was.settings, was);
  assert.equal(a.does.role, "ro_work");
  assert.equal(a.does.text, "Go");
  assert.equal(W.pageSections({ ...was, does: a.does }, names)[3].rows[0].value.text, "Workhorse", "Who still reads the role");
  // A project's routine wakes its Hive: the hub's rule, so no role and no model is sent.
  assert.deepEqual(T.turnOf({ kind: "new_task" }, { model: "m" }, was, true), { kind: "turn", text: "", to: { kind: "new_task" } });
  assert.match(RUNS, /const turn = turnOf\(target\(\), c, base \?\? null, !!project\(\)\);/);
});

test("P2-3: a new routine with programs says how often it may run, so the approval card states a real limit", () => {
  const withProgram = draft({ script: true, prog: prog(), perDay: "" });
  assert.equal(said(withProgram, "perDay", { creating: true }), "A limit is 1 at least");
  assert.equal(said(withProgram, "perDay", { creating: false }), undefined, "a change may leave it unlimited");
  assert.equal(said(draft({ perDay: "" }), "perDay", { creating: true }), undefined, "a wake alone may run unlimited");
  assert.equal(said(draft({ perDay: "100001" }), "perDay"), "A limit is 100,000 at most");
  assert.equal(said(draft({ perDay: "100000" }), "perDay"), undefined);
  assert.equal(T.draftArgs(draft({ script: true, prog: prog(), perDay: "12" }), {}, {}, null).settings.limits.per_day, 12);
  assert.match(RUNS, /refusals\(d\(\), \{ target: target\(\), inProject: !!project\(\), creating: !r \}\)/);
});

test("P2-4: the routine's Threads block is drawn on the tokens, with a 44px target on the phone", () => {
  for (const sel of [".rt-threads .rtk", ".rt-threads .rtu", ".rt-threads .rtr", ".rt-threads .rtr > .one", ".rt-threads .rmo"]) assert.ok(CSS.includes(`${sel} {`), sel);
  assert.match(CSS, /\.rt-threads \.rtr \{[^}]*min-height: var\(--u-row\);[^}]*color: var\(--u-text\);/);
  assert.match(CSS, /\.rt-threads \.rtr > \.one \{[^}]*text-overflow: ellipsis;/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.rt-threads \.rtr \{\s*min-height: 44px;/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.rt-threads \.rmo \{\s*min-height: 44px;/);
  // The list runs past the column, never a row's button alone: a swiped row is lit and clipped as its `li`.
  assert.match(CSS, /html\[data-u-at="desk"\] \.rt-threads \.rtu \{\s*margin-inline: -12px;/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.rt-threads \.rtu \{\s*margin-inline: calc\(var\(--u-gutter\) \* -1\);/);
  assert.doesNotMatch(CSS, /\.rt-threads \.rtr \{[^}]*margin-inline:/);
  assert.match(CSS, /\.rth li:not\(\[data-sw\]\):is\(:hover, :focus-within, [^{]*\) > \.rtr > \.q \{\s*visibility: hidden;/, "its actions never stand over part of its time");
  assert.match(RUNS, /<RunThreads routine=\{id\(\)\} owns=\{ownsThreads\(props\.r\)\} class="rt-threads" heading \/>/);
});

test("P2-5: sections, their rows and a run's detail are keyed, so a routine changing under the page keeps them", () => {
  assert.match(RUNS, /<For each=\{used\(\)\} keyed=\{\(s\) => s\.key\}>/);
  assert.match(PARTS, /export function KeyedFacts/);
  assert.match(PARTS, /<For each=\{keys\(\)\}>/, "rows keyed by their names");
  assert.match(PARTS, /<KeyedFacts\s+items=\{props\.section\.rows\}\s+key=\{\(r\) => r\.label\}/);
  assert.match(PARTS, /const kind = createMemo\(\(\) => props\.row\.value\.kind\);/, "a value is drawn again only when its kind changes");
  assert.match(PARTS, /<Match when=\{kind\(\) === "code"\}>\s*<Block text=\{v\("code"\)\.text\}/, "a block keeps its state while its text changes");
  const detail = RUNS.slice(RUNS.indexOf("function RunDetailView"), RUNS.indexOf("function RunScreen"));
  assert.match(detail, /<KeyedFacts[\s\S]*?key=\{\(x\) => x\.label\}/);
  // The kit's facts markup is kept, so the kit's styles still draw it.
  assert.match(PARTS, /<dl class="u-facts" aria-label=\{props\.label\}>/);
  assert.match(PARTS, /<div class=\{props\.long\?\.\(item\(\)\) \? "long" : undefined\}>/);
  assert.match(PARTS, /<dd class="u-facts-h">/);
});

test("P2-6 (superseded): Approve is never off for reading, so a press never scrolls to a program", () => {
  const review = RUNS.slice(RUNS.indexOf("function Review("), RUNS.indexOf("// Routines 3, the list"));
  assert.ok(!review.includes("notRead") && !review.includes("scrollIntoView"), "no reading gate to explain");
  assert.match(review, /onClick=\{\(\) => void approve\(\)\}/);
});

test("P2-7: CI's browser-free selection runs this file", () => {
  const here = fileURLToPath(import.meta.url);
  // ci.yml picks its browser-free tests with tools/list-unit-tests.mjs; this file must be one of them.
  const ci = readFileSync(resolve(dirname(here), "../../../../.github/workflows/ci.yml"), "utf8");
  assert.match(ci, /^ +run: npm --prefix pill\/client\/app run test:unit$/m, "ci.yml still picks them with list-unit-tests.mjs (tools/run-tests.mjs unit)");
  assert.ok(classify().unit.includes("test/uux-stage3-u6-r2.test.mjs"), "CI would leave this file out");
});

test("Minors: the page's actions, the pickers' words and the states", () => {
  // Run now keeps the focus while it waits (K21): aria-disabled, never the native disabled.
  assert.doesNotMatch(RUNS, /disabled=\{run\.busy\(\)\}/);
  assert.doesNotMatch(CSS, /opacity:\s*0\.5/, "the kit dims what waits");
  // Turn off and on: on only once off was taken, said once both were.
  assert.match(RUNS, /if \(!\(await act\.act\("routine\.turn_off", \{ routine: id\(\) \}\)\)\) return;\s*if \(await act\.act\("routine\.turn_on", \{ routine: id\(\) \}\)\) setSaid\("Watcher restarted"\);/);
  // Remove asks first, with its own refusal, cleared as it closes.
  assert.match(RUNS, /const rm = useAct\("Not removed"/);
  assert.match(RUNS, /rm\.setWhy\(""\);\s*props\.close\(\);/);
  // A value a picker no longer offers is named, never shown as its wire value.
  assert.match(RUNS, /missing=\{\(v\) => \{ const w = eventWords\(v\);/);
  assert.match(RUNS, /const machine = \(v: string\) => runsOnWordsOf\(v, scope\(\), names\(\)\);/);
  assert.match(RUNS, /name: props\.missing\?\.\(v\) \|\| "Not offered any more"/);
  // Both switches off: the line says what to do, not what it would do.
  assert.equal(T.doesLine(draft({ script: false, wake: false })), "Turn on a script, an agent, or both.");
  // "Goes to" is a link with a target's tap area, and only while its thread is there.
  assert.doesNotMatch(PARTS, /class="il /);
  assert.match(CSS, /\.rt-link::after \{[^}]*inset: calc\(\(1lh - var\(--u-tap\)\) \/ 2\) -4px;/);
  const gone = W.pageSections(routine({ does: { kind: "turn", text: "Go", to: { kind: "thread", thread: "t_gone" } } }), { ...names, goesTo: () => "A thread", hasThread: () => false });
  assert.deepEqual(gone[3].rows.find((r) => r.label === "Goes to").value, { kind: "text", text: "A thread" });
  // What a run does is one choice of three, so a form never holds a routine that does nothing.
  assert.match(RUNS, /set\(\{ script: v !== "agent", wake: v !== "script" \}\)/);
  // Review 2, Minor 1: a picker's refusal is said in its hint's place, so with no refusal it stays described by the hint
  // ("Runs on": "Where the program runs, not the agent.").
  assert.match(RUNS, /markInvalid\(el, error, \(\) => hintId\(id\(\)\), "select", \(\) => !!props\.hint\);/);
  assert.match(RUNS, /const rest = keep\?\.\(\) \? \[\.\.\.by, line\(\)\] : by;/);
  assert.match(RUNS, /label="Runs on"[^\n]*hint="Where the program runs, not the agent\."/);
  assert.match(RUNS, /c\.setAttribute\("aria-invalid", "true"\);/);
  // The ledger's count is said after Show 10 more, not on every new run; aria-controls only while its detail is there.
  assert.doesNotMatch(RUNS, /<span class="rt-q" role="status">/);
  assert.match(RUNS, /<Live text=\{counted\(\)\} \/>/);
  // A run that does not load says so, as a routine does.
  assert.match(RUNS, /<Fail text="This run did not load\. Check the connection and try again\."/);
  // Back from a run's own screen: the ledger shows as many rows as before.
  assert.match(RUNS, /const \[ledgerShown, setLedgerShown\] = createSignal\(LEDGER_PAGE\);/);
});
