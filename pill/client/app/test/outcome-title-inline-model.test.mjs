// Outcome and task detail, Direction A (waves/active #31562), read with no page: a task's code set apart from its title
// (general, never a name or project of anyone's), a thread's latest line with code inside its bold drawn as code, a
// model row named by its slug read in words, and what closes a task in the ledger's short words. Plus the source pins
// that hold the screens to it: the lane strip, the lane order, the phone's Find and sticky bar, the live run leading a
// claimed task, and the ledger's stylesheet in tokens only.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { outsideForced } from "./forced-colors-pixels.mjs";
import { CASCADE } from "../chunks.ts";

const T = await load("outcome/title");
const I = await load("md/inlineText");
const M = await load("thread/modelWords");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
/** The ledger's sheet whole: what the first screen has of it, then the rest, as they stand. */
const ledgerCss = () => source("design/first-under-ledger.css") + source("design/outcome-ledger.css");

test("parseTaskTitle: a short bracketed tag is the code, the words after it the title", () => {
  assert.deepEqual(T.parseTaskTitle("[DUR-4] Fix the reconnect stall"), { code: "DUR-4", title: "Fix the reconnect stall" });
  assert.deepEqual(T.parseTaskTitle("[IH-2] — Inbox health chips"), { code: "IH-2", title: "Inbox health chips" });
  assert.deepEqual(T.parseTaskTitle("[Pill Issue] tool call failed"), { code: "Pill Issue", title: "tool call failed" });
  assert.deepEqual(T.parseTaskTitle("  [MOBILITY-S3]   Move the thread  "), { code: "MOBILITY-S3", title: "Move the thread" });
});

test("parseTaskTitle: a long tag gives its identifier, else the title stays whole", () => {
  assert.deepEqual(T.parseTaskTitle("[Durability DUR-4 · reconnect stall rebase] Fix it"), { code: "DUR-4", title: "Fix it" });
  assert.deepEqual(T.parseTaskTitle("[Wave I follow-up for the outcome page R5A] Tidy"), { code: "R5A", title: "Tidy" });
  const plain = "[Some long words in brackets with no code at all] then words";
  assert.deepEqual(T.parseTaskTitle(plain), { code: null, title: plain });
});

test("parseTaskTitle: no tag, an empty tag or nothing after it: no code, the title as drawn", () => {
  assert.deepEqual(T.parseTaskTitle("Ship the ledger"), { code: null, title: "Ship the ledger" });
  assert.deepEqual(T.parseTaskTitle("[P1]"), { code: null, title: "[P1]" });
  assert.deepEqual(T.parseTaskTitle("[ ] Nothing in it"), { code: null, title: "[ ] Nothing in it" });
  assert.deepEqual(T.parseTaskTitle("Fix [DUR-4] later"), { code: null, title: "Fix [DUR-4] later" });
  assert.deepEqual(T.parseTaskTitle(""), { code: null, title: "" });
  // A title's own lines stay, trimmed, blank ones dropped.
  assert.deepEqual(T.parseTaskTitle("[DUR-4] First line\n\n  second line  "), { code: "DUR-4", title: "First line\nsecond line" });
  assert.deepEqual(T.parseTaskTitle("First line\n\n second"), { code: null, title: "First line\nsecond" });
});

test("parseTaskTitle is general: no project, person or code is written into it", () => {
  // Its code, not its comments (which show what a title may look like).
  const src = source("outcome/title.ts").replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
  for (const word of ["Abdullah", "pill.dev", "DUR", "IH-", "MOBILITY", "Hive", "workhorse"]) assert.ok(!src.includes(word), word);
});

test("spans: code inside bold is drawn as code, and the line reads the same without its markers", () => {
  const line = "2. **Held Back — `IH-1` (`5b1887f669`):** Verified via `waves/merges #28845`";
  assert.deepEqual(I.spans(line), [
    { t: "text", s: "2. " },
    {
      t: "b",
      s: "Held Back — `IH-1` (`5b1887f669`):",
      kids: [
        { t: "text", s: "Held Back — " },
        { t: "code", s: "IH-1" },
        { t: "text", s: " (" },
        { t: "code", s: "5b1887f669" },
        { t: "text", s: "):" },
      ],
    },
    { t: "text", s: " Verified via " },
    { t: "code", s: "waves/merges #28845" },
  ]);
  assert.equal(I.plain(line), "2. Held Back — IH-1 (5b1887f669): Verified via waves/merges #28845");
  // Italic holding code too.
  assert.deepEqual(I.spans("*see `x`*"), [{ t: "i", s: "see `x`", kids: [{ t: "text", s: "see " }, { t: "code", s: "x" }] }]);
});

test("spans: a line cut short drops the markers it left open, never shows them", () => {
  assert.deepEqual(I.spans("**Held Back — `IH-1` (`5b18"), [
    { t: "text", s: "Held Back — " },
    { t: "code", s: "IH-1" },
    { t: "text", s: " (5b18" },
  ]);
  assert.equal(I.plain("Done **almost"), "Done almost");
  // Plain bold and the old shapes stay as they were.
  assert.deepEqual(I.spans("a **bold** b"), [{ t: "text", s: "a " }, { t: "b", s: "bold" }, { t: "text", s: " b" }]);
  assert.deepEqual(I.spans("2 * 3 and snake_case_name"), [{ t: "text", s: "2 * 3 and snake_case_name" }]);
});

test("parseTaskTitle: a nested bracket, a Markdown link, a checkbox and an over-long identifier are no code (M4, M5)", () => {
  assert.deepEqual(T.parseTaskTitle("[[A]] foo"), { code: null, title: "[[A]] foo" });
  assert.deepEqual(T.parseTaskTitle("[x] Done"), { code: null, title: "[x] Done" });
  assert.deepEqual(T.parseTaskTitle("[X] Done"), { code: null, title: "[X] Done" });
  assert.deepEqual(T.parseTaskTitle("[docs](https://pill.dev) note"), { code: null, title: "[docs](https://pill.dev) note" });
  // A two-letter tag is still a code; only the lone checkbox mark is not.
  assert.deepEqual(T.parseTaskTitle("[xy] ok"), { code: "xy", title: "ok" });
  const long = "[Long tag with ABCDEFGHIJKLMNOPQRSTUVWXYZ-12345 inside it] then words";
  assert.deepEqual(T.parseTaskTitle(long), { code: null, title: long }, "an identifier past 24 characters is no badge");
});

test("spans: markers nothing opened stay as written (P2-2)", () => {
  for (const line of ["read __dirname first", "set FOO__BAR=1", "compute 2 ** 10", "press the ` key", "x**2 and y", "a `` b"]) {
    assert.deepEqual(I.spans(line), [{ t: "text", s: line }], line);
    assert.equal(I.plain(line), line, line);
  }
  // Inside a closed run nothing was cut: its markers stay too.
  assert.deepEqual(I.spans("**a `b**"), [{ t: "b", s: "a `b" }]);
  // Only the last opener of its kind is the cut one; one before it that nothing closes was written so.
  assert.equal(I.plain("2 ** 10 and **almost"), "2 ** 10 and almost");
  assert.equal(I.plain("see (`5b18"), "see (5b18");
  assert.equal(I.plain("__Held back"), "Held back");
});

test("modelWords: a listed row named by its slug reads in words; a row in words stays as written", () => {
  const models = [
    { name: "gemini-4-neon" },
    { name: "Opus 5.5", names: { harnesses: [{ name: "claude-opus-5-5" }] } },
    { name: "gpt-6.1-terra", names: { harnesses: [{ name: "gpt-6.1-terra" }] } },
    { name: "fable", label: "Fable 5.2", names: { harnesses: [{ name: "claude-fable-5-2" }] } },
  ];
  assert.equal(M.modelWords("gemini-4-neon", models), "Gemini 4 Neon");
  assert.equal(M.modelWords("claude-opus-5-5", models), "Opus 5.5");
  assert.equal(M.modelWords("gpt-6.1-terra", models), "GPT 6.1 Terra");
  assert.equal(M.modelWords("claude-fable-5-2", models), "Fable 5.2");
  assert.equal(M.listedModel("gemini-4-neon", models), "Gemini 4 Neon");
  assert.equal(M.listedModel("not-listed-1", models), undefined);
});

test("modelWords: with no models listed, a slug still reads in words", () => {
  assert.equal(M.modelWords("claude-opus-5-5", []), "Claude Opus 5.5");
  assert.equal(M.modelWords("gemini-4-neon", []), "Gemini 4 Neon");
  assert.equal(M.modelWords("gpt-6.1-terra", []), "GPT 6.1 Terra");
  assert.equal(M.modelWords("openai/gpt-6", []), "GPT 6");
  assert.equal(M.modelWords("", []), "");
  assert.equal(M.modelWords(null, []), "");
});

test("closesText: the ledger's short words", () => {
  const me = "mbr_me";
  assert.equal(T.closesText({ closes_on: { kind: "manual" }, holder: { kind: "member", member: me } }, me), "Manual, You");
  assert.equal(T.closesText({ closes_on: { kind: "manual" }, holder: { kind: "agent" } }, me), "Manual, Holder");
  assert.equal(T.closesText({ closes_on: { kind: "answer" } }), "Ask answered");
  assert.equal(T.closesText({ closes_on: { kind: "check", name: "ci" } }), "ci passes");
  assert.equal(T.closesText({ closes_on: { kind: "check", name: "ci", version: "abc" } }), "ci passes on abc");
  assert.equal(T.closesText({ closes_on: { kind: "event", pattern: "deploy.ok" } }), "deploy.ok reported");
  assert.equal(T.closesText({}), "");
});

test("the screens: the lane strip, the lane order, the phone's Find, the code badges and the live run first", () => {
  const oc = source("outcome/Outcome.tsx");
  assert.match(oc, /<ul class="cnt num hl oc-strip" aria-label="Task lanes">/);
  assert.match(oc, /aria-pressed=\{lane\(\) === l\(\)\.k \? "true" : "false"\}/, "a cell says it is picked");
  assert.match(oc, /onClick=\{\(\) => setLane\(lane\(\) === l\(\)\.k \? null : l\(\)\.k\)\}/, "a tap again shows every lane");
  const at = (re) => oc.search(re);
  const lanes = [/id="og-moving" name="In progress"/, /id="og-waiting" name="Waiting"/, /id="og-next" name="Queued"/, /id="og-closed" name="Closed"/].map(at);
  assert.ok(lanes.every((n) => n > 0), String(lanes));
  assert.deepEqual([...lanes].sort((a, b) => a - b), lanes, "In progress, Waiting, Queued, Closed");
  assert.match(oc, /class="ib oc-fb"/);
  assert.match(oc, /aria-label=\{isOther\(\) \? "Find in Other" : "Find in outcome"\}\s*aria-pressed=/);
  assert.match(oc, /<div class="oc-srch-drawer" id="oc-srch">/);
  assert.match(oc, /foldHeight=\{80\} slack=\{24\}/, "a heading and two whole lines of the statement (Step 3 V2)");
  assert.match(oc, /<span class="tk-code tk-bar-code">/);
  assert.match(oc, /<h1>Task<\/h1>/, "the phone's task bar still names the screen");
  const task = source("outcome/Task.tsx");
  assert.match(task, /<Show when=\{claimed\(\)\}>\s*<Working i=\{x\(\)\} closed=\{!owed\(\)\} \/>/);
  assert.match(task, /<Field name="Closes">/);
  assert.match(task, /<Field name="Created">/);
  assert.match(task, /<span class="tk-code">\{code\(\)\}<\/span>/);
  // P2-4, V3: the live run's row leads with its harness's mark and ends in a chevron on every screen.
  assert.match(task, /icon=\{<Pg harness=\{str\(thread\(\)\?\.harness\)\} \/>\}\s*name=\{who\(\)\}/);
  assert.match(task, /chevron\s*label=\{`\$\{who\(\)\}\. Open its thread`\}/);
  // P2-3, M9: the phone's Find is focused inside the tap (iOS raises its keys only then), names its drawer only while
  // it is there, and gives the focus back to its icon when it closes.
  assert.match(oc, /setSearching\(true\);[\s\S]{0,240}flush\(\);\s*drawerInput\?\.focus\(\);/);
  assert.doesNotMatch(oc, /requestAnimationFrame\(\(\) => drawerInput/);
  assert.match(oc, /aria-controls=\{findOpen\(\) \? "oc-srch" : undefined\}/);
  assert.match(oc, /const closeFind = \(\) => \{\s*setFind\(""\);\s*setSearching\(false\);\s*findButton\?\.focus\(\);/);
  // P2-5: the phone's held bar keeps the whole title as its tooltip.
  assert.match(oc, /<h1 class=\{\{ tt: true, who: true, "u-trail-who": true, "u-trail-fixed": isOther\(\) \}\} tabindex="-1" title=\{title\(\)\}>/);
  // P2-1, M10, M11: a picked lane with nothing to list says so; Closed picked has no open pager; the lane is declared
  // before the effect that resets it.
  assert.match(oc, /<Show when=\{lane\(\) && !laneRows\(\)\}>\s*<p class="nil">No matching tasks<\/p>/);
  assert.match(oc, /<Show when=\{lane\(\) !== "closed" && itemsPage\.hasMore\(\)\}>/);
  assert.ok(oc.indexOf("const [lane, setLane] = createSignal") < oc.indexOf("setLane(null);"), "lane declared before its reset");
  assert.match(source("outcome/Long.tsx"), /foldHeight\?: number; slack\?: number/);
  assert.match(source("thread/SubagentCard.tsx"), /<span class="hb-l">\s*<Inline text=\{line\(\)\} \/>/);
});

test("the ledger's stylesheet: loaded after r5a-work.css, tokens only, no shadow, the phone's bar sticky", () => {
  const main = source("main.tsx");
  assert.ok(main.indexOf('import "./design/first-under-ledger.css";') === main.indexOf('import "./design/r5a-work.css";') + 'import "./design/r5a-work.css";\n'.length, "right after r5a-work.css");
  // The rest of it comes with the first later screen, and stands right after those (`chunks.ts`).
  assert.equal(CASCADE[CASCADE.findIndex((r) => r.sheets.includes("design/first-under-ledger.css")) + 1].sheets.join(), "design/outcome-ledger.css");
  const css = outsideForced(ledgerCss().replace(/\/\*[\s\S]*?\*\//g, ""));
  assert.doesNotMatch(css, /#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(|(?<![\w-])(black|white|orange)(?![\w-])/i, "no literal colour");
  assert.doesNotMatch(css, /box-shadow/, "no shadow");
  assert.match(css, /\.bd \.app\.r27\.phn>\.main\.s10e>\.pgh\.wrh\{position:sticky;top:0;z-index:4;background:var\(--u-ground,var\(--ground\)\);border-bottom:1px solid var\(--u-rule,var\(--line\)\)\}/);
  assert.match(css, /\.s10e \.cnt\.oc-strip\{display:grid;grid-template-columns:repeat\(4,minmax\(0,1fr\)\)/);
  assert.match(css, /mask-image:linear-gradient\(to bottom,currentColor calc\(100% - 18px\),transparent\)/, "an 18px fade");
  // P2-5: two lines of title at most in the held bar, no padding under them for a cut line to show in.
  assert.match(css, /\.bd \.app\.r27\.phn>\.main\.s10e>\.pgh\.wrh>h1\.tt\.who\{display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden;margin-block:0 9px;padding-block:9px 0\}/);
  // V1: under 600px of pane the strip goes with the list.
  assert.match(css, /@container mn \(max-width:599\.98px\)\{\.s10e\.tko>\.mh\.lh>\.cnt\.oc-strip\{display:none\}\}/);
  // M1: an empty facts list keeps r5a-work.css's hide (no hairline drawn for nothing).
  assert.match(css, /\.s10e \.tkd>\.tkf:has\(>\*\)\{display:block;/);
  assert.doesNotMatch(css, /\.tkd>\.tkf\{display:block/);
  assert.match(source("design/r5a-work.css"), /\.s10e \.tkd>\.tkf:not\(:has\(>\*\)\)\{display:none\}/);
  // M4: a code too long for its badge ends in an ellipsis inside it. P1-1 (Review 2): clipped, never hidden, never a
  // scroll container.
  assert.match(css, /\.s10e \.tk-code\{[^}]*overflow:clip;text-overflow:ellipsis;white-space:nowrap/);
  assert.doesNotMatch(css, /\.s10e \.tk-code\{[^}]*overflow:hidden/);
  // itm_01MA9GCN2G7CP5ZNZT2WYP50XV: WebKit (iPadOS, iOS, Safari) still puts a clipped inline-block's baseline on its
  // bottom edge, so a baseline-relative alignment lifted the badge ~6px above its title there (line 1 at 26px). Set on
  // its line's top, never by a length, a percentage or `baseline`; `middle` runs ~2px low on the font's x-height and
  // grows line 1.
  const badge = css.match(/\.s10e \.tk-code\{([^}]*)\}/)?.[1] ?? "";
  assert.match(badge, /(^|;)vertical-align:top(;|$)/, "the row's badge on its line's top, not on a baseline");
  assert.doesNotMatch(badge, /vertical-align:(baseline|middle|-?[\d.]+(px|em|rem|%)?)(;|$)/, "no baseline-relative alignment on the row's badge");
  assert.equal((badge.match(/vertical-align:/g) ?? []).length, 1, "one alignment");
  // `top` is level only while the badge is its title's line tall: an 18px line inside 1px borders, on a 20px line.
  assert.match(badge, /border:1px solid var\(--u-rule,var\(--line\)\)/);
  assert.match(badge, /font:500 11px\/18px var\(--pd-mono\)/);
  assert.match(badge, /box-sizing:border-box/);
  assert.doesNotMatch(badge, /(^|;)\s*(margin|margin-block(-start|-end)?|margin-top|margin-bottom|padding-block(-start|-end)?|padding-top|padding-bottom|line-height|height|min-height|max-height|block-size|min-block-size|max-block-size|border-width|border-style|border(-block(-start|-end)?|-top|-bottom)(-width|-style)?)\s*:/, "nothing else on its height");
  for (const p of ["font", "padding", "border"]) {
    assert.equal((badge.match(new RegExp("(^|;)\\s*" + p + "\\s*:", "g")) ?? []).length, 1, `one ${p} on the badge`);
  }
  assert.match(badge, /(^|;)padding:0 6px(;|$)/);
  // m2 (#36119 Review 1): nothing anywhere in the file overrides the badge's 20px height, in any rule that selects it:
  // a repeated base rule, a surface-scoped one or one inside @media/@supports included. Only the base rule is skipped.
  const heightProp = /(^|;)\s*(margin|margin-block(-start|-end)?|margin-top|margin-bottom|padding|padding-block(-start|-end)?|padding-top|padding-bottom|line-height|font|height|min-height|max-height|block-size|min-block-size|max-block-size|border|border-width|border-style|border(-block(-start|-end)?|-top|-bottom)(-width|-style)?)\s*:/;
  // r2 (#42185 Review 2): a rule nested inside a badge rule (`@media`, `@supports`, `&:is(...)`) is matched below under
  // its own selector, which does not name the badge, so none may exist at all.
  const nestedInBadge = /\.tk-code(?![\w-])[^{}]*\{[^{}]*\{/;
  for (const nested of [".s10e .tk-code{padding:0 6px;@media (pointer:coarse){line-height:22px}}", ".s10e .tk-code{&:is(.x){line-height:22px}}", "@supports (-webkit-touch-callout:none){.s10e .tk-code{@media (hover:none){top:1px}}}"]) {
    assert.match(nested, nestedInBadge, `the nesting guard sees ${nested}`);
  }
  for (const flat of [".s10e .tk-code{padding:0 6px}@media (pointer:coarse){.s10e .tk-code{display:none}}", ".s10e .tk-code-x{color:red}.a{b:c}"]) {
    assert.doesNotMatch(flat, nestedInBadge, `the nesting guard passes ${flat}`);
  }
  assert.doesNotMatch(css, nestedInBadge, "no rule nested in a badge rule");
  // r3 (#42185 Review 2): no rule moves the badge off its line's top either, so a WebKit-only @supports nudge cannot pass
  // Chrome-only shots.
  const nudgeProp = /(^|;)\s*(position\s*:\s*(relative|absolute|fixed|sticky)|(top|bottom|inset|inset-block(-start|-end)?|translate|(-webkit-)?transform)\s*:)/;
  for (const nudge of ["position:relative;top:-1px", "top:1px", "bottom:2px", "inset:-1px 0 0", "inset-block-start:1px", "translate:0 -1px", "transform:translateY(-1px)", "-webkit-transform:translateY(1px)"]) {
    assert.match(nudge, nudgeProp, `the nudge guard sees ${nudge}`);
  }
  for (const level of ["vertical-align:top", "inset-inline:auto 0", "transition:transform .2s", "text-overflow:ellipsis"]) {
    assert.doesNotMatch(level, nudgeProp, `the nudge guard passes ${level}`);
  }
  const codeRules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(([, sel]) => /\.tk-code(?![\w-])/.test(sel));
  assert.ok(codeRules.length >= 2, "the badge's rules found");
  let base = 0;
  for (const [, sel, body] of codeRules) {
    assert.doesNotMatch(body, nudgeProp, `no vertical nudge on the badge: ${sel.trim()}`);
    if (sel.trim() === ".s10e .tk-code" && body === badge && !base++) continue;
    if (/^display:none;?$/.test(body.trim())) continue;
    assert.doesNotMatch(body, heightProp, `no height override on the badge: ${sel.trim()}`);
    assert.doesNotMatch(body, /(^|;)\s*vertical-align\s*:/, `no second alignment on the badge: ${sel.trim()}`);
  }
  assert.match(css, /\.s10e \.oc-ng \.ar\.ot>\.l1\{[^}]*line-height:20px/);
  // M6: logical padding (#32528 v2: the started threads on the run's own start edge).
  assert.match(css, /\.s10e \.tkd>\.u-sec\.tkwo>\.hb-n\.tkn:has\(>li\)\{margin:4px 0 0;padding-block:0;padding-inline:0;border-top:1px solid var\(--u-rule,var\(--line\)\)\}/);
  // V4: the narrow task header's menu target grows inward from the end edge.
  assert.match(source("design/copy-id.css"), /\.bd \.s10e \.lh>\.tbm \.ib::before\{inset-inline:auto 0;transform:translateY\(-50%\)\}/);
  // m2 (Review 2): the menu stands 12px off the copy, so its inward target never covers the copy's.
  assert.match(source("design/copy-id.css"), /\.bd \.s10e \.lh>\.tbm\{margin-inline-start:12px\}/);
});

test("#32528 v2: an outcome's rows flush on their lanes, quiet second lines, a hairline between two tasks", () => {
  const css = ledgerCss().replace(/\/\*[\s\S]*?\*\//g, "");
  // Flush: the row (its li) hangs 8px under a pointer and gives it back inside; the list stays on the edge (Wave I).
  assert.match(css, /html:not\(\[data-u-at="phone"\]\) \.s10e \.oc-ng \.al\{--oc-hang:8px\}/);
  assert.match(css, /\.s10e \.oc-ng \.al>li\{margin-inline-start:calc\(var\(--oc-hang,0px\) \* -1\)\}/);
  assert.match(css, /\.s10e \.oc-ng \.ar\.ot\{column-gap:12px;padding-block:10px;padding-inline-start:var\(--oc-hang,0px\);border-radius:8px\}/);
  assert.doesNotMatch(css, /\.oc-ng \.al\{[^}]*margin/, "the list itself never moves off the edge");
  assert.match(css, /html\[data-u-at="phone"\] \.s10e \.oc-ng \.ar\.ot\{column-gap:8px;min-height:56px;padding:12px 0;border-radius:0\}/);
  // Room under the title, quieter second line and counts.
  assert.match(css, /\.s10e \.oc-ng \.ar\.ot>\.l2\{margin-top:4px;color:var\(--u-text-2,var\(--text-2\)\);font:var\(--u-t-small,var\(--t-time\)\);line-height:18px\}/);
  assert.match(css, /html\[data-u-at="phone"\] \.s10e \.oc-ng \.ar\.ot>\.l2\{margin-top:6px\}/);
  assert.match(css, /\.s10e \.oc-ng \.ar\.ot>\.l2 \.st\{color:var\(--u-text-2,var\(--text-2\)\);font:inherit\}/, "a stuck reason never as loud as its title");
  assert.match(css, /\.s10e \.oc-ng \.ar\.ot>\.bn\{[^}]*color:var\(--u-text-2,var\(--text-2\)\);font:var\(--u-t-small,var\(--t-time\)\);line-height:18px;font-variant-numeric:tabular-nums\}/);
  // The hairline between two tasks, from the heading's edge.
  assert.match(css, /\.s10e \.oc-ng \.al>li\+li::before\{content:"";position:absolute;inset-inline:var\(--oc-hang,0px\) 0;top:0;border-top:1px solid var\(--u-rule,var\(--line\)\);pointer-events:none\}/);
  // Closer under a heading than over the next; quiet waits; the strip on its rule; Show more under its words.
  assert.match(css, /\.s10e \.oc-ng \.gp>div>\.al,\.s10e \.oc-ng \.wg>div>\.al\{margin-top:-2px\}/);
  assert.match(css, /\.s10e \.oc-ng \.wg\+\.wg\{margin-top:4px;border-top:1px solid var\(--u-rule,var\(--line\)\)\}/);
  // #32899: headings keep their targets over a pulled-up row; a hovered or open row's fill has no rule over or under it;
  // the strip's rule and a phone's count follow the writing direction.
  assert.match(css, /\.s10e \.oc-ng :is\(\.fw,\.wg>\.fold\)\{position:relative;z-index:1\}/);
  assert.match(css, /\.s10e \.oc-ng \.al>li:is\(:hover,\[data-cur\]\)::before,\.s10e \.oc-ng \.al>li:is\(:hover,\[data-cur\]\)\+li::before\{border-top-color:transparent\}/);
  assert.match(css, /\.s10e \.cnt\.oc-strip:is\(\[dir=rtl\],\[dir=rtl\] \*\)\{background-position:0 100%\}/);
  assert.match(css, /html\[data-u-at="phone"\] \.s10e \.oc-ng \.ar\.ot>\.bn\{align-self:start;margin-top:6px;padding:0;padding-inline-start:4px\}/);
  assert.doesNotMatch(css, /padding:0 0 0 4px/, "no physical side on the phone's count");
  assert.match(css, /\.s10e \.cnt\.oc-strip\{padding-bottom:6px;background:linear-gradient\(var\(--u-rule,var\(--line\)\),var\(--u-rule,var\(--line\)\)\) 8px 100%\/calc\(100% - 8px\) 1px no-repeat\}/);
  assert.match(css, /\.s10e \.ltx>\.ltxm\{align-items:flex-start;padding-top:6px\}/);
  // Wave I's own rules stay where they are.
  const wave = source("design/r5a-work.css");
  assert.match(wave, /\.s10e \.ng \.gp:last-child\{padding-bottom:6px\}/);
  assert.match(wave, /html \.s10e \.oc-ng\+\.u-fold\.tkci\{margin-top:-6px;padding-top:12px;border-top:1px solid var\(--u-rule,var\(--line\)\)\}/);
});

test("#32528 v2: the task flat and said once, Find in its head, its facts on one edge", () => {
  const css = ledgerCss().replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(css, /\.s10e \.tkd>\.u-sec\.tkwo\[data-has-list\]\{gap:0;padding:14px 0 0;border:0;border-top:1px solid var\(--u-rule,var\(--line\)\);border-radius:0\}/, "no box in a box");
  assert.match(css, /html\[data-u-at="phone"\] \.s10e \.tkd>\.tkc>\.tk-code\{display:none\}/, "the phone's bar already says the code");
  assert.match(css, /\.s10e \.hb-l code\{padding:0;border-radius:0;background:none;/, "code in a line is mono words, no pill");
  assert.match(css, /\.s10e \.tkd \.hb-n\.tkn li>\.hb-l\{grid-column:1\/-1;padding-inline-start:24px\}/);
  assert.match(css, /\.s10e \.tkd>\.u-sec\.tkwo>\.hb-n\.tkn>li\+li\{border-top:1px solid var\(--u-rule,var\(--line\)\)\}/);
  assert.match(css, /\.s10e \.tkf>\.tkfd>dd>\.cr \.chip\{margin-inline-start:-16px\}/);
  assert.doesNotMatch(css, /content:"·"/, "no mid-dot: who and when stand apart by their colour");
  // #32899 P1-1: a narrow pane's Find sits over the state line, so its taps are its own.
  assert.match(css, /\.s10e \.sp \.tkd>\.ih\[data-has-find\]\{position:relative;z-index:1;display:flex;grid-area:1\/1;/);
  // Find is the head's: the same guard, inside `.ih`, before the copy and menu; never in the state line.
  const task = source("outcome/Task.tsx");
  const ih = task.slice(task.indexOf('<header class="ih"'), task.indexOf("</header>", task.indexOf('<header class="ih"')));
  // The head says it holds Find (`data-has-find`) on the very guard Find is drawn under: the narrow rules read it.
  assert.match(ih, /^<header class="ih" data-has-find=\{claimThread\(\) && !find\.open\(\) \? "" : undefined\}>/);
  assert.match(ih, /<Show when=\{claimThread\(\) && !find\.open\(\)\}>\s*<FindButton find=\{find\} class="tf-task" \/>\s*<\/Show>\s*\{?[^]*<CopyIdButton/);
  const tkc = task.slice(task.indexOf('<p class="num stl tkc">'), task.indexOf("</p>", task.indexOf('<p class="num stl tkc">')));
  assert.doesNotMatch(tkc, /FindButton/);
  assert.equal((task.match(/<FindButton /g) ?? []).length, 1);
});
