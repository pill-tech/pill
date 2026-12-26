// Pure helpers the code, Markdown and media adapters share: a Markdown document cut into prose and fenced Mermaid
// diagrams, its outline from its headings, a waveform's peaks, and line-range picking. No page: the tests load it.

import type { OutlineItem } from "./types";
import { textSelector } from "./selectors";

/**
 * A part of a Markdown document: prose, a diagram, or a window of a fenced block too long to draw as one (`code`, plain).
 * `joins`: it goes on with the part before it, as one block of the document's; `ends`: the last window of its block.
 */
export type MdPart = { t: "md"; text: string; start: number; joins?: boolean } | { t: "code"; text: string; start: number; joins?: boolean; ends?: boolean } | { t: "mermaid"; source: string; start: number };

const FENCE = /^( {0,3})(`{3,}|~{3,})[ \t]*([^\s`]*)[^\n]*$/;

/**
 * A Markdown document as its prose and its ```` ```mermaid ```` diagrams, in order, each with its UTF-16 offset in the
 * document. Other fenced blocks stay in the prose (an unclosed fence runs to the end, as CommonMark reads it). Blank
 * lines alone (between two diagrams, before the first, after the last) are no part: an empty one would be drawn as a
 * gap of its own.
 */
export function splitMermaid(src: string): MdPart[] {
  const parts: MdPart[] = [];
  const lines = src.split("\n");
  let at = 0;
  let proseStart = 0;
  let prose = "";
  let i = 0;
  const flush = () => {
    if (prose.trim()) parts.push({ t: "md", text: prose, start: proseStart });
    prose = "";
  };
  while (i < lines.length) {
    const line = lines[i]!;
    const m = FENCE.exec(line);
    if (m) {
      const fence = m[2]!;
      const lang = m[3]!.toLowerCase();
      const open = at;
      let j = i + 1;
      let pos = at + line.length + 1;
      const body: string[] = [];
      let closed = false;
      while (j < lines.length) {
        const l = lines[j]!;
        if (new RegExp(`^ {0,3}${fence[0] === "`" ? "`" : "~"}{${fence.length},}\\s*$`).test(l)) {
          closed = true;
          break;
        }
        body.push(l);
        pos += l.length + 1;
        j++;
      }
      const block = lines.slice(i, closed ? j + 1 : j).join("\n");
      if (lang === "mermaid") {
        flush();
        parts.push({ t: "mermaid", source: body.join("\n"), start: open });
        proseStart = pos + (closed ? lines[j]!.length + 1 : 0);
      } else {
        if (!prose) proseStart = open;
        prose += block + (j + 1 < lines.length || !closed ? "\n" : "");
      }
      at = pos + (closed ? lines[j]!.length + 1 : 0);
      i = closed ? j + 1 : j;
      continue;
    }
    if (!prose) proseStart = at;
    prose += line + (i + 1 < lines.length ? "\n" : "");
    at += line.length + 1;
    i++;
  }
  flush();
  return parts;
}

/**
 * A Markdown document as the parts its Preview draws: its prose and diagrams (`splitMermaid`), and a long one's prose a
 * part at a time (`splitLong`). A Windows line end (CRLF) is read as `\n`, as Markdown reads it: a `\r` left on a line
 * hides a fence's close and a table's rule from the cutting. So each part's `start` is its place in the text with those
 * ends read so, never in the file's own: a note is found by its words in the document itself (`textSelector`).
 */
export function previewParts(src: string, long: boolean): MdPart[] {
  const parts = splitMermaid(src.replace(/\r\n/g, "\n"));
  return long ? parts.flatMap((p) => splitLong(p)) : parts;
}

/** About how long each part of a long document is (`splitLong`): a few screens, drawn in a frame or two. */
export const PART_CHARS = 48 << 10;
/** A link's address set apart from its words (`[label]: https://…`): not a footnote's text, which is drawn. */
const LINK_DEF = /^ {0,3}\[([^\]^][^\]]*)\]:[ \t]*\S/;
/** A line that goes on with the list, quote, table or indented block above a blank line, so no part starts at it. */
const GOES_ON = /^(?:[ \t]|[-*+][ \t]|\d{1,9}[.)][ \t]|>|\|)/;
/** A list's item: its indent, its marker (a bullet, or a number and its mark), and the room after it. */
const ITEM = /^( {0,3})(?:([-*+])|(\d{1,9})([.)]))([ \t]+|$)/;
/** A rule across the page (`* * *`), which reads as an item but is none. */
const RULE = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
/** The line under a table's head (`|---|:--:|`). No two runs of spaces stand side by side in it, so a line of many is read once. */
const TABLE_RULE = /^ {0,3}(?=[^|]*\|)\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*(?:\|[ \t]*)?$/;
/** A line that starts another block, so ends a table with no blank line between. */
const STARTS_BLOCK = /^ {0,3}(?:#{1,6}(?:[ \t]|$)|>|`{3,}|~{3,}|[-*+][ \t]|\d{1,9}[.)][ \t])/;

/** A link's label as Markdown matches it: case and runs of spaces aside. */
const labelOf = (s: string): string => s.trim().replace(/\s+/g, " ").toLowerCase();

/** Where a part of a long run of prose starts, and what makes it read on from the part before it. */
interface Cut {
  at: number;
  /** Drawn right under the part before it: they are one block of the document's. */
  joins: boolean;
  /** The table's head and rule, said again over its later rows. */
  head?: string;
  /** The number the list's first item here has, however the source numbers it. */
  number?: number;
}

/** A line and where it starts. */
type Line = { text: string; at: number };

const linesAt = (text: string): Line[] => {
  let at = 0;
  return text.split("\n").map((t) => {
    const line = { text: t, at };
    at += t.length + 1;
    return line;
  });
};

/** The fence a line opens (its mark, how long and how far in), or null. */
function fenceAt(line: string): { mark: string; length: number; indent: number } | null {
  const f = /^( {0,3})(`{3,}|~{3,})(.*)$/.exec(line);
  if (!f || (f[2]![0] === "`" && f[3]!.includes("`"))) return null;
  return { mark: f[2]![0]!, length: f[2]!.length, indent: f[1]!.length };
}
/** Whether a line closes `fence`. */
function closes(fence: { mark: string; length: number }, line: string): boolean {
  const f = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(line);
  return !!f && f[1]![0] === fence.mark && f[1]!.length >= fence.length;
}

/**
 * A long run of prose as parts of about `PART_CHARS`, so a document of any size is drawn a part at a time and never holds
 * the page. Cut at a blank line outside a fenced block, before a line that starts afresh; and where one block runs on
 * past that, inside it:
 *
 * - a fenced block past twice the length is drawn as plain text a window at a time (`code`), cut after whole lines;
 * - a table between two rows, its head said again over each part;
 * - a list between two of its own items, a numbered one going on from its number;
 * - anything else (one item, a quote or a paragraph that long) at the end of a line, and a line that long at a space,
 *   but for one with a picture written in it (`;base64,`), which stays whole.
 *
 * A link whose address is set apart elsewhere in the document takes that line along, so it still leads where it says.
 */
export function splitLong(part: MdPart, most = PART_CHARS): MdPart[] {
  if (part.t !== "md" || part.text.length <= most) return [part];
  const src = part.text;
  const lines = linesAt(src);
  const defs = new Map<string, string>();
  const out: MdPart[] = [];
  /** The prose from `from` to `to`, as its own parts. */
  const prose = (from: number, to: number, own: readonly Line[]) => {
    if (!src.slice(from, to).trim()) return;
    out.push(...proseParts(src, from, to, own, most));
  };
  let from = 0;
  let own: Line[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    const fence = fenceAt(line.text);
    if (!fence) {
      const def = LINK_DEF.exec(line.text);
      if (def && !defs.has(labelOf(def[1]!))) defs.set(labelOf(def[1]!), line.text);
      own.push(line);
      continue;
    }
    let end = i + 1;
    while (end < lines.length && !closes(fence, lines[end]!.text)) end++;
    const bodyAt = line.at + line.text.length + 1;
    const bodyEnd = end < lines.length ? lines[end]!.at : src.length;
    if (bodyEnd - bodyAt > 2 * most) {
      prose(from, line.at, own);
      out.push(...codeWindows(src, bodyAt, bodyEnd, fence.indent, most));
      from = end < lines.length ? lines[end]!.at + lines[end]!.text.length + 1 : src.length;
      own = [];
    } else for (let j = i; j <= Math.min(end, lines.length - 1); j++) own.push(lines[j]!);
    i = end;
  }
  prose(from, src.length, own);
  return out.map((p) => ({ ...p, start: part.start + p.start, ...(p.t === "md" && defs.size ? { text: withDefs(p.text, defs) } : {}) }));
}

/** A fenced block's text as windows of about `most`, each cut after a whole line (or inside one longer than that). */
function codeWindows(src: string, from: number, to: number, indent: number, most: number): MdPart[] {
  const out: MdPart[] = [];
  // Its last line's own end is the block's, never an empty line under it.
  const last = src[to - 1] === "\n" ? to - 1 : to;
  const dedent = indent ? new RegExp(`^ {1,${indent}}`, "gm") : null;
  for (let at = from; at < last; ) {
    let end = Math.min(last, at + most);
    if (end < last) {
      const line = src.lastIndexOf("\n", end - 1);
      if (line > at) end = line + 1;
      // Never between the two halves of one character.
      else if (/[\ud800-\udbff]/.test(src[end - 1]!)) end--;
    }
    const text = src.slice(at, end);
    out.push({ t: "code", text: dedent ? text.replace(dedent, "") : text, start: at, ...(at > from ? { joins: true } : {}), ...(end >= last ? { ends: true } : {}) });
    at = end;
  }
  return out;
}

/** A run of prose with no fenced block past `2 * most` in it, cut into its parts (`splitLong`). */
function proseParts(src: string, from: number, to: number, lines: readonly Line[], most: number): MdPart[] {
  const cuts: Cut[] = [{ at: from, joins: false }];
  let start = from;
  const cut = (c: Cut) => {
    cuts.push(c);
    start = c.at;
    soft = null;
  };
  /** The first place inside the block under way that a part could end at, once a part's length was in. */
  let soft: Cut | null = null;
  let fence: ReturnType<typeof fenceAt> = null;
  let table: string | null = null;
  let list: { inner: number; mark: string; first: number; n: number } | null = null;
  let blank = false;
  let before = "";
  for (const { text: line, at } of lines) {
    const empty = !line.trim();
    if (fence) {
      if (closes(fence, line)) fence = null;
      blank = false;
      before = line;
      continue;
    }
    // What this line is to the block under way.
    if (table !== null && (empty || STARTS_BLOCK.test(line))) table = null;
    const item = RULE.test(line) ? null : ITEM.exec(line);
    const mark = item ? (item[2] ?? item[4]!) : "";
    let sibling = false;
    if (list) {
      const indent = /^ */.exec(line)![0].length;
      if (item && item[1]!.length < list.inner && mark === list.mark) {
        sibling = true;
        list.n++;
      } else if (!empty && indent < list.inner && !/^\t/.test(line) && (blank || STARTS_BLOCK.test(line) || RULE.test(line))) list = null;
    }
    const here: Cut | null = table !== null ? { at, joins: true, head: table } : sibling ? { at, joins: true, ...(item![3] ? { number: list!.first + list!.n } : {}) } : null;
    if (blank && !empty && at - start >= most && !GOES_ON.test(line)) cut({ at, joins: false });
    // The block runs on: the part ends where it first could have.
    else if (soft && at - start >= 2 * most) cut(soft);
    // Never one that holds a picture's own bytes (`data:…;base64,`): cut from what names it, they are drawn as words.
    const endless = line.length > 2 * most && !line.includes(";base64,");
    if (here && !endless && at - start >= most && at - start < 2 * most) soft ??= here;
    else if (!empty && at > start && (endless || at - start >= 2 * most)) cut(here ?? { at, joins: !blank });
    // A line as long as several parts, which starts one of its own: cut at a space, the last in a part's length or else the first after it.
    while (endless && at + line.length - start > 2 * most) {
      let space = src.lastIndexOf(" ", start + most);
      if (space <= start) space = src.indexOf(" ", start + most);
      if (space < 0 || space + 1 >= at + line.length) break;
      cut({ at: space + 1, joins: true });
    }
    if (!list && item) list = { inner: item[0].length || 2, mark, first: item[3] ? Number(item[3]) : 0, n: 0 };
    if (table === null && !list && before.includes("|") && TABLE_RULE.test(line)) table = `${before}\n${line}\n`;
    fence = fenceAt(line);
    blank = empty;
    before = line;
  }
  return cuts.flatMap((c, i): MdPart[] => {
    const text = src.slice(c.at, cuts[i + 1]?.at ?? to);
    if (!text.trim()) return [];
    return [{ t: "md", text: c.head ? c.head + text : c.number !== undefined ? numbered(text, c.number) : c.joins ? outdent(text) : text, start: c.at, ...(c.joins ? { joins: true } : {}) }];
  });
}

/** A list's later items, the first of them numbered `n`: its own lines move in or out with its number's width. */
function numbered(text: string, n: number): string {
  const m = ITEM.exec(text);
  if (!m?.[3]) return text;
  const by = String(n).length - m[3].length;
  const lines = text.split("\n");
  lines[0] = `${m[1]}${n}${lines[0]!.slice(m[1]!.length + m[3].length)}`;
  for (let i = 1; by !== 0 && i < lines.length; i++) {
    const next = ITEM.exec(lines[i]!);
    if (next && next[1]!.length < m[0].length) break;
    if (by > 0 && /^ /.test(lines[i]!)) lines[i] = " ".repeat(by) + lines[i];
    else if (by < 0) lines[i] = lines[i]!.replace(new RegExp(`^ {1,${-by}}`), "");
  }
  return lines.join("\n");
}

/** A part cut from the middle of a block, moved out by its first line's indent: never read as an indented code block. */
function outdent(text: string): string {
  const indent = /^ */.exec(text)![0].length;
  return indent ? text.replace(new RegExp(`^ {1,${indent}}`, "gm"), "") : text;
}

/** `text` with the link addresses its own words name but that stand in another part, after it (drawn as nothing). */
function withDefs(text: string, defs: ReadonlyMap<string, string>): string {
  const want = new Set<string>();
  for (const m of text.matchAll(/\[([^\]\n]{1,300})\]/g)) {
    const def = defs.get(labelOf(m[1]!));
    if (def !== undefined) want.add(def);
  }
  const missing = [...want].filter((def) => !text.includes(def));
  return missing.length ? `${text}\n\n${missing.join("\n")}\n` : text;
}

/** A heading's text as a reader sees it: inline marks (`**`, `_`, `` ` ``, links) taken off. */
const plainHeading = (s: string): string =>
  s
    .replace(/\s+#+\s*$/, "")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[*_`~]/g, "")
    .trim();

/** A Markdown document's outline: its ATX headings (`#` to `######`) outside fenced blocks, each pointing at its text. */
export function markdownOutline(src: string): OutlineItem[] {
  const out: OutlineItem[] = [];
  let fence: string | null = null;
  let at = 0;
  for (const line of src.split("\n")) {
    const f = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (f) {
      if (fence === null) fence = f[1]![0]!;
      else if (f[1]![0] === fence) fence = null;
    } else if (fence === null) {
      const h = /^ {0,3}(#{1,6})[ \t]+(.+)$/.exec(line);
      if (h) {
        const title = plainHeading(h[2]!);
        if (title) {
          const textAt = at + line.indexOf(h[2]!);
          const sel = textSelector(h[2]!.replace(/\s+#+\s*$/, ""), src, textAt);
          out.push({ id: `h${out.length}`, title, depth: h[1]!.length, ...(sel ? { selector: sel } : {}) });
        }
      }
    }
    at += line.length + 1;
  }
  return out;
}

/**
 * A waveform's bars from decoded samples: `bars` peaks, each the largest magnitude in its slice of the (first)
 * channel, in `[0, 1]`. Strides over long slices so a long file stays quick.
 */
export function peaksOf(samples: ArrayLike<number>, bars: number): number[] {
  const n = Math.max(1, Math.floor(bars));
  const out = new Array<number>(n).fill(0);
  const len = samples.length;
  if (len === 0) return out;
  const per = len / n;
  for (let b = 0; b < n; b++) {
    const from = Math.floor(b * per);
    const to = Math.min(len, Math.max(from + 1, Math.floor((b + 1) * per)));
    const step = Math.max(1, Math.floor((to - from) / 512));
    let peak = 0;
    for (let i = from; i < to; i += step) {
      const v = Math.abs(samples[i] ?? 0);
      if (v > peak) peak = v;
    }
    out[b] = Math.min(1, peak);
  }
  return out;
}

/** Plain bars where a waveform can't be decoded (too large, or the browser can't): a steady, quiet shape, not data. */
export function fallbackPeaks(bars: number): number[] {
  return Array.from({ length: Math.max(1, Math.floor(bars)) }, (_, i) => 0.35 + 0.15 * Math.sin(i * 0.7) * Math.sin(i * 0.13));
}

/** A position along a timeline (`x` of `width`) as seconds of `duration`, held inside it. */
export function seekAt(x: number, width: number, duration: number): number {
  if (!(width > 0) || !(duration > 0) || !Number.isFinite(x)) return 0;
  return Math.min(duration, Math.max(0, (x / width) * duration));
}

/** The playback rates offered, slowest to fastest. */
export const RATES = [0.5, 0.75, 1, 1.25, 1.5, 2] as const;

/** A line range picked by click and shift-click: a click starts a new range, a shift-click stretches the last one. */
export function pickLines(prev: { start: number; end: number } | null, line: number, shift: boolean): { start: number; end: number } {
  const l = Math.max(1, Math.floor(line));
  if (!shift || !prev) return { start: l, end: l };
  return { start: Math.min(prev.start, l), end: Math.max(prev.start, l) };
}

/** Lines `start..end` (1-based, inclusive) of a text. */
export function linesOf(text: string, start: number, end: number): string {
  return text.split("\n").slice(Math.max(0, start - 1), Math.max(0, end)).join("\n");
}

/**
 * Where a choice sits among the copies of its quote in what the reader sees: `full` is the drawn text, `start` the
 * choice's UTF-16 offset in it. Null when the quote is not there at that offset (nothing to count by).
 */
export function renderedOccurrence(full: string, exact: string, start: number): { occurrence: number; of: number } | null {
  if (!exact) return null;
  const hits: number[] = [];
  for (let i = full.indexOf(exact); i !== -1 && hits.length < 1000; i = full.indexOf(exact, i + 1)) hits.push(i);
  const occurrence = hits.indexOf(start);
  return occurrence === -1 ? null : { occurrence, of: hits.length };
}

/**
 * The scale a PDF page's canvas is drawn at: the device's pixel ratio, or less when that would make more than
 * `maxPixels` pixels (then CSS scales the canvas up to the page's size: softer, never blank).
 */
export function canvasScale(cssWidth: number, cssHeight: number, dpr: number, maxPixels: number): number {
  const ratio = Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
  const area = Math.max(1, cssWidth) * Math.max(1, cssHeight);
  return Math.min(ratio, Math.sqrt(maxPixels / area));
}

/** From this width a PDF's tool row holds its Find field on its one line, under a finger too and with what it found beside it (px). */
export const PDF_FIND_INLINE_MIN = 760;

/**
 * Whether a PDF's Find is asked for by its glyph (the field then a second line, drawn only while it is asked for) rather
 * than standing in the row: always on a phone, and wherever the row is too narrow to hold the field beside the pages and
 * the zoom (the Side Panel, a tablet upright, a side of Compare). A row not yet measured is taken as narrow: a row with
 * the glyph is one line at any width, so the row never changes its height once it is measured.
 */
export function pdfFindOnAsk(placement: string, rowWidth: number): boolean {
  return placement === "mobile" || !(rowWidth >= PDF_FIND_INLINE_MIN);
}

/** A diff hunk's line ranges, as `@pierre/diffs` reads them (`additionStart`/`deletionStart` are 1-based lines). */
export type HunkRange = { additionStart?: number; additionCount?: number; deletionStart?: number; deletionCount?: number };

/**
 * Which side of a diff a note on line `line` sits on: the new side where that line is in a hunk's new lines, else the
 * old side where it is among its old ones (a note made on a removed line), else the new side.
 */
export function diffSide(hunks: readonly HunkRange[] | undefined, line: number): "additions" | "deletions" {
  const within = (start?: number, count?: number) => start !== undefined && count !== undefined && line >= start && line < start + count;
  if (!hunks?.length) return "additions";
  if (hunks.some((h) => within(h.additionStart, h.additionCount))) return "additions";
  if (hunks.some((h) => within(h.deletionStart, h.deletionCount))) return "deletions";
  return "additions";
}
