// The selector shapes that stall a streaming reply or a dragged row, read from the stylesheets themselves.
//
// Blink keys `:has()` invalidation on the rightmost compound of the selector a `:has()` sits left of. When that
// compound names no class or id (`> *`, `> :not(.x)`, `> :first-child`, `[role=button]`, `svg`, `b`, `dt`…), every
// node a reply appends is a candidate, and each append re-runs the `:has()` test for every such rule: on a 7–11k-char
// live reply that is ~3 s of style recalc a 3 s window (5–9 fps), against ~0.3 s with no `:has()` at all. A rule whose
// rightmost compound is held to a class or id costs nothing per append. A `:has()` on the document or the app's frame
// (`html`, `:root`, `body`, `.bd`, `.scr`) is re-tested on every change anywhere in the app.
//
// So, over every sheet under src (inside `@media`, `@container`, `@supports`, `@scope`, `@layer` and CSS nesting):
//   1. no `:has()` left of a combinator unless the rule's rightmost compound names a class or an id;
//   2. no `:has()` on html, :root, body, .bd or .scr;
//   3. no `[aria-busy]` left of a combinator unless the rule's rightmost compound names a class or an id. Blink keeps one
//      set per attribute of what a change to it may restyle, whatever class stands beside it: `.x[aria-busy] > span`
//      restyles every span under any element that turns busy, a whole list being read again among them.
//   4. no `~` after a compound that names no class, id or attribute (`input:checked ~ .x`). Blink has one set for all of
//      those, asked of every element put in or moved, whatever it is: each row an Overview drag passed had what such rules
//      reach (every icon, every `b`) restyled in all the rows after it, half of the drag's style time, for an ask's options.
// A subject `:has()` (`.x:has(.y)`, `.x:has(.y)::before`) is fine: it is the class/id it is attached to that is keyed.
// The frame is one element under several names (`.scr.pd.app.r27`, App.tsx), all of them held to rule 2, and a `:has()`
// counts wherever it sits in a compound: bare, or inside `:not()`, `:is()`, `:where()` or `:nth-child(… of …)`.
// Its blind spots: only the sheets under src are read, so a package's sheet the app imports (`@pierre/words/styles.css`,
// md/Words.tsx) is not; and a rule built at run time (a `<style>` a component writes) is not either.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, matchesGlob, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = join(APP, "src");

function sheets(dir, out = []) {
  for (const n of readdirSync(dir)) {
    if (n === "node_modules" || n === "dist" || n.startsWith(".")) continue;
    const p = join(dir, n);
    if (statSync(p).isDirectory()) sheets(p, out);
    else if (n.endsWith(".css")) out.push(p);
  }
  return out;
}

/** Splits on `sep` (a test on one character) outside brackets, parens and strings. */
function splitTop(s, sep) {
  const out = [];
  let d = 0, cur = "", q = null;
  for (let k = 0; k < s.length; k++) {
    const c = s[k];
    if (q) { cur += c; if (c === "\\") cur += s[++k] ?? ""; else if (c === q) q = null; continue; }
    if (c === '"' || c === "'") { q = c; cur += c; continue; }
    if (c === "\\") { cur += c + (s[++k] ?? ""); continue; }
    if (c === "(" || c === "[") d++;
    if (c === ")" || c === "]") d--;
    if (d === 0 && sep(c)) { out.push(cur); cur = ""; continue; }
    cur += c;
  }
  out.push(cur);
  return out;
}

/** A selector list's complex selectors. */
export const list = (s) => splitTop(s, (c) => c === ",").map((x) => x.trim()).filter(Boolean);

/** A complex selector's compounds, left to right (combinators dropped). */
export function compounds(sel) {
  const spaced = splitTop(sel.trim(), (c) => /[\s>+~]/.test(c));
  return spaced.map((x) => x.trim()).filter(Boolean);
}

/** The top-level parts of a compound: `.a`, `#b`, `[x]`, `:pseudo`, `:fn(args)`, `::el`, a tag or `*`. */
function parts(compound) {
  const out = [];
  let k = 0;
  while (k < compound.length) {
    const c = compound[k];
    let j = k + 1;
    if (c === "[") { let d = 1; while (j < compound.length && d) { if (compound[j] === "[") d++; else if (compound[j] === "]") d--; j++; } }
    else if (c === ":") {
      if (compound[j] === ":") j++;
      while (j < compound.length && /[\w-]/.test(compound[j])) j++;
      if (compound[j] === "(") {
        let d = 1; j++;
        while (j < compound.length && d) { if (compound[j] === "\\") { j += 2; continue; } if (compound[j] === "(") d++; else if (compound[j] === ")") d--; j++; }
      }
    } else {
      while (j < compound.length && !/[.#\[:]/.test(compound[j])) { if (compound[j] === "\\") j++; j++; }
    }
    out.push(compound.slice(k, j));
    k = j;
  }
  return out;
}

const fn = (part) => part.match(/^::?([\w-]+)\(([\s\S]*)\)$/);

/** A compound holds a `:has()`, at its top level or inside `:not()`, `:is()` or `:where()`. */
function holdsHas(compound) {
  return parts(compound).some((p) => {
    const m = fn(p);
    if (!m) return false;
    const name = m[1].toLowerCase();
    if (name === "has") return true;
    return inner(m).some((alt) => compounds(alt).some(holdsHas));
  });
}

/** The selectors a functional pseudo-class holds: `:not()`, `:is()`, `:where()`, and the `of S` of `:nth-child()`. */
function inner(m) {
  const name = m[1].toLowerCase();
  if (["not", "is", "where", "matches"].includes(name)) return list(m[2]);
  if (name === "nth-child" || name === "nth-last-child") {
    const of = m[2].match(/\bof\s+([\s\S]+)$/i);
    return of ? list(of[1]) : [];
  }
  return [];
}

/** A compound names a class or id: at its top level, or in an `:is()` / `:where()` whose every alternative's subject does. */
function keyed(compound) {
  return parts(compound).some((p) => {
    if (p.startsWith(".") || p.startsWith("#")) return true;
    const m = fn(p);
    if (!m || !["is", "where", "matches"].includes(m[1].toLowerCase())) return false;
    const alts = list(m[2]);
    return alts.length > 0 && alts.every((alt) => { const cs = compounds(alt); return cs.length > 0 && keyed(cs[cs.length - 1]); });
  });
}

const ROOT = /^(html|body|:root|\.bd|\.scr|\.app|\.r27|\.pd)$/i;

/** What is wrong with a complex selector, if anything: a non-subject `:has()` with an unkeyed rightmost compound, or a
 *  `:has()` on the document or the app's frame. Looks inside `:is()`, `:where()` and `:not()` as well. */
export function verdict(sel) {
  const cs = compounds(sel);
  if (!cs.length) return null;
  for (const c of cs) {
    const ps = parts(c);
    if (holdsHas(c) && ps.some((p) => ROOT.test(p))) return "root";
    // Inside a function the same rules hold for each alternative.
    for (const p of ps) {
      const m = fn(p);
      if (m) for (const alt of inner(m)) { const v = verdict(alt); if (v) return v; }
    }
  }
  const left = cs.slice(0, -1);
  if (left.some(holdsHas) && !keyed(cs[cs.length - 1])) return "unkeyed";
  return null;
}

/** A complex selector reads `[aria-busy]` left of a combinator, its rightmost compound naming no class or id. */
export function busyUnkeyed(sel) {
  const cs = compounds(sel);
  return cs.slice(0, -1).some((c) => /\[\s*aria-busy\b/i.test(c)) && !keyed(cs[cs.length - 1]);
}

const skipBody = /^@(-[\w]+-)?(keyframes|font-face|page|property|counter-style|font-feature-values|font-palette-values|view-transition)\b/i;

/** Every style rule's complex selectors, resolved through nesting, with the line it starts on. */
export function rules(css) {
  const body = css.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " "));
  const out = [];
  // Each frame: { kind: "rule" | "at" | "skip", sels: string[] | null } — `sels` the resolved selectors in force.
  const stack = [];
  let start = 0;
  const current = () => { for (let k = stack.length - 1; k >= 0; k--) if (stack[k].kind === "rule") return stack[k].sels; return null; };
  for (let i = 0; i < body.length; i++) {
    const c = body[i];
    if (c === '"' || c === "'") { i++; while (i < body.length && body[i] !== c) { if (body[i] === "\\") i++; i++; } continue; }
    if (c === "{") {
      const raw = body.slice(start, i);
      const pre = raw.trim();
      const line = body.slice(0, start + raw.length - raw.trimStart().length).split("\n").length;
      if (stack.some((f) => f.kind === "skip")) stack.push({ kind: "skip" });
      else if (pre.startsWith("@")) stack.push({ kind: skipBody.test(pre) ? "skip" : "at" });
      else {
        const parent = current();
        const mine = list(pre);
        const sels = parent
          ? parent.flatMap((p) => mine.map((m) => (m.includes("&") ? m.replace(/&/g, p) : `${p} ${m}`)))
          : mine;
        for (const s of sels) out.push({ sel: s, line });
        stack.push({ kind: "rule", sels });
      }
      start = i + 1;
    } else if (c === "}") { stack.pop(); start = i + 1; }
    else if (c === ";") start = i + 1;
  }
  return out;
}

/**
 * The frame `:has()` rules kept, by sheet and selector, each with why: a View's page that ends in a filling split on a
 * desk, or shows a workbench's detail on a phone (sidebar-pages/kit.css). Either way its `html` is the View's own
 * iframe's, never the app's document, so nothing the app appends re-tests it (held below: the app never loads kit.css as
 * a sheet). The app's own frame has none: once one was asked of it, Blink asks it again at every change under it, though
 * the rule holds no more (the phone's dock, a Terminal's rows).
 */
const ALLOW = new Map([
  ["sidebar-pages/kit.css  html:has(.u-page > .u-split[data-fill]:not([data-stack]))", "a View's own iframe, not the app's document"],
  ["sidebar-pages/kit.css  html:has(.u-page > .u-split[data-fill]:not([data-stack])) body", "a View's own iframe, not the app's document"],
  ['sidebar-pages/kit.css  html[data-frame="phone"]:has(.u-wb > .u-split[data-show="detail"])', "a View's own iframe, not the app's document"],
  ['sidebar-pages/kit.css  html[data-frame="phone"]:has(.u-wb > .u-split[data-show="detail"]) body', "a View's own iframe, not the app's document"],
]);

function scan() {
  const bad = { unkeyed: [], root: [] };
  const allowed = new Set();
  let hasRules = 0;
  const files = sheets(SRC);
  for (const file of files) {
    const css = asEnglish(readFileSync(file, "utf8"), { tr: "" });
    for (const { sel, line } of rules(css)) {
      if (!sel.includes(":has(")) continue;
      hasRules++;
      const v = verdict(sel);
      const key = `${relative(SRC, file)}  ${sel.replace(/\s+/g, " ").trim()}`;
      if (v && ALLOW.has(key)) { allowed.add(key); continue; }
      if (v) bad[v].push(`${relative(SRC, file)}:${line}  ${sel.replace(/\s+/g, " ").slice(0, 160)}`);
    }
  }
  return { bad, hasRules, files: files.length, allowed };
}

test("no :has() left of a combinator unless the rule's rightmost compound names a class or id", () => {
  const { bad, hasRules, files } = scan();
  assert.ok(files > 100, `the scan reads the sheets: ${files}`);
  assert.ok(hasRules > 400, `the scan finds the :has() rules: ${hasRules}`);
  assert.deepEqual(bad.unkeyed, [], `${bad.unkeyed.length} non-subject :has() rules whose rightmost compound is a tag, attribute, * or pseudo-class only: every appended node re-runs them. Key the rightmost compound on a class, or move the state onto a data attribute`);
});

test("no :has() on the document or the app's frame (html, :root, body, .bd, .scr, .app, .r27, .pd)", () => {
  const { bad, allowed } = scan();
  assert.deepEqual(bad.root, [], `${bad.root.length} :has() rules on the document or frame: every change in the app re-tests them`);
  // Each kept one still there, word for word: a kept rule that moved is looked at again, never waved through.
  assert.deepEqual([...ALLOW.keys()].filter((k) => !allowed.has(k)), [], "an allowed frame :has() that no longer exists: drop it from ALLOW");
});

test("no [aria-busy] left of a combinator unless the rule's rightmost compound names a class or id", () => {
  const bad = [];
  let busy = 0;
  for (const file of sheets(SRC)) {
    for (const { sel, line } of rules(asEnglish(readFileSync(file, "utf8"), { tr: "" }))) {
      if (!sel.includes("[aria-busy")) continue;
      busy++;
      if (busyUnkeyed(sel)) bad.push(`${relative(SRC, file)}:${line}  ${sel.replace(/\s+/g, " ").slice(0, 160)}`);
    }
  }
  assert.ok(busy > 30, `the scan finds the [aria-busy] rules: ${busy}`);
  assert.deepEqual(bad, [], `${bad.length} [aria-busy] rules whose rightmost compound is a tag, attribute, * or pseudo-class only: any list that turns busy restyles every such node in it. Key the rightmost compound on a class`);
  for (const s of ['.a[aria-busy="true"] > span:first-child', "[aria-busy] b", ".a:has(> .b[aria-busy=true]) > :is(p, .c)", ".a:not([aria-busy]) > *"]) assert.equal(busyUnkeyed(s), true, s);
  for (const s of ['.a[aria-busy="true"] > .b', ".a[aria-busy=true]", "span[aria-busy]::after", ".a[aria-busy] > span.b", ".a > span"]) assert.equal(busyUnkeyed(s), false, s);
});

/** A compound names a class, an id or an attribute: at its top level, or in an `:is()` / `:where()` whose every alternative's
 *  subject does. */
function saysName(compound) {
  return parts(compound).some((p) => {
    if (/^[.#[]/.test(p)) return true;
    const m = fn(p);
    if (!m || !["is", "where", "matches"].includes(m[1].toLowerCase())) return false;
    const alts = list(m[2]);
    return alts.length > 0 && alts.every((alt) => saysName(compounds(alt).at(-1) ?? ""));
  });
}

/** A complex selector has a `~` after a compound that names no class, id or attribute. Looks inside `:is()`, `:where()` and
 *  `:not()` as well. */
export function siblingUnnamed(sel) {
  const before = splitTop(sel, (c) => c === "~").slice(0, -1);
  return before.some((s) => !saysName(compounds(s).at(-1) ?? "")) || compounds(sel).some((c) => parts(c).some((p) => { const m = fn(p); return !!m && inner(m).some(siblingUnnamed); }));
}

/** The ones kept, all in `@media (forced-colors: active)`: a browser out of High Contrast never asks them. */
const HIGH_CONTRAST = new Set([
  "design/high-contrast-later.css  .sel.pd-sel > select:disabled ~ :is(.sel-v, .ic)",
  "design/stepper.css  .nst :is(.nst-b[data-disabled], .nst-b:disabled, input:disabled, input:disabled ~ .nst-v)",
  'onboarding/onboarding.css  .onb .onb-hx .sel.pd-sel.pd-sel.pd-sel>select:is(:disabled,[aria-disabled="true"])~.sel-v',
  'onboarding/onboarding.css  .onb .onb-hx .sel>select:is(:disabled,[aria-disabled="true"])~.ic',
]);

test("no ~ after a compound that names no class, id or attribute", () => {
  const bad = [], kept = new Set();
  let siblings = 0;
  for (const file of sheets(SRC)) {
    for (const { sel, line } of rules(asEnglish(readFileSync(file, "utf8"), { tr: "" }))) {
      if (!sel.includes("~")) continue;
      siblings++;
      if (!siblingUnnamed(sel)) continue;
      const key = `${relative(SRC, file)}  ${sel.replace(/\s+/g, " ").trim()}`;
      if (HIGH_CONTRAST.has(key)) kept.add(key);
      else bad.push(`${relative(SRC, file)}:${line}  ${sel.replace(/\s+/g, " ").slice(0, 160)}`);
    }
  }
  assert.ok(siblings > 100, `the scan finds the ~ rules: ${siblings}`);
  assert.deepEqual(bad, [], `${bad.length} rules every moved row restyles the rows after it for. Name what stands before the ~: a class, or \`:where([type])\` on an input, which weighs nothing`);
  assert.deepEqual([...HIGH_CONTRAST].filter((k) => !kept.has(k)), [], "a kept rule that no longer exists: drop it from HIGH_CONTRAST");
  // What the options' rules are named by is there to be found.
  assert.match(readFileSync(join(SRC, "asks/Options.tsx"), "utf8"), /<label class="aop-o"[^\n]*>\s*<input type=\{props\.several \? "checkbox" : "radio"\}/);
  for (const s of ["input:checked ~ .a", ".a > input:checked~.b::before", "* ~ .a", ".a > :first-child ~ .b .c", ".a :is(.b, input:disabled ~ .c)", "select:is(:disabled, [a]) ~ .b", ".a ~ li ~ .b"]) assert.equal(siblingUnnamed(s), true, s);
  for (const s of ["input:where([type]):checked ~ .a", ".a ~ .b", ".a:hover ~ *", ":is(.a, [b]) ~ .c", "input:checked + .a", 'td[a~="b"]::after', "li > .a:not(.b) ~ .c > b"]) assert.equal(siblingUnnamed(s), false, s);
});

/** The compounds of a selector that hold a `:has()` and stand left of a combinator: Blink marks each element one is asked
 *  of, and a node put in or taken out anywhere under it restyles what any such rule could reach there. */
const asksLeft = (sel) => compounds(sel).slice(0, -1).filter(holdsHas);

/** A compound names a part `re` matches: at its top level, or as an alternative's subject in an `:is()` / `:where()`. */
function names(compound, re) {
  return parts(compound).some((p) => {
    if (re.test(p)) return true;
    const m = fn(p);
    return !!m && ["is", "where", "matches"].includes(m[1].toLowerCase()) && list(m[2]).some((alt) => names(compounds(alt).at(-1) ?? "", re));
  });
}

const PAGE = /^\.(us-page|us-main|u-page|u-body|u-col|u-set-col|acx|acx-models|acx-models-sec|acx-ml)$/;
/** What a list of models can be named by: each class its `<ul>` has (held below), and its attribute. */
const MODELS = /^(\.(u-list|acx-rows|acx-ml)|\[data-models\b[^\]]*\])$/;
const NO_MODELS = ":where(:not([data-models]))";

/** A complex selector asks a `:has()` of what may be a list of models, left of a combinator or as its subject, whatever it
 *  stands in. `NO_MODELS` lets it by only before the `:has()`: a browser reads a compound from its start, and is done with
 *  a list of models there. Looks inside `:is()`, `:where()` and `:not()` as well. */
function asksModels(sel) {
  return compounds(sel).some((c) => {
    const ps = parts(c), k = ps.findIndex(holdsHas);
    if (k < 0 || ps.slice(0, k).includes(NO_MODELS)) return false;
    return names(ps.filter((p) => !holdsHas(p)).join(""), MODELS) || ps.some((p) => { const m = fn(p); return !!m && inner(m).some(asksModels); });
  });
}

test("no :has() is asked of a Settings page left of a combinator, or of a list of models anywhere", () => {
  // A list of 460 models puts rows in and takes them out as it scrolls. Three such rules on its ancestors had 8,307 elements
  // restyled over 40 steps, where 4,232 are with no `:has()` in the app at all.
  const page = [], lists = [];
  let held = 0;
  for (const file of sheets(SRC)) {
    if (relative(SRC, file) === "sidebar-pages/kit.css") continue;
    for (const { sel, line } of rules(asEnglish(readFileSync(file, "utf8"), { tr: "" }))) {
      if (!sel.includes(":has(")) continue;
      const at = `${relative(SRC, file)}:${line}  ${sel.replace(/\s+/g, " ").slice(0, 200)}`;
      if (asksLeft(sel).some((c) => names(c, PAGE))) page.push(at);
      if (asksModels(sel)) lists.push(at);
      else if (sel.includes(NO_MODELS)) held++;
    }
  }
  assert.ok(held + lists.length >= 3, `the scan finds the lists' rules: ${held + lists.length}`);
  assert.deepEqual(page, [], "say it with an attribute on the page (`data-ap-build`)");
  assert.deepEqual(lists, [], `hold it to \`.u-list${NO_MODELS}\`, before its \`:has()\``);
  for (const s of [".us-page:has(> .a) > .b", ".x .us-page:has(.a) .b::after", ":is(.us-page,.plc):has(.a) > .b"]) assert.ok(asksLeft(s).some((c) => names(c, PAGE)), s);
  for (const s of [".us-page:has(.a)", ".us-page > .b:has(.a)::after", ".us-page[data-a] > .b", ".us-page .b:has(.a) > .c"]) assert.ok(!asksLeft(s).some((c) => names(c, PAGE)), s);
  for (const s of [
    ":is(.us-rows,.u-list):has(>li>.us-more)", ".u-set-col .u-list:has(> li > .us-more) > li > .u-row", ".u-list:not(:has(.a)) > li",
    `.u-list:has(.a)${NO_MODELS} > .b`, ".x .acx-ml:has(.a)", "ul[data-models]:has(.a)", ":is(.u-list:has(.a) > li, .b) > .c", ".u-list:is(:has(.a), .b)",
  ]) assert.equal(asksModels(s), true, s);
  for (const s of [
    `:is(.us-rows,.u-list)${NO_MODELS}:has(>li>.us-more)`, `.u-list${NO_MODELS}:has(.a) > li > .u-row:has(.b)`, `:is(.u-list${NO_MODELS}:has(.a), .b) > .c`,
    ".us-rows:has(.a) > li", ".u-list .u-row:has(.a)", ".x:has(> .u-list > .a)", ".u-list > li:not(:has(.a)) > .b", ".u-list > .a",
  ]) assert.equal(asksModels(s), false, s);
});

test("a list of models says so, and no row of one ends as the rules that pass it by would have it", () => {
  const at = (f) => asEnglish(readFileSync(join(SRC, "settings", f), "utf8"), { tr: "" });
  const all = readdirSync(join(SRC, "settings"), { recursive: true }).filter((f) => f.endsWith(".tsx") && /<VirtualRows /.test(at(f))).sort();
  assert.deepEqual(all, ["Auth.tsx", "Harnesses.tsx", "MultiSource.tsx", "PillRouter.tsx"]);
  for (const f of all) {
    const s = at(f);
    const [, ul] = s.match(/(<ul [^\n]*>)\s*<VirtualRows /) ?? [];
    assert.match(ul ?? "", /^<ul class="u-list[^"]*" data-models /, f);
    for (const c of ul.match(/class="([^"]*)"/)[1].split(" ")) assert.match(`.${c}`, MODELS, `${f}: a class the rules over a list of models are found by`);
    assert.equal(s.split(" data-models ").length, 2, `${f}: no other list says it`);
    // Auth.tsx draws its row apart, in `row`.
    const drawn = f === "Auth.tsx" ? s.slice(s.indexOf("const row = (m: () => CatalogEntry) => {"), s.indexOf('<div class="acx-models"')) : s.slice(s.indexOf("<VirtualRows "), s.indexOf("</VirtualRows>"));
    assert.match(drawn, /<RowSwitch|<Toggle/, f);
    assert.doesNotMatch(drawn, /u-set-v|us-more|\bchevron\b|\bmore=|\bvalue=/, f);
  }
});

test("the theme builder's page says so for as long as the builder is in it", () => {
  const builder = src("settings/appearance/Builder.tsx");
  assert.match(builder, /onSettled\(\(\) => followPage\(controls!\.parentElement!\)\);/);
  assert.match(builder, /const page = column\.closest<HTMLElement>\("\.us-page"\);/);
  // Before the bar is measured, which it is as its rules draw it.
  assert.match(builder, /page\?\.setAttribute\("data-ap-build", ""\);\s*look\(\);/);
  assert.match(builder, /return \(\) => \{[^}]*page\?\.removeAttribute\("data-ap-build"\);/);
  assert.equal(readdirSync(SRC, { recursive: true }).filter((f) => f.endsWith(".tsx") && /class="[^"]*\bap-build[ "]/.test(readFileSync(join(SRC, f), "utf8"))).join(), "settings/appearance/Builder.tsx");
});

const KIT = join(SRC, "sidebar-pages/kit.css");
/** The files that can load a sheet: every script extension Vite takes, and the sheets themselves. */
const LOADERS = /\.(?:[cm]?[jt]s|[jt]sx|css)$/;

/** The file a specifier names, its `?query` dropped: `/…` from the app's root, as Vite reads it. In a script's import a
 *  name with no `./` is a package's (null); in a sheet or a `new URL()` it is a file beside this one. */
function named(file, spec, beside) {
  const path = spec.split(/[?#]/)[0];
  if (path.startsWith("/")) return join(APP, path);
  return beside || path.startsWith(".") ? resolve(dirname(file), path) : null;
}

/** What a sheet loads: its `@import`s and `url()`s, comments and other strings passed over. */
function sheetLoads(css) {
  const gap = String.raw`(?:\s|/\*[\s\S]*?\*/)*`;
  const token = new RegExp(String.raw`/\*[\s\S]*?\*/|@import${gap}(?:"([^"]*)"|'([^']*)')|\burl\(\s*(?:"([^"]*)"|'([^']*)'|([^"'()\s]+))\s*\)|"(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\]|\\[\s\S])*'`, "gi");
  return [...css.matchAll(token)].map((m) => m.slice(1).find((x) => x !== undefined)).filter((x) => x !== undefined);
}

/**
 * Every way `file` loads kit.css, as written: an import or re-export, `import()`, `require()`, `new URL(…,
 * import.meta.url)`, an `import.meta.glob()` that takes it in, and a sheet's `@import` or `url()`. Read as code, so a
 * comment is nothing, and by the file named, so another `…kit.css` is nothing. Its blind spot: a specifier put together
 * at run time (`import(name)`, a template with a `${}`).
 */
export function kitUses(file, text) {
  if (file.endsWith(".css")) return sheetLoads(text).filter((s) => named(file, s, true) === KIT);
  // Parsed only where it could matter: the name, or a glob, whose pattern need not say it.
  if (!/kit\.css|\bglob\b/.test(text)) return [];
  const uses = [];
  const take = (node, beside = false) => { if (node && ts.isStringLiteralLike(node) && named(file, node.text, beside) === KIT) uses.push(node.text); };
  const isMeta = (node, name) => ts.isPropertyAccessExpression(node) && ts.isMetaProperty(node.expression) && node.name.text === name;
  const glob = ([globs, options]) => {
    const said = (ts.isArrayLiteralExpression(globs) ? [...globs.elements] : [globs]).filter(ts.isStringLiteralLike).map((n) => n.text);
    const base = options && ts.isObjectLiteralExpression(options) ? options.properties.find((p) => ts.isPropertyAssignment(p) && p.name.text === "base")?.initializer : null;
    const from = base && ts.isStringLiteralLike(base) ? join(named(file, base.text, true), "_") : file;
    const takes = (g) => matchesGlob(relative(APP, KIT), relative(APP, g.startsWith("**") ? join(APP, g) : named(from, g, true)));
    if (!said.some((g) => g.startsWith("!") && takes(g.slice(1)))) uses.push(...said.filter((g) => !g.startsWith("!") && takes(g)));
  };
  const visit = (node) => {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) take(node.moduleSpecifier);
    else if (ts.isCallExpression(node) && (node.expression.kind === ts.SyntaxKind.ImportKeyword || (ts.isIdentifier(node.expression) && node.expression.text === "require"))) take(node.arguments[0]);
    else if (ts.isCallExpression(node) && isMeta(node.expression, "glob") && node.arguments.length) glob(node.arguments);
    else if (ts.isNewExpression(node) && ts.isIdentifier(node.expression) && node.expression.text === "URL" && node.arguments?.[1] && isMeta(node.arguments[1], "url")) take(node.arguments[0], true);
    ts.forEachChild(node, visit);
  };
  visit(ts.createSourceFile(file, text, ts.ScriptTarget.Latest));
  return uses;
}

test("kit.css never styles the app's document: only its text is imported, for a View's iframe", () => {
  const uses = readdirSync(SRC, { recursive: true }).filter((f) => LOADERS.test(f)).flatMap((f) => kitUses(join(SRC, f), asEnglish(readFileSync(join(SRC, f), "utf8"), { tr: "" })).map((s) => `${f}  ${s}`));
  assert.deepEqual(uses, ["sidebar-pages/index.ts  ./kit.css?raw"], `src/sidebar-pages/kit.css is loaded by ${JSON.stringify(uses)}. Only sidebar-pages/index.ts may, and only as text ("./kit.css?raw"): loaded as a sheet it styles the app's own document, where its html:has() rules are re-tested on every change. Take its text from sidebar-pages (\`kitCss\`) instead`);
  assert.match(asEnglish(readFileSync(join(SRC, "sidebar-pages/sandbox.ts"), "utf8"), { tr: "" }), /<style id="pill-kit">\$\{o\.kitCss\}<\/style>/, "put in the View's own page");
});

test("the kit.css guard itself: every way to load it, and nothing that only looks like one", () => {
  const uses = (f, text) => (LOADERS.test(f) ? kitUses(join(SRC, f), text) : []);
  for (const [f, text, spec] of [
    ["sidebar-pages/a.ts", 'import "./kit.css";', "./kit.css"],
    ["sidebar-pages/a.ts", 'import css from "./kit.css?raw";', "./kit.css?raw"],
    ["views/a.tsx", 'export { default } from "../sidebar-pages/kit.css?inline";', "../sidebar-pages/kit.css?inline"],
    ["views/a.tsx", 'const x = <a>{import("/src/sidebar-pages/kit.css")}</a>;', "/src/sidebar-pages/kit.css"],
    ["sidebar-pages/a.ts", 'void import(/* a comment */ "./kit.css");', "./kit.css"],
    ["sidebar-pages/a.ts", 'const u = new URL("./kit.css", import.meta.url);', "./kit.css"],
    ["sidebar-pages/a.ts", "const u = new URL(`kit.css`, import.meta.url).href;", "kit.css"],
    ["sidebar-pages/a.ts", 'import.meta.glob("./*.css", { eager: true });', "./*.css"],
    ["views/a.ts", 'import.meta.glob(["./*.css", "../**/kit.css"]);', "../**/kit.css"],
    ["views/a.ts", 'import.meta.glob<string>("/src/*/*.css");', "/src/*/*.css"],
    ["views/a.ts", 'import.meta.glob("./*.css", { base: "../sidebar-pages" });', "./*.css"],
    ...["js", "mjs", "cjs", "jsx", "mts", "cts"].map((ext) => [`sidebar-pages/a.${ext}`, 'import "./kit.css";', "./kit.css"]),
    ["sidebar-pages/a.cjs", 'require("./kit.css");', "./kit.css"],
    ["design/a.css", '@import "../sidebar-pages/kit.css";', "../sidebar-pages/kit.css"],
    ["sidebar-pages/a.css", "@import/* a comment */'kit.css' layer(kit);", "kit.css"],
    ["sidebar-pages/a.css", '.a { content: "/*"; } @import url(./kit.css) screen;', "./kit.css"],
  ]) assert.deepEqual(uses(f, text), [spec], `${f}: ${text}`);
  for (const [f, text] of [
    ["sidebar-pages/a.ts", '// import "./kit.css";\n/* import("./kit.css") */ export const a = 1;'],
    ["sidebar-pages/a.ts", 'export const said = \'import "./kit.css"\';'],
    ["sidebar-pages/a.ts", 'import "./ui-kit.css"; import "../design/kit.css"; import "kit.css"; import "./kit.css.ts";'],
    ["design/a.ts", 'import "./kit.css"; new URL("./kit.css", import.meta.url); import.meta.glob("./*.css");'],
    ["sidebar-pages/a.ts", 'import.meta.glob(["./*.css", "!./kit.css"]);'],
    ["sidebar-pages/a.ts", 'new URL("./kit.css", "https://example.com/");'],
    ["sidebar-pages/a.css", '/* @import "./kit.css"; */ .a { content: "url(./kit.css)"; background: url(./ui-kit.css); }'],
    ["sidebar-pages/a.md", 'import "./kit.css";'],
  ]) assert.deepEqual(uses(f, text), [], `${f}: ${text}`);
});

test("the scan itself", () => {
  // Unkeyed rightmost compounds.
  for (const s of [
    ".a:has(>.b) > *", ".a:has(>.b) > :not(.c)", ".a:has(.b) > :first-child", ".a:has(.b) [role=button]",
    ".a:has(.b) svg", ".a:not(:has(>.ra :focus-visible)) > .ra :is(button,[role=button])", ".l:has(.x) b",
    ".a:has(.b) > :is(.c, span)", ":is(.a:has(.b)) > dt", ".x :is(.a:has(.b) > *)",
  ]) assert.equal(verdict(s), "unkeyed", s);
  // Keyed rightmost compounds and subject :has().
  for (const s of [
    ".a:has(>.b) > .c", ".a:has(.b) > :is(.c, .d)", ".a:has(.b) > #x", ".a:has(.b) > span.c::before", ".a:has(.b)",
    ".a:has(.b)::after", ".a .b:not(:has(.c))", "[data-k]:has(.x)", ".a > *", ".a:has(.b) > .c:not(.d)", ".a:has(.b) > :where(.c)",
  ]) assert.equal(verdict(s), null, s);
  // The document and the frame.
  for (const s of ["html:has(.main.akv) .u-toast-stack", ".scr:has(.pgh)", ".scr:has(>.pgh + .pb) .x", ":root:has(.a)", "body:has(.a) .b", ".bd:has(.a)", ".scr.pd:has(.x) .y"]) assert.equal(verdict(s), "root", s);
  for (const s of [".scr .a:has(.b)", "html[data-u-at=\"phone\"] .u-toast-stack", ".scrim:has(.a)", ".approw:has(.a)", ".pdx:has(.a) .b"]) assert.equal(verdict(s), null, s);
  // Review 1 (#42014): a :has() wrapped in another pseudo on the frame, and the frame's other names.
  for (const s of [".scr:not(:has(.x)) .y", "html:not(:has(.x)) .y", ".bd:is(:has(.a),:has(.b)) .c", ":root:where(:has(.a)) .b", "body:not(:has(.x))", ".app.r27:has(.x) .y", ".pd:has(.x)"]) assert.equal(verdict(s), "root", s);
  // A :has() in an `of S`.
  assert.equal(verdict(".a:nth-child(1 of :has(.b)) > *"), "unkeyed");
  assert.equal(verdict(".a:nth-last-child(2 of .c:has(.b)) > .d"), null);
  assert.equal(verdict(".a:nth-child(2n+1) > *"), null, "no `of`: no :has()");
  // Nesting and at-rules.
  const rs = rules(".a:has(.b){color:red; & > *{x:y} .c{x:y}}\n@media (max-width:10px){.d:has(.e) span{x:y}}\n@keyframes k{0%{a:b}}\n@supports (x:y){.f{&:has(.g) i{x:y}}}");
  assert.deepEqual(rs.map((r) => r.sel), [".a:has(.b)", ".a:has(.b) > *", ".a:has(.b) .c", ".d:has(.e) span", ".f", ".f:has(.g) i"]);
  assert.deepEqual(rs.map((r) => verdict(r.sel)), [null, "unkeyed", null, "unkeyed", null, "unkeyed"]);
  assert.equal(rs[3].line, 2);
});

// The attributes the rewritten rules read in place of a `:has()`, each set by the very condition that draws what the
// `:has()` looked for. A guard that drifts from that condition turns a rule on or off where the old one did not, so each
// is read from the source here (the live probe, test/css-has-shots.mjs EQUIV, shows the same on the running app).
const src = (path) => asEnglish(readFileSync(join(SRC, path), "utf8"), { tr: "" });
/** One function of a module, from its `function name(` to the next top-level function. */
function fnBody(code, name) {
  const at = code.search(new RegExp(`\\nexport function ${name}\\(|\\nfunction ${name}\\(`));
  assert.ok(at >= 0, `function ${name}`);
  const next = code.slice(at + 1).search(/\n(export )?function [A-Za-z]/);
  return code.slice(at, next < 0 ? undefined : at + 1 + next);
}

test("a label holds a tip (`data-has-inf`) exactly when its Help draws the .inf: Titled, FormRow, AddBar", () => {
  const form = src("settings/Form.tsx");
  // Help's trigger is the `.inf` (with a class beside it when asked for).
  assert.match(fnBody(src("settings/Tip.tsx"), "Help"), /<PopoverTrigger class=\{props\.class \? `inf \$\{props\.class\[0\]\}` : "inf"\}/);
  for (const name of ["Titled", "FormRow", "AddBar"]) {
    const body = fnBody(form, name);
    const span = body.match(/<span class="ilb( hlp)?" data-has-inf=\{props\.help \? "" : undefined\}>([\s\S]*?)\n {4,6}<\/span>/);
    assert.ok(span, `${name}: its label says data-has-inf on props.help`);
    assert.match(span[2], /<Show when=\{props\.help\}>\s*<Help\b/, `${name}: the Help it holds is drawn on the same props.help, a direct child of the label`);
    assert.equal((body.match(/<Help\b/g) ?? []).length, 1, `${name}: one Help`);
  }
  assert.equal((src("design/app.css").match(/\[data-has-inf\]/g) ?? []).length, 1, "app.css reads it once");
});

test("a task's fact holds a control (`data-has-cr`) exactly on Holder, whose root is the .cr", () => {
  const task = src("outcome/Task.tsx");
  assert.match(fnBody(task, "Field"), /<div class="tkfd" data-has-cr=\{props\.cr \? "" : undefined\}>\s*<dt>\{props\.name\}<\/dt>\s*<dd class="fv">\{props\.children\}<\/dd>/);
  assert.match(fnBody(task, "Holder"), /return \(\s*<div class="cr">/, "Holder's root is the .cr");
  assert.match(task, /<Field name="Holder" cr>\s*<Holder i=\{x\(\)\} \/>\s*<\/Field>/);
  // No other Field says it, and no other Field holds a .cr.
  assert.equal((task.match(/<Field [^>]*\bcr\b[^>]*>/g) ?? []).length, 1, "only Holder's Field is a control's");
  assert.equal((task.match(/class="cr"/g) ?? []).length, 1, "the one .cr is Holder's");
});

test("Working on it says it holds its list (`data-has-list`) on the branch that draws the .u-list, never the fallback", () => {
  const task = src("outcome/Task.tsx");
  const fallback = task.match(/fallback=\{\s*<Show when=\{!props\.closed\}>\s*(<section class="u-sec tkwo"[^>]*>)[\s\S]*?<\/section>/);
  assert.ok(fallback, "the fallback section");
  assert.doesNotMatch(fallback[1], /data-has-list/, "Nobody yet: no list, no attribute");
  assert.match(task, /<section class="u-sec tkwo" aria-labelledby="tkwo-h" data-has-list="">\s*<h3 id="tkwo-h">\{heading\(\)\}<\/h3>\s*<ul class="u-list">/, "the list's own section, its ul its direct child");
  assert.equal((task.match(/data-has-list/g) ?? []).length, 1);
});

test("an outcome's open row (`data-cur`) is its button's aria-current, the same expression", () => {
  const oc = src("outcome/Outcome.tsx");
  const row = oc.match(/<li class="cpw" data-cur=\{([^}]+)\}[\s\S]*?<button[\s\S]*?aria-current=\{([^}]+)\}/);
  assert.ok(row, "the row and its button");
  assert.equal(row[1].replace(/ \? ""/, " ?"), row[2].replace(/ \? "true"/, " ?"), "one condition for both");
  assert.equal((oc.match(/aria-current=/g) ?? []).length, 1, "the row's button is the one aria-current here");
});

test("a View's menu sheet says it is in groups (`data-grouped`) exactly when it draws more than one .vw-ledger", () => {
  // Was `[role="group"]:has(> .vw-ledger + .vw-ledger)`: one .vw-ledger a group, and nothing else in the box.
  const host = src("views/HostOverlays.tsx");
  assert.match(host, /const menuGroups = \(\) => groups\(menuOf\(\)\?\.lines \?\? \[\]\);/);
  assert.match(host, /<div role="group" [^>]*?data-grouped=\{menuGroups\(\)\.length > 1 \? "" : undefined\}>\s*<For each=\{menuGroups\(\)\}>\s*\{\(items, n\) => \(\s*<ul class="u-list vw-ledger"[\s\S]*?<\/ul>\s*\)\}\s*<\/For>\s*<\/div>/);
  assert.match(src("design/views.css"), /\n\.vw-ov-menu \[role="group"\] \.vw-ledger > li \+ li \{\n {2}border-top: 0;\n\}/);
});

test("a sheet says it is filtered (`data-has-filter`) exactly when some header cell is `has-filter`", () => {
  const sheet = src("deliverables/office/SpreadsheetEditor.tsx");
  // Every column 0..cols-1 draws a header cell, `has-filter` when `filterable(c)`.
  assert.match(sheet, /<For each=\{Array\.from\(\{ length: extent\(\)\.cols \}, \(_, i\) => i\)\}>\s*\{\(c\) => \(\s*<th\s+scope="col"\s+data-col=\{c\}\s+class=\{\{ "has-filter": filterable\(c\),/);
  assert.match(sheet, /const filterable = \(c: number\) => \{\s*const f = sheetFilter\(\);\s*return !props\.compact && !!f && c >= f\.range\.c0 && c <= f\.range\.c1;\s*\};/);
  // So some cell is: the filter's range [c0, c1] meets [0, cols).
  assert.match(sheet, /const hasFilterHead = \(\) => \{\s*const f = sheetFilter\(\);\s*return !props\.compact && !!f && f\.range\.c0 <= f\.range\.c1 && f\.range\.c1 >= 0 && f\.range\.c0 < extent\(\)\.cols;\s*\};/);
  assert.match(sheet, /class=\{\["dlv-grid", \{ "is-nogrid": !gridlines\(\) \}\]\}\s*data-sizes=\{sizeId\}\s*data-has-filter=\{hasFilterHead\(\) \? "" : undefined\}/);
  // A grid draws 8 columns at least (a card's; 18 on a canvas): never none, so `c0 < cols` is the whole of it.
  const model = src("deliverables/office/sheetModel.ts");
  assert.match(model, /cols: Math\.min\(GRID_COLS_MOST, Math\.max\(lastCol \+ 1, canvas \? GRID_COLS_LEAST : GRID_COLS_CARD, fitCols\)\)/);
  assert.ok(Number(model.match(/GRID_COLS_CARD = (\d+)/)[1]) >= 1 && Number(model.match(/GRID_COLS_LEAST = (\d+)/)[1]) >= 1, "the floors are columns");
  // The same, worked: for ranges and widths, the cells drawn and the attribute agree.
  const cells = (r, cols) => Array.from({ length: cols }, (_, c) => c >= r.c0 && c <= r.c1).some(Boolean);
  const head = (r, cols) => r.c0 <= r.c1 && r.c1 >= 0 && r.c0 < cols;
  for (const cols of [1, 5, 8, 26, 64]) for (const c0 of [-2, 0, 3, 5, 30]) for (const c1 of [-1, 0, 2, 4, 6, 40]) assert.equal(head({ c0, c1 }, cols), cells({ c0, c1 }, cols), JSON.stringify({ cols, c0, c1 }));
});

test("the tray's window says it is the popover (`html[data-tray]`), and a sheet hides the mini pill as its sibling", () => {
  // Was `html:has(.tpop)`: the popover is drawn alone in its own window, so the tray branch says it before it draws.
  const main = src("main.tsx");
  assert.match(main, /const \{ TrayApp \} = await import\("\.\/tray\/TrayPopover"\);\s*\/\/[^\n]*\n\s*document\.documentElement\.setAttribute\("data-tray", ""\);\s*render\(\(\) => <TrayApp \/>, mount\(\)\);/);
  assert.match(fnBody(src("tray/TrayPopover.tsx"), "TrayPopover"), /<div class="pd tpop"/, "the popover's root is the .tpop, drawn by TrayApp");
  assert.match(src("design/desktop-companion.css"), /\nhtml\[data-tray\],\nhtml\[data-tray\] body \{\n {2}overflow: hidden;\n\}/);
  // Was `.app.r27:has(>.sheet)>.map`: a `.sheet` sibling of the pill, before it or after it, the same weight.
  assert.match(src("design/split-pane.css"), /\n\.app\.r27>\.sheet~\.map,\.app\.r27>\.map:has\(~\.sheet\)\{display:none\}/);
});

// ------------------------------------------------------------------- an Expanded file's folded column (#42252)
// Was three `:has(>.main.dlv-page …)` rules on the app's frame (itm_01MAD8EK8HCVY1N1M93VPV837H): the page says it on the
// root instead (`data-u-dlv-edge`, deliverables/dlvEdgeRoot.ts), `toggle` exactly where its bar draws `.dlv-sb-toggle`.

/** A document whose root keeps its attributes, for the root's attribute alone. */
function fakeRoot() {
  const attrs = new Map();
  const writes = [];
  const documentElement = {
    getAttribute: (k) => (attrs.has(k) ? attrs.get(k) : null),
    setAttribute: (k, v) => (writes.push([k, String(v)]), attrs.set(k, String(v))),
    removeAttribute: (k) => (writes.push([k, null]), attrs.delete(k)),
  };
  return { document: { documentElement }, edge: () => (attrs.has("data-u-dlv-edge") ? attrs.get("data-u-dlv-edge") : null), writes };
}

test("holdDlvEdge: counted, `toggle` over `opening`, each release once, and nothing left once all are let go", async () => {
  const { holdDlvEdge } = await load("deliverables/dlvEdgeRoot");
  const was = globalThis.document;
  const root = fakeRoot();
  globalThis.document = root.document;
  try {
    assert.equal(root.edge(), null);
    const open1 = holdDlvEdge("opening");
    assert.equal(root.edge(), "opening");
    const tog1 = holdDlvEdge("toggle");
    assert.equal(root.edge(), "toggle", "the toggle wins over opening");
    const tog2 = holdDlvEdge("toggle");
    tog1();
    assert.equal(root.edge(), "toggle", "a page that goes as the next comes takes nothing from the next");
    tog1();
    tog1();
    assert.equal(root.edge(), "toggle", "a release said twice counts once");
    tog2();
    assert.equal(root.edge(), "opening", "back to opening while one still opens");
    open1();
    assert.equal(root.edge(), null, "all let go: no attribute");
    open1();
    tog2();
    assert.equal(root.edge(), null, "late releases never go below none");
    const again = holdDlvEdge("opening");
    assert.equal(root.edge(), "opening", "and a new hold is said again (never counted under zero)");
    const n = root.writes.length;
    const same = holdDlvEdge("opening");
    assert.equal(root.writes.length, n, "the same value is not written again");
    same();
    again();
    assert.equal(root.edge(), null);
  } finally {
    globalThis.document = was;
  }
  // No document (a test with no page, a worker): holds and releases, writing nothing.
  delete globalThis.document;
  try {
    const r = holdDlvEdge("toggle");
    r();
  } finally {
    if (was !== undefined) globalThis.document = was;
  }
});

test("`data-u-dlv-edge` stands for the frame `:has()` it replaced: the phases, the toggle's condition, the rules", () => {
  const strip = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
  const leaf = src("deliverables/dlvEdgeRoot.ts");
  assert.doesNotMatch(strip(leaf), /(?:^|\n)\s*(?:import|export\b[^\n]*\bfrom)\b/, "a leaf: no imports nor re-exports, no cycle");
  assert.match(leaf, /const v = held\.toggle > 0 \? "toggle" : held\.opening > 0 \? "opening" : null;/);

  // The view's phase is its <Show> branches, in their order: the surface (record and view), else trouble, else skeleton.
  const view = src("deliverables/DeliverableView.tsx");
  assert.match(view, /const viewPhase = createMemo<DlvViewPhase>\(\(\) => \(record\(\) && view\(\) \? "ready" : failed\(\) \? "failed" : "opening"\)\);/);
  assert.match(view, /createEffect\(viewPhase, \(ph\) => \{\s*props\.onPhase\?\.\(ph\);\s*\}\);/);
  assert.match(view, /<Show\s+when=\{record\(\) && view\(\)\}/, "ready is the branch that mounts the surface");
  assert.match(view, /<Show\s+when=\{failed\(\)\}\s+fallback=\{\s*<Show\s+when=\{cancelled\(\)\}\s+fallback=\{\s*<Streaming[^]*?<div class="dlv-state" role="status" aria-label="Opening">/, "failed, else the Opening skeleton");

  // The surface draws its toggle on `appSidebar`, outside a phone's, the panel's and a card's placements.
  const surface = src("deliverables/DeliverableSurface.tsx");
  assert.match(surface, /<Show when=\{props\.appSidebar && props\.placement !== "mobile" && props\.placement !== "panel" && props\.placement !== "inline"\}>\s*<button\s+type="button"\s+class="dlv-icon-btn dlv-sb-toggle"/);
  assert.equal((surface.match(/dlv-sb-toggle/g) ?? []).length, 1, "the one toggle");

  // The page: `appSidebar` and `toggle` on the same condition (not a pop-out, not a phone; its placements are fullpage,
  // compare or a phone's mobile), held while mounted and let go at once with it.
  const page = src("deliverables/DeliverablePage.tsx");
  const focus = src("deliverables/expandedFocus.ts");
  assert.match(focus, /const folds = \(\) => !pop && !phone\(\) && on\(\);/);
  assert.match(focus, /appSidebar: \(\) => \(folds\(\) \? \{ open: !sidebarOff\(\), onToggle: toggleSidebar \} : null\),/);
  assert.match(page, /const focus = useExpandedFocus\(\);/);
  assert.match(page, /appSidebar=\{focus\.appSidebar\(\)\}/);
  assert.match(page, /const placement = \(\): DeliverablePlacement => \(props\.view === "compare" \? "compare" : phone\(\) \? "mobile" : "fullpage"\);/);
  assert.match(focus, /const edgeKind = createMemo<DlvEdgeKind \| null>\(\(\) => \(!folds\(\) \? null : viewPhase\(\) === "opening" \? "opening" : "toggle"\)\);/);
  assert.match(focus, /createRenderEffect\(edgeKind, \(kind\) => \(kind \? holdDlvEdge\(kind\) : undefined\)\);/);
  assert.match(page, /onPhase=\{focus\.onPhase\}/);
  assert.equal((focus.match(/holdDlvEdge\(/g) ?? []).length, 1);

  // The shared surface says the phase to the host holding it, and again at once to the next host of the same file.
  const shared = src("deliverables/sharedSurface.tsx");
  assert.match(shared, /const ph = phaseState && phaseState\.key === k \? phaseState\.value : "opening";\s*untrack\(\(\) => c\.props\(\)\.onPhase\?\.\(ph\)\);/);
  assert.match(shared, /onPhase=\{\(ph\) => \{\s*phaseState = \{ key: k\.slice\(0, k\.lastIndexOf\("#"\)\), value: ph \};\s*(?:\/\/[^\n]*\s*)*if \(untrack\(claims\)\.length > 0\) untrack\(\(\) => p\(\)\.onPhase\?\.\(ph\)\);\s*\}\}/);
  assert.equal((shared.match(/phaseState = null;/g) ?? []).length, 3, "forgotten with the file: closed, let go, remounted");

  // A pinned Deliverable draws no toggle and says no edge: folded by hand, its strip stays.
  const pinned = src("views/PinnedDeliverableScreen.tsx");
  assert.doesNotMatch(pinned, /appSidebar|holdDlvEdge|dlvEdgeRoot|useExpandedFocus/);
  // The rules, after both the mouse's and the finger's room, on the root's attribute alone.
  const ux = src("design/sidebar-ux.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const pad = ":root[data-u-dlv-edge] .bd .app.r27.sb-off{padding-inline-start:var(--u-safe-start)}";
  const hide = ":root[data-u-dlv-edge=toggle]:not([data-resizing=sidebar]) .bd .app.r27.sb-off>.sb-pull{display:none}";
  assert.ok(ux.includes(pad) && ux.includes(hide));
  assert.ok(ux.indexOf(pad) > ux.indexOf(".bd .app.r27.sb-off{padding-inline-start:calc(44px + var(--u-safe-start))}"));
  assert.ok(ux.indexOf(pad) > ux.indexOf(".bd .app.r27.sb-off{grid-template-columns:minmax(0,1fr);"));
  assert.doesNotMatch(ux, /:has\(>\.main\.dlv-page/);
  assert.equal((ux.match(/data-u-dlv-edge/g) ?? []).length, 2);
});

// ------------------------------------------------------------------- a thread's turns and its pane
// Blink pools what every `X:has(…) Y` rule may restyle into one set, shared by all of them: an element any `:has()`
// anchors on, told that something in it changed (a word appended, the pointer moved over a child), restyles every
// element under it that any of those rules could name. An anchor high in a thread (the pane, a turn, a message) so makes
// each word streamed and each hover cost the whole turn, some 4,000 elements. What stands in a thread says its state
// itself instead: an attribute set by the condition that draws the part, or a sibling's combinator.

/** The thread's anchors no `:has()` may sit on: the pane, its list, its composer and strip, a turn, a message and its row. */
const THREAD_ANCHOR = /^(?:article|\.(?:th|msgs|cmp|desk|desk-band|ag|btw|me-tl|lsw|mc-b))$|^\[data-k\]$/;
/** Those kept, each with why. */
const THREAD_ALLOW = new Set([
  // An outcome's composer, whose field is a textarea (`.s10e`): a thread's holds none, and the anchor is the box alone.
  "design/inline-composer.css  .scr .cmp:has(.rte:not([data-empty])) .snd:where(.s10e, .s10e *)",
  "design/no-focus-outline.css  .cmp:has(textarea:focus-visible)",
]);

test("no :has() on a thread's pane, its list, its composer, a turn or a message's row", () => {
  const found = [];
  for (const file of sheets(SRC)) {
    const name = relative(SRC, file);
    const css = asEnglish(readFileSync(file, "utf8"), { tr: "" });
    // The boards' own sheets are pulled whole (tools/boards.py): not this test's to hold.
    if (css.startsWith("/* Pulled from the boards by tools/boards.py.")) continue;
    for (const { sel, line } of rules(css)) {
      if (!sel.includes(":has(")) continue;
      // New discussion's pane (`.th.fresh[data-calm]`, App.tsx) is one of its own, with no turn in it, ever.
      for (const c of compounds(sel)) if (holdsHas(c) && !c.startsWith(".th.fresh[data-calm]:") && parts(c).some((p) => THREAD_ANCHOR.test(p))) found.push([`${name}  ${sel.replace(/\s+/g, " ")}`, line]);
    }
  }
  assert.deepEqual(found.filter(([k]) => !THREAD_ALLOW.has(k)), [], "say the state on the element (an attribute set where the part is drawn) or read a sibling (`.x~.cmp`)");
  assert.match(src("App.tsx"), /<section class="th pane fresh" ref=\{\(el: HTMLElement\) => seedPane\(el\)\} data-calm=/);
  assert.doesNotMatch(src("thread/Thread.tsx"), /data-calm/, "never a thread's");
});

test("a thread's pane starts with the marks the last one in its place had, and watchPane still measures it", () => {
  const vp = src("shell/viewport.ts"), thread = src("thread/Thread.tsx");
  assert.match(thread, /const born = untrack\(\(\) => \(\{ split: props\.split\?\.role, dl: sideFile\(\), lin: linBeside\(\) \? "beside" : null \}\)\);/);
  assert.match(thread, /seedPane\(el, born\);\s*layout\.bind\(el\);/);
  assert.equal((src("App.tsx").match(/ref=\{\(el: HTMLElement\) => seedPane\(el\)\}/g) ?? []).length, 2, "New and Home's threads too");
  // All but one put back from out of sight, whose marks are its own, measured already: never a new one's seeds.
  assert.match(vp, /const back = new Set\(now\.filter\(\(p\) => !turned && !panes\.has\(p\) && measured\.has\(p\)\)\);\s*for \(const p of now\) if \(\(!panes\.has\(p\) \|\| turned\) && !back\.has\(p\)\) mark\(p, contentBox\(p\)\);/, "a new pane is measured before it is drawn, seeded or not");
  assert.equal((vp.match(/measured\.add\(/g) ?? []).length, 1, "measured where a pane is marked with its size, nowhere else");
});

/** What stands before the first `:has()` in a compound names something: a class, an id, an attribute, a `:where()`, or a
 *  tag that holds neither a screen nor a reply's words (a `h1`). */
function gated(compound) {
  for (const p of parts(compound)) {
    if (/^[.#[]/.test(p) || (/^[a-z]/i.test(p) && !/^(?:div|section|article|main|body|html|li|ul|ol)$/i.test(p))) return true;
    const m = fn(p);
    if (!m) continue;
    const name = m[1].toLowerCase();
    if (name === "has") return false;
    const alts = inner(m);
    if (alts.some(holdsHas)) return alts.every((alt) => { const last = compounds(alt).at(-1); return !holdsHas(last) || gated(last); });
    if ((name === "is" || name === "where") && alts.length) return true;
  }
  return true;
}

test("no rule asks a :has() of every div or section, or of every element: its own compound names something first", () => {
  // Blink reads a selector's last compound whole before it looks at the parent: `.akv>div:has(…)` is asked of every div
  // there is, the app's frame, the pane and its list too, and each is an anchor from then on. Anything drawn or taken
  // away in them (the way back to the latest, on the first wheel up) then restyles all they hold.
  // `.akv>div:where(.akv>*):has(…)` is the same rule, stopped at the parent.
  const open = [];
  // Not kit.css: a View's own iframe, never the app's document (above).
  for (const file of sheets(SRC).filter((f) => f !== KIT))
    for (const { sel, line } of rules(asEnglish(readFileSync(file, "utf8"), { tr: "" }))) {
      const last = compounds(sel).at(-1);
      if (last && holdsHas(last) && !gated(last)) open.push(`${relative(SRC, file)}  ${sel.replace(/\s+/g, " ")}`);
    }
  assert.deepEqual(open, [], "say the parent before the :has(), in :where()");
  assert.equal(gated("div:has(>.b)"), false);
  assert.equal(gated(":is(.a,div:has(.b)):where(.c)"), false);
  assert.equal(gated(":not(:has(.b))"), false);
  for (const c of [".a:has(.b)", "div:where(.a>*):has(>.b)", "[data-k]:has(.b)", ".a:not(:has(.b))", ":is(.a,.b:has(.c))"]) assert.equal(gated(c), true, c);
});

/** Whether a selector asks an element round its subject for the text of its class (`[class^="x"] *`, inside a `:not()` or a `:where()` too). */
const classTextRound = (sel) => /\[class\s*[~|^$*]?=[^\]]*\](?:[^\s,()>+~]|\([^()]*\))*(?:\s*[>+~]\s*|\s+)[^\s,)>+~]/.test(sel);

test("no rule asks what stands round an element for the text of its class", () => {
  // `[class^="x"] *` makes every change of any class, on any element, one that may touch all it holds: Blink styles the
  // lot again. A long thread's list takes a class on the first wheel up (`msgs-over`): 6,100 elements, 150 ms and more.
  // Name the class, or let what is inside inherit a value (rtl-chevrons.css `--mark-turn`).
  const found = [];
  for (const file of sheets(SRC).filter((f) => f !== KIT))
    for (const { sel, line } of rules(asEnglish(readFileSync(file, "utf8"), { tr: "" }))) if (classTextRound(sel)) found.push(`${relative(SRC, file)}:${line}  ${sel.replace(/\s+/g, " ")}`);
  assert.deepEqual(found, []);
  for (const s of ['[class^="x"] *', '.a:not(:where([class^="x"], [class*=" x"] *))', '[class*="x"]>.b', '[class*=x]:where(.c) ~ .b']) assert.equal(classTextRound(s), true, s);
  for (const s of ['[class^="x"], [class*=" x"]', '.a [class*=" x"]']) assert.equal(classTextRound(s), false, s);
});

test("a turn's words are asked a :has() only once they are said, and only the last of them a sibling's", () => {
  // `.txb:has(+ …)` on every box has each word that streams in re-test all of a turn's boxes; `.txb:has(>…)` on the one
  // still being written restyles its every list and mark. The gate stands before the `:has()` in its compound, so the
  // browser never reaches it elsewhere.
  const seen = [];
  for (const file of sheets(SRC))
    for (const { sel, line } of rules(asEnglish(readFileSync(file, "utf8"), { tr: "" }))) {
      if (!/\.txb/.test(sel) || !sel.includes(":has(")) continue;
      seen.push(sel);
      const bare = sel.replaceAll(":where([data-last-said]):has(+ .ag-tl:last-child)", "");
      assert.ok(!/\.txb[^,>]*:has\([+~]/.test(bare), `${relative(SRC, file)}:${line} a sibling's :has() on every box: ${sel}`);
      if (bare.includes(":has(")) assert.match(bare, /\.txb:where\(\[data-said\]\)/, `${relative(SRC, file)}:${line} a :has() on words still being written: ${sel}`);
    }
  assert.equal(seen.length, 4, "the rules of a time under its words (thread-tools.css)");
  const thread = src("thread/Thread.tsx");
  assert.match(thread, /<div class="txb" data-b=\{b\(\)\.key\} data-said=\{textOf\(b\(\)\)\.open \? undefined : ""\} data-last-said=\{!props\.turn\.live && b\(\)\.key === lastText\(\) \? "" : undefined\}>/);
  assert.match(thread, /<Show when=\{!textOf\(b\(\)\)\.open\}>\s*<Stamp [^>]*class="txs" \/>/, "said: its time is drawn");
  assert.match(thread, /const lastText = createMemo\(\(\) => props\.turn\.blocks\.filter\(\(b\) => b\.kind === "text"\)\.at\(-1\)\?\.key\);/);
  assert.match(thread, /const hasRow = createMemo\(\(\) => !props\.turn\.live && !failure\(\) && \(words\(\)\.length > 0 \|\| forkHere\(\) !== null\)\);/, "the row comes only once the turn has ended");
  assert.match(thread, /<Show when=\{hasRow\(\)\}>\s*<ReplyActions/);
});

test("nothing in a turn is styled by the turn's own :hover or :focus-within", () => {
  // Blink keeps one set for every `X:hover Y` of the app: read from the turn, it looks through all the turn holds.
  const found = [];
  for (const file of sheets(SRC))
    for (const { sel, line } of rules(asEnglish(readFileSync(file, "utf8"), { tr: "" })))
      // Where a rule is held to (`:where(.th .ask *)`) is not what it reads the hover of.
      if (compounds(sel.replace(/:where\([^()]*\)/g, "")).slice(0, -1).some((c) => /\.(?:ag|msgs|th)(?![\w-])/.test(c) && /:(?:hover|focus-within)/.test(c))) found.push(`${relative(SRC, file)}:${line}  ${sel}`);
  assert.deepEqual(found, [], "read `.ag[data-over]` (thread/turnOver.ts)");
  const thread = src("thread/Thread.tsx");
  assert.match(thread, /<article class="ag" data-k=\{props\.turn\.key\} data-tl=\{hasRow\(\) \? "" : undefined\} ref=\{\(el: HTMLElement\) => watchOver\(\(turnEl = el\)\)\}>/);
  assert.match(thread, /onCleanup\(\(\) => leaveOver\(turnEl\)\);/);
  // One watch for every turn, and no search of the page in it: a long thread is thousands of elements. That it says what
  // `:hover` and `:focus-within` say, whatever moves them, is held in both engines by turn-over-browser.test.mjs.
  const over = src("thread/turnOver.ts");
  assert.match(over, /const OVER = ":is\(:hover,:focus-within\)";/);
  for (const type of ["mouseover", "mousemove", "mouseout", "focusin", "focusout", "scroll", "click", "keydown"]) assert.ok(over.includes(`["${type}", `), type);
  assert.match(over, /document\.addEventListener\(type, hear, \{ capture: true, passive: true \}\)/);
  assert.doesNotMatch(over, /querySelector|getElementsBy|elementFromPoint|getBoundingClientRect|\bel\.addEventListener/);
});

test("each attribute a thread's rule reads is set by the condition that draws the part it stands for", () => {
  const thread = src("thread/Thread.tsx"), composer = src("thread/Composer.tsx"), versions = src("thread/Versions.tsx");
  // `.cmp[data-more]`: the queued strip (`.qs`), the brief (`.brc`) or the chips (`.acs`) are the
  // composer's own children.
  assert.match(composer, /const more = createMemo\(\(\) => \(!!props\.thread && queued\(\)\.length > 0\) \|\| !!carried\(\) \|\| carriesChips\(draftKey\(\)\)\);/);
  assert.match(composer, /<div class=\{\["cmp cmp-one", [^\n]*\} data-more=\{more\(\) \? "" : undefined\}>\s*<Show when=\{props\.thread && queued\(\)\.length > 0\}>\s*<Queued/);
  assert.doesNotMatch(composer, /class="mns"/, "a tag is drawn in the words, never on a strip");
  assert.match(composer, /<Show when=\{carried\(\)\}>\{\(b\) => <BriefHeader /);
  assert.match(src("thread/BriefHeader.tsx"), /return \(\s*<section class="brc" /);
  assert.match(composer, /<AttachedChips draft=\{draftKey\(\)\} \/>/);
  assert.match(src("attach/Chips.tsx"), /<Show when=\{carriesChips\(props\.draft\)\}>\s*<ul class="acs" aria-label="Attached">/);
  // The Desk stands before the composer in the pane, so `~` reads it.
  const pane = thread.slice(thread.indexOf('"th pane"'));
  const at = (t) => (assert.ok(pane.includes(t), t), pane.indexOf(t));
  assert.ok(at("<Desk\n") < at("<Composer\n"));
  // `.th[data-desked]`: the Desk is drawn once the thread's row is there, always with the foot after it.
  assert.match(pane, /data-desked=\{row\(\) \? "" : undefined\}/);
  assert.match(pane, /<Show when=\{row\(\)\}>\s*<Desk\n/);
  assert.match(pane.slice(at("<Desk\n")), /^[\s\S]*?\/>\s*<\/Show>\s*\{\/\*[\s\S]*?\*\/\}\s*<div class="th-foot">/);
  // `article.me[data-bub]`: the two that draw a `.me-b`; the one sent while its files upload draws none and says none.
  assert.equal((thread.match(/data-bub=""/g) ?? []).length, 2);
  assert.equal((thread.match(/<article class=(?:\{[^{}]*?)?"me[ "]/g) ?? []).length, 2, "every message's article in the thread says it");
  const up = src("thread/UploadBubbles.tsx");
  assert.ok(up.includes('"me-up": true') && !/me-b\b|data-bub/.test(up));
  // `.desk[data-jump]`: Jump to latest is drawn in the band, while the reader is away.
  const desk = src("thread/Desk.tsx");
  assert.match(desk, /data-jump=\{band\(\) && props\.away \? "" : undefined\}/);
  assert.match(desk, /<Show when=\{band\(\)\}>[\s\S]*?<Show when=\{props\.away\}>\s*<button type="button" class="ib desk-dn"/);
  assert.equal((desk.match(/desk-dn/g) ?? []).length, 1);
  // Its row: the switcher, all three of its icons, the dictated mark.
  assert.match(versions, /<span class="me-tl" data-vsw=\{props\.switcher \? "" : undefined\} data-three=\{props\.copy && props\.editable && props\.fork \? "" : undefined\}>/);
  assert.match(versions, /<Show when=\{props\.switcher\}>\{\(s\) => <VersionSwitch/);
  assert.match(versions, /<Show when=\{props\.copy\}>[\s\S]*?<Show when=\{props\.editable\}>[\s\S]*?<Show when=\{props\.fork\}>\{\(at\) => <ForkButton at=\{at\} class="me-fork" \/>\}<\/Show>\s*<\/span>/);
  assert.match(versions, /\(\) => !!props\.switcher && !editing\(\),\s*\(on\) => void props\.onVersions\?\.\(on\)/, "the article says it while the row that holds the switcher is drawn");
  assert.match(versions, /<div class="me-b" data-dict=\{props\.dictated && !editing\(\) \? "" : undefined\} lang=\{bodyLang\(props\.text\)\}>/);
  // A work line's own words at its end, and Stop on the lease card, the band's words.
  assert.match(thread, /data-as=\{bad\(\) \|\| \(props\.agent && props\.agent\.steps > 0\) \? "" : undefined\}/);
  assert.match(thread, /<Show when=\{bad\(\)\} fallback=\{<Show when=\{props\.agent && props\.agent\.steps > 0\}>/);
  assert.match(thread, /data-as=\{failed\(\) \? "" : undefined\}/);
  assert.match(src("thread/LeaseWait.tsx"), /data-stop=\{props\.stop \? "" : undefined\}[\s\S]*<Show when=\{props\.stop\}>\s*<button type="button" class="btn lsw-stop"/);
  assert.match(src("thread/Desk.tsx"), /data-says=\{onBand\(\) \|\| status\(\) \? "" : undefined\}>\s*<Show when=\{onBand\(\)\}>\s*<span class="desk-own"[\s\S]*?<Show when=\{status\(\)\}>\s*<p class="desk-st one"/);
  // A card's stretched button is its first child, so what follows it is read with `~`.
  assert.match(src("thread/MindCard.tsx"), /<div class="mc-b"[^>]*>\s*<Show when=\{props\.onOpen\}>\s*<button\s+type="button"\s+class="mc-hit"/);
});
