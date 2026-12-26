// A control a row ends with keeps a control's ink and type. A row's end (`.u-row-e`, and Settings' `.us-row-e`) is
// muted and small: `--u-text-2` in `--u-t-small` (12px) or `--u-t-val`. The field reset of unified.css
// (`:is(.u-page, …) :is(button, input, textarea, select) { font: inherit; color: inherit }`) and the screens'
// `.scr button { color: inherit }` (board9c.css) each weigh a class and an element (0,1,1), more than `.u-btn`,
// `.u-input` or `.chip` (0,1,0). So a kit button, a field or a picker's chip at a row's end took the end's muted 12px
// words and read as disabled; `.pri` and `.danger` said their own ink again but kept the 12px.
//
// unified.css now says the ink and type once more at two classes: `.u-btn.u-btn` and `.u-input.u-input` (0,2,0), before
// the variants that say their own (`.pri`, `.quiet`, `.danger`, `.mono`, a code field's face), and
// `:is(.u-row-e, .us-row-e) .chip` (0,2,0); a pressed pill's digits stay tabular at `.u-btn.u-press` (0,2,0), after
// them. Read from the stylesheets alone, with no page: this file runs where no browser is (the CI's browser-free set).
// The same rules measured on Settings' own pages are `uux-row-end-controls-live.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const strip = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const unified = strip(read("design/unified.css"));

// ---- reading a stylesheet ---------------------------------------------------------------------------------------

/** A selector written one way: no space around combinators, commas or parentheses, attribute values unquoted. */
const norm = (sel) =>
  sel
    .replace(/\s+/g, " ")
    .replace(/\s*([>+~,()])\s*/g, "$1")
    .replace(/\[([\w-]+)=(["'])([^"']*)\2\]/g, "[$1=$3]")
    .trim();

/**
 * Every rule of a stylesheet that holds declarations: its selectors (each written as `norm` writes it), its
 * declarations as `{ prop: value }` and the at-rules and rules it sits in (`@scope`, `@media`, a nesting parent).
 */
function rulesOf(source) {
  const css = strip(source);
  const out = [];
  const stack = [];
  let start = 0;
  for (let i = 0; i < css.length; i++) {
    const ch = css[i];
    if (ch === "{") {
      stack.push({ prelude: css.slice(start, i).trim(), open: i, nested: false });
      if (stack.length > 1) stack[stack.length - 2].nested = true;
      start = i + 1;
    } else if (ch === "}") {
      const block = stack.pop();
      if (!block) continue;
      const body = css.slice(block.open + 1, i);
      // The declarations of a block are what is left once its nested blocks are taken out.
      const own = block.nested ? body.replace(/[^{};]*\{[^{}]*\}/g, "") : body;
      const decls = Object.fromEntries(
        own
          .split(";")
          .map((d) => d.trim())
          .filter((d) => d.includes(":") && !d.startsWith("@"))
          .map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim().replace(/\s+/g, " ")]),
      );
      if (!block.prelude.startsWith("@") && Object.keys(decls).length) {
        out.push({ selectors: splitList(block.prelude).map(norm), decls, within: stack.map((b) => b.prelude.replace(/\s+/g, " ")) });
      }
      start = i + 1;
    } else if (ch === ";") {
      // A declaration ends: a nested rule's selector starts after it.
      start = i + 1;
    }
  }
  return out;
}
/** The rules whose selector list holds `sel` (as `norm` writes it). */
const rulesFor = (rules, sel) => rules.filter((r) => r.selectors.includes(norm(sel)));
/** Whether one of `sel`'s rules declares each of `want` (and, given `within`, sits in an at-rule that matches it). */
function declares(rules, sel, want, within) {
  return rulesFor(rules, sel).some((r) => Object.entries(want).every(([p, v]) => r.decls[p] === v) && (!within || r.within.some((w) => within.test(w))));
}

const board9c = rulesOf(read("design/board9c.css"));
const app = rulesOf(read("design/app.css"));

// ---- unified.css: what the rules say, in what order, and what each weighs -----------------------------------------

/** Where the first rule whose selector list is exactly `sel` starts in unified.css (-1: none). */
function ruleAt(css, sel, from = 0) {
  const want = sel.replace(/\s+/g, " ").trim();
  for (const m of css.slice(from).matchAll(/([^{};]+)\{/g)) if (m[1].replace(/\s+/g, " ").trim() === want) return from + m.index + m[0].indexOf(m[1].trim());
  return -1;
}
/** The declarations of the rule at `at`. */
function bodyAt(css, at) {
  const open = css.indexOf("{", at);
  return css.slice(open + 1, css.indexOf("}", open)).trim();
}
/** The declarations of a rule, as `{ prop: value }`. */
const decls = (body) => Object.fromEntries(body.split(";").map((d) => d.trim()).filter(Boolean).map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()]));

/** Selectors' specificity, [ids, classes, elements], as Selectors 4 counts it: `:is()` its heaviest, `:where()` none. */
function specificity(sel) {
  let s = sel.trim();
  let a = 0, b = 0, c = 0;
  // :is() / :not() / :has(): their heaviest argument; :where(): nothing.
  for (;;) {
    const m = s.match(/:(is|not|has|where)\(/);
    if (!m) break;
    let depth = 1, i = m.index + m[0].length;
    for (; i < s.length && depth; i++) depth += s[i] === "(" ? 1 : s[i] === ")" ? -1 : 0;
    const inner = s.slice(m.index + m[0].length, i - 1);
    if (m[1] !== "where") {
      const best = splitList(inner).map(specificity).sort((x, y) => y[0] - x[0] || y[1] - x[1] || y[2] - x[2])[0];
      a += best[0]; b += best[1]; c += best[2];
    }
    s = s.slice(0, m.index) + " " + s.slice(i);
  }
  a += (s.match(/#[\w-]+/g) ?? []).length;
  b += (s.match(/\.[\w-]+/g) ?? []).length + (s.match(/\[[^\]]+\]/g) ?? []).length + (s.match(/(?<!:):[\w-]+/g) ?? []).length;
  c += (s.replace(/\[[^\]]+\]/g, "").match(/(^|[\s>+~])[a-z][\w-]*/gi) ?? []).length + (s.match(/::[\w-]+/g) ?? []).length;
  return [a, b, c];
}
const outranks = (x, y) => x[0] - y[0] || x[1] - y[1] || x[2] - y[2];

const RESET = ":is(.u-page, .u-sheet, .u-menu, .u-kit) :is(button, input, textarea, select)";
const FINGER_FIELDS = ":is(input:not([type=checkbox],[type=radio],[type=range],[type=color],[type=file]),textarea,select,[contenteditable=true])";

test("the stylesheet reader reads a rule whatever its spacing, quotes or order, and the at-rule it sits in", () => {
  const rules = rulesOf(`@scope (.bd) { .scr  >  button { cursor:pointer ; color : inherit } .x [a="b"]{color:red} }\n@media (pointer:coarse){ :is(a, b){ font-size: 16px  !important } }\n.p { color: blue; .q { color: green } }`);
  assert.ok(declares(rules, ".p", { color: "blue" }), "a nesting parent keeps its own declarations");
  assert.ok(declares(rules, ".q", { color: "green" }, /^\.p$/), "a nested rule after a declaration is read with its parent");
  assert.ok(declares(rules, ".scr > button", { color: "inherit", cursor: "pointer" }));
  assert.ok(declares(rules, ".x [a=b]", { color: "red" }));
  assert.ok(declares(rules, ":is(a,b)", { "font-size": "16px !important" }, /^@media \(pointer:\s*coarse\)/));
  assert.ok(!declares(rules, ":is(a,b)", { "font-size": "16px !important" }, /^@scope/));
  assert.ok(!declares(rules, ".scr button", { color: "inherit" }), "a combinator is part of the selector");
});

test("specificity() weighs a nested :is()/:not() by its heaviest argument, its commas split at the top level only", () => {
  assert.deepEqual(specificity(":is(.a, :not(.b, :is(.c)))"), [0, 1, 0]);
  // The old `/,(?![^(]*\))/` split cut `:not(#b, :is(.c))` at its comma (a `(` comes before the next `)`) and lost the
  // id: (0,1,0), not (1,0,0).
  assert.deepEqual(specificity(":is(.a, :not(#b, :is(.c)))"), [1, 0, 0]);
  assert.deepEqual(specificity(":is(.a, :not(.b, :is(#c)))"), [1, 0, 0]);
  assert.deepEqual(specificity(":is(p, :not(.b, :is(.c .d)))"), [0, 2, 0]);
  assert.deepEqual(specificity(".x :is(.a, :where(#b, .c), :not(.d, :is(.e.f, g)))"), [0, 3, 0]);
  assert.deepEqual(specificity(':is(.a, [aria-label="x, y"])'), [0, 1, 0], "a comma in a quoted attribute splits nothing");
});

test("what pulls a control to the row end's muted 12px is still there, so the rules below stay needed", () => {
  // The field reset and the screens' `.scr button`: each a class and an element, both `color: inherit`.
  const reset = ruleAt(unified, RESET);
  assert.ok(reset >= 0, "unified.css keeps its field reset");
  assert.deepEqual(decls(bodyAt(unified, reset)), { font: "inherit", color: "inherit" });
  assert.deepEqual(specificity(RESET), [0, 1, 1]);
  assert.ok(declares(board9c, ".scr button", { color: "inherit", "font-family": "inherit" }), "board9c.css: .scr button { color: inherit; font-family: inherit }");
  assert.deepEqual(specificity(".scr button"), [0, 1, 1]);
  // A row's end is muted and small.
  const end = decls(bodyAt(unified, ruleAt(unified, ".u-row-e")));
  assert.equal(end.color, "var(--u-text-2)");
  assert.equal(end.font, "var(--u-t-small)");
  // And the controls' own rules weigh one class, under the reset.
  for (const sel of [".u-btn", ".u-input"]) {
    assert.ok(ruleAt(unified, sel) >= 0, sel);
    assert.ok(outranks(specificity(RESET), specificity(sel)) > 0, `${sel} alone loses to the reset`);
  }
});

test(".u-btn.u-btn says the button's ink and type at (0,2,0), after .u-btn and before every variant that says its own", () => {
  const base = ruleAt(unified, ".u-btn");
  const twice = ruleAt(unified, ".u-btn.u-btn");
  assert.ok(base >= 0 && twice > base, ".u-btn.u-btn comes after .u-btn");
  assert.deepEqual(decls(bodyAt(unified, twice)), { color: "var(--u-text)", font: "var(--u-t-ui)" });
  // Directly after .u-btn: nothing in between but .u-btn's own declarations.
  assert.equal(unified.slice(unified.indexOf("}", base) + 1, twice).trim(), "", ".u-btn.u-btn follows .u-btn at once");
  // Its geometry stays at one class: .u-btn.u-btn says only ink and type.
  assert.ok(Object.keys(decls(bodyAt(unified, base))).includes("height"));
  assert.deepEqual(specificity(".u-btn.u-btn"), [0, 2, 0]);
  for (const over of [RESET, ".scr button"]) assert.ok(outranks(specificity(".u-btn.u-btn"), specificity(over)) > 0, `.u-btn.u-btn outranks ${over}`);
  // Each variant weighs the same and comes after it, so it says its own ink; none says a font, so each keeps --u-t-ui.
  for (const [sel, ink] of [[".u-btn.pri", "var(--u-on-button)"], [".u-btn.quiet", undefined], [".u-btn.danger,\n.u-btn.danger > .u-ic", "var(--u-fault)"]]) {
    const at = ruleAt(unified, sel);
    assert.ok(at > twice, `${sel.split(",")[0]} comes after .u-btn.u-btn`);
    const d = decls(bodyAt(unified, at));
    assert.equal(d.color, ink, `${sel.split(",")[0]}'s ink`);
    assert.equal(d.font, undefined, `${sel.split(",")[0]} keeps the button's type`);
    assert.deepEqual(specificity(sel.split(",")[0]), [0, 2, 0]);
  }
  assert.equal(decls(bodyAt(unified, ruleAt(unified, ".u-btn.quiet"))).background, "none");
});

test("a pressed pill keeps its tabular digits: .u-btn.u-press (0,2,0) after .u-btn.u-btn, whose font would reset them", () => {
  const twice = ruleAt(unified, ".u-btn.u-btn");
  const press = ruleAt(unified, ".u-btn.u-press");
  assert.ok(press > twice, ".u-btn.u-press comes after .u-btn.u-btn");
  assert.deepEqual(decls(bodyAt(unified, press)), { "font-variant-numeric": "tabular-nums" });
  assert.deepEqual(specificity(".u-btn.u-press"), [0, 2, 0]);
  assert.ok(outranks(specificity(".u-btn.u-press"), specificity(".u-btn.u-btn")) >= 0);
  // No one-class `.u-press` says the digits any more: at (0,1,0) it lost to `.u-btn.u-btn`'s `font`.
  const rules = rulesOf(read("design/unified.css"));
  assert.equal(rulesFor(rules, ".u-press").filter((r) => "font-variant-numeric" in r.decls).length, 0);
  // The pill is drawn as both classes (settings/Form.tsx, PressPill).
  assert.match(read("settings/Form.tsx"), /"u-btn u-press"/);
});

test(".u-input.u-input says the field's ink and type at (0,2,0); .mono comes after it and stays its own; the phone's field keeps that type", () => {
  const base = ruleAt(unified, ".u-input");
  const twice = ruleAt(unified, ".u-input.u-input");
  assert.ok(base >= 0 && twice > base);
  assert.equal(unified.slice(unified.indexOf("}", base) + 1, twice).trim(), "", ".u-input.u-input follows .u-input at once");
  assert.deepEqual(decls(bodyAt(unified, twice)), { color: "var(--u-text)", font: "var(--u-t-ui)" });
  const mono = ruleAt(unified, ".u-input.mono");
  assert.ok(mono > twice, ".u-input.mono comes after it and wins at the same weight");
  assert.equal(decls(bodyAt(unified, mono)).font, "var(--u-t-code)");
  // The phone's field takes a wider inset and no type of its own; nor does a finger's (app.css).
  assert.match(unified, /html\[data-u-at="phone"\] \{\s*\.u-input \{\s*padding: 0 16px;\s*\}/);
  assert.ok(!declares(app, FINGER_FIELDS, { "font-size": "16px !important" }, /^@media \(pointer:\s*coarse\)$/), "app.css: no 16px floor under a finger");
});

test("a chip at a row's end takes the button's ink and type at (0,2,0), under a pressed chip's and with its icon its own", () => {
  const sel = ":is(.u-row-e, .us-row-e) .chip";
  const at = ruleAt(unified, sel);
  assert.ok(at > ruleAt(unified, ".u-row-e"), "after the row end it reads");
  assert.deepEqual(decls(bodyAt(unified, at)), { color: "var(--u-text)", font: "var(--u-t-ui)" });
  assert.deepEqual(specificity(sel), [0, 2, 0]);
  for (const over of [RESET, ".scr button", ".chip"]) assert.ok(outranks(specificity(sel), specificity(over)) > 0, `outranks ${over}`);
  // A pressed chip's ink stays its own; the chip's icon is its own element, untouched.
  // (The Inbox's filter bar, `.nfr`, is gone (owner, 15 Dec 2026), and its rules with it: a field's picks keep theirs.)
  assert.ok(declares(app, ".pks .chip[aria-pressed=true]", { color: "var(--on-button)" }), "app.css: a pressed chip says its own ink");
  assert.ok(outranks(specificity(".pks .chip[aria-pressed=true]"), specificity(sel)) > 0);
  assert.ok(declares(board9c, ".chip>.ic", { color: "var(--text-2)" }), "board9c.css: the chip's icon says its own ink");
  assert.doesNotMatch(sel, /\.ic/);
});

test("the new rules read the unified tokens alone: no literal colour, no legacy token, no width query", () => {
  const added = [".u-btn.u-btn", ".u-input.u-input", ":is(.u-row-e, .us-row-e) .chip", ".u-btn.u-press"].map((s) => bodyAt(unified, ruleAt(unified, s))).join("\n");
  assert.doesNotMatch(added, /#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i);
  assert.doesNotMatch(added, /var\(--(?!u-)/);
  assert.doesNotMatch(unified, /@media[^{]*\((?:min|max)-width/);
});
