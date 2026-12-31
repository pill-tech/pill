// UI/UX Audit Wave B (#32919), the settings half: UX-13 Usage says one total to the cent, UX-14 the desktop Settings
// sidebar's counts are in the fault colour, UX-37(2) Appearance names the mode the address asked for, UX-15 Approved has
// one You row and lists your channels once, UX-25 Memory names its Auto model in words and says "Looking" quietly on its own Look again.
// Pure parts compiled from their sources; what the screens draw read from the source text.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const source = (rel) => asEnglish(readFileSync(resolve(here, "../src", rel), "utf8"));

const C = await load("usage/cents");
const A = await load("themeChoice");
const W = await load("thread/modelWords");

test("UX-13: cents round once, half away from zero, and sums are of rounded cents", () => {
  assert.equal(C.toCents(1.005), 101);
  assert.equal(C.toCents(0.125), 13);
  assert.equal(C.toCents(-2.675), -268);
  assert.equal(C.toCents(Number.NaN), 0);
  assert.equal(C.sumCents([0.1, 0.2]), 0.3);
  // Parts whose float sum rounds to 76.22 while their shown values add to 76.20: the total is what is shown.
  const parts = [25.404, 25.404, 25.404, 0.004];
  assert.equal(Number((parts.reduce((a, b) => a + b, 0)).toFixed(2)), 76.22);
  assert.equal(C.sumCents(parts), 76.2);
});

test("UX-13: the breakdown's rows and its total come from the same cents", () => {
  const rows = [
    [1, 3, 0, 0, 0, 0, 40.116, 0],
    [2, 1, 0, 0, 0, 0, 36.104, 0],
    [3, 1, 0, 0, 0, 0, 0.004, 0],
  ];
  const { rows: out, total } = C.centRows(rows);
  assert.deepEqual(out.map((r) => r[6]), [40.12, 36.1, 0]);
  assert.equal(total, 76.22);
  // The rows handed in are left as they were.
  assert.equal(rows[0][6], 40.116);
  // The shown rows add up to the total, to the cent.
  assert.equal(C.sumCents(out.map((r) => r[6])), total);
});

test("UX-13: the chart's key says each lane in the breakdown's cents; the rest is the total less the named lanes", () => {
  const rows = [
    [1, 0, 0, 0, 0, 0, 40.116, 0],
    [2, 0, 0, 0, 0, 0, 30.004, 0],
    [3, 0, 0, 0, 0, 0, 3.333, 0],
    [4, 0, 0, 0, 0, 0, 2.777, 0],
  ];
  const { rows: shown, total } = C.centRows(rows);
  const lanes = [
    { key: "1", keys: ["1"], total: 40.1149 },
    { key: "2", keys: ["2"], total: 30.0049 },
    { key: "other", keys: ["3", "4"], total: 6.1 },
  ];
  const out = C.centLanes(lanes, shown, total);
  assert.deepEqual(out.map((l) => l.total), [40.12, 30, 6.11]);
  assert.equal(C.sumCents(out.map((l) => l.total)), total);
  // A lane drawn from a hub's own "other" series (no id of its own): the rest as well.
  const hubRest = C.centLanes([{ key: "1", keys: ["1"], total: 40 }, { key: "other", keys: ["other"], total: 36 }], shown, total);
  assert.equal(C.sumCents(hubRest.map((l) => l.total)), total);
});

test("UX-13 (P2-3): rows are shared out of the hub's total to the cent, largest remainder, each within a cent", () => {
  // Two $0.004 models in one project: each rounds to nothing, but the hub's $0.008 is 1 cent, and one of them carries it.
  const two = C.reconcileCents([0.004, 0.004], C.toCents(0.008));
  assert.deepEqual(two, [1, 0], "the earlier of two equal remainders takes the owed cent");
  assert.equal(two.reduce((t, c) => t + c, 0), 1);
  // The project view of the same usage: one row of $0.008, the same 1 cent.
  assert.deepEqual(C.reconcileCents([0.008], C.toCents(0.008)), [1]);
  // Float drift ($76.24 over parts that round to $76.23): the sum is the anchored total and no row moves past a cent.
  const parts = [40.123, 30.004, 6.113];
  const anchored = C.toCents(76.24);
  const got = C.reconcileCents(parts, anchored);
  assert.equal(got.reduce((t, c) => t + c, 0), anchored);
  got.forEach((c, i) => assert.ok(Math.abs(c - C.toCents(parts[i])) <= 1, `row ${i}: ${c} within a cent of ${C.toCents(parts[i])}`));
  assert.deepEqual(got, [4012, 3001, 611], "the largest remainder (.4) takes the owed cent");
  // Taken back too: parts whose whole cents already pass the total give one back, from the smallest remainder.
  assert.deepEqual(C.reconcileCents([0.019, 0.019], 1), [0, 1]);
  assert.deepEqual(C.reconcileCents([0.019, 0.012], 1), [1, 0]);
  assert.deepEqual(C.reconcileCents([], 5), []);
  // Review 2 Minor 4: whole cents stay whole (float sums never leave a stray remainder), and float noise never breaks
  // a tie between equal remainders: the earlier row takes the cent.
  assert.deepEqual(C.reconcileCents([0.1, 0.2, 0.30000000000000004], 60), [10, 20, 30]);
  assert.deepEqual(C.reconcileCents([0.1 + 0.2, 0.3], 60), [30, 30]);
  assert.deepEqual(C.reconcileCents([0.115, 0.11500000000000001], 23), [12, 11]);
  // Review 2b Minor 1: dollar rows with float-noisy cents (0.07 * 100, 0.29 * 100) share out a cent owed or taken back to
  // the earliest row, never to a row whose remainder is only noise.
  assert.deepEqual(C.reconcileCents([40, 12.5, 0.07, 0.29, 0.03], 5290), [4001, 1250, 7, 29, 3]);
  assert.deepEqual(C.reconcileCents([40, 12.5, 0.07, 0.29, 0.03], 5288), [3999, 1250, 7, 29, 3]);
});

test("UX-13 (P2-3): Group by never moves the figure: every grouping's rows sum to the same anchored total", () => {
  const hub = 76.2349;
  const cents = C.toCents(hub);
  const row = (id, usd) => [id, 0, 0, 0, 0, 0, usd];
  const byModel = [row(1, 40.1213), row(2, 30.0049), row(3, 6.1087)];
  const byProject = [row(10, 0.004), row(11, 0.004), row(12, 76.2269)];
  const byHarness = [row(20, 76.2349)];
  const totals = [byModel, byProject, byHarness].map((rows) => {
    const r = C.reconcileRows(rows, cents);
    assert.equal(C.toCents(r.rows.reduce((t, x) => t + x[6], 0)), cents, "the rows add up to the figure");
    r.rows.forEach((x, i) => assert.ok(Math.abs(C.toCents(x[6]) - C.toCents(rows[i][6])) <= 1));
    return r.total;
  });
  assert.deepEqual(totals, [76.23, 76.23, 76.23]);
  // The breakdown's original rows are left as they were.
  assert.equal(byProject[0][6], 0.004);
});

test("UX-13: Usage's figure, its breakdown and its chart read one cent source", () => {
  const usage = source("usage/Usage.tsx");
  assert.match(usage, /import \{ centLanes, reconcileRows, toCents \} from "\.\/cents";/);
  // The figure is the hub's own total in cents, whatever Group by shows; the rows are shared out of it.
  assert.match(usage, /const totalCents = createMemo\(\(\) => \(u\.view\(\) \? toCents\(u\.view\(\)!\.totals\.usd\) : 0\)\);/);
  assert.match(usage, /return reconcileRows\(v\.breakdown\[shownBy\(\)\] \?\? \[\], totalCents\(\)\);/);
  assert.match(usage, /top: reconcileRows\(v\.breakdown\.model, totalCents\(\)\)\.rows/);
  assert.match(usage, /saidValue = money\(cent\(\)\.total\)/);
  assert.match(usage, /splitMoney\(cent\(\)\.total\)\[0\]/);
  assert.match(usage, /<UsageLedger rows=\{cent\(\)\.rows\}.*total=\{cent\(\)\.total\}/);
  assert.match(usage, /<UsageShares rows=\{cent\(\)\.rows\}.*total=\{cent\(\)\.total\}/);
  assert.match(usage, /measure\(\) === "usd" \? centLanes\(drawn, cent\(\)\.rows, cent\(\)\.total\) : drawn/);
  assert.doesNotMatch(usage, /splitMoney\(V\(\)\.totals\.usd\)/);
  const chart = source("usage/UsageChart.tsx");
  assert.match(chart, /props\.measure === "usd" \? sumCents\(props\.lanes\.map\(\(l\) => l\.total\)\)/);
});

test("UX-14: the desktop Settings sidebar's waiting count is in the fault colour, as the phone's row is", () => {
  const css = source("design/settings2.css");
  const rule = css.slice(css.indexOf(".us-side-n {"), css.indexOf("}", css.indexOf(".us-side-n {")));
  assert.match(rule, /color: var\(--u-fault\);/);
  assert.doesNotMatch(rule, /--u-text-2/);
  const settings = source("settings/Settings.tsx");
  assert.match(settings, /<span class="us-side-n">\{waits\(\)\}<\/span>/);
  assert.match(settings, /fault=\{waits\(\) > 0 && !defs\(\)\[a\.id\]\?\.calm\?\.\(\)\}/);
  // What an area says is nothing gone wrong (`calm`) is counted there too, in neither place in the fault colour.
  assert.match(settings, /class="us-side-row" data-calm=\{defs\(\)\[a\.id\]\?\.calm\?\.\(\) \? "" : undefined\}/);
  assert.match(css, /\[data-calm\] > \.us-side-n \{\s*color: var\(--u-text-2\);/);
});

test("UX-37(2): Appearance names what the page draws when the address asks for a mode", () => {
  assert.equal(A.shownThemeFor("dark", "paper", "ink"), "light", "?mode=paper over a kept Dark");
  assert.equal(A.shownThemeFor("light", "ink", "ink"), "dark", "?mode=ink over a kept Light");
  assert.equal(A.shownThemeFor("system", "paper", "ink"), "light", "?mode=paper over System on a dark device");
  assert.equal(A.shownThemeFor("system", "ink", "ink"), "system", "System, drawing what the device asks");
  assert.equal(A.shownThemeFor("system", "ink", "paper"), "dark", "?mode=ink over System on a light device");
  assert.equal(A.shownThemeFor("dark", "ink", "paper"), "dark");
  assert.equal(A.shownThemeFor("light", "paper", "ink"), "light");
  assert.equal(A.resolveMode("light", "ink"), "paper");
  assert.equal(A.resolveMode("dark", "paper"), "ink");
  assert.equal(A.resolveMode("system", "paper"), "paper");
  // One shownTheme for every picker: Settings reads theme.ts's, as onboarding does; no second copy of the rule.
  const settings = source("settings/Settings.tsx");
  assert.match(settings, /import \{ setTheme, shownTheme \} from "\.\.\/theme";/);
  assert.match(settings, /<LChoice seg name="Appearance" value=\{shownTheme\(\)\} /);
  assert.doesNotMatch(settings, /from "\.\/appearance"/);
  assert.doesNotMatch(settings, /prefers-color-scheme/);
});

test("UX-15: Approved lists you once, Owner once, and your channels once on your page", () => {
  const ap = source("assistant/Approved.tsx");
  const list = ap.slice(ap.indexOf("export function ApprovedList"), ap.indexOf("export function ApprovedDetail"));
  // One row, never one per channel.
  assert.doesNotMatch(list, /<For each=\{yours\(\)\}/);
  assert.equal((list.match(/<Pic name="You" \/>/g) ?? []).length, 1);
  assert.equal((list.match(/Owner\s*<\/Badge>/g) ?? []).length, 1);
  assert.match(list, /joinList\(yours\(\)\.map\(\(y\) => ctx\.label\(str\(y\.a\.channel\)\)\)\)/);
  // Your page: Channels once; no "Your channels" list beside it; adding another sits under Channels.
  assert.doesNotMatch(ap, /<h3>Your channels<\/h3>/);
  assert.doesNotMatch(ap, /class="aolines"/);
  assert.equal((ap.match(/<h3>Channels<\/h3>/g) ?? []).length, 1);
  assert.match(ap, /<Show when=\{owner\(\)\}>\s*<AddYourLine \/>\s*<\/Show>/);
  assert.match(ap, /Add your contact/);
  // Step 4 (Review 1 P2-2): with more than one of your channels, your page switches between them; each is its `you-<n>`
  // page, so the Style it names and the Chat it opens are that channel's.
  assert.match(ap, /<Show when=\{owner\(\) && addresses\(props\.c\)\.length > 1\}>\s*<div class="ads ayls">\s*<SegmentedControl\s+class="aseg ayl"\s+aria-label="Your channel"\s+value=\{String\(props\.line\)\}/);
  assert.match(ap, /ctx\.pick\("approved", youKey\(Number\(v\)\), \{ replace: true \}\)/);
  assert.match(ap, /`\$\{styleHere\(\)\}, on \$\{ctx\.label\(str\(addr\(\)\?\.channel\)\)\}`/, "Style names the channel it is set on");
  assert.match(source("design/assistant.css"), /@media \(pointer:coarse\)\{\.asx \.ayl>:is\(button,\[data-slot=segmented-control-item\]\)\{min-height:44px\}\}/);
  // Back from any of your channels' pages finds the one You row (Minor 11).
  const as = source("assistant/Assistant.tsx");
  assert.match(as, /you\(row\) \? rows\(\)\.find\(\(r\) => you\(r\.dataset\.id\)\)/);
});

test("UX-25: Memory's Auto model is named in words, and Looking is a quiet status, never a dimmed button", () => {
  assert.equal(W.prettyModel("claude-haiku-5-5"), "Claude Haiku 5.5");
  assert.equal(W.modelWords("claude-haiku-5-5", []), "Claude Haiku 5.5");
  const mem = source("settings/Memory.tsx");
  assert.match(mem, /`Auto uses \$\{modelWords\(p\.model, m\.models\(\)\)\}`/);
  assert.doesNotMatch(mem, /`Auto uses \$\{p\.model\}/);
  // P2-4: Look again stays mounted while it looks (K21: the focus stays on it), its busy word drawn quietly.
  assert.match(mem, /action=\{\{ label: "Look again", busy: d\.looking\(\) \? "Looking" : undefined, onPress: \(\) => void d\.load\(true\) \}\}/);
  assert.doesNotMatch(mem, /action=\{d\.looking\(\) \? undefined/, "never unmounted while it looks");
  assert.doesNotMatch(mem, /mm-look/);
  // The live region is always mounted, empty until it looks.
  assert.match(mem, /<span class="sr" role="status">\s*\{d\.looking\(\) \? "Looking" : ""\}\s*<\/span>/);
  const css = source("design/memory.css");
  const quiet = css.match(/\.mmdt>\.us-sec-h>\.us-sec-a\[aria-busy="true"\],\s*\.mmdt>\.us-row\.us-add\[aria-busy="true"\]\{([^}]*)\}/);
  assert.ok(quiet, "the busy action's quiet rule");
  for (const d of ["opacity:1", "background:none", "box-shadow:none", "color:var(--u-text-2)"]) assert.ok(quiet[1].split(";").includes(d), d);
  assert.doesNotMatch(css.slice(css.indexOf("UX-25")), /outline/, "no focus ring of its own (no-focus-outline.css)");
});

test("Wave B settings: no mid-dot added to the screens it touches", () => {
  for (const f of ["usage/cents.ts", "themeChoice.ts"]) assert.ok(!source(f).includes("·"), f);
  const ap = source("assistant/Approved.tsx");
  const list = ap.slice(ap.indexOf("export function ApprovedList"), ap.indexOf("export function ApprovedDetail"));
  assert.ok(!list.includes("·"));
});
