// HC-1C, the stylesheet diet and the boot chunk, read from the files themselves.
//
// The five large sheets (the boards' screens.css, board9c.css, ask.css, board9a.css and the app's app.css) once held
// whole boards the app no longer draws (9b's Runs and 10f's Files, each held to a screen root no element carries) and
// rules for classes long gone: ~390 KB the browser matched on every style recalculation. Every selector left can match:
// none asks for a class that nothing in the app names. A thread's turns are contained. The screens off the first
// screen's path load as chunks of their own.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { outsideForced } from "./forced-colors-pixels.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = join(APP, "src");
const SHEETS = ["screens.css", "board9c.css", "ask.css", "board9a.css", "app.css"];
const sheet = (name) => readFileSync(join(SRC, "design", name), "utf8");

/** Every file under `dir` the app's code, markup or data may name a class in (CSS aside, tests aside). */
function names(dir, out = []) {
  for (const n of readdirSync(dir)) {
    if (n === "node_modules" || n === "dist" || n.startsWith(".")) continue;
    const p = join(dir, n);
    // The pal's engine and its vendored three.js draw on a canvas and set no class: their identifiers (`tp`, `pb`…)
    // are not class names.
    if (/[\\/]pillPal[\\/](vendor|[^\\/]+\.js$)/.test(p)) continue;
    if (statSync(p).isDirectory()) names(p, out);
    else if ([".ts", ".tsx", ".js", ".mjs", ".jsx", ".html", ".svg", ".json", ".md"].includes(extname(n)) && !/\.test\.m?[jt]s$/.test(n)) out.push(readFileSync(p, "utf8"));
  }
  return out;
}
const corpus = [...names(SRC), ...names(join(APP, "public")), ...names(join(APP, "../sync/src")), readFileSync(join(APP, "index.html"), "utf8")].join("\n");
const tokens = new Set(corpus.match(/[A-Za-z0-9_-]+/g));
// A class built from a prefix (`ic-${kind}`, "st-" + state) or ending in a suffix (`${name}-on`): any class with it is
// taken as named.
const prefixes = new Set([...corpus.matchAll(/([A-Za-z_][A-Za-z0-9_-]*-)\$\{/g), ...corpus.matchAll(/["'`]([A-Za-z_][A-Za-z0-9_-]*-)["'`]\s*\+/g)].map((m) => m[1]));
const suffixes = new Set([...corpus.matchAll(/\}(-[A-Za-z0-9_-]*[A-Za-z0-9_])/g), ...corpus.matchAll(/\+\s*["'`](-[A-Za-z0-9_-]*[A-Za-z0-9_])["'`]/g)].map((m) => m[1]));
const named = (c) => c.includes("\\") || tokens.has(c) || [...prefixes].some((p) => p.length >= 2 && c.length > p.length && c.startsWith(p)) || [...suffixes].some((s) => s.length >= 3 && c.length > s.length && c.endsWith(s));

/** A selector list's parts, split on the commas outside brackets and strings. */
function split(s) {
  const out = [];
  let d = 0, cur = "", q = null;
  for (let k = 0; k < s.length; k++) {
    const c = s[k];
    if (q) { cur += c; if (c === "\\") cur += s[++k] ?? ""; else if (c === q) q = null; continue; }
    if (c === '"' || c === "'") { q = c; cur += c; continue; }
    if (c === "\\") { cur += c + (s[++k] ?? ""); continue; }
    if (c === "(" || c === "[") d++;
    if (c === ")" || c === "]") d--;
    if (c === "," && d === 0) { out.push(cur); cur = ""; continue; }
    cur += c;
  }
  out.push(cur);
  return out.map((x) => x.trim()).filter(Boolean);
}

/** The class a selector requires that nothing names, if any: outside `:not()` and other functions, or in an `:is()`,
 *  `:where()` or `:has()` whose every alternative requires one. Such a selector never matches. */
function unmatched(sel) {
  let k = 0;
  while (k < sel.length) {
    const c = sel[k];
    if (c === "\\") { k += 2; continue; }
    if (c === "[") { let d = 1; k++; while (k < sel.length && d) { if (sel[k] === "[") d++; else if (sel[k] === "]") d--; k++; } continue; }
    if (c === ".") {
      const m = sel.slice(k + 1).match(/^(?:[A-Za-z0-9_-]|\\.)+/);
      if (m) { if (!named(m[0])) return m[0]; k += 1 + m[0].length; continue; }
    }
    if (c === ":") {
      const m = sel.slice(k).match(/^::?([A-Za-z-]+)\(/);
      if (m) {
        let d = 1, j = k + m[0].length;
        const from = j;
        while (j < sel.length && d) { if (sel[j] === "\\") { j += 2; continue; } if (sel[j] === "(") d++; else if (sel[j] === ")") d--; j++; }
        if (["is", "where", "has"].includes(m[1].toLowerCase())) {
          const alts = split(sel.slice(from, j - 1)).map(unmatched);
          if (alts.length && alts.every(Boolean)) return alts[0];
        }
        k = j;
        continue;
      }
    }
    k++;
  }
  return null;
}

// The app's frame (.bd > .scr.pd.app.r27, a phone's .phn, the gate's .gate) stands outside every screen root, so a
// selector held to one (`:where(.s10h) .x`, `.x:where(.s10h)`, a card in a thread `:where(.th .ask) .x`; tools/boards.py
// `hold`) whose subject is a frame never matches: the boards' own frame rules, copied in with each screen.
const FRAME = /^\.(scr|pd|app|r27|phn|bd|gate|isg)$/;
const HELD = /:where\((\.s10[a-z]|\.th \.ask)\) ?/;
function frameHeld(sel) {
  if (!HELD.test(sel)) return null;
  const body = sel.replace(HELD, "");
  let d = 0, cut = 0;
  for (let k = 0; k < body.length; k++) { const c = body[k]; if (c === "(" || c === "[") d++; else if (c === ")" || c === "]") d--; else if (!d && /[\s>+~]/.test(c)) cut = k + 1; }
  let dd = 0, top = "";
  for (const c of body.slice(cut)) { if (c === "(" || c === "[") dd++; if (!dd) top += c; if (c === ")" || c === "]") dd--; }
  return (top.match(/\.[\w-]+/g) ?? []).find((c) => FRAME.test(c)) ?? null;
}

/** Every style rule's selector list in a sheet (comments and strings skipped; at-rules' bodies walked, their preludes not). */
function preludes(css) {
  const out = [];
  const body = css.replace(/\/\*[\s\S]*?\*\//g, (m) => " ".repeat(m.length));
  let start = 0;
  const stack = [];
  for (let i = 0; i < body.length; i++) {
    const c = body[i];
    if (c === '"' || c === "'") { i++; while (i < body.length && body[i] !== c) { if (body[i] === "\\") i++; i++; } continue; }
    if (c === "{") {
      const pre = body.slice(start, i).trim();
      const rule = !pre.startsWith("@") && !stack.includes("rule");
      if (rule) out.push(pre);
      stack.push(pre.startsWith("@") ? "at" : "rule");
      start = i + 1;
    } else if (c === "}") { stack.pop(); start = i + 1; }
    else if (c === ";") start = i + 1;
  }
  return out;
}

test("the boards no longer drawn are gone: no rule held to 9b's or 10f's screen root, which no element carries", () => {
  for (const root of ["s9b", "s10f"]) assert.ok(!named(root), `.${root} is named in the app again: then its board's rules are live`);
  for (const name of SHEETS) {
    const css = sheet(name).replace(/\/\*[\s\S]*?\*\//g, "");
    assert.doesNotMatch(css, /\.s(9b|10f)(?![\w-])/, `${name} holds a rule for a screen the app never draws`);
  }
  // The screens still drawn by their own board keep theirs.
  for (const root of ["s10h", "s10e", "s10g"]) assert.ok(named(root) && sheet("screens.css").includes(`:where(.${root}) .`), root);
  // Each held rule says where its root stands (boards-scope.test.mjs): longer than one `:where(R, R *)`, far cheaper to match.
  assert.ok(sheet("screens.css").length < 210_000 && sheet("screens.css").length > 120_000, `screens.css is ${sheet("screens.css").length} bytes`);
});

test("every selector in the five large sheets can match: none requires a class nothing in the app names", () => {
  const dead = [];
  let selectors = 0;
  for (const name of SHEETS) {
    for (const pre of preludes(sheet(name))) {
      for (const sel of split(pre)) {
        selectors++;
        const c = unmatched(sel);
        if (c) dead.push(`${name}: .${c} in ${sel.slice(0, 120)}`);
        const f = frameHeld(sel);
        if (f) dead.push(`${name}: the frame ${f} held to a screen root in ${sel.slice(0, 120)}`);
      }
    }
  }
  assert.ok(selectors > 4000, `the scan reads the sheets: ${selectors} selectors`);
  assert.deepEqual(dead.slice(0, 40), [], `${dead.length} selectors that can never match: delete their rules (or the selector from its list)`);
});

test("the scan itself: a selector is dead only for a class required outside :not(), or one every alternative requires", () => {
  assert.equal(unmatched(".th .msgs > [data-k]"), null);
  assert.equal(unmatched(".th .zz-never-named-zz"), "zz-never-named-zz");
  assert.equal(unmatched(".th:not(.zz-never-named-zz)"), null, "a class the selector refuses is no requirement");
  assert.equal(unmatched(".comp:where(.s9b, .s9b *)"), "s9b");
  assert.equal(unmatched(".comp:is(.th, .zz-never-named-zz)"), null, "one live alternative keeps it");
  assert.equal(unmatched(".ilb:has(.zz-never-named-zz)>.tip"), "zz-never-named-zz");
  assert.deepEqual(split(".a:is(.b,.c), .d[data-x='1,2']"), [".a:is(.b,.c)", ".d[data-x='1,2']"]);
  assert.equal(frameHeld(".scr:has(.pgh):where(.s10h)"), ".scr", "the frame as subject, held to a screen");
  assert.equal(frameHeld(":where(.th .ask) .pd[data-mode=\"paper\"]"), ".pd");
  assert.equal(frameHeld(".scr :where(.s10h) *"), null, "the frame as an ancestor is fine");
  assert.equal(frameHeld(".phn :where(.s10e) .sft"), null);
  assert.equal(frameHeld(".phn .sft:where(.s10e)"), null);
  assert.equal(frameHeld(".scr:has(.pgh)"), null, "unheld (9c's own) rules are the frame's");
});

test("a thread's turns are contained, and let go while they hold what covers the window", () => {
  const css = sheet("app.css");
  assert.match(css, /\n\.th \.msgs>\[data-k\]\{contain:layout style\}/);
  assert.match(css, /\n\.th \.msgs>\[data-k\]\[data-whole\]\[data-whole\]\{contain:none\}/);
  const surface = readFileSync(join(SRC, "deliverables/DeliverableSurface.tsx"), "utf8");
  assert.match(surface, /\(\) => \(props\.placement === "mobile" \? sectionEl\(\) : null\),\s*\(el\) => \{\s*const turn = el\?\.closest\("\.msgs>\[data-k\]"\);\s*if \(!turn\) return;\s*turn\.setAttribute\("data-whole", ""\);\s*return \(\) => turn\.removeAttribute\("data-whole"\);/, "the phone's sheet says it on its turn, and takes it back");
  assert.doesNotMatch(css, /\.msgs>\[data-k\]\{[^}]*content-visibility/, "no content-visibility: the virtual list measures every drawn turn");
  // What it lets go for is what the app draws fixed over the window from inside a reply. A view's full screen is not
  // one: it goes through a portal, out of the turn, so no turn has to let go of anything for it.
  const view = readFileSync(join(SRC, "viz/HtmlView.tsx"), "utf8");
  assert.match(view, /<Portal mount=\{overMount\(\)\}>[\s\S]*?\{view\(true\)\}/, "full screen is drawn through a portal");
  assert.doesNotMatch(css, /\.msgs>\[data-k\]:has\([^)]*\.vhv/, "no rule waits for a full screen that is never in a turn");
});

test("nothing drawn over the whole window is mounted in a turn, and no `:has()` is asked of the turns themselves", () => {
  // A turn is a containing block (`contain: layout style`): what fills the window is drawn beside the thread or in the
  // app's overlay (`openBeside`, DeliverableOverlay), and a file in a turn is only ever its card's crop.
  const card = readFileSync(join(SRC, "thread/DeliverableCard.tsx"), "utf8");
  const placed = [...card.matchAll(/placement=(\S+)/g)].map((m) => m[1]);
  assert.deepEqual(placed, ['"inline"'], "a card in a turn draws its file inline alone");
  const css = sheets().map(([, c]) => c).join("\n");
  assert.ok(/\.th \.msgs>\[data-k\]\{contain:layout style\}/.test(css), "turns are contained");
  assert.doesNotMatch(css, /\.msgs>\[data-k\][^{,]*:has\(/, "a turn drawn or let go of is asked no `:has()` of its own");
});

/** Every sheet under src, its comments taken out, as `[file, css]`. */
function sheets(dir = SRC) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((d) => (d.isDirectory() ? sheets(join(dir, d.name)) : d.name.endsWith(".css") ? [[join(dir, d.name).slice(SRC.length + 1), readFileSync(join(dir, d.name), "utf8").replace(/\/\*[\s\S]*?\*\//g, "")]] : []));
}
/** Every rule of a sheet (its comments taken out), as its selector list and the blocks it stands in, outermost first. */
function placed(css) {
  const out = [];
  const inside = [];
  let from = 0, q = null;
  for (let k = 0; k < css.length; k++) {
    const c = css[k];
    if (c === "\\") k++;
    else if (q) q = c === q ? null : q;
    else if (c === '"' || c === "'") q = c;
    else if (c === "{") {
      const said = css.slice(from, k).trim();
      if (!said.startsWith("@")) out.push([said, [...inside]]);
      inside.push(said);
      from = k + 1;
    } else if (c === "}" || c === ";") {
      if (c === "}") inside.pop();
      from = k + 1;
    }
  }
  return out;
}
/** Splits at the characters `at` says, outside brackets. */
function outside(text, at) {
  const out = [];
  let cur = "";
  let depth = 0;
  for (const c of text) {
    if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    if (depth === 0 && at.test(c)) {
      out.push([cur, c]);
      cur = "";
    } else cur += c;
  }
  return [...out, [cur, ""]];
}
/** A selector's compounds, each with how it stands to the one before it (` `, `>`, `+`, `~`). */
function compounds(sel) {
  const out = [];
  let how = " ";
  for (const [c, sep] of outside(sel.trim(), /[\s>+~]/)) {
    if (c) {
      out.push([how, c]);
      how = " ";
    }
    if (/[>+~]/.test(sep)) how = sep;
  }
  return out;
}
/** A compound taken apart: its `own` text outside every `:is()` and `:where()`, that text with no bracket's contents
 *  (`names`), and each `:is()`'s or `:where()`'s alternatives (`lists`). */
function parted(c) {
  const lists = [];
  let own = "", names = "";
  for (let k = 0; k < c.length; ) {
    const fn = /^:(?:is|where)\(/i.exec(c.slice(k))?.[0];
    if (!fn && c[k] !== "(" && c[k] !== "[") { own += c[k]; names += c[k++]; continue; }
    const from = k + (fn?.length ?? 1);
    let j = from;
    for (let depth = 1; depth && j < c.length; j++) depth += "([".includes(c[j]) ? 1 : ")]".includes(c[j]) ? -1 : 0;
    if (fn) lists.push(split(c.slice(from, j - 1)));
    else own += c.slice(k, j);
    k = j;
  }
  return { own, names, lists };
}

test("no sheet has the whole page styled again as a screen reader's line is put on its body", () => {
  // Every composer puts its own there (`TriggerMenuStatus`, thread/Composer.tsx), so each thread opened does. A rule that
  // styles anything at all beside an `.sr`, however deep in an `:is()` or a `:not()` it says so, has Chrome style the whole
  // of what the line is put in: 1,800 elements, 30 ms of a switch (measured with bench/switch.mjs's threads). What stands
  // beside it is named instead.
  const wide = (sel) => /\.(?:u-)?sr(?![\w-])[^,{}]*[+~]\s*(?:\*|:(?!(?:is|where)\(\s*[.#[]))/.test(sel);
  for (const s of [".x>:is(.sr,.u-sr):first-child+*", ".x>.y:is(:first-child, :is(.sr, .u-sr):first-child + *)", ".x>:not(:first-child):where(:not(:is(.sr,.u-sr):first-child + *))", ".sr~:not(.y)"]) assert.ok(wide(s), s);
  for (const s of [".x>.sr:first-child+.y", ".x>:is(.sr,.u-sr):first-child + :is(.y,.z)", ".x>*+.sr", ".x:not(.sr)>.y+.z"]) assert.ok(!wide(s), s);
  assert.deepEqual(sheets().flatMap(([file, css]) => [...css.matchAll(/([^{};]+)\{/g)].filter(([, sel]) => !sel.trim().startsWith("@") && wide(sel)).map(([, sel]) => `${file}: ${sel.trim().slice(0, 140)}`)), []);
});

test("no sheet has every turn on the page styled again as one is drawn or let go of", () => {
  // Five ways a rule, wherever it is meant for, does that to every list on the page (what each costs was measured with the
  // thread's own rules and turns, one turn put in and taken out: waves/active #55513):
  // - Chrome: a sibling rule with no class, id or attribute on either side (`.dph>*+*`, `tr+tr>*`). It is kept as one
  //   that any added child may match, and what it styles as anything at all: all of the list. `>:where(:not(:first-child))`
  //   says the same, at the same weight, and is asked of the first child alone.
  // - Chrome: the thread's own pane asked what it holds with `:has()`. A new discussion's and Home's hold no turns: theirs may.
  // - WebKit: how far from the end a child is, asked of the thread's own children (thread/paneMarks.ts marks the last).
  //   Let be only where a pointer hovers, by where the rule stands and never by what it says: the same selector copied out
  //   of that block costs a phone and a tablet all of it.
  // - Chrome: the same where what is styled is a bare tag (`.x>span+span`, `.x>:focus-visible+span`): every such tag in the list.
  //   `li+li` and a table's cells were measured too, and cost next to nothing (waves/active #76454).
  // - Chrome: a `::highlight()` said of any element: each element drawn is given its own. It is held to the part it marks,
  //   and never to the thread, which costs more than said of any element. So the thread's own Find's two stay bare
  //   (thread/search/search.css): they alone cost little, and held to the thread, or put on while Find is open, more.
  const FINDS = new Set(["::highlight(pill-find)", "::highlight(pill-find-current)"]);
  const FROM_END = /:(?:nth-last-child|nth-last-of-type|last-of-type|only-of-type)\b/;
  const HOVERS = /^@media\s*\(any-hover:\s*hover\)$/;
  const fromEnd = (css) =>
    placed(css).flatMap(([list, inside]) =>
      HOVERS.test(inside.at(-1) ?? "") ? [] : split(list).filter((sel) => compounds(sel).some(([how, c], i, parts) => i > 0 && how === ">" && /\.msgs\b/.test(parts[i - 1][1]) && FROM_END.test(c))),
    );
  const LAST = ".msgs>.ag:not(:nth-last-child(1 of :not(.sr)))>.ag-tl";
  const HOVERED = `@media (any-hover:hover){\n  .x{color:red}\n  ${LAST}{top:100%}\n}`;
  assert.deepEqual(fromEnd(HOVERED), [], "where a pointer hovers");
  for (const [css, what] of [
    [`${HOVERED}\n${LAST}{top:100%}`, "copied word for word after the block"],
    [`${LAST}{top:100%}\n${HOVERED}`, "and before it"],
    [`${HOVERED}\n.x,${LAST}{top:100%}`, "in a list"],
    [`${HOVERED}\n@media (any-hover:none){${LAST}{top:100%}}`, "where nothing hovers"],
    [`${HOVERED}\n@media (pointer:coarse){${LAST}{top:100%}}`, "on a finger's screen"],
    [`.y::after{content:"@media (any-hover:hover){"}${LAST}{top:100%}`, "after a block only written in a string"],
  ])
    assert.deepEqual(fromEnd(css), [LAST], what);
  const without = (c) => c.replace(/:not\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)/g, "");
  // Held to a class, an id or an attribute: its own, or one in every alternative of an `:is()` or a `:where()`.
  const held = (c) => {
    const { own, lists } = parted(c);
    return /[.#[]/.test(without(own)) || lists.some((l) => l.every(held));
  };
  const asked = (c) => /^\.th(?![\w-])/.test(c) && /:has\(/.test(c) && !/\.(?:fresh|home-th)(?![\w-])/.test(without(c));
  for (const c of [".th:has(>.x)", ".th:not(.fresh):has(>.x)", ".th:not(.home-th,.fresh):not(:has(>.x))"]) assert.ok(asked(c), c);
  for (const c of [".th.fresh[data-calm]:has(>.sy-off:not([hidden]))", ".th.home-th:has(.x)", ".th:not(.fresh)", ".thh:has(.x)"]) assert.ok(!asked(c), c);
  const TAGS_FREE = /^(?:li|td|th)(?![\w-])/i;
  // What a compound styles with nothing to hold it: 2 anything at all, 1 any of a tag that costs, 0 neither. An `:is()`
  // or a `:where()` styles as much as its widest alternative.
  const reach = (c) => {
    if (held(c)) return 0;
    const { own, lists } = parted(compounds(c).at(-1)?.[1] ?? "");
    if (/^[a-z]/i.test(own)) return TAGS_FREE.test(own) ? 0 : 1;
    return Math.min(2, ...lists.map((l) => Math.max(...l.map(reach))));
  };
  const subject = (parts) => parts.at(-1)?.[1] ?? "";
  const taggedSibling = (sel) => {
    const parts = compounds(sel);
    return reach(subject(parts)) === 1 && parts.some(([how, c], i) => i > 0 && /[+~]/.test(how) && !held(parts[i - 1][1]) && !held(c));
  };
  const anySibling = (sel) => {
    const parts = compounds(sel);
    return reach(subject(parts)) === 2 && parts.some(([how], i) => i > 0 && /[+~]/.test(how) && !held(parts[i - 1][1]));
  };
  for (const s of [".x>span+span", ".x > span + span::before", ".x>:focus-visible+span", ".x>span~b", ".x h3+ul>span"]) assert.ok(taggedSibling(s), s);
  for (const s of [".x>span:is(span):where(:not(:first-child))", ".x>:where([type=checkbox]):focus-visible+span", ".x>li+li", ".x tbody th+td", ".x>span+.y", ".x>.y+span", ".x h3+ul>li:first-child"]) assert.ok(!taggedSibling(s), s);
  for (const s of [".x>span+:is(span,b)", ".x>span+:where(span,b)", ".x>span+:is(li,span)", ".x>span+:is(.a,span)", ".x>:is(.a,b)+span"]) assert.ok(taggedSibling(s), s);
  for (const s of [".x>li+:is(li,td)", ".x>li+:where(li,td)", ".x>span+:is(.a,.b)", ".x>:is(.a,.b)+span"]) assert.ok(!taggedSibling(s) && !anySibling(s), s);
  for (const s of [".x>*+*", "tr+tr>*", ".x>span+:is(li,:hover)", ".x>span+:where(.a,*)"]) assert.ok(anySibling(s), s);
  // The scope of a highlight: the parts known to be marked, and nothing else (no thread, pane or page). Every alternative
  // stands in one of them, and no other class or id is named; a new part is measured, then added here.
  const PARTS = new Set([".dlv", ".dlv-office-doc", ".dla-md-sheet", ".dla-pdf-page", ".rte"]);
  const marks = (c) => parted(c).names.match(/[.#][\w-]+/g) ?? [];
  const foreign = (sel) => compounds(sel).some(([, c]) => marks(c).some((n) => !PARTS.has(n)) || parted(c).lists.flat().some(foreign));
  const within = (sel) => {
    const parts = compounds(sel);
    // What stands before a `+` or a `~` is beside the element, not round it.
    return parts.some(([, c], i) => !/[+~]/.test(parts[i + 1]?.[0] ?? "") && (marks(c).some((n) => PARTS.has(n)) || parted(c).lists.some((l) => l.every(within))));
  };
  const wideHighlight = (sel) => {
    if (!sel.includes("::highlight(")) return false;
    if (FINDS.has(sel.trim())) return false;
    const scope = `${sel.slice(0, sel.indexOf("::highlight("))}*`;
    return foreign(scope) || !within(scope);
  };
  for (const s of ["::highlight(x)", "*::highlight(x)", ":root::highlight(x)", ".th ::highlight(x)", ".msgs ::highlight(x)", ":where(.th *)::highlight(x)", ":where(.th *)::highlight(pill-find)"]) assert.ok(wideHighlight(s), s);
  for (const s of [":where(.dlv *)::highlight(x)", ".dla-pdf-page ::highlight(x)", ":where(.rte,.rte *)::highlight(x)", "::highlight(pill-find)", ".th ::selection"]) assert.ok(!wideHighlight(s), s);
  for (const s of ['html[data-mode="paper"] ::highlight(x)', ".pane ::highlight(x)", ":where(.dlv, .pane *)::highlight(x)", ".th .dlv ::highlight(x)", ".dlv-bar ::highlight(x)", ".dlv+::highlight(x)", "html:has(.dlv) ::highlight(x)", ":not(.dlv)::highlight(x)"]) assert.ok(wideHighlight(s), s);
  for (const s of ['html[data-mode="paper"] :where(.dlv *)::highlight(x)', ":where(.dlv-office-doc *)::highlight(x)", ":where(.dla-md-sheet *)::highlight(x)", ".rte::highlight(x)"]) assert.ok(!wideHighlight(s), s);
  // What a sheet says under Windows' High Contrast alone (no-focus-outline.css) costs nothing anywhere else.
  const bad = [];
  for (const [file, css] of sheets()) {
    const calm = outsideForced(css);
    for (const sel of fromEnd(css)) bad.push(`${file}: from the end, of a turn: ${sel.slice(0, 140)}`);
    for (const [, list] of css.matchAll(/([^{};]+)\{/g)) {
      if (list.trim().startsWith("@")) continue;
      for (const sel of split(list)) {
        const parts = compounds(sel);
        if (taggedSibling(sel) && calm.includes(sel.trim())) bad.push(`${file}: any child, any of a tag: ${sel.trim().slice(0, 140)}`);
        if (wideHighlight(sel)) bad.push(`${file}: a highlight of every element: ${sel.trim().slice(0, 140)}`);
        for (const [, c] of parts) if (asked(c)) bad.push(`${file}: asked of the pane: ${sel.trim().slice(0, 140)}`);
        if (anySibling(sel)) bad.push(`${file}: any child, anything: ${sel.trim().slice(0, 140)}`);
      }
    }
  }
  assert.deepEqual(bad, []);
});

test("the screens off the first screen's path are chunks of their own, preloaded once the app is idle", () => {
  const app = readFileSync(join(SRC, "App.tsx"), "utf8");
  const LAZY = { NeedsYou: "asks/NeedsYou", AskPanes: "asks/AskPanes", Outcome: "outcome/Outcome", Board: "board/Board", Usage: "usage/Usage", Assistant: "assistant/Assistant", Files: "files/Files", Queue: "queue/Queue", AgentDiscussions: "agents/AgentDiscussions", ChannelChat: "chat/ChannelChat" };
  for (const [name, path] of Object.entries(LAZY)) {
    assert.match(app, new RegExp(`const ${name} = later\\(\\(\\) => import\\("\\./${path}"\\), "${name}"\\);`), name);
    assert.doesNotMatch(app, new RegExp(`^import [^;]*from "\\./${path}";`, "m"), `${name} is not imported at the top as well`);
  }
  assert.match(app, /const LATER = \[[^\]]*\];/);
  for (const name of Object.keys(LAZY)) assert.match(app.match(/const LATER = \[([^\]]*)\]/)[1], new RegExp(`\\b${name}\\b`), `${name} preloaded`);
  // No boundary round the main pane: nothing async between a screen and its rows, a loaded screen drawn at once and
  // the empty pane standing in only while its chunk comes.
  const later = readFileSync(join(SRC, "kit/later.tsx"), "utf8");
  for (const src of [app, later]) assert.doesNotMatch(src.replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\//g, ""), /<Loading\b|\blazy\(/);
  assert.match(later, /wait: \(\) => JSX\.Element = \(\) => <div class="main" \/>/);
  assert.match(later, /<Show when=\{ready\(\)\} fallback=\{wait\(\)\}>/);
  // Loaded, it is drawn there and then: no `<Show>` round it, whose step later let the page beside it ask the hub first.
  assert.match(later, /if \(got\) return draw\(props\);\s*if \(asks\) void preload\(\)\.catch\(\(\) => undefined\);\s*return \(\s*<Show/);
  // What the frame mounts as it is first drawn asks for nothing by being mounted: it comes once that is painted.
  assert.match(later, /export const host = [^\n]*=> later\(load, name, nothing, false\);/);
  for (const [, name] of app.matchAll(/^          <(\w+(?:Host|Modal|Dialog)|Search|GoTo) \/>$/gm)) if (new RegExp(`const ${name} = `).test(app)) assert.match(app, new RegExp(`const ${name} = host\\(`), name);
  assert.match(later, /loading = undefined;\s*throw e;/, "a chunk that failed is asked for again");
  // Fetched after the first screen (`shell/ahead.ts`, ahead.test.mjs), started once by the app as it settles; never as
  // the app's module runs, which held the first screen back (170 ms of every measured launch).
  assert.match(app, /const rest = ahead\(\{\s*soon: \(\) => SOON\.filter\(/);
  assert.match(app, /onSettled\(\(\) => \{\s*if \(frame\) watchPane\(frame\);\s*rest\.start\(\);/);
  assert.equal(app.match(/\brest\.start\(\)/g).length, 1);
  // A chunk that fails while preloading is met as any other: no listener of its own swallows main.tsx's
  // `vite:preloadError` (it would hide a failure the person's own screen met meanwhile).
  assert.doesNotMatch(app, /addEventListener\(\s*["'`]vite:preloadError/);
  // The one immediate stop in App.tsx is ⌘⇧\'s keydown (split pane, ahead of the sidebar's ⌘\), never an event of a load.
  assert.deepEqual(app.match(/[^\n]*stopImmediatePropagation[^\n]*/g)?.map((l) => l.trim()) ?? [], ["if (toggleSplitPane()) (e.preventDefault(), e.stopImmediatePropagation());"]);
  // Built: each is a chunk of its own (Rolldown names a chunk for the module it starts from), not part of the entry.
  const dist = join(APP, "dist/assets");
  let built = [];
  try { built = readdirSync(dist); } catch { return; }
  for (const name of Object.keys(LAZY)) assert.ok(built.some((f) => new RegExp(`^${name}-[\\w-]+\\.js$`).test(f)), `a ${name} chunk in dist/assets`);
});
