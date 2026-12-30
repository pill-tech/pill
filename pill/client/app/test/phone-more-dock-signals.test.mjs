// The phone's Home draws no Assistant or Routines row (they are More's, uux-phone-nav-dedup), so what those rows said at
// desktop width is said in More instead (itm_01M9V8CQE655623SFJ6189GWER, #13149 P2-1):
// - the Assistant's senders waiting for approval (`useWaiting`), a plain count on More's Assistant row;
// - Home's own routines (outside projects) that are on and failing (the sidebar's Routines failed mark), the outline
//   fault mark and "N failed" on More's Routines row;
// - both summed in one count on the dock's More, its name saying each in words, and nothing at zero. No status dot is
//   added: the one owner-approved dot (Health) stays while something is wrong and nothing is counted; with a count, the
//   count itself takes the fault's colour.
// The rules are read as a module, the wiring and the styles as source, as the app's other unit tests read them.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
/** A stylesheet with its comments out, so a rule is matched only where it is in force. */
const css = (path) => source(path).replace(/\/\*[\s\S]*?\*\//g, "");
/** The body of the one rule written with exactly this selector. */
function block(sheet, selector) {
  const at = sheet.indexOf(`${selector} {`);
  assert.ok(at >= 0, `a rule for ${selector}`);
  return sheet.slice(at + selector.length + 2, sheet.indexOf("}", at));
}

const QUIET = { waiting: 0, failed: 0 };
const WELL = { well: true, fault: "" };

// ------------------------------------------------------------------ 1. the rules

test("More's places: the Assistant carries the waiting count, Routines the failed mark, the rest nothing", async () => {
  const d = await load("shell/dock");
  assert.deepEqual(
    d.MORE_PLACES.map((p) => [p.label, p.signal ?? null]),
    [
      ["Overview", null],
      ["Assistant", "waiting"],
      ["Routines", "failed"],
      ["Files", null],
      ["Terminal", null],
      ["Usage", null],
      ["Views", null],
      ["Settings", null],
    ],
  );
});

test("the sheet lists the Terminal only where the hub offers it, and every other place either way", async () => {
  const [d, { terminalOfferedBy }] = await loadMany(["shell/dock", "terminal/offered"]);
  const labels = () => d.morePlaces().map((p) => p.label);
  assert.deepEqual(labels(), ["Overview", "Assistant", "Routines", "Files", "Usage", "Views", "Settings"]);
  terminalOfferedBy(() => true);
  assert.deepEqual(labels(), d.MORE_PLACES.map((p) => p.label));
});

test("a row's signal: a plain count for the Assistant, 'N failed' for Routines, its name in words; none at zero", async () => {
  const d = await load("shell/dock");
  const [assistant, routines, files] = ["Assistant", "Routines", "Files"].map((label) => d.MORE_PLACES.find((p) => p.label === label));
  // Zero: nothing drawn, and the row keeps its own name (no aria-label written).
  for (const p of d.MORE_PLACES) assert.equal(d.moreRowSignal(p, QUIET), null, `${p.label} is quiet at zero`);
  // The Assistant: its count, as the dock counts (99+ past 99), and only its own signal.
  assert.deepEqual(d.moreRowSignal(assistant, { waiting: 3, failed: 0 }), { kind: "count", text: "3", name: "Assistant, 3 waiting for approval" });
  assert.deepEqual(d.moreRowSignal(assistant, { waiting: 120, failed: 0 }), { kind: "count", text: "99+", name: "Assistant, 120 waiting for approval" });
  assert.equal(d.moreRowSignal(assistant, { waiting: 0, failed: 4 }), null, "a failing routine is never the Assistant's");
  // Routines: how many failed, the singular said right.
  assert.deepEqual(d.moreRowSignal(routines, { waiting: 0, failed: 1 }), { kind: "failed", text: "1 failed", name: "Routines, 1 failed" });
  assert.deepEqual(d.moreRowSignal(routines, { waiting: 0, failed: 2 }), { kind: "failed", text: "2 failed", name: "Routines, 2 failed" });
  assert.equal(d.moreRowSignal(routines, { waiting: 5, failed: 0 }), null, "a waiting sender is never Routines'");
  // A place with no signal says nothing whatever the counts.
  assert.equal(d.moreRowSignal(files, { waiting: 9, failed: 9 }), null);
});

test("the dock's More: one count for both, its name saying each and Health's fault; plain 'More' when quiet", async () => {
  const d = await load("shell/dock");
  assert.equal(d.moreCount(QUIET), null, "no count at zero");
  assert.equal(d.moreCount({ waiting: 2, failed: 0 }), "2");
  assert.equal(d.moreCount({ waiting: 0, failed: 1 }), "1");
  assert.equal(d.moreCount({ waiting: 2, failed: 1 }), "3", "summed");
  assert.equal(d.moreCount({ waiting: 99, failed: 1 }), "99+", "as the Inbox's, 99+ past 99");
  assert.equal(d.moreName(QUIET, WELL), "More");
  assert.equal(d.moreName({ waiting: 2, failed: 0 }, WELL), "More, Assistant 2 waiting for approval");
  assert.equal(d.moreName({ waiting: 0, failed: 1 }, WELL), "More, 1 routine failed");
  assert.equal(d.moreName({ waiting: 2, failed: 3 }, WELL), "More, Assistant 2 waiting for approval, 3 routines failed", "in the sheet's order");
  // Health's fault, as before, last; its words or "health issue".
  assert.equal(d.moreName(QUIET, { well: false, fault: "Home server offline" }), "More, Home server offline");
  assert.equal(d.moreName(QUIET, { well: false, fault: "" }), "More, health issue");
  assert.equal(d.moreName({ waiting: 1, failed: 1 }, { well: false, fault: "Home server offline" }), "More, Assistant 1 waiting for approval, 1 routine failed, Home server offline");
  // The locked glossary: never the retired name.
  for (const s of [d.moreName({ waiting: 4, failed: 2 }, { well: false, fault: "" }), d.moreRowSignal(d.MORE_PLACES.find((p) => p.label === "Assistant"), { waiting: 4, failed: 0 }).name]) assert.doesNotMatch(s, /needs you/i);
});

// ------------------------------------------------------------------ 2. one source for each signal

test("Home's failing routines: one predicate for the column's Routines mark and the dock's hook, Home's own routines only", () => {
  const side = source("shell/Sidebar.tsx");
  assert.match(side, /export function failingRoutines\(listed: Row\[\], runs: Row\[\]\): Row\[\] \{\s*return listed\.filter\(\(r\) => r\.state === "on" && failing\(runsOf\(runs, str\(r\.id\)\)\)\);/);
  const col = side.slice(side.indexOf("export function Column("), side.indexOf("function RolesRow("));
  assert.match(col, /const failed = \(\) => failingRoutines\(listed\(\), runs\(\)\);/, "the column reads the same predicate");
  assert.match(col, /mark=\{failed\(\)\.length \? "failed" : null\}/, "its mark as before");
  const hook = side.slice(side.indexOf("export function useHomeRoutinesFailed()"), side.indexOf("export type HealthSummary"));
  assert.match(hook, /useRows\("routine", \(\) => \(\{ kind: "routine", where: \{\} as Record<string, Json> \}\)\)/, "every routine, as the column reads at Home");
  assert.match(hook, /const runs = useRunMarks\(\);/);
  assert.match(col, /const runs = useRunMarks\(\);/, "the same runs, one list snapshot (a subscription per run stalled the app)");
  assert.match(side, /function useRunMarks\(\): Accessor<Row\[\]> \{\s*return usePicksLoaded\(\(\) => \(\{ kind: "run" \}\), RUN_MARK_PICKED\)\.rows;/);
  assert.match(hook, /failingRoutines\(all\(\)\.filter\(\(r\) => listedRoutine\(r, null\)\), runs\(\)\)\.length/, "Home's own (listedRoutine at null), as More's Routines opens Home's screen");
  // The waiting count is the Assistant's own, the sidebar's.
  assert.match(source("assistant/act.ts"), /export function useWaiting\(\): Accessor<number>/);
});

test("the dock reads both once, while it is shown, sums them on More and hands them to its sheet", () => {
  const dock = source("shell/Dock.tsx");
  const bar = dock.slice(dock.indexOf("function DockBar()"));
  assert.equal((dock.match(/useWaiting\(\)/g) ?? []).length, 1, "the waiting count, read once");
  assert.equal((dock.match(/useHomeRoutinesFailed\(\)/g) ?? []).length, 1, "the failing routines, read once");
  assert.ok(bar.includes("useWaiting()") && bar.includes("useHomeRoutinesFailed()"), "in the shown dock's body, never on the desktop");
  assert.match(bar, /const signals = \(\): MoreSignals => \(\{ waiting: waiting\(\), failed: failed\(\) \}\);/);
  assert.match(bar, /const moreN = \(\) => moreCount\(signals\(\)\);/);
  // The count: More alone, the Inbox's own mark (aria-hidden: its words are in the name), none at zero.
  assert.match(bar, /<Show when=\{t\.tab === "more" && moreN\(\)\}>\s*\{\(n\) => \(\s*<b class=\{\{ "u-dock-n": true, num: true, bad: !well\(\) \}\} aria-hidden="true">\s*\{n\(\)\}\s*<\/b>/);
  // One mark on More: the Health dot while something is wrong and nothing is counted; with a count, the count in the
  // fault's colour. Never both over one icon.
  assert.match(bar, /<Show when=\{t\.tab === "more" && !well\(\) && !moreN\(\)\}>\s*<span class="u-dock-dot" aria-hidden="true" \/>/);
  // The name says every signal; Inbox's count and name untouched.
  assert.match(bar, /tab === "more" \? moreName\(signals\(\), \{ well: well\(\), fault: faultText\(\) \}\) : label/);
  assert.match(bar, /tab === "needs" \? needsName\(needs\(\)\)/);
  assert.match(bar, /<Show when=\{t\.tab === "needs" && dockCount\(needs\(\)\)\}>/);
  assert.match(bar, /<MoreSheet open=\{more\(\)\} onClose=\{\(\) => setMore\(false\)\} summary=\{summary\} signals=\{signals\} \/>/);
  // No new dot anywhere in the dock: the one owner-approved u-dock-dot stays the only one.
  assert.equal((dock.match(/-dot\b/g) ?? []).length, 1);
});

test("More's rows: each says its signal at its end (aria-hidden) and in its name; nothing written at zero", () => {
  const sheet = source("shell/MoreSheet.tsx");
  assert.match(sheet, /signals: \(\) => MoreSignals \}\): JSX\.Element/, "the dock's signals, handed down");
  assert.doesNotMatch(sheet, /useWaiting\(|useHomeRoutinesFailed\(/, "More reads no second set");
  assert.match(sheet, /const sig = \(\) => moreRowSignal\(p, props\.signals\(\)\);/);
  // The name: the row's own words at zero (aria-label left out), the signal in words otherwise.
  assert.match(sheet, /<button type="button" class="u-more-b" aria-label=\{sig\(\)\?\.name\} onClick=\{\(\) => pick\(p\)\}>/);
  assert.match(sheet, /<span>\{p\.label\}<\/span>\s*<Show when=\{sig\(\)\}>/, "after the place's word");
  assert.match(sheet, /<span class=\{g\(\)\.kind === "failed" \? "u-more-sig bad" : "u-more-sig"\} aria-hidden="true">/);
  // The failed mark is the outline fault icon (16a, the sidebar's own), never a dot.
  assert.match(sheet, /<Show when=\{g\(\)\.kind === "failed"\}>\s*<Ic i="i-fault" class="u-ic" \/>\s*<\/Show>\s*<span class="num">\{g\(\)\.text\}<\/span>/);
  assert.doesNotMatch(sheet, /-dot\b/);
});

// ------------------------------------------------------------------ 3. the styles

test("styles: the row's signal on its end in tokens, the fault's colour for failed, no dot; the 48px rows and 44px dock stand", () => {
  const s = css("shell/dock.css");
  const sig = block(s, ".u-more .u-more-b > .u-more-sig");
  for (const d of ["margin-inline-start: auto", "color: var(--u-text)", "font: var(--u-t-name)", "font-variant-numeric: tabular-nums", "white-space: nowrap", "flex: none"])
    assert.ok(sig.includes(`${d};`), `the signal: ${d}`);
  assert.doesNotMatch(sig, /border-radius: 50%|#[0-9a-f]{3,8}\b/i, "no dot, no raw colour");
  assert.match(block(s, ".u-more .u-more-b > .u-more-sig.bad"), /color: var\(--u-fault, var\(--fault\)\);/);
  assert.match(block(s, ".u-more .u-more-b > .u-more-sig > .u-ic"), /width: 16px;\s*height: 16px;/);
  // Finger targets: More's rows 48px, the dock's buttons the 44px tap floor; the count is the Inbox's own mark.
  assert.match(block(s, ".u-more .u-more-b"), /min-height: 48px;/);
  assert.match(block(s, ".u-dock-b"), /min-height: var\(--u-tap, 44px\);/);
  const n = block(s, ".u-dock-n");
  for (const d of ["background: var(--u-text)", "color: var(--u-ground)", "border-radius: var(--u-r-pill, 999px)"]) assert.ok(n.includes(`${d};`), `the count: ${d}`);
  // The Health dot stands alone, where it always was; a count while Health is not well takes the fault's colour.
  assert.match(block(s, ".u-dock-dot"), /left: calc\(50% \+ 9px\);/, "alone, where it always was");
  assert.match(block(s, ".u-dock-n.bad"), /background: var\(--u-fault, var\(--fault\)\);/);
  assert.match(block(s, ".u-dock-n"), /left: calc\(50% \+ 5px\);/);
  assert.doesNotMatch(block(s, ".u-dock-n"), /--u-fault/, "a count is the text's colour while Health is well");
  // Exactly one dot rule in the sheet: the owner-approved Health dot.
  assert.equal((s.match(/border-radius: 50%/g) ?? []).length, 1);
});
