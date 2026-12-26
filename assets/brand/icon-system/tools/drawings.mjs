// Every drawing Pill's source makes outside the app's sprite, found by what it is and not by a list of known files, so a
// new one cannot be missed: `audit-icons.mjs` holds them to `inventory/outside-sprite.json` and to the baseline.
//
//   svg      an inline <svg> (TSX, a string, HTML, or Rust)
//   symbol   a <symbol> in a sprite of its own
//   element  an SVG part made with createElementNS: an <svg>, a shape, or one whose name is worked out as it runs
//   css      a data: SVG in a stylesheet or in code
//   arrow    a chevron or a tick made of two sides of a box turned on its corner, or a triangle made of a box's borders,
//            in a stylesheet, a page's <style> or a string of rules, its sides and its turn in one rule or in several
//   typed    an arrow, a triangle or another sign typed as a character, or as its escape (`\u203a`, `\25BE`, `&rsaquo;`),
//            that stands alone where an icon would
//   markup   shapes kept as a string of markup, for a renderer elsewhere
//   shape    path data in a string, or a shape's name with its numbers, outside any of these: an icon set kept as data
//   file     an .svg file beside the source

import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { extname, join, relative } from "node:path";

const APP = "pill/client/app";
/** Where the app, the desktop shell and the pages the hub and the releases site serve are drawn. */
const PLACES = [`${APP}/src`, `${APP}/index.html`, `${APP}/public`, `${APP}/secrets`, "pill/desktop/ui", "pill/crates/hub/src", "pill/crates/hub/stock_views", "pill/crates/node/src", "pill/crates/release-sign/src"];
export const SPRITE = `${APP}/src/design/sprite.svg`;
const CODE = new Set([".ts", ".tsx", ".js", ".jsx", ".mjs", ".html", ".css", ".rs"]);

const walk = (p) => {
  if (!existsSync(p)) return [];
  if (!statSync(p).isDirectory()) return [p];
  return readdirSync(p).sort().flatMap((f) => (["node_modules", "dist", ".git", "tests"].includes(f) ? [] : walk(join(p, f))));
};
export const hash = (s) => createHash("sha256").update(s.replace(/\s+/g, " ").trim()).digest("hex").slice(0, 12);
/**
 * A drawing at rest, with none of the app's hooks (`--ic-body`, `--ic-back`, `--ic-dose`): a copy sent where the app's
 * own styles never reach. A page there may refuse a style attribute outright (the releases site's policy does).
 */
export const still = (b) => b.replaceAll(' style="fill:var(--ic-body,none)"', "").replaceAll(' style="opacity:var(--ic-back,1)"', "").replaceAll(' style="fill:var(--ic-dose,none)"', ' fill="none"');
/** A symbol's drawing without the trailing zeros and joins that change nothing. */
export const plain = (b) => b.replace(/(\d)\.0+(?!\d)/g, "$1").replace(/(\.\d*?[1-9])0+(?!\d)/g, "$1").replace(/\s+/g, " ").replace(/"\/><path d="/g, "");

/** `text` with its comments blanked, every character left where it was. A `/*` inside a word (`image/*`) opens none. */
export function uncommented(text, ext) {
  const blank = (s) => s.replace(/[^\n]/g, " ");
  if (ext === ".html") return uncommented(text.replace(/<!--[\s\S]*?-->/g, blank), ".js");
  if (ext === ".css") return text.replace(/\/\*[\s\S]*?\*\//g, blank);
  return text.replace(/(^|[\s;,(){}[\]>])(\/\*[\s\S]*?\*\/|\/\/[^\n]*)/g, (_, a, c) => a + blank(c));
}

/**
 * The sprite's names a file says, right or wrong. An `i-` name is one wherever it is quoted. An `h-` name is a hallmark's
 * where an icon is asked for: after `#`, `i=` or `icon=`, `icon:`, in a table of icons (`AREA_ICON`, any with an `i-` name
 * beside it), or on a line that says another icon's name. An alignment's (`"h-left"`) is none.
 */
export function namesIn(t) {
  const out = [...t.matchAll(/["'`#](i-[a-z][a-z0-9-]*)["'`]/g)].map((m) => m[1]);
  for (const m of t.matchAll(/["'`#](h-[a-z][a-z0-9-]*)["'`]/g)) {
    const from = t.lastIndexOf("\n", m.index) + 1, to = (t.indexOf("\n", m.index) + 1 || t.length + 1) - 1, line = t.slice(from, to);
    // The table it stands in: from the brace that opens round it, and what that is called.
    let at = m.index, depth = 0;
    while (at-- > 0) if (t[at] === "}") depth++;
      else if (t[at] === "{" && depth-- === 0) break;
    const table = at < 0 ? "" : t.slice(at, (t.indexOf("}", m.index) + 1 || t.length + 1) - 1), called = at < 0 ? "" : t.slice(t.lastIndexOf("\n", at) + 1, at);
    if (t[m.index] === "#" || /\bi(?:con)?\s*[=:]/i.test(line) || /["'`]i-[a-z]/.test(line) || /["'`]i-[a-z]/.test(table) || /icon|mark|glyph/i.test(called)) out.push(m[1]);
  }
  return out;
}

/** The end of the tag that opens at `at`: its `>`, past any in quotes or braces. */
function tagEnd(t, at) {
  let quote = "", depth = 0;
  for (let i = at; i < t.length; i++) {
    const c = t[i];
    if (quote) c === quote && (quote = "");
    else if (depth === 0 && (c === '"' || c === "'")) quote = c;
    else if (c === "{") depth++;
    else if (c === "}") depth--;
    else if (c === ">" && depth <= 0 && t[i - 1] !== "=") return i + 1;
  }
  return t.length;
}

const MARKUP = /(["'`])(\s*<(?:g|path|rect|circle|ellipse|line|polyline|polygon)[\s>][\s\S]*?>\s*)\1/g;
const PATH = /(["'`])([Mm]\s*-?(?:\d+\.?\d*|\.\d+)(?:[\s,]+|(?=[-.]))-?(?:\d+\.?\d*|\.\d+)(?:\s*[a-zA-Z]|[\s,]+-?\.?\d|-\.?\d|\.\d)[^"'`]*)\1/g;

/** Whether a rule's body turns its box onto a corner: an odd eighth, or near enough to look one. */
function turned(body) {
  const by = [...body.matchAll(/(?:^|[;\s])(?:transform\s*:[^;]*?\brotateZ?\(\s*|rotate\s*:\s*(?:z\s+)?)(-?(?:\d+\.?\d*|\.\d+))(deg|turn|grad|rad)/g)];
  return by.some(([, n, unit]) => Math.abs(((Math.abs(Number(n)) * { deg: 1, turn: 360, grad: 0.9, rad: 180 / Math.PI }[unit]) % 90) - 45) <= 10);
}
/** Whether it draws two sides of a box, and only two, that meet. */
function cornered(body) {
  const on = [false, false, false, false], thick = (v) => /[1-9]/.test(v);
  const SIDE = { top: 0, "block-start": 0, right: 1, "inline-end": 1, bottom: 2, "block-end": 2, left: 3, "inline-start": 3 };
  for (const [, side, width, value] of body.matchAll(/(?:^|[;\s])border(?:-(top|right|bottom|left|(?:block|inline)-(?:start|end)))?(-width)?\s*:\s*([^;]+)/g)) {
    const w = value.match(/(?<![\w.#-])(?:\d+\.?\d*|\.\d+)(?:px|em|rem)?(?![\w.%])/g) ?? [];
    if (side) on[SIDE[side]] = w.length > 0 && thick(w[0]);
    else if (width) [w[0], w[1] ?? w[0], w[2] ?? w[0], w[3] ?? w[1] ?? w[0]].forEach((x, i) => (on[i] = !!x && thick(x)));
    else on.fill(w.length > 0 && thick(w[0]));
  }
  return on.filter(Boolean).length === 2 && on[0] !== on[2];
}
/** Whether it is a triangle: a box of no size whose borders are the drawing, some of them seen through. */
const wedge = (body) => /(?:^|[;\s])(?:width|inline-size)\s*:\s*0(?:px)?\s*(?:;|$)/.test(body) && /(?:^|[;\s])(?:height|block-size)\s*:\s*0(?:px)?\s*(?:;|$)/.test(body) && /(?:^|[;\s])border[\w-]*\s*:[^;]*\btransparent\b/.test(body);

/** `selector` at each comma outside brackets. */
function each(selector) {
  const out = [""];
  let depth = 0;
  for (const c of selector) {
    if ("([".includes(c)) depth++;
    if (")]".includes(c)) depth--;
    if (c === "," && !depth) out.push("");
    else out[out.length - 1] += c;
  }
  return out.map((s) => s.replace(/\s+/g, " ").trim()).filter(Boolean);
}
/** What a selector draws on, whatever stands round it and whatever state it is in: `.a[open] > .b:hover::after` is `.b::after`. */
function subject(selector) {
  let s = selector, was;
  do (was = s), (s = s.replace(/\([^()]*\)|\[[^\]]*\]/g, "")); while (s !== was);
  const last = s.split(/[\s>+~]+/).at(-1).replace(/(?<!:):(?!:|before\b|after\b)[\w-]+/g, "");
  return /[.#]/.test(last) || /^[a-z]/i.test(last) ? last : selector;
}
/**
 * The arrows a text's rules draw: where each stands, and its selector. Sides and turn are read together in one rule, then
 * across every rule of one selector, then of one subject: split over two rules, a chevron is still a chevron.
 */
function arrows(t) {
  const rules = [];
  // From the brace that ends what came before to the rule's own: asked of every run of text, that is slow on a bundle's.
  for (const m of t.matchAll(/\{([^{}]*)\}/g)) {
    if (!/(?:^|[;\s])(?:border|rotate|transform)/.test(m[1])) continue;
    let from = m.index;
    while (from > 0 && t[from - 1] !== "{" && t[from - 1] !== "}") from--;
    const head = t.slice(from, m.index);
    if (head) rules.push({ at: from + head.length - head.trimStart().length, end: m.index + m[0].length, sel: head.split(/[;`]|\*\/|<style[^>]*>|(?<!=)["'](?!\])/).at(-1).trim(), body: m[1] });
  }
  const out = [], seen = new Set();
  const put = (r, sel, keys) => (out.push({ at: r.at, end: r.end, sig: sel }), keys.forEach((k) => seen.add(k)));
  for (const r of rules) if ((turned(r.body) && cornered(r.body)) || wedge(r.body)) put(r, r.sel, each(r.sel).flatMap((s) => [s, subject(s)]));
  for (const key of [(s) => s, subject]) {
    const by = Map.groupBy(rules.flatMap((r) => each(r.sel).map((s) => ({ r, k: key(s) }))), ({ k }) => k);
    for (const [k, of] of by) {
      if (seen.has(k) || of.length < 2) continue;
      const all = of.map(({ r }) => r.body), side = of.find(({ r }) => cornered(r.body)) ?? of.find(({ r }) => /border/.test(r.body));
      if (all.some(turned) && (all.some(cornered) || cornered(all.join(";")))) put(side.r, k, [k, subject(k)]);
    }
  }
  return out.sort((a, b) => a.at - b.at);
}
/** Signs that stand for an icon: arrows, triangles, stars, ticks, crosses, dots in a row. Never the names of keys (⌘ ⇧ ⌥ ⌃ ⌫ ↵). */
const SIGN = "[\\u2190-\\u21A8\\u21AA-\\u21B4\\u21B6-\\u21E4\\u21E8-\\u21FF\\u22EE\\u22EF\\u2039\\u203A\\u23E9-\\u23FA\\u25A0-\\u25FF\\u2600-\\u27BF\\u27F0-\\u27FF\\u2900-\\u297F\\u2B00-\\u2BFF]";
const TYPED = new RegExp(`(["'\`>}])(\\s*${SIGN}\\uFE0F?\\s*)(?=(["'\`<{]))`, "gu");
const ONE = new RegExp(SIGN, "u");
/**
 * `text` with every sign written as an escape (`\u203a`, `\u{203a}`, a stylesheet's `\203A`, that one again in a string,
 * a page's `&#8250;` or `&rsaquo;`) said as the sign, then blanks for the rest of it: all else stays where it was.
 */
const NAMED = { larr: 0x2190, uarr: 0x2191, rarr: 0x2192, darr: 0x2193, harr: 0x2194, lsaquo: 0x2039, rsaquo: 0x203a, starf: 0x2605, star: 0x2606, check: 0x2713, cross: 0x2717 };
const spelled = (text) =>
  text.replace(/\\{1,2}(?:u\{0*([\da-f]{4,5})\}|u([\da-f]{4})|0{0,2}([\da-f]{4})(?![\da-f]))(?:\\{1,2}(?:u\{fe0f\}|ufe0f|0{0,2}fe0f(?![\da-f])))?|&(?:#x0*([\da-f]{4,5})|#0*(\d{4,6})|([a-z]+));/gi, (all, a, b, c, x, n, name) => {
    const code = n ? Number(n) : name ? NAMED[name] : parseInt(a ?? b ?? c ?? x, 16);
    const sign = code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : "";
    return ONE.test(sign) ? sign.padEnd(all.length) : all;
  });
const SHAPE = "path|rect|circle|ellipse|line|polyline|polygon";
/** Whether an <svg>'s inside is anything but `<use>`. */
const ownDrawing = (inside) => {
  let s = inside;
  for (let at; (at = s.search(/<use[\s/>]/)) >= 0; ) s = s.slice(0, at) + s.slice(tagEnd(s, at));
  return s.replace(/<\/use>/g, "").trim() !== "";
};

/** The drawings of one file's text: each its kind, its line, a signature that stays as code round it moves, its hash. */
export function drawingsIn(file, source) {
  const ext = extname(file), out = [], taken = [];
  let t = uncommented(source, ext);
  // A Rust file's own tests, at its end, draw nothing Pill shows.
  if (ext === ".rs") t = t.replace(/\n#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*mod \w+ \{[\s\S]*$/, "");
  const add = (kind, at, end, sig, body, own = false, drawn = t.slice(at, end)) => {
    const d = { file, kind, line: t.slice(0, at).split("\n").length, sig: sig.replace(/\s+/g, " ").trim().slice(0, 120), hash: hash(drawn) };
    // What it draws, where that can be held against the sprite; kept off the record.
    if (body !== undefined) Object.defineProperty(d, "body", { value: plain(body) });
    // Whether it holds shapes of its own, and is not only the sprite's `<use>`; kept off the record too.
    out.push(Object.defineProperty(d, "own", { value: own }));
    taken.push([at, end]);
  };
  const free = (at) => !taken.some(([a, b]) => at >= a && at < b);
  for (const m of t.matchAll(/url\(\s*(["']?)(data:image\/svg\+xml[\s\S]*?)\1\s*\)|(["'`])(data:image\/svg\+xml[\s\S]*?)\3/g)) {
    const body = m[2] ?? m[4];
    // `mask` and `-webkit-mask` say the same drawing twice.
    if (out.some((d) => d.kind === "css" && d.hash === hash(m[0]))) taken.push([m.index, m.index + m[0].length]);
    else add("css", m.index, m.index + m[0].length, body);
  }
  // Rust's `format!` doubles a rule's braces.
  for (const a of arrows(ext === ".rs" ? t.replaceAll("{{", " {").replaceAll("}}", "} ") : t)) add("arrow", a.at, a.end, a.sig);
  const say = ext === ".rs" ? "" : spelled(t);
  for (const m of say.matchAll(TYPED)) if (m[1] !== ">" || m[3] === "<" || m[3] === "{") {
    const at = m.index + m[1].length + m[2].length - m[2].trimStart().length, line = t.slice(t.lastIndexOf("\n", at) + 1, (t.indexOf("\n", at) + 1 || t.length + 1) - 1);
    add("typed", at, at + 1, `${m[2].trim()}  ${line.trim()}`, undefined, false, m[2].trim());
  }
  if (ext === ".css") return out;
  for (const m of t.matchAll(/<symbol\b[^>]*?\bid=["']([^"']+)["'][^>]*>([\s\S]*?)<\/symbol>/g)) add("symbol", m.index, m.index + m[0].length, m[1], m[2]);
  for (const m of t.matchAll(/<svg(?=[\s>/])/g)) {
    if (!free(m.index)) continue;
    const end = tagEnd(t, m.index), close = t.indexOf("</svg>", end), next = t.slice(end).search(/<svg[\s>/]/);
    const whole = t[end - 2] !== "/" && close >= 0 && (next < 0 || close < end + next);
    // A sheet of symbols is its symbols.
    if (/<symbol\b/.test(t.slice(end, whole ? close : end))) continue;
    // A document of its own (it says its namespace) is a picture sent elsewhere: what it draws may be a master's.
    const alone = whole && /\sxmlns=/.test(t.slice(m.index, end)) && !/[{$]/.test(t.slice(end, close));
    const opening = t.slice(m.index, end);
    add("svg", m.index, whole ? close + 6 : end, opening, alone ? t.slice(end, close) : undefined, /\b(?:innerHTML|dangerouslySetInnerHTML|ref)=/.test(opening) || (whole && ownDrawing(t.slice(end, close))));
  }
  for (const m of t.matchAll(/createElementNS\(\s*([^(),]*),\s*(?:(["'`])([\w:-]+)\2|[^()"'`]+)\s*\)/g)) {
    if (/xhtml/.test(m[1]) || (m[3] && !new RegExp(`^(?:svg|symbol|image|${SHAPE})$`).test(m[3]))) continue;
    add("element", m.index, m.index + m[0].length, t.slice(0, m.index).split("\n").at(-1) + m[0], undefined, m[3] !== "svg");
  }
  // Markup with numbers put in as it runs is a chart; path data written out inside it is still read below.
  for (const m of t.matchAll(MARKUP)) if (free(m.index) && !m[2].includes("{")) add("markup", m.index, m.index + m[0].length, m[2], m[2]);
  for (const m of t.matchAll(PATH)) if (free(m.index)) add("shape", m.index, m.index + m[0].length, m[2]);
  for (const m of t.matchAll(/\[\s*["'](?:rect|circle|ellipse|line|polyline|polygon)["']\s*,\s*\{[^{}]*\}/g)) if (free(m.index)) add("shape", m.index, m.index + m[0].length, m[0]);
  return out;
}

/** Every drawing outside the sprite in the source tree at `root`. */
export function drawings(root) {
  return PLACES.flatMap((p) => walk(join(root, p))).flatMap((p) => {
    const file = relative(root, p);
    if (file === SPRITE || /\.(test|spec)\.\w+$/.test(file) || /(^|\/)tests?\.rs$/.test(file)) return [];
    if (file.endsWith(".svg")) return [{ file, kind: "file", line: 1, sig: file.split("/").at(-1), hash: hash(readFileSync(p, "utf8")) }];
    return CODE.has(extname(file)) ? drawingsIn(file, readFileSync(p, "utf8")) : [];
  });
}

/**
 * The drawings `allowed` does not cover, and the entries that cover nothing now. An entry is a `file` (or a folder,
 * ending in `/`), `why` it stays outside, and, but for a file that is all other companies' marks, what of it: a `kind`,
 * or a `match` in a drawing's signature, and how many (`n`, one if unsaid). `"draws": "use"` says it is the sprite's own
 * symbol by `<use>` and nothing else, and is held to it. A whole file may say its count too (`n`), and is then held to that.
 */
export function sortOut(all, allowed) {
  const left = new Set(all), wrong = [];
  for (const e of allowed) {
    const hits = all.filter((d) => left.has(d) && (e.file.endsWith("/") ? d.file.startsWith(e.file) : d.file === e.file) && (!e.kind || d.kind === e.kind) && (!e.match || d.sig.includes(e.match)));
    const what = `${e.file}${e.kind ? ` ${e.kind}` : ""}${e.match ? ` "${e.match}"` : ""}`, narrow = e.kind || e.match || e.n !== undefined;
    if (!e.why) wrong.push(`${what}: says no why`);
    if (e.draws !== undefined && e.draws !== "use") wrong.push(`${what}: "draws" is "use" or is left out`);
    const own = e.draws === "use" ? hits.filter((d) => d.own) : [];
    if (own.length) {
      wrong.push(`${what}: says it draws nothing of its own, and does on line ${own.map((d) => d.line).join(", ")}`);
      continue;
    }
    if (!hits.length) wrong.push(`${what}: is not there now, so its entry goes`);
    // More than an entry counts: which one is new cannot be told, so none of them is covered.
    else if (narrow && hits.length > (e.n ?? 1)) wrong.push(`${what}: ${hits.length} drawings, ${e.n ?? 1} allowed`);
    else {
      if (narrow && hits.length < (e.n ?? 1)) wrong.push(`${what}: ${hits.length} drawings, ${e.n} counted: lower its count`);
      for (const d of hits) left.delete(d);
    }
  }
  return { escaped: [...left], wrong };
}
