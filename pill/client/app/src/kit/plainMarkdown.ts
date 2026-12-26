// Markdown read as plain words, for what a notification or a toast says: a banner, a lock screen and the kit's toast
// draw text as it is, so `**`, a code tick or a link's target would stand there as written. The hub reads a
// notification's words the same way before it sends them (pill/crates/proto/src/plain_markdown.rs), and the app
// shows those as they come; this reads a toast's words drawn from a row's own title or text, case for case alike
// (test/notifications-markdown.test.mjs holds the hub's table).
//
// What goes: fences (their code stays, as written), rules, a table's divider and its pipes (its cells joined by a
// space), a line's quote marks, bullets, numbers, task boxes and heading marks, code ticks (the code stays as written:
// `foo_bar`, `a * b`), a picture's or a link's target (its alt text or label stays, its own marks read too), an
// autolink's angle brackets, emphasis and strikethrough, the HTML tags a message may carry (a block's, `<li>` or `<br>`,
// a space) and a backslash before punctuation. What stays: `snake_case`, a bare run of marks (`2 * 3 * 4`, `*** #1`),
// `a < b > c`, `Vec<String>`, `||` outside a table, quotes, URLs and every letter.
//
// A line's own marks are read line by line, its inline ones over the paragraph it is in, so `**Release` / `train**` over
// two lines is bold as markdown draws it. A blank line, a rule, a fence, a heading, a list item, a deeper quote or a
// table's row ends the paragraph before it.
//
// Linear in its input, whatever it is: no pattern is tried at each place in turn. Code spans find their closers
// through per-length queues, links their targets through parentheses matched once, and emphasis follows CommonMark's
// delimiter run algorithm over a linked list with its bottoms per kind. Read by code point, as the hub reads chars.

/** The HTML tags taken out of a line (their words stay): those a message carries. Anything else is words. */
const TAGS = new Set([
  "a", "abbr", "b", "big", "blockquote", "br", "caption", "center", "cite", "code", "del", "details", "div", "em", "font", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "ins", "kbd", "li", "mark", "ol", "p", "pre", "q", "s", "samp",
  "small", "span", "strike", "strong", "sub", "summary", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "tt", "u", "ul", "var",
]);

/**
 * Those of `TAGS` that stand for a block or a line's break: each leaves a space, so the words on its two sides never join
 * (`<li>one</li><li>two</li>`).
 */
export const BLOCK_TAGS: ReadonlySet<string> = new Set([
  "blockquote", "br", "caption", "center", "details", "div", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "li", "ol", "p", "pre", "summary", "table", "tbody", "td", "tfoot", "th", "thead", "tr",
  "ul",
]);

const WS = /\p{White_Space}/u;
const WORDISH = /[\p{Alphabetic}\p{N}]/u;
const CONTROL = /\p{Cc}/u;
const ASCII_PUNCT = /^[!-/:-@[-`{-~]$/;
const space = (c: string): boolean => WS.test(c);
// Trimmed by scanning in from each end, never by a pattern anchored at the end (`/\s+$/` tries again from every space
// of an inner run, quadratic on `a` and 100k spaces and `b`). Every White_Space code point is in the BMP, so one code
// unit is one character here.
const trimStart = (s: string): string => {
  let i = 0;
  while (i < s.length && WS.test(s[i]!)) i++;
  return i === 0 ? s : s.slice(i);
};
const trimEnd = (s: string): string => {
  let j = s.length;
  while (j > 0 && WS.test(s[j - 1]!)) j--;
  return j === s.length ? s : s.slice(0, j);
};
const trim = (s: string): string => trimEnd(trimStart(s));
/** Its whitespace, newlines too, one space; none at either end. */
const words = (s: string): string => s.split(/\p{White_Space}+/u).filter(Boolean).join(" ");

/** One line of plain words: its whitespace, newlines too, one space. */
export function plainMarkdownLine(input: string): string {
  return words(plainMarkdownText(input));
}

// ------------------------------------------------------------- titles

/** A title longer than this is no title: said as it is, so the patterns below never run on crafted length. */
const TITLE_MOST = 600;
/** What a title may hold that is not its words: without any of it, it is read as it is. */
const MARKED = /[*~`[<#]|^[-_\s]*$/;
// Bold and strikethrough round whole words: never a glob (`src/**/*.rs`), an operator (`2 ** 3`) or `**kwargs`.
const TITLE_BOLD = /(^|[\s([{"'“‘—–])(\*{2,3}|~~)(?=[\p{L}\p{N}\p{Extended_Pictographic}`["'“‘(<#])((?:(?!\2).)*[^\s*~])\2(?=$|[\s\p{P}])/gu;
// A link or a picture, its target one word (a pair of parentheses in it too): never a call or an index (`on[i](e)`).
const TITLE_LINK = /(^|[^\p{L}\p{N}_\])])!?\[([^[\]]*)\]\((?:[^()\s]|\([^()\s]*\))+(?:\s"[^"]*")?\)/gu;
const TITLE_AUTOLINK = /<(https?:\/\/[^<>\s]+)>/gi;
const TITLE_CODE = /(^|[^`])(`+)(?!`)((?:(?!\2).)+)\2(?!`)/g;

/**
 * A thread's or an ask's title in plain words, one line. A title is a name first, typed by a person as often as an agent
 * writes one in markdown, so only what can be nothing else goes: a heading's marks, bold, strikethrough, a link's or a
 * picture's target and code ticks. What a line of a message would lose stays: `__init__.py`, `src/*.rs`, `<table>`,
 * `[ui][bug]`, the number in `2. Second pass`. Marks alone (`---`, a picture with no words) say nothing.
 */
export function plainMarkdownTitle(input: string): string {
  const line = words(input);
  if (line.length > TITLE_MOST || !MARKED.test(line)) return line;
  if (!plainMarkdownLine(line)) return "";
  const rest = atx(line);
  return words(
    (rest === null ? line : closingHashes(trimStart(rest)))
      .replace(TITLE_BOLD, "$1$3")
      .replace(TITLE_LINK, "$1$2")
      .replace(TITLE_AUTOLINK, "$1")
      .replace(TITLE_CODE, "$1$3"),
  );
}

// ------------------------------------------------------------- lines

/**
 * The lines of `input` that say something, as plain words, one `\n` between each: a fence's code lines as written
 * (trimmed), every other line's whitespace one space.
 */
export function plainMarkdownText(input: string): string {
  if (!input) return "";
  const lines = input.split("\n").map((l) => (l.endsWith("\r") ? l.slice(0, -1) : l));
  const out: string[] = [];
  let fence: Fence | null = null;
  let table = false;
  // The paragraph being read: its lines, their own marks off, and how deep in quotes it stands.
  let para: string[] = [];
  let depth = 0;
  // Its end: its inline marks read over all its lines, and each line that still says something said.
  const say = () => {
    if (!para.length) return;
    for (const line of inline(para.join("\n")).split("\n")) {
      const said = words(line);
      if (said) out.push(said);
    }
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i]!;
    if (fence) {
      const seen = trim(fence.quoted ? unquoted(raw)[1] : raw);
      if (closedBy(fence, seen)) fence = null;
      else if (seen) out.push(seen);
      continue;
    }
    const [quotes, seen] = unquoted(raw);
    const t = trim(seen);
    if (!t) {
      say();
      table = false;
      continue;
    }
    const f = openedBy(t, quotes > 0);
    if (f) {
      say();
      fence = f;
      table = false;
      continue;
    }
    if (thematic(t) || divider(t)) {
      say();
      continue;
    }
    const next = lines[i + 1];
    const row: boolean = t.includes("|") && (table || (next !== undefined && divider(trim(unquoted(next)[1]))));
    table = row;
    const line: Line = row ? { words: cells(t), opens: true, alone: true } : blocks(t);
    if (line.opens || quotes > depth) say();
    if (!para.length) depth = quotes;
    para.push(line.words);
    if (line.alone) say();
  }
  say();
  return out.join("\n");
}

// ------------------------------------------------------------- blocks

/** A line with its quote marks off (`> > x`), and how many it had. */
function unquoted(line: string): [number, string] {
  let s = line;
  let quotes = 0;
  for (;;) {
    const t = trimStart(s);
    if (!t.startsWith(">")) return [quotes, t];
    s = t.slice(1);
    quotes++;
  }
}

/** An open code fence: its mark, how many, and whether it is in a quote. */
type Fence = { mark: string; n: number; quoted: boolean };

function openedBy(t: string, quoted: boolean): Fence | null {
  const mark = t[0];
  if (mark !== "`" && mark !== "~") return null;
  let n = 0;
  while (t[n] === mark) n++;
  // A backtick fence's info string holds no backtick (```x``` is code in a line).
  if (n < 3 || (mark === "`" && t.slice(n).includes("`"))) return null;
  return { mark, n, quoted };
}

function closedBy(f: Fence, t: string): boolean {
  if (t.length < f.n) return false;
  for (const c of t) if (c !== f.mark) return false;
  return true;
}

/** A rule: three or more of one of `-`, `*`, `_`, with spaces between if any. */
function thematic(t: string): boolean {
  const mark = t[0];
  if (mark !== "-" && mark !== "*" && mark !== "_") return false;
  let n = 0;
  for (const c of t) {
    if (c === mark) n++;
    else if (c !== " " && c !== "\t") return false;
  }
  return n >= 3;
}

/** A table's divider row (`| --- | :-: |`, `-|-`): dashes, colons and bars only, a bar and a dash among them. */
function divider(t: string): boolean {
  if (!t.includes("|") || !t.includes("-")) return false;
  for (const c of t) if (c !== "|" && c !== "-" && c !== ":" && c !== " " && c !== "\t") return false;
  return true;
}

/** A table row's cells, trimmed, joined by a space (an escaped `\|` is a cell's own, read later as `|`). */
function cells(t: string): string {
  let s = trim(t);
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|") && !s.endsWith("\\|")) s = s.slice(0, -1);
  const out: string[] = [];
  let cell = "";
  let escaped = false;
  for (const c of s) {
    if (c === "|" && !escaped) {
      out.push(cell);
      cell = "";
    } else cell += c;
    escaped = c === "\\" && !escaped;
  }
  out.push(cell);
  return out
    .map(trim)
    .filter(Boolean)
    .join(" ");
}

/**
 * A line of a paragraph, its own marks off: whether it opens a paragraph of its own rather than going on with the one
 * above, and whether that paragraph is this line alone (a heading, a table's row).
 */
type Line = { words: string; opens: boolean; alone: boolean };

/**
 * A line's own marks off, however they nest: quote, bullet or number (and a task box after it), then a heading's (and its
 * closing hashes). A heading's words are inline text: `## 2026. Year in review` keeps its number.
 */
function blocks(t: string): Line {
  let s = t;
  let opens = false;
  for (;;) {
    s = trimStart(s);
    let rest: string | null;
    if (s.startsWith(">")) s = s.slice(1);
    else if ((rest = bullet(s) ?? ordered(s)) !== null) s = taskBox(trimStart(rest)) ?? rest;
    else if ((rest = atx(s)) !== null) return { words: closingHashes(trimStart(rest)), opens: true, alone: true };
    else return { words: s, opens, alone: false };
    opens = true;
  }
}

/** Whether `rest` is where a mark ends: the line's end, a space or a tab. */
const markEnds = (rest: string): boolean => rest === "" || rest[0] === " " || rest[0] === "\t";

function bullet(s: string): string | null {
  if (s[0] !== "-" && s[0] !== "*" && s[0] !== "+") return null;
  const rest = s.slice(1);
  return markEnds(rest) ? rest : null;
}

function ordered(s: string): string | null {
  let digits = 0;
  while (digits < s.length && s[digits]! >= "0" && s[digits]! <= "9") digits++;
  if (digits < 1 || digits > 9) return null;
  if (s[digits] !== "." && s[digits] !== ")") return null;
  const rest = s.slice(digits + 1);
  return markEnds(rest) ? rest : null;
}

function taskBox(s: string): string | null {
  if (!(s.startsWith("[ ]") || s.startsWith("[x]") || s.startsWith("[X]"))) return null;
  const rest = s.slice(3);
  return markEnds(rest) ? rest : null;
}

function atx(s: string): string | null {
  let hashes = 0;
  while (s[hashes] === "#") hashes++;
  if (hashes < 1 || hashes > 6) return null;
  const rest = s.slice(hashes);
  return markEnds(rest) ? rest : null;
}

/** A heading's closing hashes (`## Title ##`) off: only after a space, never `C#`. */
function closingHashes(t: string): string {
  const s = trimEnd(t);
  let end = s.length;
  while (end > 0 && s[end - 1] === "#") end--;
  const kept = s.slice(0, end);
  return end < s.length && (kept === "" || kept.endsWith(" ") || kept.endsWith("\t")) ? trimEnd(kept) : s;
}

// ------------------------------------------------------------- inline

/** A character of a line as it is read: `live` while it may still be a mark (never in code, never escaped), `shown` while it stays in the words. */
type Tok = { c: string; live: boolean; shown: boolean };
const live = (c: string): Tok => ({ c, live: true, shown: true });
const kept = (c: string): Tok => ({ c, live: false, shown: true });
const gone = (c: string): Tok => ({ c, live: false, shown: false });

/** A paragraph's inline marks off: code, escapes, autolinks and tags first (whichever opens first), then pictures and links, then emphasis. */
function inline(line: string): string {
  const toks = lex(Array.from(line));
  links(toks);
  emphasis(toks);
  let out = "";
  for (const t of toks) if (t.shown) out += t.c;
  return out;
}

const runOf = (chars: string[], at: number, c: string): number => {
  let n = 0;
  while (at + n < chars.length && chars[at + n] === c) n++;
  return n;
};

/** Code spans, backslash escapes, autolinks and HTML tags. */
function lex(chars: string[]): Tok[] {
  const n = chars.length;
  // Every run of backticks by its length, in order: a span's closer is the next run of the opener's length, each run
  // passed over once.
  const runs = new Map<number, { at: number[]; head: number }>();
  for (let i = 0; i < n; ) {
    if (chars[i] !== "`") {
      i++;
      continue;
    }
    const len = runOf(chars, i, "`");
    const q = runs.get(len) ?? { at: [], head: 0 };
    q.at.push(i);
    runs.set(len, q);
    i += len;
  }
  const toks: Tok[] = [];
  let i = 0;
  while (i < n) {
    const c = chars[i]!;
    if (c === "\\" && i + 1 < n && ASCII_PUNCT.test(chars[i + 1]!)) {
      toks.push(gone("\\"), kept(chars[i + 1]!));
      i += 2;
    } else if (c === "`") {
      const len = runOf(chars, i, "`");
      const q = runs.get(len);
      if (q) while (q.head < q.at.length && q.at[q.head]! <= i) q.head++;
      const close = q && q.head < q.at.length ? q.at[q.head++]! : -1;
      if (close >= 0) {
        for (let k = 0; k < len; k++) toks.push(gone("`"));
        let from = i + len;
        let to = close;
        // One space each side off, as CommonMark does, when the code is not all spaces.
        const strip = to - from >= 2 && chars[from] === " " && chars[to - 1] === " " && chars.slice(from, to).some((x) => x !== " ");
        if (strip) {
          toks.push(gone(" "));
          from++;
          to--;
        }
        for (let k = from; k < to; k++) toks.push(kept(chars[k]!));
        if (strip) toks.push(gone(" "));
        for (let k = 0; k < len; k++) toks.push(gone("`"));
        i = close + len;
      } else {
        for (let k = 0; k < len; k++) toks.push(kept("`"));
        i += len;
      }
    } else if (c === "<") {
      const a = angle(chars, i);
      if (a?.link) {
        toks.push(gone("<"));
        for (let k = i + 1; k < a.end; k++) toks.push(kept(chars[k]!));
        toks.push(gone(">"));
        i = a.end + 1;
      } else if (a) {
        const at = toks.length;
        for (let k = i; k <= a.end; k++) toks.push(gone(chars[k]!));
        // Its space stands inside the brackets (`<p>` is three characters at least), so an emphasis mark beside the tag
        // still sees `<` or `>` there, as CommonMark does (`**done<br>**`).
        if (a.block) toks[at + 1] = kept(" ");
        i = a.end + 1;
      } else {
        toks.push(live("<"));
        i++;
      }
    } else {
      toks.push(live(c));
      i++;
    }
  }
  return toks;
}

const asciiLetter = (c: string | undefined): boolean => !!c && ((c >= "a" && c <= "z") || (c >= "A" && c <= "Z"));
const asciiWordish = (c: string | undefined): boolean => asciiLetter(c) || (!!c && c >= "0" && c <= "9");

/**
 * What opens at `chars[at] === "<"`, if anything: an autolink (`<https://…>`, `<who@where>`) or one of `TAGS`, opening
 * or closing. Each read stops at the next `<`, so no character is read for two of them.
 */
function angle(chars: string[], at: number): { end: number; link: boolean; block: boolean } | null {
  const n = chars.length;
  // An autolink: no space, no `<`, a scheme's colon or an `@`.
  let j = at + 1;
  while (j < n && chars[j] !== ">" && chars[j] !== "<" && !space(chars[j]!)) j++;
  if (j < n && chars[j] === ">" && j > at + 1) {
    const inner = chars.slice(at + 1, j);
    if (scheme(inner) || inner.includes("@")) return { end: j, link: true, block: false };
  }
  // A tag: `<name`, `</name`, then `>`, `/` or a space, up to the next `>` before any `<`.
  j = at + 1;
  if (chars[j] === "/") j++;
  const from = j;
  while (j < n && asciiWordish(chars[j])) j++;
  if (j === from || !asciiLetter(chars[from])) return null;
  const name = chars.slice(from, j).join("").toLowerCase();
  if (!TAGS.has(name) || j >= n || !(chars[j] === ">" || chars[j] === "/" || space(chars[j]!))) return null;
  while (j < n && chars[j] !== ">" && chars[j] !== "<") j++;
  return j < n && chars[j] === ">" ? { end: j, link: false, block: BLOCK_TAGS.has(name) } : null;
}

/** A URI scheme and its colon (`https:`), then something. */
function scheme(inner: string[]): boolean {
  const colon = inner.indexOf(":");
  if (colon < 2 || colon > 32 || colon + 1 >= inner.length || !asciiLetter(inner[0])) return false;
  for (let k = 1; k < colon; k++) {
    const c = inner[k]!;
    if (!asciiWordish(c) && c !== "+" && c !== "." && c !== "-") return false;
  }
  return true;
}

const isMark = (t: Tok | undefined, c: string): boolean => !!t && t.live && t.shown && t.c === c;

/** Whether the space at `k` is a block tag's own (`lex`): the words' beside it, never a gap in a target (`https://x.dev/<p>/y`). */
const tagSpace = (toks: Tok[], k: number): boolean => {
  const before = toks[k - 1];
  return !!before && before.c === "<" && !before.live && !before.shown;
};

/**
 * Pictures (`![alt](src)`), links (`[label](url)`) and reference links (`[label][ref]`): their alt text or label stays.
 * A link's target is read through parentheses matched once beforehand (balanced, as in
 * `https://en.wikipedia.org/wiki/Foo_(bar)`); a label nests, the nearest `[` taking each `]`.
 */
function links(toks: Tok[]): void {
  const n = toks.length;
  const closeOf = new Int32Array(n).fill(-1);
  const open: number[] = [];
  for (let k = 0; k < n; k++) {
    if (isMark(toks[k], "(")) open.push(k);
    else if (isMark(toks[k], ")")) {
      const o = open.pop();
      if (o !== undefined) closeOf[o] = k;
    }
  }
  // Where the next space is, and the next and last of anything else, from each place: a target is checked in steps.
  const nextSpace = new Int32Array(n + 1).fill(n);
  const nextWord = new Int32Array(n + 1).fill(n);
  const gap = (k: number): boolean => space(toks[k]!.c) && !tagSpace(toks, k);
  for (let k = n - 1; k >= 0; k--) {
    const sp = gap(k);
    nextSpace[k] = sp ? k : nextSpace[k + 1]!;
    nextWord[k] = sp ? nextWord[k + 1]! : k;
  }
  const lastWord = new Int32Array(n).fill(-1);
  for (let k = 0; k < n; k++) lastWord[k] = gap(k) ? (k === 0 ? -1 : lastWord[k - 1]!) : k;
  // `( target )` from `from` to `to` (both inside): nothing, `<…>`, one word, or one word and a title in quotes or parentheses.
  const target = (from: number, to: number): boolean => {
    const first = nextWord[from]!;
    if (first >= to || toks[first]!.c === "<") return true;
    const end = nextSpace[first]!;
    if (end >= to) return true;
    const after = nextWord[end]!;
    if (after >= to) return true;
    const q = toks[after]!.c;
    const closer = q === '"' ? '"' : q === "'" ? "'" : q === "(" ? ")" : null;
    if (!closer) return false;
    const last = lastWord[to - 1]!;
    return last > after && toks[last]!.c === closer;
  };
  const hide = (from: number, to: number) => {
    for (let k = from; k <= to; k++) toks[k]!.shown = false;
  };
  const openers: Array<[number, boolean]> = [];
  let k = 0;
  while (k < n) {
    if (isMark(toks[k], "[")) openers.push([k, k > 0 && isMark(toks[k - 1], "!")]);
    else if (isMark(toks[k], "]")) {
      const top = openers.pop();
      if (top) {
        const [o, picture] = top;
        const start = picture ? o - 1 : o;
        const end = k + 1 < n && isMark(toks[k + 1], "(") ? closeOf[k + 1]! : -1;
        if (end >= 0 && target(k + 2, end)) {
          hide(start, o);
          hide(k, end);
          k = end + 1;
          continue;
        }
        if (isMark(toks[k + 1], "[")) {
          // A reference's label holds no bracket: read to the next one, never past it.
          let m = k + 2;
          while (m < n && !isMark(toks[m], "]") && !isMark(toks[m], "[")) m++;
          if (m < n && isMark(toks[m], "]")) {
            hide(start, o);
            hide(k, m);
            k = m + 1;
            continue;
          }
        }
      }
    }
    k++;
  }
}

/** A run of one of `*`, `_` or `~` (`~~` only) that may open or close emphasis; what is left of it is `toks[lo..hi)`. */
type Delim = { c: string; n: number; lo: number; hi: number; open: boolean; close: boolean };

/**
 * Punctuation as CommonMark reads it for flanking: ASCII punctuation, and any other character that is neither a
 * letter, a digit, a space nor a control (Unicode punctuation and symbols: `—`, `“`, emoji).
 */
const punct = (c: string): boolean => ASCII_PUNCT.test(c) || (c.codePointAt(0)! > 0x7f && !WORDISH.test(c) && !WS.test(c) && !CONTROL.test(c));

/**
 * Emphasis and strikethrough: CommonMark's delimiter runs, the nearest opener that fits taking each closer, a run with
 * space on both sides (`2 * 3`) or inside a word for `_` (`foo_bar`) never either.
 */
function emphasis(toks: Tok[]): void {
  const n = toks.length;
  const delims: Delim[] = [];
  for (let k = 0; k < n; ) {
    const t = toks[k]!;
    if (!(t.live && t.shown && (t.c === "*" || t.c === "_" || t.c === "~"))) {
      k++;
      continue;
    }
    let end = k;
    while (end < n && toks[end]!.live && toks[end]!.shown && toks[end]!.c === t.c) end++;
    const len = end - k;
    const before = k === 0 ? " " : toks[k - 1]!.c;
    const after = end === n ? " " : toks[end]!.c;
    const left = !space(after) && (!punct(after) || space(before) || punct(before));
    const right = !space(before) && (!punct(before) || space(after) || punct(after));
    const open = t.c === "_" ? left && (!right || punct(before)) : left;
    const close = t.c === "_" ? right && (!left || punct(after)) : right;
    if ((open || close) && (t.c !== "~" || len === 2)) delims.push({ c: t.c, n: len, lo: k, hi: end, open, close });
    k = end;
  }
  const m = delims.length;
  // The list of openers still in play, as links back: one used up or passed over leaves it in one step.
  const prev = new Int32Array(m);
  for (let i = 0; i < m; i++) prev[i] = i - 1;
  const kind = (c: string) => (c === "*" ? 0 : c === "_" ? 1 : 2);
  const bottom = new Int32Array(18).fill(-1);
  const slot = (d: Delim) => kind(d.c) * 6 + (d.open ? 3 : 0) + (d.n % 3);
  // Moving on from `cur`: it stays in the list for later closers only while it may still open.
  const leave = (cur: number) => {
    const d = delims[cur]!;
    if (cur + 1 < m && (!d.open || d.lo === d.hi)) prev[cur + 1] = prev[cur]!;
  };
  let cur = 0;
  while (cur < m) {
    const d = delims[cur]!;
    if (!d.close || d.lo === d.hi) {
      leave(cur);
      cur++;
      continue;
    }
    const floor = bottom[slot(d)]!;
    let j = prev[cur]!;
    let found = -1;
    while (j >= 0 && j > floor) {
      const o = delims[j]!;
      if (o.c === d.c && o.open && o.lo < o.hi && fits(o, d)) {
        found = j;
        break;
      }
      j = prev[j]!;
    }
    if (found < 0) {
      bottom[slot(d)] = prev[cur]!;
      leave(cur);
      cur++;
      continue;
    }
    const o = delims[found]!;
    const used = d.c === "~" || (o.hi - o.lo >= 2 && d.hi - d.lo >= 2) ? 2 : 1;
    o.hi -= used;
    for (let k = o.hi; k < o.hi + used; k++) toks[k]!.shown = false;
    for (let k = d.lo; k < d.lo + used; k++) toks[k]!.shown = false;
    d.lo += used;
    // Every run between them is passed over, and the opener too once used up.
    prev[cur] = o.lo === o.hi ? prev[found]! : found;
    if (d.lo === d.hi) {
      leave(cur);
      cur++;
    }
  }
}

/**
 * Whether opener `o` may take closer `d`: `~~` only with `~~`; and CommonMark's rule of 3 (a run that both opens and
 * closes is no match for one whose lengths sum to a multiple of 3, unless both are).
 */
function fits(o: Delim, d: Delim): boolean {
  if (d.c === "~") return o.hi - o.lo === 2 && d.hi - d.lo === 2;
  return !((o.open && o.close) || (d.open && d.close)) || (o.n + d.n) % 3 !== 0 || (o.n % 3 === 0 && d.n % 3 === 0);
}
