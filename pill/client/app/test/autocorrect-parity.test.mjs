// iOS and iPadOS WebKit autocorrect apart from spellcheck: `spellcheck="false"` only drops the red underline, and the
// keyboard still swaps a token, a path or a command for a dictionary word as it is typed. So every field that turns
// spellcheck off (on an element, a component, or a props object spread onto one) says `autocorrect` too, in the same
// place: `autocorrect="off"`, or an expression (`autocorrect={props.code ? "off" : undefined}`) where the field is
// prose some of the time. Desktop browsers ignore the attribute; the four surfaces share this one app.
//
// A field that turns spellcheck off yet is prose, where the keyboard's autocorrect helps, is counted in PROSE with its
// reason. Imperative `setAttribute("spellcheck", "false")` is out of the tree's sight here.
//
// The shared primitives decide for their callers: kit/Field keeps autocorrect on a multi-line field that is not mono,
// and settings/Form's LText on a `kind="sentence"`. Both rules and the callers they reach are pinned below, so a
// token field that becomes multi-line, or a primitive that turns autocorrect off for all, is seen.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = join(APP, "src");
const KINDS = { ".tsx": ts.ScriptKind.TSX, ".jsx": ts.ScriptKind.JSX, ".ts": ts.ScriptKind.TS };

/** Fields that turn spellcheck off yet keep the keyboard's autocorrect, by file: how many, and why. */
const PROSE = {
  "src/runs/Runs.tsx": [1, "a routine's instructions, written to an agent in plain words"],
  "src/settings/Dictation.tsx": [1, "the dictation prompt, written to a model in plain words"],
};

function sources(dir, out = []) {
  for (const n of readdirSync(dir)) {
    if (n === "node_modules" || n === "dist" || n.startsWith(".")) continue;
    const p = join(dir, n);
    if (statSync(p).isDirectory()) sources(p, out);
    else if (extname(n) in KINDS && !/\.test\.[jt]sx?$/.test(n)) out.push(p);
  }
  return out;
}

function bare(e) {
  while (e && (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isSatisfiesExpression(e) || ts.isNonNullExpression(e))) e = e.expression;
  return e;
}

/** `e` can give the string `v`. */
function mayBe(e, v) {
  e = bare(e);
  if (!e) return false;
  if (ts.isStringLiteral(e) || ts.isNoSubstitutionTemplateLiteral(e)) return e.text === v;
  if (ts.isConditionalExpression(e)) return mayBe(e.whenTrue, v) || mayBe(e.whenFalse, v);
  return false;
}

/** `e` can give the string "false". */
const mayBeFalse = (e) => mayBe(e, "false");

/** A property's name as written, plain, quoted or a computed literal; a computed identifier (`[autocorrect]`) has none. */
function nameOf(n) {
  if (n && ts.isComputedPropertyName(n)) {
    const k = bare(n.expression);
    return k && (ts.isStringLiteral(k) || ts.isNoSubstitutionTemplateLiteral(k)) ? k.text : undefined;
  }
  return n && (ts.isIdentifier(n) || ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) ? n.text : undefined;
}

/** Every element, component or object in `text` that turns spellcheck off and says nothing of autocorrect: `{ line, what }`. */
export function missingAutocorrect(text, file = "snippet.tsx") {
  const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, KINDS[extname(file)] ?? ts.ScriptKind.TSX);
  const found = [];
  const at = (node, what) => found.push({ line: sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1, what });
  const visit = (node) => {
    if (ts.isJsxAttributes(node)) {
      const attrs = node.properties.filter(ts.isJsxAttribute);
      const named = (n) => attrs.find((a) => ts.isIdentifier(a.name) && a.name.text === n);
      const sc = named("spellcheck");
      const off = sc?.initializer && (ts.isStringLiteral(sc.initializer) ? sc.initializer.text === "false" : ts.isJsxExpression(sc.initializer) && mayBeFalse(sc.initializer.expression));
      if (off && !named("autocorrect")) at(sc, `<${node.parent.tagName.getText(sf)} ${sc.getText(sf)}>`);
    } else if (ts.isObjectLiteralExpression(node)) {
      const props = node.properties.filter((p) => ts.isPropertyAssignment(p));
      const sc = props.find((p) => nameOf(p.name) === "spellcheck");
      if (sc && mayBeFalse(sc.initializer) && !node.properties.some((p) => p.name && nameOf(p.name) === "autocorrect")) at(sc, `{ ${sc.getText(sf)} }`);
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return found;
}

test("the matcher asks autocorrect of every field that turns spellcheck off", () => {
  const bad = [
    `const a = <input spellcheck="false" />;`,
    `const a = <textarea class="mono" spellcheck="false" autocapitalize="off" />;`,
    `const a = <CommandInput aria-label="Search" spellcheck="false" />;`,
    `const a = <textarea spellcheck={props.code ? "false" : "true"} />;`,
    `const a = <input spellcheck={("false")} />;`,
    `const a = <input {...rest} spellcheck="false" />;`,
    `const p = { autocapitalize: "off" as const, spellcheck: "false" as const };`,
    `const p = { "spellcheck": "false" };`,
    // m1: a computed identifier names whatever the variable holds, so it says nothing of autocorrect.
    `const p = { spellcheck: "false", [autocorrect]: "off" };`,
    `const p = { ["spellcheck"]: "false" };`,
  ];
  for (const s of bad) assert.equal(missingAutocorrect(s).length, 1, `caught exactly once: ${s}`);
  assert.deepEqual(missingAutocorrect(`const n = 1;\nconst a = <input\n  type="search"\n  spellcheck="false"\n/>;`), [{ line: 4, what: `<input spellcheck="false">` }]);
  const good = [
    `const a = <input autocorrect="off" spellcheck="false" />;`,
    `const a = <input spellcheck="false" autocorrect="off" />;`,
    `const a = <CommandInput autocorrect="off" spellcheck="false" />;`,
    `const a = <textarea autocorrect={props.code ? "off" : undefined} spellcheck={props.code ? "false" : "true"} />;`,
    `const a = <textarea spellcheck="true" />;`,
    `const a = <div contenteditable="true" spellcheck={mode()} />;`,
    `const a = <input data-spellcheck="false" />;`,
    `const p = { autocorrect: "off" as const, spellcheck: "false" as const };`,
    `const p = { spellcheck: "true" };`,
    `const p = { [spellcheck]: "false" };`,
    `const p = { ["spellcheck"]: "false", ["autocorrect"]: "off" };`,
    `t.setAttribute("spellcheck", "false");`,
    `const s = '<input spellcheck="false">';`,
  ];
  for (const s of good) assert.deepEqual(missingAutocorrect(s), [], `passed: ${s}`);
});

test("every field under src that turns spellcheck off turns autocorrect off too, prose aside", () => {
  const files = sources(SRC);
  assert.ok(files.length > 100, `read the app's sources (${files.length} files)`);
  const missing = [];
  const counted = {};
  for (const p of files) {
    const rel = relative(APP, p).split("\\").join("/");
    const found = missingAutocorrect(readFileSync(p, "utf8"), p);
    if (!found.length) continue;
    if (PROSE[rel]) counted[rel] = found.length;
    else missing.push(...found.map((f) => `${rel}:${f.line}  ${f.what}`));
  }
  assert.deepEqual(missing, [], `a field with spellcheck="false" needs autocorrect="off" for iOS and iPadOS:\n  ${missing.join("\n  ")}`);
  // Prose is counted exactly, so a new field in those files is not let through, and a fixed one leaves the list.
  const want = Object.fromEntries(Object.entries(PROSE).map(([f, [n]]) => [f, n]));
  assert.deepEqual(counted, want, "the prose fields that keep autocorrect, by file");
});

/** The `autocorrect` value a primitive's props object gives, as written, whitespace folded. */
function primitiveRule(rel, holderName) {
  const p = join(APP, rel);
  const sf = ts.createSourceFile(p, readFileSync(p, "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const out = [];
  const visit = (node) => {
    if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.name.text === holderName) {
      const walk = (n) => {
        if (ts.isPropertyAssignment(n) && nameOf(n.name) === "autocorrect") out.push(n.initializer.getText(sf).replace(/\s+/g, " "));
        ts.forEachChild(n, walk);
      };
      walk(node);
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return out;
}

/** Every `<tag …>` under src whose attributes pass `keep`, as `file` (one entry per element). */
function elements(tag, keep) {
  const out = [];
  for (const p of sources(SRC)) {
    if (extname(p) !== ".tsx") continue;
    const text = readFileSync(p, "utf8");
    if (!text.includes(`<${tag}`)) continue;
    const sf = ts.createSourceFile(p, text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const visit = (node) => {
      if ((ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) && node.tagName.getText(sf) === tag) {
        const attrs = node.attributes.properties.filter(ts.isJsxAttribute);
        const named = (n) => attrs.find((a) => ts.isIdentifier(a.name) && a.name.text === n);
        if (keep(named)) out.push(relative(APP, p).split("\\").join("/"));
      }
      ts.forEachChild(node, visit);
    };
    visit(sf);
  }
  return out.sort();
}

test("the shared fields keep autocorrect for prose, and the callers that are prose are the ones that get it", () => {
  // P2-1: kit/Field and LText turn autocorrect off for a token, a name or a path, never for prose.
  assert.deepEqual(primitiveRule("src/kit/Field.tsx", "common"), [`props.multiline && !props.mono ? undefined : ("off" as const)`], "kit/Field: prose is a multi-line field that is not mono");
  assert.deepEqual(primitiveRule("src/settings/Form.tsx", "field"), [`area() ? undefined : ("off" as const)`], "LText: prose is a sentence");
  // The callers that rule reaches: each is prose. A new one is a choice: prose, or `mono` for a token, a script or a path.
  const prose = elements("Field", (named) => named("multiline") && !named("mono"));
  assert.deepEqual(prose, [
    "src/roles/AddRole.tsx", // the same words, in the redesigned Roles' sheet
    "src/roles/Roles.tsx", // a role's "When to use", written for the other agents in plain words (#41191)
    "src/settings/ProjectParts.tsx", // the project's Description
    "src/settings/Skills.tsx", // a skill's Description
    "src/settings/integrations/AddPlugin.tsx", // "What should it connect to?", a request in plain words
    "src/settings/integrations/TriggerRoutineSheet.tsx", // Says: what the agent is told when it wakes, as Runs' Says
  ], "multi-line kit/Field callers that keep autocorrect");
  const sentences = elements("LText", (named) => {
    const k = named("kind")?.initializer;
    return !!k && ts.isStringLiteral(k) && k.text === "sentence";
  });
  assert.deepEqual(sentences, ["src/settings/Skills.tsx"], "LText sentences that keep autocorrect: a skill's Description");
  // A mono multi-line field is a script or a list of arguments: autocorrect stays off.
  assert.ok(elements("Field", (named) => named("multiline") && named("mono")).includes("src/settings/integrations/TriggerRoutineSheet.tsx"), "the routine's Script is mono");
});

/** The tags that are a search or find field whatever their attributes say: ui-sdk's combobox and command-palette inputs. */
const SEARCH_TAGS = new Set(["ComboboxInput", "CommandInput"]);

/**
 * Every search or find field in `text` that leaves spellcheck on, or autocorrect anything but able to be "off":
 * `{ line, what }`. Its scope, read statically from the tree:
 *   - an `<input>` with a literal `type="search"` or `enterkeyhint="search"`;
 *   - every `<ComboboxInput>` and `<CommandInput>`, whatever its attributes.
 * A dynamic marker (`type={"search"}`, `type={kind()}`) or a find field known only by its placeholder or label is out
 * of its sight. `autocorrect` passes when some branch of it gives "off" (Memory's recall mode keeps autocorrect by
 * `mode() === "search" ? "off" : undefined`); `autocorrect="on"` or `autocorrect={undefined}` does not.
 */
export function searchWithoutParity(text, file = "snippet.tsx") {
  const sf = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, KINDS[extname(file)] ?? ts.ScriptKind.TSX);
  const found = [];
  const visit = (node) => {
    const tag = (ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) && node.tagName.getText(sf);
    if (tag === "input" || SEARCH_TAGS.has(tag)) {
      const attrs = node.attributes.properties.filter(ts.isJsxAttribute);
      const named = (n) => attrs.find((a) => ts.isIdentifier(a.name) && a.name.text === n);
      const literal = (n, v) => {
        const i = named(n)?.initializer;
        return !!i && ts.isStringLiteral(i) && i.text === v;
      };
      /** The attribute `n` can give the string `v`. */
      const may = (n, v) => {
        const i = named(n)?.initializer;
        return !!i && (ts.isStringLiteral(i) ? i.text === v : ts.isJsxExpression(i) && mayBe(i.expression, v));
      };
      if (SEARCH_TAGS.has(tag) || literal("type", "search") || literal("enterkeyhint", "search")) {
        const lacks = [!may("spellcheck", "false") && `spellcheck="false"`, !may("autocorrect", "off") && `autocorrect="off"`].filter(Boolean);
        if (lacks.length) found.push({ line: sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1, what: lacks.join(" ") });
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return found;
}

test("the search matcher asks both attributes of every search field", () => {
  assert.deepEqual(searchWithoutParity(`const a = <input type="search" />;`), [{ line: 1, what: `spellcheck="false" autocorrect="off"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <input type="search" spellcheck="false" />;`), [{ line: 1, what: `autocorrect="off"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <input\n  type="search"\n  autocorrect="off"\n/>;`), [{ line: 1, what: `spellcheck="false"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <input type="search" autocorrect="off" spellcheck="true" />;`), [{ line: 1, what: `spellcheck="false"` }]);
  // A find field that is not `type="search"` (the Deliverable Surface's) is known by its return key.
  assert.deepEqual(searchWithoutParity(`const a = <input aria-label="Find" enterkeyhint="search" />;`), [{ line: 1, what: `spellcheck="false" autocorrect="off"` }]);
  // M1: autocorrect has to be able to say "off"; naming it is not enough.
  assert.deepEqual(searchWithoutParity(`const a = <input type="search" autocorrect="on" spellcheck="false" />;`), [{ line: 1, what: `autocorrect="off"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <input type="search" autocorrect={undefined} spellcheck="false" />;`), [{ line: 1, what: `autocorrect="off"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <input type="search" autocorrect={m() ? "on" : undefined} spellcheck="false" />;`), [{ line: 1, what: `autocorrect="off"` }]);
  // P2-1: ui-sdk's combobox and command inputs are search fields whatever their attributes say.
  assert.deepEqual(searchWithoutParity(`const a = <ComboboxInput class="spk-i" placeholder="Search projects" />;`), [{ line: 1, what: `spellcheck="false" autocorrect="off"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <ComboboxInput spellcheck="false" />;`), [{ line: 1, what: `autocorrect="off"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <CommandInput aria-label="Search" autocomplete="off" />;`), [{ line: 1, what: `spellcheck="false" autocorrect="off"` }]);
  assert.deepEqual(searchWithoutParity(`const a = <CommandInput autocorrect="on" spellcheck="false" />;`), [{ line: 1, what: `autocorrect="off"` }]);
  const good = [
    `const a = <input type="search" autocorrect="off" spellcheck="false" />;`,
    `const a = <input type="search" autocorrect={m() === "search" ? "off" : undefined} spellcheck="false" />;`,
    `const a = <input type="search" autocorrect={("off")} spellcheck={props.x ? "false" : "true"} />;`,
    `const a = <input type="text" />;`,
    `const a = <input type="text" enterkeyhint="go" />;`,
    `const a = <Search type="search" />;`,
    `const a = <ComboboxInput class="spk-i" placeholder="Search projects" autocorrect="off" spellcheck="false" />;`,
    `const a = <CommandInput aria-label="Search" autocomplete="off" autocorrect="off" spellcheck="false" />;`,
    `const a = <ComboboxTrigger aria-label="Show projects" />;`,
  ];
  for (const s of good) assert.deepEqual(searchWithoutParity(s), [], `passed: ${s}`);
});

test("every search and find field under src turns spellcheck and autocorrect off", () => {
  // A search or find field matches what is typed as written: a model id, a path, a name, or part of a word. The
  // keyboard's autocorrect swaps the half-typed word for a dictionary one and the match is lost (itm_01MAAB16G3VQ).
  // Memory's recall mode, a question in plain words, keeps autocorrect by its own expression. ui-sdk's ComboboxInput
  // sets spellcheck="false" itself but never autocorrect, so its callers (settings/Form's SearchPicks) say both.
  const files = sources(SRC).filter((p) => extname(p) === ".tsx");
  const missing = [];
  let seen = 0;
  for (const p of files) {
    const text = readFileSync(p, "utf8");
    if (![`type="search"`, `enterkeyhint="search"`, ...[...SEARCH_TAGS].map((t) => `<${t}`)].some((m) => text.includes(m))) continue;
    seen++;
    const rel = relative(APP, p).split("\\").join("/");
    missing.push(...searchWithoutParity(text, p).map((f) => `${rel}:${f.line}  needs ${f.what}`));
  }
  assert.ok(seen >= 20, `read the files with search fields (${seen})`);
  assert.deepEqual(missing, [], `a search field needs spellcheck="false" and autocorrect="off" for iOS and iPadOS:\n  ${missing.join("\n  ")}`);
});
