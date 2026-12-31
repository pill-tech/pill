// A select waiting on a choice says so in the fault ink (ruling 47): unified.css's `[data-fault] > select` rule, set by
// Select.tsx while `fault` holds and nothing is chosen (Runs.tsx's picker row, `fault={!!error()}`). r5c-polish.css loads
// after unified.css and says every `.pd-sel` select's ink at `.sel.pd-sel.pd-sel > select` (0,3,1); the fault rule
// weighed the same (0,3,1), so the tie went to the later sheet and the fault ink never showed. It now weighs (0,4,1).
//
// Read from the stylesheets and the components alone, with no page (the CI's browser-free set):
// - every stylesheet under src/ the app's document loads (main.tsx's, in its order, then each component's, later in
//   the cascade), and every rule in it that can reach the `<select>` Select.tsx draws (by `.pd-sel`, by a class a
//   `<Select class=…>` puts on its span, or by any ancestor), nested rules weighed with their parents, is outranked by
//   the fault rule: by more than a tie when it loads later or sits in `@scope` (whose proximity wins a tie), and
//   always when it says `!important` or `-webkit-text-fill-color`; save a remedy (a `[data-fault]` rule that says the
//   fault ink itself) and the rules listed below with why;
// - a listed rule's selects never pass `fault`, wherever they are drawn (Settings' `.u-set-models` pages included).
// The ink measured in a page is `uux-sel-fault-ink-live.test.mjs`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { appSheets } from "./app-sheets.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const filesOf = (ext) =>
  readdirSync(SRC, { recursive: true })
    .map((f) => String(f).split(sep).join("/"))
    .filter((f) => f.endsWith(ext))
    .sort();
// One space for a descendant; none around `>`, `+`, `~` and `,`, or inside `()`. A space after `)` is a descendant.
const norm = (sel) =>
  sel
    .replace(/\s+/g, " ")
    .replace(/\s*([>+~,])\s*/g, "$1")
    .replace(/\(\s+/g, "(")
    .replace(/\s+\)/g, ")")
    .trim();
/** Split at top-level commas (not inside `()` or `[]`). */
function splitList(s) {
  const out = [];
  let depth = 0, from = 0;
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    else if (ch === "," && !depth) out.push(s.slice(from, i)), (from = i + 1);
  }
  out.push(s.slice(from));
  return out.map((x) => x.trim()).filter(Boolean);
}

// ---------------------------------------------------------------------------------------------------------------- CSS

/** A selector nested in `parents` (CSS nesting): `&` is the parent list, else the parent list is its ancestor. */
function nest(parents, sel) {
  const p = `:is(${parents.join(",")})`;
  if (sel.includes("&")) return norm(sel.replaceAll("&", p));
  return norm(/^[>+~]/.test(sel) ? p + sel : `${p} ${sel}`);
}

/**
 * Every style rule that holds declarations, in source order: its selectors (as `norm` writes them, nested ones with
 * their parents), its declarations (`important` kept), and whether it sits in `@scope` or `@layer`.
 */
const parsed = new Map();
function rulesOf(source) {
  if (!parsed.has(source)) parsed.set(source, parse(source));
  return parsed.get(source);
}
function parse(source) {
  // Comments out; braces and semicolons in strings blanked, so they neither open blocks nor end declarations.
  const css = source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'/g, (s) => s.replace(/[{};]/g, " "));
  const out = [];
  const stack = [];
  let start = 0;
  const decl = (text) => {
    const top = stack[stack.length - 1];
    const d = text.trim();
    if (!top || !d.includes(":") || d.startsWith("@")) return;
    const prop = d.slice(0, d.indexOf(":")).trim().toLowerCase();
    let value = d.slice(d.indexOf(":") + 1).trim();
    const important = /!\s*important$/i.test(value);
    if (important) value = value.replace(/!\s*important$/i, "").trim();
    top.decls.push({ prop, value, important });
  };
  for (let i = 0; i < css.length; i++) {
    const ch = css[i];
    if (ch === "{") {
      const prelude = css.slice(start, i).trim();
      const up = stack[stack.length - 1];
      const frame = { prelude, decls: [], scoped: !!up?.scoped, layered: !!up?.layered, parents: up?.parents ?? null, selectors: null };
      if (prelude.startsWith("@scope")) {
        frame.scoped = true;
        // `&` in a scope's own rules is its root, as `:is(root)`; its other rules are written as they weigh.
        const root = prelude.match(/^@scope\s*\(([^)]*)\)/)?.[1];
        frame.scopeRoot = root ? splitList(root).map(norm) : null;
        frame.parents = null;
      } else if (prelude.startsWith("@layer")) frame.layered = true;
      else if (!prelude.startsWith("@")) {
        const own = splitList(prelude);
        const scopeRoot = !up?.parents && stack.findLast((f) => f.scopeRoot)?.scopeRoot;
        frame.selectors = up?.parents
          ? own.map((s) => nest(up.parents, s))
          : scopeRoot
            ? own.map((s) => (s.includes("&") ? norm(s.replaceAll("&", `:is(${scopeRoot.join(",")})`)) : norm(s)))
            : own.map(norm);
        frame.parents = frame.selectors;
      }
      stack.push(frame);
      start = i + 1;
    } else if (ch === ";") {
      decl(css.slice(start, i));
      start = i + 1;
    } else if (ch === "}") {
      decl(css.slice(start, i));
      const frame = stack.pop();
      if (frame?.selectors && frame.decls.length) out.push({ selectors: frame.selectors, decls: frame.decls, scoped: frame.scoped, layered: frame.layered, order: out.length });
      start = i + 1;
    }
  }
  return out;
}

/** Specificity [ids, classes, elements], as Selectors 4 counts it: `:is()`/`:not()`/`:has()` their heaviest, `:where()` none. */
function specificity(sel) {
  let s = sel.trim();
  let a = 0, b = 0, c = 0;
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

/** A complex selector's compounds and the combinators between them (` `, `>`, `+`, `~`). */
function compoundsOf(sel) {
  const compounds = [], combs = [];
  let depth = 0, cur = "";
  for (const ch of sel) {
    if (ch === "(" || ch === "[") depth++;
    else if (ch === ")" || ch === "]") depth--;
    // `norm` leaves one space for a descendant and none around the other combinators.
    if (!depth && /[ >+~]/.test(ch)) {
      compounds.push(cur), combs.push(ch), (cur = "");
      continue;
    }
    cur += ch;
  }
  if (cur) compounds.push(cur);
  return { compounds, combs };
}

/**
 * Whether `compound` can match `el` ({tag, classes, attrs: null for any}). `:is()`/`:where()` need one branch that can;
 * `:not()`, `:has()` and other pseudo-classes are taken as able to (the guard errs towards reading a rule); a
 * pseudo-element is not the element's own words.
 */
const PSEUDO_ELEMENT = /::|:(before|after|first-line|first-letter|marker|placeholder|selection)\b/;
function fits(compound, el) {
  let s = compound;
  if (PSEUDO_ELEMENT.test(s)) return false;
  for (;;) {
    const m = s.match(/:([\w-]+)\(/);
    if (!m) break;
    let depth = 1, i = m.index + m[0].length;
    for (; i < s.length && depth; i++) depth += s[i] === "(" ? 1 : s[i] === ")" ? -1 : 0;
    const inner = s.slice(m.index + m[0].length, i - 1);
    if ((m[1] === "is" || m[1] === "where") && !splitList(inner).some((br) => fits(compoundsOf(br).compounds.at(-1) ?? "", el))) return false;
    s = s.slice(0, m.index) + s.slice(i);
  }
  const attrs = [...s.matchAll(/\[\s*([\w-]+)/g)].map((m) => m[1]);
  s = s.replace(/\[[^\]]*\]/g, "");
  const tag = s.match(/^([a-z][\w-]*|\*)/i)?.[1];
  if (tag && tag !== "*" && tag.toLowerCase() !== el.tag) return false;
  if ([...s.matchAll(/\.([\w-]+)/g)].some((m) => !el.classes.has(m[1]))) return false;
  if (el.attrs && attrs.some((a) => !el.attrs.has(a))) return false;
  return true;
}

// ---------------------------------------------------------------------------------------------------------------- TSX

/** Every opening `<name …>` tag in `source` (JSX-aware: `{}` and strings inside it do not end it), with its line. */
function tagsOf(source, name) {
  const out = [];
  for (const m of source.matchAll(new RegExp(`<${name}(?=[\\s/>])`, "g"))) {
    let i = m.index + m[0].length, depth = 0, q = null;
    for (; i < source.length; i++) {
      const ch = source[i];
      if (q) {
        if (ch === q && source[i - 1] !== "\\") q = null;
        continue;
      }
      if ('"\'`'.includes(ch)) q = ch;
      else if (ch === "{") depth++;
      else if (ch === "}") depth--;
      else if (ch === ">" && !depth) break;
    }
    out.push({ name, at: m.index, line: source.slice(0, m.index).split("\n").length, text: source.slice(m.index, i + 1) });
  }
  return out;
}

/** A tag's attributes: name → raw value (`"…"`, `{…}`, or `true` when bare); a spread is `...`. */
function attrsOf(tag) {
  const out = new Map();
  let i = tag.indexOf(" ") < 0 ? tag.length : tag.search(/\s/);
  const balanced = (from) => {
    let depth = 0, q = null, j = from;
    for (; j < tag.length; j++) {
      const ch = tag[j];
      if (q) {
        if (ch === q && tag[j - 1] !== "\\") q = null;
        continue;
      }
      if ('"\'`'.includes(ch)) q = ch;
      else if (ch === "{") depth++;
      else if (ch === "}" && !--depth) return j + 1;
    }
    return j;
  };
  while (i < tag.length) {
    while (/\s/.test(tag[i] ?? "")) i++;
    if (i >= tag.length || tag[i] === "/" || tag[i] === ">") break;
    if (tag[i] === "{") {
      const end = balanced(i);
      out.set("...", tag.slice(i, end));
      i = end;
      continue;
    }
    const name = tag.slice(i).match(/^[\w:.-]+/)?.[0];
    if (!name) break;
    i += name.length;
    if (tag[i] !== "=") {
      out.set(name, true);
      continue;
    }
    i++;
    const end = tag[i] === "{" ? balanced(i) : tag.indexOf(tag[i], i + 1) + 1;
    out.set(name, tag.slice(i, end));
    i = end;
  }
  return out;
}

/** The string literals a class attribute's value can put on an element. */
const classWords = (raw) => (typeof raw === "string" ? [...raw.matchAll(/"([^"]*)"|'([^']*)'|`([^`$]*)`/g)].flatMap((m) => (m[1] ?? m[2] ?? m[3]).split(/\s+/)).filter(Boolean) : []);

/** The function a source offset sits in, by the nearest top-level `function Name(` or `const Name = (…) =>` above it. */
function ownerOf(source, at) {
  let name = null;
  for (const m of source.slice(0, at).matchAll(/(?:^|\n)(?:export\s+)?(?:(?:default\s+)?function\s+([A-Za-z_$][\w$]*)|const\s+([A-Z][\w$]*)\s*(?::[^=\n]+)?=\s*(?:\(|[\w$]+\s*=>))/g)) name = m[1] ?? m[2];
  return name;
}
/** A function's body, from `function Name(` to the next top-level `function`/`export`. */
function bodyOf(source, name) {
  const m = source.match(new RegExp(`(?:^|\\n)(?:export\\s+)?(?:default\\s+)?function\\s+${name}\\b`));
  if (!m) return null;
  const rest = source.slice(m.index + m[0].length);
  const end = rest.search(/\n(?:export\s|function\s|const\s|let\s|class\s)/);
  return rest.slice(0, end < 0 ? undefined : end);
}

/**
 * Reads the components: the components that hand `fault` on to a Select (Select itself, SelectIn, LChoice, and any
 * that forward `fault={props.fault}` to one of them), every call site that passes one `fault` (with the classes its
 * Select is drawn with: the tag's own, and `inherited`, those the components between it and the Select set themselves),
 * and the classes a Select's span and select can carry.
 */
function readSelects(tsx) {
  const takers = new Set(["Select"]);
  const forwards = new Map(); // "file:offset" of a forwarding `fault={props.fault}` → { owner, name, classes }
  for (let grew = true; grew; ) {
    grew = false;
    for (const [f, src] of tsx) {
      for (const name of takers) {
        for (const t of tagsOf(src, name)) {
          const a = attrsOf(t.text);
          if (a.get("fault") !== "{props.fault}") continue;
          const owner = ownerOf(src, t.at);
          forwards.set(`${f}:${t.at}`, { owner, name, classes: classWords(a.get("class")) });
          if (owner && /^[A-Z]/.test(owner) && !takers.has(owner)) takers.add(owner), (grew = true);
        }
      }
    }
  }
  // The classes a component puts on the Select it hands `fault` to, itself or by a component it draws, to any depth: a
  // caller's own tag never says them.
  const inherited = new Map([...takers].map((name) => [name, new Set()]));
  for (let grew = true; grew; ) {
    grew = false;
    for (const { owner, name, classes } of forwards.values()) {
      const into = inherited.get(owner);
      if (!into) continue;
      for (const c of [...classes, ...inherited.get(name)]) if (!into.has(c)) into.add(c), (grew = true);
    }
  }
  const sites = [];
  const spanClasses = new Set(["sel", "pd-sel"]);
  const selectClasses = new Set();
  const unread = [];
  for (const [f, src] of tsx) {
    for (const name of takers) {
      for (const t of tagsOf(src, name)) {
        const a = attrsOf(t.text);
        if (name === "Select") {
          for (const [attr, into] of [["class", spanClasses], ["selectClass", selectClasses]]) {
            const raw = a.get(attr);
            if (raw === undefined) continue;
            const words = classWords(raw);
            if (!words.length && raw !== "{undefined}") unread.push(`${f}:${t.line} ${attr}=${raw}`);
            for (const w of words) into.add(w);
          }
        }
        if (forwards.has(`${f}:${t.at}`)) continue;
        if (!a.has("fault") && !a.has("...")) continue;
        sites.push({ file: f, line: t.line, name, owner: ownerOf(src, t.at), classes: classWords(a.get("class")), inherited: inherited.get(name), text: t.text });
      }
    }
  }
  return { takers, sites, spanClasses, selectClasses, unread };
}

// -------------------------------------------------------------------------------------------------------- the guard

/** The fault rule as unified.css writes it: a `.pd-sel[data-fault]`'s select in `--u-fault`. */
const UNIFIED = rulesOf(read("design/unified.css"));
const FAULTS = UNIFIED.flatMap((r) => (r.decls.some((d) => d.prop === "color" && d.value === "var(--u-fault)") ? r.selectors.filter((s) => /\.pd-sel\b.*\[data-fault\]>select$/.test(s)) : []));
const FAULT = FAULTS[0] ?? "";
const FAULT_ORDER = UNIFIED.find((r) => r.selectors.includes(FAULT))?.order ?? -1;
const POLISH = ".sel.pd-sel.pd-sel>select";

/**
 * Rules that may say a Select's ink over the fault rule, and why. `cls`: they reach only a Select drawn with that class
 * (`<Select class="…">`, or a component that sets it on the Select it hands `fault` to), which must never pass `fault`. `ctx`: they reach only a Select drawn inside an element of that
 * class, so no Select drawn in a component that draws one (or in a component such a component draws) may pass `fault`.
 */
const EXEMPT = new Map([
  // A fixed choice is disabled: it says the muted ink on purpose, fault or not.
  [".sel.pd-sel.pd-sel[data-fixed]>select:disabled", { why: "a fixed select's muted ink" }],
  [".s10g .hx-sel[data-fixed] select:disabled", { why: "a fixed harness select's muted ink" }],
  // Settings' model and harness pages (`.u-set-models`: Auth.tsx, Harnesses.tsx, PillRouter.tsx) and a harness's API
  // provider (class "hx-sel", Auth.tsx) pass no `fault` today: checked below. One that starts to
  // must say the fault ink at its own weight (a `[data-fault]` rule in `--u-fault`, which this guard lets through).
  [".u-set-models .stf .sel.pd-sel.pd-sel>select", { why: "a Settings form's select, which never waits on a fault", ctx: "u-set-models" }],
  [".acx .sel.pd-sel.pd-sel.hx-sel>select", { why: "a harness's API provider select, which never waits on a fault", cls: "hx-sel" }],
  // Inbox history's filters (asks/InboxHistory.tsx, class "ih-sel", "on" while one narrows the list) always hold a
  // choice and never pass `fault`: checked below.
  [":root :is(.ih,.ih-sheet) .ih-sel.sel.pd-sel.pd-sel.pd-sel:not(.asel)>:is(select,.sel-v)", { why: "an Inbox history filter, which never waits on a fault", cls: "ih-sel" }],
  [":root :is(.ih,.ih-sheet) .ih-sel.on.sel.pd-sel.pd-sel.pd-sel:not(.asel)>:is(select,.sel-v)", { why: "an Inbox history filter in use, which never waits on a fault", cls: "ih-sel" }],
  // Under a finger (r5c-polish.css, #19458) the select's own 16px words go unpainted (-webkit-text-fill-color) and
  // Select.tsx's `.sel-v` draws the choice in 13px over it, saying the fault ink by its own `[data-fault]` rule; the
  // select's `color` is left alone, so it is still the fault ink (uux-sel-fault-ink-live, mobile-settings).
  [":root .sel.pd-sel.pd-sel.pd-sel>select", { why: "a finger's select, its words drawn by .sel-v in the fault ink" }],
]);

/** The stylesheets a component imports for its side effects (not `?raw`), by path under src/. */
function cssImports(file, source) {
  return [...source.matchAll(/^import\s+"(\.{1,2}\/[^"]+\.css)";/gm)].map((m) => resolve(dirname(resolve(SRC, file)), m[1])).filter((p) => p.startsWith(SRC + sep)).map((p) => p.slice(SRC.length + 1).split(sep).join("/"));
}
const TSX = new Map(filesOf(".tsx").concat(filesOf(".ts")).map((f) => [f, read(f)]));
/** The app's own stylesheets, each where it stands (`app-sheets.mjs`); then every other one a component loads, which lands later. */
const MAIN = appSheets();
const LATER = [...new Set([...TSX].flatMap(([f, s]) => (f === "main.tsx" ? [] : cssImports(f, s))))].filter((f) => !MAIN.includes(f)).sort();
/** Stylesheets under src/ the app's document never loads, and why. */
const FRAMED = new Map([
  ["sidebar-pages/kit.css", "a Page's kit, set in the Page's own iframe (sandbox.ts, handed to the sandbox host page), not the app's document"],
  ["cards2/kit/kit.css", "the mini-app cards' kit, for a card's own page in its sandboxed frame, not the app's document"],
]);
const PAGE = [...MAIN, ...LATER].map((name, rank) => ({ name, rank, css: read(name) }));

const SELECTS = readSelects(TSX);
const SPAN = { tag: "span", classes: SELECTS.spanClasses, attrs: new Set(["class", "data-fixed", "data-fault"]) };
const SELECT = { tag: "select", classes: SELECTS.selectClasses, attrs: null };

/** Whether `compound` names `el`: its tag or one of its classes, outside `:not()`/`:has()` or in an `:is()` branch. */
function names(compound, el) {
  const top = compound.replace(/:(not|has)\((?:[^()]|\([^()]*\))*\)/g, "").replace(/\[[^\]]*\]/g, "");
  const branches = [...top.matchAll(/:(?:is|where)\(((?:[^()]|\([^()]*\))*)\)/g)].flatMap((m) => splitList(m[1]).map((b) => compoundsOf(b).compounds.at(-1) ?? ""));
  const own = top.replace(/:(?:is|where)\((?:[^()]|\([^()]*\))*\)/g, "");
  if (new RegExp(`^${el.tag}(?![\\w-])`, "i").test(own) || [...own.matchAll(/\.([\w-]+)/g)].some((m) => el.classes.has(m[1]))) return true;
  return branches.some((b) => names(b, el));
}

/**
 * Whether a selector can match the `<select>` Select.tsx draws, as `<span class="sel pd-sel …"><select>`: its subject
 * names a select (`select`, or a class a `<Select selectClass>` sets), or is any element whose parent names the span.
 */
function reaches(sel) {
  const { compounds, combs } = compoundsOf(sel);
  const n = compounds.length - 1;
  if (n < 0 || !fits(compounds[n], SELECT)) return false;
  const comb = combs[n - 1];
  if (comb === "+" || comb === "~") return false; // the select is its span's first child
  const parent = comb === ">" && fits(compounds[n - 1], SPAN);
  if (comb === ">" && !parent) return false;
  if (names(compounds[n], SELECT)) return true;
  return !!parent && names(compounds[n - 1], SPAN);
}

/** Why `rule`'s `sel` says a Select's ink over the fault rule, or null. */
function over(rule, sel, sheet, unifiedRank) {
  const inks = rule.decls.filter((d) => d.prop === "color" || d.prop === "-webkit-text-fill-color");
  if (inks.some((d) => d.important)) return "says it !important";
  if (inks.some((d) => d.prop === "-webkit-text-fill-color" && !/^currentcolor$/i.test(d.value))) return "paints over color with -webkit-text-fill-color";
  if (!inks.length || rule.layered) return null; // a layered declaration loses to the unlayered fault rule
  const by = outranks(specificity(FAULT), specificity(sel));
  if (by > 0) return null;
  if (by < 0) return "outweighs it";
  if (rule.scoped) return "ties it, and @scope's proximity wins the tie";
  const later = sheet.rank > unifiedRank || (sheet.rank === unifiedRank && rule.order > FAULT_ORDER);
  return later ? "ties it and comes later" : null;
}

/** Every rule in `sheets` that reaches a Select's select and says its ink: `bad` the ones over the fault rule. */
function check(sheets) {
  const unifiedRank = sheets.find((s) => s.name === "design/unified.css")?.rank ?? -1;
  const seen = [], bad = [], remedies = [], exempt = new Set();
  for (const sheet of sheets) {
    for (const r of rulesOf(sheet.css)) {
      const inks = r.decls.filter((d) => d.prop === "color" || d.prop === "-webkit-text-fill-color");
      if (!inks.length) continue;
      for (const sel of r.selectors) {
        if (sel === FAULT || !reaches(sel)) continue;
        seen.push(`${sheet.name}: ${sel}`);
        // A remedy: a fault rule of its own, at its own weight, in the fault ink.
        if (/\[data-fault\]/.test(sel) && inks.every((d) => d.value === "var(--u-fault)" && !d.important)) {
          remedies.push(`${sheet.name}: ${sel}`);
          continue;
        }
        if (EXEMPT.has(sel)) {
          exempt.add(sel);
          continue;
        }
        const why = over(r, sel, sheet, unifiedRank);
        if (why) bad.push(`${sheet.name}: ${sel} ${JSON.stringify(specificity(sel))}${r.scoped ? " (@scope)" : ""} says ${inks.map((d) => `${d.prop}: ${d.value}${d.important ? " !important" : ""}`).join("; ")}: ${why}`);
      }
    }
  }
  return { seen, bad, remedies, exempt };
}

/** Every `fault` call site an exempt rule could bury. */
function exemptFaults(tsx) {
  const { sites } = readSelects(tsx);
  const bad = [];
  const at = (s) => `${s.file}:${s.line} <${s.name}> in ${s.owner ?? "?"}`;
  for (const [sel, { cls, ctx }] of EXEMPT) {
    if (cls)
      for (const s of sites) {
        if (s.classes.includes(cls)) bad.push(`${at(s)} has class "${cls}" and passes fault, buried by ${sel}`);
        else if (s.inherited.has(cls)) bad.push(`${at(s)} passes fault to a Select that <${s.name}> gives class "${cls}", buried by ${sel}`);
      }
    if (!ctx) continue;
    const draws = (src) => new RegExp(`["'\`\\s]${ctx}(?=["'\`\\s])`).test(src);
    const ctxFiles = [...tsx].filter(([, src]) => draws(src)).map(([f]) => f);
    // The components a ctx file draws (one hop): a Select passing `fault` inside one is drawn inside the ctx too.
    const drawn = new Set(ctxFiles.flatMap((f) => [...tsx.get(f).matchAll(/<([A-Z][\w$]*)(?=[\s/>])/g)].map((m) => m[1])));
    for (const s of sites) {
      if (ctxFiles.includes(s.file)) bad.push(`${at(s)} passes fault in a file that draws .${ctx}, buried by ${sel}`);
      else if (s.owner && drawn.has(s.owner)) bad.push(`${at(s)} passes fault in ${s.owner}, which a .${ctx} file draws, buried by ${sel}`);
    }
  }
  // SelectIn is what Settings' forms (`.stf`) draw a select with.
  for (const s of sites) if (s.name === "SelectIn") bad.push(`${at(s)}: a Settings form's select now waits on a fault: say its fault ink over .u-set-models .stf's`);
  return { sites, bad: [...new Set(bad)] };
}

test("the fault select rule weighs (0,4,1) and says the fault ink", () => {
  assert.deepEqual(FAULTS, [".sel.pd-sel.pd-sel[data-fault]>select"], "unified.css says the fault select's ink once, at .pd-sel twice");
  assert.deepEqual(specificity(FAULT), [0, 4, 1]);
});

test("r5c-polish.css loads after unified.css and its select ink is outranked by the fault rule, not tied", () => {
  assert.ok(MAIN.indexOf("design/unified.css") >= 0 && MAIN.indexOf("design/r5c-polish.css") > MAIN.indexOf("design/unified.css"));
  const polish = rulesOf(read("design/r5c-polish.css")).filter((r) => r.selectors.includes(POLISH) && r.decls.some((d) => d.prop === "color"));
  assert.ok(polish.length > 0, `r5c-polish.css still says ${POLISH}'s ink (else this guard reads nothing)`);
  assert.ok(outranks(specificity(FAULT), specificity(POLISH)) > 0, `${FAULT} outranks ${POLISH}`);
});

test("every stylesheet under src/ is read: main.tsx's, a component's, or one the app's document never loads", () => {
  assert.ok(MAIN.includes("wiki/wiki.css") && MAIN.some((f) => f.startsWith("shell/")), "main.tsx's sheets outside design/ are read too");
  assert.ok(LATER.includes("runs/runs2.css"), "a component's own sheet (Runs.tsx's runs2.css) is read, as later than main.tsx's");
  const unread = filesOf(".css").filter((f) => !MAIN.includes(f) && !LATER.includes(f) && !FRAMED.has(f));
  assert.deepEqual(unread, [], `a stylesheet the guard does not place in the cascade: say where it loads, or add it to FRAMED with why`);
  for (const f of FRAMED.keys()) assert.ok(!MAIN.includes(f) && !LATER.includes(f), `${f} is in the app's document after all`);
  assert.deepEqual(SELECTS.unread, [], "every <Select class/selectClass> is read as words");
});

test("no stylesheet the app loads says a Select's ink over the fault rule", () => {
  const { seen, bad, exempt } = check(PAGE);
  assert.ok(seen.length >= 10, `the guard read the select ink rules (${seen.length})`);
  // Same-select overriders that name no `.pd-sel`, nested rules and scoped ones are read too.
  for (const want of ["design/r5b-accounts-usage.css: .s10g .hx-sel[data-fixed] select:disabled", "design/assistant.css: .asel select", "design/board9c.css: .sel select"]) assert.ok(seen.includes(want), `read ${want}`);
  assert.deepEqual([...EXEMPT.keys()].filter((s) => !exempt.has(s)), [], "every exemption is a rule the app still has");
  assert.deepEqual(bad, [], bad.join("\n"));
});

test("the guard lets a [data-fault] remedy through and fails what says the ink over the fault rule", () => {
  const unified = PAGE.find((s) => s.name === "design/unified.css").rank;
  const run = (css, rank = PAGE.length) => check([...PAGE, { name: "probe.css", rank, css }]).bad.filter((b) => b.startsWith("probe.css"));
  // A remedy: heavier than an exempt rule, in the fault ink, as EXEMPT prescribes.
  assert.deepEqual(run(".acx .sel.pd-sel.pd-sel.hx-sel[data-fault] > select { color: var(--u-fault) }"), []);
  assert.deepEqual(run(".u-set-models .stf .sel.pd-sel.pd-sel[data-fault] > select { color: var(--u-fault) }"), []);
  // The same weight in another ink, later: it ties and wins.
  assert.equal(run(".acx .sel.pd-sel.pd-sel[data-fault] > select { color: var(--text) }").length, 1);
  assert.equal(run(".acx .sel.pd-sel.pd-sel > select { color: var(--text) }").length, 1);
  // A lighter rule that loads earlier loses the tie; the same rule loading later wins it.
  assert.deepEqual(run(".x .sel.pd-sel.pd-sel > select { color: red }", unified - 1), []);
  assert.equal(run(".x .sel.pd-sel.pd-sel > select { color: red }").length, 1);
  // A same-select overrider with no `.pd-sel`: a wrapper class a <Select class> sets, or any ancestor.
  assert.equal(run(".a .b .c .us-wait > select:hover { color: red }").length, 1, "a wrapper class from Form.tsx's LChoice");
  assert.equal(run(".a .b .c .d select { color: red }").length, 1, "any ancestor");
  assert.deepEqual(run(".a .b .c .d .not-a-select-wrapper > select { color: red }"), [], "a parent no Select's span can be");
  assert.deepEqual(run(".a .b .c i + select { color: red }"), [], "the select has no sibling before it");
  // A nested rule weighs with its parent: (0,1,0) + (0,3,1) ties.
  assert.equal(run(".u-page { .sel.pd-sel.pd-sel > select { color: red } }").length, 1);
  assert.equal(run(".u-page { & .sel.pd-sel.pd-sel > select { color: red } }").length, 1);
  assert.equal(run("@media (pointer: coarse) { .u-page { > .sel.pd-sel.pd-sel > select { color: red } } }").length, 1);
  // !important wins at any weight; -webkit-text-fill-color paints over color at any weight.
  assert.equal(run(".x select { color: red !important }", 0).length, 1);
  assert.equal(run(".x select { -webkit-text-fill-color: red }", 0).length, 1);
  // A scoped rule wins a tie by proximity, even loading earlier; a lighter scoped one still loses.
  assert.equal(run("@scope (.bd) { .y .sel.pd-sel.pd-sel > select { color: red } }", 0).length, 1);
  assert.deepEqual(run("@scope (.bd) { .sel select { color: red } }", 0), []);
  // A layered rule loses to the unlayered fault rule, unless !important.
  assert.deepEqual(run("@layer base { .a .b .c .sel.pd-sel > select { color: red } }"), []);
  assert.equal(run("@layer base { .sel > select { color: red !important } }").length, 1);
});

test("the exempt selects never pass fault, wherever they are drawn", () => {
  const { sites, bad } = exemptFaults(TSX);
  assert.ok(SELECTS.takers.has("SelectIn") && SELECTS.takers.has("LChoice"), `the components that hand fault on to a Select are found (${[...SELECTS.takers]})`);
  assert.ok(SELECTS.spanClasses.has("hx-sel") && SELECTS.spanClasses.has("asel") && SELECTS.spanClasses.has("us-wait"), "a <Select class>'s words are read");
  assert.ok(sites.some((s) => s.file === "runs/Runs.tsx"), "Runs.tsx's picker, which waits on a fault, is read");
  assert.deepEqual(bad, [], `if this select can wait on a fault, raise its fault rule too:\n${bad.join("\n")}`);
});

test("a fault passed at an exempt select is caught: Harnesses.tsx, Auth.tsx, Inbox history, LChoice, one hop down", () => {
  const caught = (edits) => {
    const tsx = new Map(TSX);
    for (const [f, edit] of Object.entries(edits)) tsx.set(f, edit(tsx.get(f) ?? ""));
    return exemptFaults(tsx).bad;
  };
  const onTag = (name, cls) => (src) => {
    const t = tagsOf(src, name).find((t) => !cls || attrsOf(t.text).get("class") === `"${cls}"`);
    assert.ok(t, `a <${name}${cls ? ` class="${cls}"` : ""}> to edit`);
    return src.slice(0, t.at) + `<${name} fault={true}` + src.slice(t.at + name.length + 1);
  };
  const add = (jsx) => (src) => src + `\nexport function Probe() {\n  return ${jsx};\n}\n`;
  assert.ok(caught({ "settings/Auth.tsx": onTag("Select", "hx-sel") }).some((b) => b.startsWith("settings/Auth.tsx")), "Auth.tsx's hx-sel");
  assert.ok(caught({ "asks/InboxHistory.tsx": onTag("Select") }).some((b) => b.includes('"ih-sel"')), "Inbox history's ih-sel");
  assert.ok(caught({ "settings/Auth.tsx": onTag("SelectIn") }).length, "a SelectIn");
  assert.ok(caught({ "settings/PillRouter.tsx": add(`<div class="u-set-models"><div class="stf"><Select value="" options={[]} fault onChange={() => {}} /></div></div>`) }).length, "a direct <Select fault> in .u-set-models .stf");
  assert.ok(caught({ "settings/Harnesses.tsx": add(`<LChoice name="x" value="" options={[]} fault={true} onChange={() => {}} />`) }).length, "an LChoice in a .u-set-models file");
  // One hop: a component drawn in a .u-set-models file whose own Select waits on a fault.
  assert.ok(
    caught({
      "settings/ProbePick.tsx": () => `export function ProbePick() {\n  return <Select value="" options={[]} fault={true} onChange={() => {}} />;\n}\n`,
      "settings/Auth.tsx": add(`<ProbePick />`),
    }).some((b) => b.includes("ProbePick, which a .u-set-models file draws")),
    "a component one hop down",
  );
  // A new forwarder, `fault={props.fault}`, is followed to its call site.
  assert.ok(
    caught({
      "settings/ProbeFwd.tsx": () => `export function ProbeFwd(props) {\n  return <Select value="" options={[]} fault={props.fault} onChange={() => {}} />;\n}\n`,
      "settings/Harnesses.tsx": add(`<ProbeFwd fault={true} />`),
    }).some((b) => b.includes("<ProbeFwd>")),
    "a new component that hands fault on",
  );
  // A forwarder that sets an exempt class itself: its caller's tag does not say the class, and is caught by it all the
  // same, one forwarder down or two, whichever comes first in the source.
  for (const cls of ["hx-sel", "ih-sel"]) {
    const inner = `export function ProbeInner(props) {\n  return <Select class="${cls}" value="" options={[]} fault={props.fault} onChange={() => {}} />;\n}\n`;
    const outer = `export function ProbeOuter(props) {\n  return <ProbeInner fault={props.fault} />;\n}\n`;
    const wrap = (src) => ({ "probe/Wrap.tsx": () => src });
    const call = (name) => ({ "probe/Call.tsx": add(`<${name} fault={true} />`) });
    const says = (name) => (b) => b.startsWith("probe/Call.tsx") && b.includes(`<${name}> gives class "${cls}"`);
    assert.ok(caught({ ...wrap(inner), ...call("ProbeInner") }).some(says("ProbeInner")), `a component that sets ${cls} and hands fault on`);
    const arrow = `function before() {}\nexport const ProbeInner = (props: { fault?: boolean }) => (\n  <Select class="${cls}" value="" options={[]} fault={props.fault} onChange={() => {}} />\n);\n`;
    assert.ok(caught({ ...wrap(arrow), ...call("ProbeInner") }).some(says("ProbeInner")), `the same, written as an arrow`);
    for (const src of [inner + outer, outer + inner]) assert.ok(caught({ ...wrap(src), ...call("ProbeOuter") }).some(says("ProbeOuter")), `${cls} set two components down`);
    // Set and handed on, but no caller passes a fault: nothing is buried.
    assert.deepEqual(caught({ ...wrap(inner + outer), "probe/Call.tsx": add(`<ProbeOuter />`) }), [], `${cls} with no fault passed`);
    // The class on another Select the component draws, one that takes no fault, is not the forwarded one's.
    const beside = `export function ProbeBeside(props) {\n  return <><Select class="${cls}" value="" options={[]} onChange={() => {}} /><Select value="" options={[]} fault={props.fault} onChange={() => {}} /></>;\n}\n`;
    assert.deepEqual(caught({ ...wrap(beside), ...call("ProbeBeside") }), [], `${cls} on a Select beside the forwarded one`);
  }
  // Outside every exempt rule's reach, a fault is the point: none is caught.
  assert.deepEqual(caught({ "settings/ProbeElsewhere.tsx": () => `export function ProbeElsewhere() {\n  return <LChoice name="x" value="" options={[]} fault onChange={() => {}} />;\n}\n` }), []);
});
