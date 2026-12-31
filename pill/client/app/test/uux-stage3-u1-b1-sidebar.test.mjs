// Unified UX Stage 3, wave U1-B1, the sidebar's part (UNIFIED_SPEC 7.1 and section 9: S8 the two halves, S9 what the
// three "Hide settled" switches hide, and Settings 1's ways in from the sidebar). The pure rules are run from
// `shell/grouping.ts`; the wiring is read from the files themselves, with no page and no hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
const g = await load("shell/grouping");
const sb = source("shell/Sidebar.tsx");
const css = source("shell/sidebar-reorder.css");
const ux = source("design/sidebar-ux.css");

// ------------------------------------------------------------------ S8: the two halves

test("S8: Outcomes on top at first; the member's order; one half (no grip) with no outcome to show, and at Home", () => {
  assert.deepEqual(g.halvesShown(undefined, true), ["outcomes", "discussions"], "Outcomes on top at first");
  assert.deepEqual(g.halvesShown([], true), ["outcomes", "discussions"]);
  assert.deepEqual(g.halvesShown(["discussions", "outcomes"], true), ["discussions", "outcomes"], "the member's order");
  assert.deepEqual(g.halvesShown(["discussions"], true), ["discussions", "outcomes"], "the rest follow in the default order");
  assert.deepEqual(g.halvesShown(["discussions", "discussions", "nope"], true), ["discussions", "outcomes"], "repeats and unknowns dropped");
  assert.deepEqual(g.halvesShown(["discussions", "outcomes"], false), ["discussions"], "Home, or a project with no outcome: one section");
});

test("S8: a move goes one place, is said in the app's form, and stops at either end", () => {
  const down = g.moveHalf(["outcomes", "discussions"], "outcomes", 1);
  assert.deepEqual(down, { order: ["discussions", "outcomes"], at: 1, of: 2 });
  assert.equal(g.movedWords("outcomes", down.at, down.of), "Outcomes moved to 2 of 2");
  assert.equal(g.movedWords("discussions", 0, 2), "Discussions moved to 1 of 2");
  assert.equal(g.moveHalf(["outcomes", "discussions"], "outcomes", -1), null, "the top half goes no higher");
  assert.equal(g.moveHalf(["outcomes", "discussions"], "discussions", 1), null, "the last no lower");
  assert.equal(g.moveHalf(["discussions"], "discussions", -1), null, "one half alone never moves");
});

test("S8: a folded half shows its head alone, and both do while a head is lifted", () => {
  assert.equal(g.headAlone(false, false), false);
  assert.equal(g.headAlone(true, false), true);
  assert.equal(g.headAlone(false, true), true);
});

test("S8 wiring: each head folds from one press, a grip named Move {name} moves it by the keys and a drag, saved with member.set_ui_prefs", () => {
  const head = sb.slice(sb.indexOf("function HalfHead("), sb.indexOf("const OPEN_HALF"));
  assert.match(head, /<button type="button" class="hf" aria-expanded=\{props\.ctl\.folded\(\) \? "false" : "true"\}/, "the head's one press");
  assert.ok(head.indexOf("{name()}") < head.indexOf('class="cl-count num"') && head.indexOf('class="cl-count num"') < head.indexOf('class="ic s chv"'), "name, count, then the chevron");
  assert.match(head, /aria-label=\{`Move \$\{name\(\)\}`\}/, "the grip is named Move {name}");
  assert.match(head, /aria-keyshortcuts="ArrowUp ArrowDown"/);
  assert.match(head, /<Show when=\{props\.ctl\.grip\(\)\}>/, "no grip with one half");
  assert.match(sb, /the\(\)\.setMemberUiPrefs\(patch\)/, "saved for good, for every device of the member's");
  assert.match(sb, /saveSidebarPrefs\(\{ sidebar_order: order \}\)/, "the order");
  assert.match(sb, /saveSidebarPrefs\(\{ sidebar_collapsed: \{ \[h\]:/, "the folds");
  assert.match(sb, /resolveMemberUiPrefs\(me\(\)\)/, "read back from the member's own row");
  assert.match(sb, /if \(a\.ok\) return;\s*\/\/[^\n]*\n\s*setDrawnAhead\(null\);\s*toast\(\{ text: "Not saved", tone: "fault" \}\);/, "drawn ahead, taken back and said when the hub refuses");
  // P2-5: the member's own row, never the first member of the workspace.
  assert.match(sb, /const mine = useRow\("member", \(\) => status\(\)\?\.member \?\? null\);/);
  assert.ok(!/members\(\)\[0\]/.test(sb.slice(sb.indexOf("function useSidebarPrefs"), sb.indexOf("function useSidebarPrefs") + 600)));
  assert.match(sb, /announce\(movedWords\(h, order\.indexOf\(h\), order\.length\)\)/, "a move is said to a screen reader");
  assert.match(sb, /e\.key === "ArrowUp" \? -1 : 1/);
  assert.match(sb, /Escape puts a lifted head back where it was/);
  assert.match(sb, /grip: both,/, "the grips show only with both halves");
  assert.match(sb, /const both = \(\) => listsOutcomes\(\) && outcomesHere\(\);/);
  // The halves in the member's order, Outcomes' source still first (as shipped).
  const col = sb.slice(sb.indexOf("export function Column("));
  assert.match(col, /<For each=\{halves\(\)\}>/);
  assert.ok(col.indexOf("<Outcomes ") < col.indexOf("<Threads "));
  // The Discussions half carries its folds: Working, Snoozed and Settled fold away with it.
  const threads = sb.slice(sb.indexOf("function Threads("), sb.indexOf("function SettleZone("));
  const alone = threads.lastIndexOf("<Show when={!half().alone()}>");
  assert.ok(alone > 0 && alone < threads.indexOf('<Fold id="working" name="Working"'), "Working, Snoozed and Settled travel with their half");
});

test("S8 CSS: a grip that takes no room at rest and opens to 24px on hover and focus on the desktop, an always-shown 44px target on the phone", () => {
  assert.match(css, /\.hgr\{[^}]*width:0;height:24px;[^}]*opacity:0;pointer-events:none/);
  assert.match(css, /\.cl-h\.hh:hover \.hgr,\.cl-h\.hh:focus-within \.hgr,\.cl-h\.hh\.lift \.hgr\{width:24px;opacity:1;pointer-events:auto\}/);
  assert.match(css, /\.bd \.app\.r27\.phn \.hgr\{width:44px;height:44px;opacity:1;pointer-events:auto\}/);
  assert.match(css, /\.cl-h \.hf\[aria-expanded=true\]>\.chv\{transform:rotate\(90deg\)\}/);
  assert.match(css, /prefers-reduced-motion:reduce\)\{\.cl-h \.hf>\.chv,\.hgr,/);
});

test("S8 CSS: the heads' tools end on the column's end edge, side by side, Discussions' grip up against its + (waves/active #32216)", () => {
  // No end inset of the head's own (the 10px, 16px on the phone, of the old right-aligned count): the tools end where
  // the rows' counts and times do, on every surface.
  const head = css.match(/(?:^|\n)\.cl-h\{([^}]*)\}/);
  assert.ok(head, "the head's own rule");
  assert.doesNotMatch(head[1], /padding/, `no end inset on the head: ${head[1]}`);
  assert.doesNotMatch(ux, /\.cl-h\{padding-right/, "nor on the phone's");
  assert.doesNotMatch(ux, /\.cl-h>\.cl-count/, "the count is in the head's button now: no rules for one beside it");
  assert.match(css, /\.hh-e\{display:inline-flex;align-items:center;gap:0;flex:0 0 auto\}/, "grip and + with no gap between them");
  // The desktop: Discussions' grip draws its dots at its end, by the +; Outcomes' lone grip opens 4px in, on the +'s
  // middle. Neither takes room at rest (the grip's own width:0 rule, above, holds: no padding that would keep 2px).
  assert.match(css, /\.hh-e>\.hgr:not\(:last-child\)\{justify-items:end\}/);
  // Outcomes' grip is the last of its head's end (alone, or after the head's Less), so it stands as before either way.
  assert.match(css, /\.hh-e>\.hgr:last-child\{margin-inline-end:4px\}/);
  assert.doesNotMatch(css, /\.hgr:only-child/, "no rule that a head's Less would turn off");
  assert.doesNotMatch(css.match(/\n\.hgr\{([^}]*)\}/)[1], /padding:[^0]/, "the grip at rest keeps no padding");
  // A finger (a phone, or an iPad's coarse pointer), the same rules under each: the marks at the ends nearer the
  // column's edge, the +'s circle its padding box round the + (a clear border, uneven, sets it off).
  const finger = (pre) => [
    `${pre}.hh-e>.hgr{justify-items:end}`,
    `${pre}.hh-e>.hgr:last-child{margin-inline-end:0}`,
    `${pre}.hh-e>.hgr:last-child .ic{margin-inline-end:11px}`,
    `${pre}.hh-e>.add{box-sizing:border-box;border:solid transparent;border-block-width:6px;border-inline-width:8px 4px;border-start-start-radius:24px 22px;border-end-start-radius:24px 22px;border-start-end-radius:20px 22px;border-end-end-radius:20px 22px;background-clip:padding-box}`,
  ];
  for (const rule of finger(".bd .app.r27.phn ")) assert.ok(css.includes(rule), `the phone: ${rule}`);
  const coarseAt = css.indexOf("@media (pointer:coarse){\n  .bd .app.r27 .hh-e");
  assert.ok(coarseAt >= 0, "a coarse pointer's block");
  const coarse = css.slice(coarseAt);
  for (const rule of finger(".bd .app.r27 ")) assert.ok(coarse.slice(0, coarse.indexOf("\n}")).includes(rule), `a coarse pointer: ${rule}`);
  // Above the resize strip where they end on the column's edge (a mouse at 768-1199: the strip takes its last 6px),
  // under a lifted head (z-index 4). Flush on the scrolling column's edge, a ring drawn outside them would be cut: the
  // app draws none (owner, 2026-12-15), the rule that keeps it so is still there.
  assert.ok(css.includes(".bd .app.r27:not(.phn) .hh-e>:is(.add,.hgr){position:relative;z-index:3}"), "over the strip");
  assert.match(css, /\.cl-h\.hh\.lift\{z-index:4;/, "a lifted head stays over them");
  assert.match(source("design/no-focus-outline.css"), /:focus-visible,[\s\S]*?\{outline:none !important\}/, "no focus rings in the app");
  // Literal colours: none; the marks keep the tokens they had.
  const added = css.slice(css.indexOf(".hh-e{"), css.indexOf("@media (prefers-reduced-motion:reduce){.cl-h .hf>.chv"));
  assert.doesNotMatch(added.replace(/color-mix\(in srgb,#000 38%,transparent\)/, ""), /#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i, "tokens only");
});

// ------------------------------------------------------------------ S9: what the three switches hide

test("S9: the switches are read from the resolved preferences when given, else from the wire; off at first", () => {
  assert.deepEqual(g.hiddenSettled(null), { outcomes: false, threads: false, discussions: false });
  assert.deepEqual(g.hiddenSettled({ id: "m", ui_prefs: {} }), { outcomes: false, threads: false, discussions: false });
  assert.deepEqual(g.hiddenSettled({ id: "m", ui_prefs: { hide_settled_outcomes: true, hide_settled_discussions: true } }), { outcomes: true, threads: false, discussions: true }, "the wire's fields");
  const resolved = { hideSettledOutcomes: false, hideSettledThreads: true, hideSettledDiscussions: false };
  assert.deepEqual(g.hiddenSettled({ id: "m", ui_prefs: { hide_settled_outcomes: true } }, resolved), { outcomes: false, threads: true, discussions: false }, "the resolved keys win where they exist");
  assert.deepEqual(g.hiddenSettled({ id: "m", ui_prefs: { hide_settled_threads: "yes" } }), { outcomes: false, threads: false, discussions: false }, "only true hides");
});

test("S9: the Outcomes heading goes only when no outcome is open or kept for later", () => {
  assert.equal(g.outcomesShown({ open: 0, later: 0, settled: 3 }, false), true, "settled ones shown while not hidden");
  assert.equal(g.outcomesShown({ open: 0, later: 0, settled: 3 }, true), false, "the heading goes with its Settled fold");
  assert.equal(g.outcomesShown({ open: 1, later: 0, settled: 3 }, true), true, "an open outcome keeps it");
  assert.equal(g.outcomesShown({ open: 0, later: 2, settled: 3 }, true), true, "and one for later");
  assert.equal(g.outcomesShown({ open: 0, later: 0, settled: 0 }, false), false, "nothing at all: no half");
  assert.equal(g.outcomesShown({ open: 0, later: 0, settled: 0, other: 2 }, false), true, "tasks in no outcome keep it, for their Other row");
  assert.equal(g.outcomesShown({ open: 0, later: 0, settled: 3, other: 1 }, true), true, "Other keeps it with Settled hidden");
  assert.equal(g.outcomesShown({ open: 0, later: 0, settled: 0, other: 0 }, false), false);
});

test("S9: each switch hides its one Settled fold: a project's Discussions, Home's Threads", () => {
  const h = { outcomes: false, threads: true, discussions: false };
  assert.equal(g.settledFoldHidden(h, null), true, "Home's by Threads");
  assert.equal(g.settledFoldHidden(h, "prj_a"), false, "a project's by Discussions");
  assert.equal(g.settledFoldHidden({ outcomes: true, threads: false, discussions: true }, "prj_a"), true);
});

test("S9 wiring: Settled folds go, Snoozed stays, nothing else is touched", () => {
  const threads = sb.slice(sb.indexOf("function Threads("), sb.indexOf("function SettleZone("));
  assert.match(threads, /<Show when=\{!settledHidden\(\)\}>\s*<Fold id="settled" name="Settled"/, "the list's Settled fold");
  assert.doesNotMatch(threads, /<Show when=\{!settledHidden\(\)\}>\s*<Fold id="snoozed" name="Snoozed"/, "Snoozed stays");
  const outcomes = sb.slice(sb.indexOf("function Outcomes("), sb.indexOf("function ProjectHead("));
  assert.match(outcomes, /<Show when=\{done\(\)\.length > 0 && !hideSettled\(\)\}>/, "the Outcomes' Settled fold");
  assert.match(outcomes, /outcomesShown\(\{ open: open\(\)\.length, later: later\(\)\.length, settled: done\(\)\.length, other: otherCount\(\) \}, hideSettled\(\)\)/);
  // From the sidebar's own preferences, with a change drawn ahead: the folds go or come back at once.
  assert.match(sb, /const hidden = createMemo<HiddenSettled>\(\(\) => hiddenSettled\(me\(\), prefs\(\)\)\);/);
  // Every reader of the member's row in the sidebar reads the acting member's own, never the workspace's first (P2-5).
  assert.doesNotMatch(sb, /member\(\)\[0\]/, "no member()[0]");
  assert.doesNotMatch(sb, /useRows\("member"/, "no list of every member's rows");
  // The foot reads the member through the one health and member summary (`useHealthSummary`, which the phone's More
  // reads too): the acting member's own row.
  const summary = sb.slice(sb.indexOf("export function useHealthSummary("), sb.indexOf("export function Foot("));
  assert.match(summary, /const me = useRow\("member", \(\) => status\(\)\?\.member \?\? null\);\s*const memberName = \(\) => str\(me\(\)\?\.name\) \|\| "You";/);
  assert.match(sb.slice(sb.indexOf("export function Foot(")), /memberName: name \} = useHealthSummary\(\);/, "the foot reads it");
});

// ------------------------------------------------------------------ Settings 1: the ways in from the sidebar

test("Settings 1: the account button and a project's menu open their addresses, the rail's New project its sheet; no window", () => {
  assert.doesNotMatch(sb, /openSystem/, "nothing opens the retired window");
  assert.match(sb, /<button type="button" class="wsb" aria-label=\{`\$\{name\(\)\}, settings`\}[^>]*onClick=\{\(\) => go\(settingsAt\(\)\)\}>/, "the account button: #/settings");
  assert.doesNotMatch(sb.slice(sb.indexOf("export function Foot(")), /class="wsb" aria-haspopup/, "a place, not a dialog");
  // The rail's + opens New project's sheet over wherever the member is, behind the same gate (`canCreate`).
  assert.match(sb, /<Show when=\{canCreate\(\)\}>\s*<button type="button" class="npr" aria-label="New project" title="New project" onClick=\{\(\) => openNewProject\(\)\}>/, "the rail: the sheet");
  assert.doesNotMatch(sb, /settingsAt\("projects", "add"\)/, "never the old page's address");
  assert.match(sb, /if \(value === "settings"\) go\(settingsAt\("projects", id\(\)\)\);/, "a project's menu: #/settings/projects/<project>");
  // On the desktop the list of areas is the sidebar's body while the member is in Settings.
  const col = sb.slice(sb.indexOf("export function Column("));
  assert.match(col, /const inSettings = \(\) => place\(\)\.screen\.kind === "settings-page" && !phone\(\);/);
  assert.match(col, /<SettingsSide \/>/);
  // It comes with Settings, fetched after the first screen; the record it reads is a leaf of its own.
  assert.match(sb, /const SettingsSide = later\(\(\) => import\("\.\.\/settings\/Settings"\), "SettingsSide", nothing\);/);
  assert.match(sb, /import \{ useSettings \} from "\.\.\/settings\/state";/);
});
