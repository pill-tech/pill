// WayBench's anti-overfit lint: benchmark text must never leak into what the
// agent is told. It fails when a distinctive word n-gram (6 words by default)
// from a Track B or C scenario's member text, title or request (what the
// extractor is told was asked for) appears in what the agent is
// told: Pill's system prompt (`pill/crates/hub/src/prompt.rs`), its tool
// docs (`hub/src/tools.rs`, and the command and read descriptions agents
// read in `proto/src/command.rs`, the modules it declares
// (`proto/src/command/`) and `proto/src/reads.rs`), the View
// guide (`hub/src/sidebar_pages.rs`), the wiki's own prompts and
// guidance (`proto/src/wiki.rs`, `record/src/reduce/wiki.rs`,
// `hub/src/wiki.rs`) and every shipped workflow guide
// (`hub/src/workflow_guides/`), where a hill-climb could otherwise
// "pass" a scenario by quoting it. Rust string escapes (`\n`, `\t`, `\"`)
// are undone first, so words either side of one never glue together.
//
// Distinctive means it carries content of its own: at least `minContent`
// (3) of its words are neither common English nor Pill product terms, so
// ordinary phrasing ("you can set it up for") and product vocabulary never
// trip it. Private held-out files (way/heldout/*.private.mjs) are scanned
// too, when present, and so are the Foundations F5 suite's (`--suite f5`)
// and WikiBench's seeded ones (page titles, bodies, decisions, outcomes,
// commits: wiki/scenarios.mjs `scenarioTexts`).
//
//   node pill/bench/way/overfit-lint.mjs [--n 6] [--target <file>]...
//
// Exits 0 when clean, 1 on any hit (listed with the scenario, the n-gram, and
// the file and line it was found at), 2 when a target is missing or a guide
// source's test-only items cannot be told from what ships.

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createRegistry, loadFoundationsScenarios, loadScenarios } from "./runner.mjs";
import { loadHeldout } from "./graders/heldout.mjs";
import { scenarioTexts as wikiScenarioTexts } from "../wiki/scenarios.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const REPO = join(here, "..", "..", "..");

/** The workflow guides' sources: `workflow_guides/mod.rs`, `packs.rs` and every pack, by name; none where the checkout holds no Rust. */
export function workflowGuideTargets(dir = join(REPO, "pill", "crates", "hub", "src", "workflow_guides")) {
  const packs = join(dir, "packs");
  if (!existsSync(packs)) return [];
  return [join(dir, "mod.rs"), join(dir, "packs.rs"), ...readdirSync(packs).filter((f) => f.endsWith(".rs")).sort().map((f) => join(packs, f))];
}

/**
 * The files of the modules a `pill-proto` source (`command`, `rows`) declares
 * (`mod name;`, its `#[cfg(test)]` ones left out), sorted by name: its types
 * and the docs agents read on them. A module declared with no file is named
 * all the same, so the lint fails on it; none where the checkout holds no Rust.
 */
export function protoDomainFiles(root, dir = join(REPO, "pill", "crates", "proto", "src")) {
  const source = join(dir, `${root}.rs`);
  if (!existsSync(source)) return [];
  const lines = readFileSync(source, "utf8").split("\n");
  const names = lines.flatMap((line, i) => (lines[i - 1] === "#[cfg(test)]" ? [] : (/^(?:pub )?mod (\w+);$/.exec(line)?.[1] ?? [])));
  return names.sort().map((name) => join(dir, root, `${name}.rs`));
}

/** What the agent is told: the system prompt, the tool, command and read docs, the View guide, the wiki's review prompts and guidance, and the workflow guides. */
export const DEFAULT_TARGETS = [
  join(REPO, "pill", "crates", "hub", "src", "prompt.rs"),
  join(REPO, "pill", "crates", "hub", "src", "tools.rs"),
  join(REPO, "pill", "crates", "proto", "src", "command.rs"),
  ...protoDomainFiles("command"),
  join(REPO, "pill", "crates", "proto", "src", "reads.rs"),
  join(REPO, "pill", "crates", "hub", "src", "sidebar_pages.rs"),
  join(REPO, "pill", "crates", "proto", "src", "wiki.rs"),
  join(REPO, "pill", "crates", "record", "src", "reduce", "wiki.rs"),
  join(REPO, "pill", "crates", "hub", "src", "wiki.rs"),
  ...workflowGuideTargets(),
];

/** A Rust source's string escapes undone (`\n`, `\t`, `\r` to spaces, `\"` and `\'` to quotes), so escaped line breaks never glue two words into one. */
export function unescapeRust(text) {
  return String(text ?? "").replace(/\\[ntr]/g, " ").replace(/\\(["'\\])/g, "$1");
}

/**
 * Rust source with the insides of its strings, characters and comments
 * blanked (same length, same lines), so what is left is code alone: a
 * bracket, a `;` or an attribute seen in it is one. Throws on a string or
 * comment that never ends.
 */
export function rustCode(text) {
  const src = String(text ?? "");
  // One token whose inside is no code: a comment (a block one nests: below), a raw string, a string, a character. A lifetime is none.
  const token = /\/\/[^\n]*|\/\*|\b(?:b|c)?r(#*)"|"|'(?:\\(?:u\{[^}\n]*\}|x[0-9a-fA-F]{2}|[^\n])|[^\\'\n])'/gu;
  const blank = (s) => s.replace(/[^\n]/g, " ");
  let out = "";
  let at = 0;
  for (let m; (m = token.exec(src)); ) {
    let end = token.lastIndex;
    if (m[0] === "/*") {
      const edge = /\/\*|\*\//g;
      edge.lastIndex = end;
      for (let depth = 1; depth; end = edge.lastIndex) {
        const e = edge.exec(src);
        if (!e) throw new Error(`a comment opened at line ${src.slice(0, m.index).split("\n").length} never ends`);
        depth += e[0] === "/*" ? 1 : -1;
      }
    } else if (!m[0].startsWith("//") && m[0].endsWith('"')) {
      const close = m[1] === undefined ? /(?:[^"\\]|\\[\s\S])*"/y : new RegExp(`[\\s\\S]*?"${m[1]}`, "y");
      close.lastIndex = end;
      if (!close.test(src)) throw new Error(`a string opened at line ${src.slice(0, m.index).split("\n").length} never ends`);
      end = close.lastIndex;
    }
    out += src.slice(at, m.index) + blank(src.slice(m.index, end));
    at = token.lastIndex = end;
  }
  return out + src.slice(at);
}

const CLOSES = { ")": "(", "]": "[", "}": "{" };
/** An item that ends at its `;`, whatever braces its value holds (a `const fn` ends at its body). */
const ENDS_AT_SEMICOLON = /^(?:pub(?:\([^)]*\))?\s+)?(?:use|static|type|const(?!\s+(?:async\s+|unsafe\s+|extern\s+)*fn\b))\b/;
/** The start of a top-level item as rustfmt writes it: at the line's start. */
const TOP_ITEM = /^(?:pub\b|const\b|static\b|fn\b|mod\b|use\b|type\b|struct\b|enum\b|union\b|trait\b|impl\b|unsafe\b|async\b|extern\b|macro_rules!|#!?\[)/m;

/** Where the item starting at `from` in `code` (rustCode) ends, and where its own words begin (past its attributes). */
function itemEnd(code, from) {
  const open = [];
  let start = from;
  let semicolon = null;
  for (let i = from; i < code.length; i++) {
    const c = code[i];
    if (semicolon === null) {
      if (/\s/.test(c)) continue;
      if (c === "#" && !open.length) {
        // An attribute: past its brackets.
        let depth = 0;
        for (i = code.indexOf("[", i); i >= 0 && i < code.length; i++) if (code[i] === "[") depth++; else if (code[i] === "]" && --depth === 0) break;
        if (i < 0) break;
        continue;
      }
      start = i;
      semicolon = ENDS_AT_SEMICOLON.test(code.slice(i, i + 200));
    }
    if ("([{".includes(c)) open.push(c);
    else if (CLOSES[c]) {
      if (open.pop() !== CLOSES[c]) throw new Error("its brackets do not match");
      if (c === "}" && !open.length && !semicolon) return { start, end: i + 1 };
    } else if (c === ";" && !open.length) return { start, end: i + 1 };
  }
  throw new Error("it never ends");
}

/**
 * A workflow guide source with its test-only items blanked (each top-level
 * `#[cfg(test)]` item, whole; lines kept, so a hit's line is still right): a
 * pack's table of turns its tests weigh ships nowhere, so no agent is told
 * it. Anything it does not take for one stays, and is scanned. It fails
 * closed: it throws, never answers less than what ships, where an item's end
 * cannot be told, where what it would blank holds another top-level item,
 * or a guide outside a test module.
 */
export function shippedRust(text) {
  const src = String(text ?? "");
  const code = rustCode(src);
  const attr = /^#\[cfg\(test\)\]/gm;
  let out = "";
  let at = 0;
  for (let m; (m = attr.exec(code)); ) {
    const refuse = (why) => new Error(`the test-only item at line ${src.slice(0, m.index).split("\n").length} was not left out: ${why}`);
    let item;
    try {
      item = itemEnd(code, m.index);
    } catch (e) {
      throw refuse(e.message);
    }
    const body = code.slice(item.start, item.end);
    if (TOP_ITEM.test(body.slice(body.indexOf("\n") + 1 || body.length))) throw refuse("another top-level item is inside it");
    if (!/^(?:pub(?:\([^)]*\))?\s+)?mod\b/.test(body) && /(?<!->\s*)\bWorkflowGuide\s*\{/.test(body)) throw refuse("it holds a workflow guide, outside a test module");
    out += src.slice(at, m.index) + src.slice(m.index, item.end).replace(/[^\n]/g, "");
    at = attr.lastIndex = item.end;
  }
  return out + src.slice(at);
}

/** A target's text as the agent is told it: a Rust source unescaped, a workflow guide's without its test-only items. */
function toldText({ path, text }) {
  if (!/\.rs$/.test(String(path))) return text;
  if (!isGuideSource(path)) return unescapeRust(text);
  try {
    return unescapeRust(shippedRust(text));
  } catch (e) {
    throw new Error(`${path}: ${e.message}`, { cause: e });
  }
}

const isGuideSource = (path) => /workflow_guides[\\/].*\.rs$/.test(String(path));

export const DEFAULT_N = 6;
export const DEFAULT_MIN_CONTENT = 3;

/** Common English words: an n-gram of these alone says nothing distinctive. */
export const STOPWORDS = new Set(
  `a about above after again against all also am an and any are as at be because been before being below between both but by can could did do does doing done down during each else even ever every few for from further get gets got had has have having he her here hers him his how i if in into is it its itself just let like make makes made many may me might more most much must my need needs no nor not now of off on once one only or other our ours out over own please put quite rather really right same say says see seem she should so some such than that the their theirs them then there these they thing things this those through to too under until up upon us use used very want wants was way we well were what when where whether which while who whom whose why will with within without would yes yet you your yours yourself
  able again ago almost already always another anyone anything around away back best better big can't come could day days don't done easy end enough first give go going good great hand help here keep kind know last later least less little long look lot lots maybe mean new next nice nothing number often old once open own part people place point quick quickly ready real same set show side small soon start still sure take tell than thank thanks time today together try two up week while work works year years`.split(/\s+/).filter(Boolean),
);

/** Pill's own vocabulary: shared on purpose between scenarios and the prompt. */
export const PRODUCT_TERMS = new Set(
  `pill task tasks outcome outcomes project projects inbox ask asks notice notices deliverable deliverables wiki doc docs view views sidebar routine routines integration integrations hive thread threads board role roles seat seats member members owner agent agents tool tools tracked track tracking offer offers decision decisions record dashboard page pages reply replies chat`.split(/\s+/),
);

/** A text's words, lowercased, each with the line it starts on. */
export function tokenize(text) {
  const out = [];
  const lines = String(text ?? "").split("\n");
  lines.forEach((line, i) => {
    for (const m of line.toLowerCase().matchAll(/[a-z0-9]+(?:'[a-z]+)?/g)) out.push({ w: m[0].replace(/'/g, ""), line: i + 1 });
  });
  return out;
}

/** Whether an n-gram (a list of words) is distinctive: at least `minContent` content words. */
export function distinctive(words, { minContent = DEFAULT_MIN_CONTENT } = {}) {
  return words.filter((w) => !STOPWORDS.has(w) && !PRODUCT_TERMS.has(w) && !/^\d+$/.test(w)).length >= minContent;
}

/** Every distinctive n-gram of a text, as `"w1 w2 ... wn"`. */
export function ngrams(text, { n = DEFAULT_N, minContent = DEFAULT_MIN_CONTENT } = {}) {
  const ws = tokenize(text).map((t) => t.w);
  const out = new Set();
  for (let i = 0; i + n <= ws.length; i++) {
    const g = ws.slice(i, i + n);
    if (distinctive(g, { minContent })) out.add(g.join(" "));
  }
  return out;
}

/**
 * The lint, pure: `texts` `[{ id, text }]` (scenario texts), `targets`
 * `[{ path, text }]` (what the agent is told; a `.rs` target is unescaped first, a workflow guide's
 * without its test-only items, or refused where those cannot be told apart: `shippedRust`). Answers every hit:
 * `{ id, ngram, path, line }`.
 */
export function lintOverfit({ texts = [], targets = [], n = DEFAULT_N, minContent = DEFAULT_MIN_CONTENT } = {}) {
  targets = targets.map((t) => ({ ...t, text: toldText(t) }));
  const wanted = new Map();
  for (const { id, text } of texts) for (const g of ngrams(text, { n, minContent })) if (!wanted.has(g)) wanted.set(g, id);
  const hits = [];
  if (!wanted.size) return hits;
  for (const { path, text } of targets) {
    const toks = tokenize(text);
    const seen = new Set();
    for (let i = 0; i + n <= toks.length; i++) {
      const g = toks.slice(i, i + n).map((t) => t.w).join(" ");
      if (wanted.has(g) && !seen.has(g)) {
        seen.add(g);
        hits.push({ id: wanted.get(g), ngram: g, path, line: toks[i].line });
      }
    }
  }
  return hits;
}

/**
 * Every member text, title and request of the loaded Track B and C
 * scenarios (and private held-out ones), the Foundations F5 suite's among them (`foundations:
 * false` leaves those out; a `registry` given is scanned as it is), and
 * every text WikiBench seeds (`wiki: false` leaves those out), as
 * `[{ id, text }]`.
 */
export async function scenarioTexts({ registry = null, wiki = true, foundations = true } = {}) {
  const reg = registry ?? (await loadScenarios({ registry: createRegistry() }));
  if (!registry && foundations) await loadFoundationsScenarios({ registry: reg });
  if (!registry) await loadHeldout(reg);
  const out = [];
  for (const s of reg.all()) {
    if (s.track !== "B" && s.track !== "C") continue;
    const requests = [s.script?.request, ...(s.script?.sessions ?? []).flat().map((turn) => turn?.request)];
    const texts = [...(s.prompts ?? []), s.title, s.script?.title, ...requests];
    for (const text of new Set(texts.filter((t) => typeof t === "string" && t.trim()))) out.push({ id: s.id, text });
  }
  if (wiki) out.push(...wikiScenarioTexts());
  return out;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const args = process.argv.slice(2);
  const nAt = args.indexOf("--n");
  const n = nAt >= 0 ? Number(args[nAt + 1]) : DEFAULT_N;
  const extra = args.flatMap((a, i) => (a === "--target" ? [args[i + 1]] : []));
  const paths = extra.length ? extra : DEFAULT_TARGETS;
  const missing = paths.filter((p) => !existsSync(p));
  if (missing.length) {
    console.error(`overfit-lint: missing target(s): ${missing.join(", ")}`);
    process.exit(2);
  }
  const texts = await scenarioTexts();
  let hits;
  try {
    hits = lintOverfit({ texts, targets: paths.map((p) => ({ path: p, text: readFileSync(p, "utf8") })), n });
  } catch (e) {
    console.error(`overfit-lint: ${e.message}`);
    process.exit(2);
  }
  const where = (p) => relative(process.cwd(), p) || p;
  if (hits.length) {
    for (const h of hits) console.error(`${where(h.path)}:${h.line}: "${h.ngram}" is benchmark text (${h.id})`);
    console.error(`overfit-lint: ${hits.length} benchmark n-gram(s) found in what the agent is told`);
    process.exit(1);
  }
  console.log(`overfit-lint: clean (${texts.length} scenario texts, ${paths.length} target(s), ${n}-grams)`);
}
