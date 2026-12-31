// Wave SB-WAIT-1: Settings, General's "Sidebar sections" (Working on, Waiting off, Snoozed shown at first) and the
// sidebar's folds they show or hide. The pure rule (`sidebarSections`) is run from `shell/grouping.ts`; the wiring is
// read from the files themselves, with no page and no hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);
const g = await load("shell/grouping");
const sb = source("shell/Sidebar.tsx");
const settle = source("shell/settle.tsx");
const settings = source("settings/Settings.tsx");
const fn = (src, name) => {
  const at = src.search(new RegExp(`(export )?(async )?function ${name}\\b`));
  assert.ok(at >= 0, `function ${name}`);
  const next = src.slice(at + 1).search(/\n(export )?(async )?function /);
  return next < 0 ? src.slice(at) : src.slice(at, at + 1 + next);
};
const threads = sb.slice(sb.indexOf("function Threads("), sb.indexOf("function SettleZone("));

test("the switches: Working and Snoozed shown, Waiting not, at first; resolved prefs win; only true turns one", () => {
  const first = { working: true, waiting: false, hideSnoozed: false };
  assert.deepEqual(g.sidebarSections(null), first);
  assert.deepEqual(g.sidebarSections({ id: "m", ui_prefs: {} }), first);
  assert.deepEqual(g.sidebarSections({ id: "m", ui_prefs: { show_waiting_section: true, hide_working_section: true, hide_snoozed_threads: true } }), { working: false, waiting: true, hideSnoozed: true }, "the wire's fields");
  assert.deepEqual(g.sidebarSections({ id: "m", ui_prefs: { show_waiting_section: "yes", hide_working_section: 1, hide_snoozed_threads: {} } }), first, "only true");
  const resolved = { showWaitingSection: true, hideWorkingSection: false, hideSnoozedThreads: true };
  assert.deepEqual(g.sidebarSections({ id: "m", ui_prefs: { hide_working_section: true } }, resolved), { working: true, waiting: true, hideSnoozed: true }, "the resolved prefs win (a change drawn ahead)");
});

test("the groups' snapshot carries what a thread waits on, so Waiting needs no row watched per thread", () => {
  const grouped = settle.match(/export const GROUPED_BY = \[([^\]]*)\];/);
  assert.ok(grouped);
  for (const f of ["holds_work", "waits_on_helpers", "helper_wait_indefinite"]) assert.ok(grouped[1].includes(`"${f}"`), f);
  assert.ok(!grouped[1].includes('"waiting_on"'), "a peer wait lasts only while a turn runs: never at rest");
  assert.doesNotMatch(grouped[1], /"last_at"|"last_turn/, "lines and turn ends stay out of the groups' snapshot");
});

test("the folds in order, each under its switch; Settled as before", () => {
  const alone = threads.lastIndexOf("<Show when={!half().alone()}>");
  const at = (s) => threads.indexOf(s);
  assert.ok(alone > 0 && alone < at('<Fold id="working" name="Working"'), "the folds travel with their half");
  // Closed, each keeps the row of the thread on screen, and none under a swipe back, which draws the list as it lands (#82840).
  assert.match(threads, /<Show when=\{sections\(\)\.working\}>\s*<Fold id="working" name="Working" count=\{working\(\)\.length\} keys=\{working\(\)\} peek=\{keptRow\(\)\}>/);
  assert.match(threads, /<Show when=\{sections\(\)\.waiting\}>\s*<Fold id="waiting" name="Waiting" count=\{waiting\(\)\.length\} keys=\{waiting\(\)\} peek=\{keptRow\(\)\}>/);
  assert.match(sb, /const keptRow = \(\): string \| null => \(swipePeeking\(\) \? null : current\(\)\);/);
  assert.match(threads, /<Show when=\{!sections\(\)\.hideSnoozed\}>\s*<Fold id="snoozed" name="Snoozed"/);
  assert.match(threads, /<Show when=\{!settledHidden\(\)\}>\s*<Fold id="settled" name="Settled"/);
  assert.ok(at('<Fold id="working" name="Working"') < at('<Fold id="waiting" name="Waiting"') && at('<Fold id="waiting" name="Waiting"') < at('<Fold id="snoozed" name="Snoozed"') && at('<Fold id="snoozed" name="Snoozed"') < at('<Fold id="settled" name="Settled"'), "Working, Waiting, Snoozed, Settled");
  // A waiting row is a held row, out of the list's order, swept and picked within its own fold as a working one (#20442).
  assert.match(threads, /<HeldRow\s+id=\{key\}\s+project=\{props\.project\}\s+waiting\s+mark=[\s\S]*?sweep=\{waitingSweep\}\s+selected=\{selected\(\)\.has\(key\)\}/);
  assert.match(threads, /const waitingSweep = sweepOf\("waiting", waiting, foldOne\);/);
  assert.match(threads, /const sweeps = \[sweep, workingSweep, waitingSweep, snoozedSweep\];/);
  assert.match(threads, /<SweepPill sweep=\{waitingSweep\} \/>/);
  // The bulk bar picks Waiting rows, and never Snoozed ones hidden from view.
  assert.match(threads, /const pickable = createMemo\(\(\) => new Set\(\[\.\.\.shown\(\), \.\.\.working\(\), \.\.\.waiting\(\), \.\.\.\(sections\(\)\.hideSnoozed \? \[\] : snoozedKeys\(\)\)\]\)\);/);
  // Never put in order by a drag, a finger's or the browser's own.
  assert.match(sb, /reorder: \(\) => \(props\.orderable && !props\.settled && !props\.wake && !props\.working && !props\.waiting \?/);
  assert.match(sb, /if \(props\.orderable && !props\.wake && !props\.working && !props\.waiting\) \{\s*e\.dataTransfer\?\.setData\(THREAD_ORDER_DRAG/);
  assert.match(sb, /data-thread-id=\{props\.settled \|\| props\.wake \|\| props\.working \|\| props\.waiting \? undefined : props\.id\}/);
  assert.match(sb, /!props\.working && !props\.waiting \? "Alt\+ArrowUp Alt\+ArrowDown F2" : "F2"/);
  // The column passes the member's switches, drawn ahead with the layout.
  assert.match(sb, /const sections = createMemo<SidebarSections>\(\(\) => sidebarSections\(me\(\), prefs\(\)\)\);/);
  assert.match(sb, /<Threads project=\{projectId\(\)\} half=\{halfCtl\.discussions\} hidden=\{layout\.hidden\} sections=\{layout\.sections\} \/>/);
});

test("a fold's mark is its id's, in whatever language it is named: a ring, a pause, a clock, a check", () => {
  assert.match(sb, /const FOLD_ICONS = \{ working: "i-ring", waiting: "i-pause", snoozed: "i-clock", settled: "i-check" \} as const;/);
  assert.match(fn(sb, "FoldHead"), /<Ic i=\{FOLD_ICONS\[props\.id\]\} class="ic s fh-ic" \/>/);
  assert.match(fn(sb, "Fold"), /<FoldHead id=\{props\.id\} name=\{props\.name\}/, "a list's folds");
  assert.match(fn(sb, "Outcomes"), /<FoldHead id="settled" name="Settled"/, "Settled under Outcomes");
});

test("only jobs under way and pending wakes are read, only while Waiting is on; the split is the pure splitSidebarThreads", () => {
  for (const state of ["queued", "running"]) {
    assert.match(threads, new RegExp(`usePicks\\(\\(\\) => \\(sections\\(\\)\\.waiting \\? \\{ kind: "job", where: \\{ notify_on_end: true, state: "${state}" \\} \\} : null\\), \\["notify_thread", "thread"\\]\\)`), state);
  }
  assert.doesNotMatch(threads, /where: \{ notify_on_end: true \}/, "never every ended job");
  assert.match(threads, /usePicks\(\(\) => \(sections\(\)\.waiting \? \{ kind: "wake", where: \{ state: "pending", "target\.kind": "thread" \} \} : null\), \["target\.thread"\]\)/);
  assert.match(threads, /jobWaiters\(\[\.\.\.Object\.values\(queuedJobPicks\(\)\.picked\), \.\.\.Object\.values\(runningJobPicks\(\)\.picked\)\]\)/);
  assert.match(threads, /return splitSidebarThreads\(g\.active, g\.picked, sections\(\), stay, editingId\(\), prev, waitingJobs\(\), waitingWakes\(\)\);/);
  // What else reads the list in play is untouched: a Waiting row still counts as held.
  assert.match(threads, /return g\.active\.filter\(listedByHub\)\.length \+ g\.snoozed\.filter\(\(s\) => listedByHub\(s\.key\)\)\.length;/);
});

test("Settings, General: one Sidebar section between Resources and This device, its typed switches, found by Search", () => {
  const page = fn(settings, "GeneralPage");
  assert.match(page, /<ResourcesSection \/>\s*<SidebarSections \/>\s*<LSection name="This device"/);
  const sec = fn(settings, "SidebarSections");
  assert.match(sec, /const mine = useRow\("member", \(\) => status\(\)\?\.member \?\? null\);/, "the acting member's own row");
  assert.match(sec, /const prefs = createMemo\(\(\) => resolveMemberUiPrefs\(me\(\)\)\);/);
  assert.match(sec, /<LSection name="Sidebar" id="us-ss" note="Hidden sections stay in Search">/);
  assert.match(sec, /checked=\{k\.on\(prefs\(\)\)\} disabled=\{!me\(\)\} onChange=\{\(on\) => wrote\("member\.set_ui_prefs", \{ \[k\.field\]: k\.flip \? !on : on \}\)\}/);
  for (const w of ["Show working section", "Show waiting section", "Show snoozed threads"]) assert.ok(settings.includes(`"${w}"`), w);
  assert.match(settings, /on: \(p\) => !p\.hideWorkingSection, field: "hide_working_section", flip: true/, "Working is shown while not hidden");
  assert.match(settings, /on: \(p\) => p\.showWaitingSection,\s*field: "show_waiting_section",/);
  assert.match(settings, /on: \(p\) => !p\.hideSnoozedThreads, field: "hide_snoozed_threads", flip: true,/);
  assert.match(settings, /help: "Threads waiting on a background thread, tool or task fold into a section of their own\. Off, they stay in the list\."/, "Waiting says what it holds");
  const index = fn(settings, "generalIndex");
  assert.match(index, /\.\.\.sectionSwitches\(\)\.map\(\(k\) => \(\{ name: k\.spoken, words: k\.words, path: \[\] \}\)\),/);
  // Each its own words: a search for one finds that one alone.
  const words = [...settings.matchAll(/words: "(sidebar sections [^"]*)"/g)].map((m) => m[1]);
  assert.equal(words.length, 6);
  for (const [w, only] of [["waiting", [1]], ["working", [0]], ["snoozed", [2]], ["settled", [3, 4, 5]]]) assert.deepEqual(words.map((x, i) => (x.includes(w) ? i : -1)).filter((i) => i >= 0), only, w);
});
