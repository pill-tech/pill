// The document editor's logic, apart from its view: the engine's drawn blocks matched to the blocks `crates/office`
// numbers (the indices every edit addresses), runs as styled spans, what a selection is already formatted as, a
// table's cells, the outline, and the places the capability map keeps as they are. And what the Docs / Word chrome
// reads (below "Docs / Word parity"): the file's styles and lists, sizes and colours, the word count, the word at a
// caret, what Clear formatting sends, and the shortcuts.

import type { OutlineItem } from "../adapterContract";
import { decodeText } from "../adapters/textEdit";
import { boxLine, cellLeft, cellSpanOps, cellWrite, codePointOffset, isRtlText, respan, restretch, spansText, tableCellOps, tableCellRangeOps, type CellSpan, type CellWrite, type HeldWords } from "./officeOps";
import type { DocBlock, DocComment, DocTable, LinkSpan, OfficePatch, ParagraphFormat, RunFormat } from "./officeTypes";
import { blockText, headingLevel, type EngineBlock } from "./sheetModel";
import { symbolChar } from "./symbolFonts";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

/** A run's formatting as the engine draws it (`RunStyle`, the fields taken). */
export interface EngineRunStyle {
  b?: boolean;
  i?: boolean;
  /** Underline kind (`single`, `double`…) or `none`. */
  u?: string;
  strike?: boolean;
  dstrike?: boolean;
  /** `RRGGBB` or `#RRGGBB`. */
  color?: string;
  /** Size in points (`w:sz` halved). */
  sz?: number;
  /** The run's font (`w:rFonts`), by name. */
  font?: string;
  /** Its highlight (`w:highlight`) as the engine draws it: `#rrggbb`. */
  hl?: string;
  /** Its shading (`w:shd`), `#rrggbb`: Google Docs writes a highlight as one. */
  shd?: string;
}

/** A run's tracked change as the engine says it: its revision's own id and author; `mv`, one end of a move. */
export interface EngineChange {
  k: "ins" | "del";
  id?: string;
  author?: string;
  mv?: boolean;
}

export interface EngineRun {
  t: string;
  text?: string;
  s?: EngineRunStyle;
  tc?: EngineChange;
  /** A link's target (`w:hyperlink`): outside, or `lk` a bookmark in the file. */
  href?: string;
  lk?: string;
  /** The text is a field's result (`fld` its instruction, `fn` its number): the next field update writes it. */
  fld?: string;
  fn?: number;
  /** The comment threads whose range covers it. */
  cm?: string[];
  /** Formatting the person changed (`d`) and source properties `s` does not hold (`rp`): two runs differing in either are formatted apart. */
  d?: Record<string, unknown>;
  rp?: string;
  /** A symbol font's character by its code (`w:sym`, Insert Symbol), in a run whose `t` is `ref`: no part of the text. */
  sym?: { font?: string; char?: string };
  /** Where it is in the file: its paragraph (one cut in two by a page's end has the same), and its run there. */
  src?: number[];
}

/** A body block as the engine streams it (`docx:blocks`), loosely: the fields the editor reads. */
export interface EngineDocBlock {
  t: string;
  pid?: number;
  sid?: string;
  runs?: EngineRun[];
  /**
   * Its paragraph properties: alignment, direction, the left indent (`indL`, points) and the line spacing (`line`: a
   * multiple of single when `lineRule` is `auto`, else points).
   */
  ps?: { align?: string; bidi?: boolean; indL?: number; line?: number; lineRule?: string; bBottom?: { style?: string } };
  ro?: boolean;
  lst?: "bullet" | "number";
  ilvl?: number;
  /** A list item's marker as the file numbers it (its start, restarts, format, a style's list): what Pages prints too. */
  marker?: { text?: string; s?: EngineRunStyle; tab?: boolean };
  /** `src`: the row and the cell (`w:tc`) of it in the file, which one that goes on a merge from above, left out here, still counts in. */
  rows?: { cells: { blocks: EngineDocBlock[]; src?: number[] }[] }[];
}

/**
 * The engine's cell for the file's `col` of a row that `crates/office` reads `cells` cells in (unsaid: not looked at);
 * none for one that goes on a merge from above, which the engine leaves out, nor for any where it reads more cells.
 */
function engineCell(table: EngineDocBlock | null | undefined, row: number, col: number, cells?: number) {
  const all = table?.rows?.[row]?.cells ?? [];
  if (!all.some((c) => c.src)) return cells === undefined || all.length === cells ? all[col] : undefined;
  return cells === undefined || all.every((c) => (c.src?.[1] ?? cells) < cells) ? all.find((c) => c.src?.[1] === col) : undefined;
}

/** Paragraphs looked ahead at when the engine's next one does not read as the block expected (a split, an extra). */
const LOOKAHEAD = 3;

const textOf = (b: EngineDocBlock) => blockText(b as EngineBlock);

/**
 * The engine block drawn for each `crates/office` block, in order: a paragraph is taken only when its text reads the
 * same (so its runs cover exactly the text the edits count in), else null and the plain text is drawn. Tables keep the
 * two lists in step; section breaks and anything else the engine adds are skipped.
 */
export function alignBlocks(blocks: readonly DocBlock[], engine: readonly EngineDocBlock[]): (EngineDocBlock | null)[] {
  const out: (EngineDocBlock | null)[] = [];
  let j = 0;
  const nextOf = (t: string, from: number) => {
    for (let k = from; k < engine.length; k++) if (engine[k]!.t === t) return k;
    return -1;
  };
  for (let i = 0; i < blocks.length; i++) {
    const b = blocks[i]!;
    const want = b.kind === "table" ? "tbl" : "p";
    const first = nextOf(want, j);
    if (first < 0) {
      out.push(null);
      continue;
    }
    if (want === "tbl") {
      out.push(engine[first]!);
      j = first + 1;
      continue;
    }
    let hit = -1;
    for (let k = first, seen = 0; k >= 0 && seen <= LOOKAHEAD; k = nextOf("p", k + 1), seen++) {
      if (textOf(engine[k]!) === b.text) {
        hit = k;
        break;
      }
    }
    if (hit >= 0) {
      out.push(engine[hit]!);
      j = hit + 1;
    } else {
      out.push(null);
      // The engine's paragraph is one of the next blocks (this one is missing from what it drew): keep it for them.
      // Otherwise it is this paragraph, drawn differently: step past it.
      const seen = textOf(engine[first]!);
      const later = blocks.slice(i + 1, i + 2 + LOOKAHEAD).some((x) => x.kind !== "table" && x.text === seen);
      if (!later) j = first + 1;
    }
  }
  return out;
}

/** Two values as the engines send them (plain data), the same throughout. */
function sameData(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => k in b && sameData((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
}

/**
 * `next`, each item that says what the one before it in its place did (`was`) being that same object: both engines send
 * the whole document again for every edit, and what is drawn from an object is drawn again only for another.
 */
export function keepSame<T>(was: readonly T[], next: readonly T[]): T[] {
  return next.map((v, i) => (i < was.length && sameData(was[i], v) ? was[i]! : v));
}

/**
 * Whether `now` is the paragraph that stood in its place before an edit (`was`), its words changed. Where blocks came or
 * went (`moved`) the place says little: only one whose words were added to or cut is the same, never a new empty one.
 */
export function sameParagraph(was: DocBlock | undefined, now: DocBlock, moved: boolean): boolean {
  if (was?.kind !== "paragraph" || now.kind !== "paragraph") return false;
  return !moved || (!!was.text && !!now.text && (was.text.startsWith(now.text) || now.text.startsWith(was.text)));
}

/** A paragraph as last drawn without its words (they changed since): its marker, its indent and its side. */
export const unworded = (e: EngineDocBlock | null | undefined): EngineDocBlock | null => (e?.t === "p" ? { ...e, runs: undefined } : null);

const HEX = /^#?([0-9a-f]{6})$/i;

/** A run's formatting as `style` text: weight, slant, lines, a checked colour and a checked size; nothing else. */
export function runCss(s: EngineRunStyle | undefined): string {
  if (!s) return "";
  const parts: string[] = [];
  if (s.b) parts.push("font-weight:700");
  if (s.i) parts.push("font-style:italic");
  const lines = [s.u && s.u !== "none" ? "underline" : "", s.strike || s.dstrike ? "line-through" : ""].filter(Boolean);
  if (lines.length) parts.push(`text-decoration:${lines.join(" ")}`);
  const m = s.color ? HEX.exec(s.color) : null;
  if (m) parts.push(`color:#${m[1]}`);
  const pt = runSizePt(s);
  if (pt !== null) parts.push(`font-size:${pt}pt`);
  const family = fontStackCss(s.font);
  if (family) parts.push(`font-family:${family}`);
  const mark = s.hl ? HEX.exec(s.hl) : s.shd ? HEX.exec(s.shd) : null;
  if (mark) parts.push(`background-color:#${mark[1]}`);
  return parts.join(";");
}

/**
 * A symbol drawn among a paragraph's words: its character, null for one no table knows (its place is marked). `tc`: the
 * tracked change its own run is in; the words round it do not tell.
 */
export interface DrawnSymbol {
  char: string | null;
  tc?: EngineChange;
}

/** A run drawn. One that is a symbol (`sym`) has no text: the words' offsets, copies and Find never meet it. */
export interface DrawnRun {
  text: string;
  css: string;
  sym?: DrawnSymbol;
}

/**
 * A run that is a symbol, as drawn; null for any other. It takes its run's look but not its font, a symbol font or one
 * the page may not have: the stylesheet gives it the one that draws it.
 */
const drawnSymbol = (r: EngineRun): DrawnRun | null =>
  r.t === "ref" && r.sym ? { text: "", css: runCss(r.s && { ...r.s, font: undefined }), sym: { char: symbolChar(r.sym.font, r.sym.char), ...(r.tc ? { tc: r.tc } : {}) } } : null;

/** The runs drawn: text runs and symbols, a tracked deletion left out (it is not the document's text). */
export function shownRuns(b: EngineDocBlock | null | undefined): DrawnRun[] {
  return (b?.runs ?? []).flatMap((r): DrawnRun[] => {
    if (r.tc?.k === "del") return [];
    const symbol = drawnSymbol(r);
    if (symbol) return [symbol];
    return r.t === "text" && r.text ? [{ text: r.text, css: runCss(r.s) }] : [];
  });
}

/** Words and symbols one tracked change struck, side by side. */
export interface StruckRuns {
  /** Where they stood in the paragraph's text (UTF-16), and how many of the symbols kept there are before them. */
  at: number;
  after: number;
  tc: EngineChange;
  runs: DrawnRun[];
}

/**
 * What a paragraph's runs say of its changes that its text does not: what was struck, in order, and the symbols kept,
 * each by where it stands. Nothing where the runs do not read as `text` (an edit is ahead of the engine).
 */
export function trackedRuns(b: EngineDocBlock | null | undefined, text: string): { struck: StruckRuns[]; symbols: { at: number; tc?: EngineChange }[] } {
  const struck: StruckRuns[] = [];
  const symbols: { at: number; tc?: EngineChange }[] = [];
  let said = "";
  let after = 0;
  /** The stretch the last run was struck in: a run that is kept ends it. */
  let open: StruckRuns | null = null;
  for (const r of b?.runs ?? []) {
    const run = drawnSymbol(r) ?? (r.t === "text" && r.text ? { text: r.text, css: runCss(r.s) } : null);
    if (!run) continue;
    if (r.tc?.k === "del") {
      if (!open || open.tc.id !== r.tc.id || open.tc.author !== r.tc.author || !open.tc.mv !== !r.tc.mv) struck.push((open = { at: said.length, after, tc: r.tc, runs: [] }));
      open.runs.push(run);
      continue;
    }
    open = null;
    if (run.sym) {
      symbols.push({ at: said.length, ...(r.tc ? { tc: r.tc } : {}) });
      after++;
    } else {
      said += run.text;
      after = 0;
    }
  }
  return said === text ? { struck, symbols } : { struck: [], symbols: [] };
}

/** Whether a paragraph holds a symbol that is the document's (one struck is not): with no words it is still not empty. */
export const holdsSymbol = (b: EngineDocBlock | null | undefined): boolean => !!b?.runs?.some((r) => r.t === "ref" && r.sym && r.tc?.k !== "del");

/**
 * The symbols alone, as the placeholder of the box their paragraph or cell opens in: seen until something is typed, and
 * never its value. None where it holds none with a character.
 */
export const keptSymbols = (runs: readonly DrawnRun[]): string | undefined => runs.map((r) => (r.sym?.char ? `${r.sym.char}\uFE0E` : "")).join("") || undefined;

/**
 * A table cell's words with the symbols among them, by the cell's place; none where it holds no symbol, or where the
 * engine's cell does not read as `text` (an open box is ahead of it). Its words take no look of their own, as every
 * cell's.
 */
export function cellSymbols(table: EngineDocBlock | null | undefined, row: number, col: number, cells: number, text: string): DrawnRun[] {
  const paras = engineCell(table, row, col, cells)?.blocks ?? [];
  if (!paras.some((p) => p.runs?.some((x) => x.sym))) return [];
  const out = paras.flatMap((p, i) => [...(i ? [{ text: "\n", css: "" }] : []), ...shownRuns(p).map((x) => (x.sym ? x : { text: x.text, css: "" }))]);
  return out.map((x) => x.text).join("") === text ? out : [];
}

/** Whether a run stands among a cell's words as no word of them: a symbol, a picture, a note's mark. */
const isMark = (r: EngineRun): boolean => r.t !== "text";
/** The link a run is in, told from any other beside it. Empty for none. */
const linkIn = (r: EngineRun): string => (r.href || r.lk ? JSON.stringify([r.href, r.lk, r.rp]) : "");
/** What the words of a run are in that is written apart from those round it: a link, a comment's range. Empty for neither. */
const heldIn = (r: EngineRun): string => (linkIn(r) || r.cm?.length ? JSON.stringify([linkIn(r), r.cm]) : "");

/** Stretches cut where comments on no words stand (`noted`), and as they were before that. */
const cutAt = (spans: readonly CellSpan[], noted: readonly { para: number; at: number }[]): CellSpan[] =>
  spans.flatMap((s) => {
    const letters = [...s.text];
    const cuts = [...new Set(noted.filter((n) => n.para === s.para && n.at >= s.start && n.at <= s.start + letters.length).map((n) => n.at - s.start))].sort((a, b) => a - b);
    return [0, ...cuts].map((at, k): CellSpan => ({ ...s, start: s.start + at, text: letters.slice(at, cuts[k]).join(""), ...(k ? { noted: true } : {}) }));
  });
const uncut = (spans: readonly CellSpan[]): CellSpan[] => {
  const out: CellSpan[] = [];
  for (const s of spans) {
    if (s.noted && out.length) out[out.length - 1] = { ...out[out.length - 1]!, text: out[out.length - 1]!.text + s.text };
    else out.push(s);
  }
  return out;
};

/**
 * The stretches of words in a table cell that holds more than plain ones (a symbol, a picture, a note's mark, a link, a
 * comment), cut at each of those and at the end of each line: what `cellSpanOps` writes in place. Null for any other
 * cell, written whole (`tableCellOps`). `text` is the cell as it reads now. A drawing still behind it says where those
 * were: its stretches are the ones last written (`left`) where they read so, else the words typed since fall round them
 * as they were written (`restretch`). `noted`: where comments stand on no words, which nothing drawn shows
 * (`commentPoints`), by paragraph and code point. In a merged row whose drawing does not say which cell is which
 * (`engineCell`), the cell is one stretch.
 */
export function cellSpans(table: EngineDocBlock | null | undefined, row: number, col: number, cells: number, text: string, left?: readonly CellSpan[] | null, noted: readonly { para: number; at: number }[] = []): CellSpan[] | null {
  const r = table?.rows?.[row];
  const marked = (blocks: readonly EngineDocBlock[]) => blocks.some((p) => p.runs?.some((x) => isMark(x) || (x.tc?.k !== "del" && heldIn(x))));
  if (!r) return null;
  const cell = engineCell(table, row, col, cells);
  if (!cell) return !text.includes("\n") && r.cells.some((c) => marked(c.blocks)) ? [{ para: 0, start: 0, text }] : null;
  const paras = cell.blocks;
  if (!(marked(paras) || noted.length) || paras.some((p) => p.t !== "p")) return null;
  // A paragraph drawn as two (a page ends in it) is one in the file: which one words are in is not known.
  const from = paras.flatMap((p) => p.runs?.find((x) => x.src)?.src?.[0] ?? []);
  if (new Set(from).size < from.length) return null;

  const drawn: CellSpan[] = [];
  paras.forEach((p, para) => {
    let [words, start, held, link] = ["", 0, "", ""];
    const links: string[] = [];
    const cut = (end: number) => {
      drawn.push({ para, start, text: words, ...(held ? { held: true } : {}), ...(link ? { link: links.indexOf(link) + 1 } : {}) });
      start += [...words].length + end;
      words = "";
    };
    /** On to words that are in something else. Between two links, and after the last, there is room for words that are in neither. */
    const turn = (to: string, into: string) => {
      if (to === held) return;
      cut(0);
      if (held && to && !(link && link === into)) {
        [held, link] = ["", ""];
        cut(0);
      }
      [held, link] = [to, into];
      if (link && !links.includes(link)) links.push(link);
    };
    for (const x of p.runs ?? []) {
      if (!isMark(x) && x.tc?.k === "del") continue;
      turn(heldIn(x), linkIn(x));
      if (isMark(x)) {
        cut(0);
        continue;
      }
      const lines = textOf({ t: "p", runs: [x] }).split("\n");
      lines.forEach((line, i) => {
        words += line;
        if (i < lines.length - 1) cut(1);
      });
    }
    turn("", "");
    cut(0);
  });
  if (spansText(drawn) === text) return cutAt(drawn, noted);
  const last = left && uncut(left);
  if (last && last.length === drawn.length && last.every((s, i) => s.para === drawn[i]!.para && s.link === drawn[i]!.link) && spansText(last) === text) return cutAt(last, noted);
  const now = respan(drawn, restretch(drawn, boxLine(text)));
  return spansText(now) === text ? cutAt(now, noted) : null;
}

/** Where the comments of a table's cell that stand on no words are (all of theirs taken out, or never any): `cellSpans`' `noted`. */
export const commentPoints = (comments: readonly DocComment[] | null | undefined, at: { block: number; row: number; col: number }): { para: number; at: number }[] =>
  (comments ?? []).flatMap(({ anchor: a }) => (a && a.block_index === at.block && a.row === at.row && a.col === at.col && a.start === a.end && a.end_block_index === undefined ? [{ para: a.para_index ?? 0, at: a.start }] : []));

/** An edit of a table cell: what it stages, and where the cell holds more than plain words the same edit in place. */
export interface CellEdit {
  ops: OfficePatch[];
  inPlace: CellWrite | null;
  /** The cell's stretches once `ops` are written (`cellSpans` takes them back); null where that is not known. */
  left: CellSpan[] | null;
}

/**
 * What writes `after` over a table cell that reads `before`: its whole text, or in place where it holds more than plain
 * words, which the engine never writes over (`cellSpans`, `cellSpanOps`). While changes are tracked a cell of one line is
 * written whole all the same: struck and put in, the words go round what stands there by themselves; `inPlace` is for
 * where the engine refuses that. Nothing where the cell already says it.
 */
export function planCellEdit(at: { block: number; row: number; col: number }, drawn: EngineDocBlock | null | undefined, cells: number, before: string, after: string, tracking: boolean, left?: readonly CellSpan[] | null, comments?: readonly DocComment[] | null): CellEdit {
  if (before === after) return { ops: [], inPlace: null, left: null };
  const spans = cellSpans(drawn, at.row, at.col, cells, before, left, commentPoints(comments, at));
  const inPlace = spans && cellWrite(at.block, at.row, at.col, spans, after);
  if (!inPlace || (tracking && !before.includes("\n"))) return { ops: tableCellOps(at.block, at.row, at.col, before, after), inPlace, left: null };
  return { ops: cellSpanOps(inPlace), inPlace, left: cellLeft(inPlace) };
}

/** Whether that writes anything (`planCellEdit`), asked at each key: told by the words alone, but where only line breaks differ. */
export const cellEdited = (before: string, after: string, edit: () => CellEdit): boolean => before !== after && (boxLine(before) !== boxLine(after) || edit().ops.length > 0);

export interface SelectionFormat {
  bold: boolean;
  italic: boolean;
  underline: boolean;
  strike: boolean;
}

/**
 * What the UTF-16 range `from..to` of a paragraph is formatted as throughout (all of it when the range is empty): a
 * toggle shows pressed only when every character is. Null when the engine gave no runs for it.
 */
export function selectionFormat(b: EngineDocBlock | null | undefined, from: number, to: number): SelectionFormat | null {
  const runs = (b?.runs ?? []).filter((r) => r.t === "text" && r.tc?.k !== "del" && r.text);
  if (!runs.length) return null;
  const lo = Math.min(from, to);
  const hi = Math.max(from, to);
  const whole = lo === hi;
  const f: SelectionFormat = { bold: true, italic: true, underline: true, strike: true };
  let at = 0;
  let any = false;
  for (const r of runs) {
    const start = at;
    const end = at + r.text!.length;
    at = end;
    if (!whole && (end <= lo || start >= hi)) continue;
    any = true;
    const s = r.s ?? {};
    f.bold &&= !!s.b;
    f.italic &&= !!s.i;
    f.underline &&= !!s.u && s.u !== "none";
    f.strike &&= !!(s.strike || s.dstrike);
  }
  return any ? f : null;
}

/** A table's cells as `crates/office` previews them: null where the preview stops (shown, not editable). */
export function tableGrid(t: DocTable | undefined): (string | null)[][] {
  if (!t) return [];
  const rows = Math.max(t.rows, t.preview.length);
  const cols = Math.max(t.cols, ...t.preview.map((r) => r.length), 0);
  return Array.from({ length: rows }, (_, r) => Array.from({ length: cols }, (_, c) => t.preview[r]?.[c] ?? null));
}

/** The headings, for the navigator: Title and Heading 1 to 6, by block. */
export function docOutline(blocks: readonly DocBlock[]): OutlineItem[] {
  const out: OutlineItem[] = [];
  for (const b of blocks) {
    if (b.kind !== "paragraph") continue;
    const level = headingLevel(b.style_id ?? undefined);
    const title = b.text.trim();
    if (!level || !title) continue;
    out.push({ id: `b${b.block_index}`, title: title.slice(0, 120), depth: level - 1 });
    if (out.length >= 500) break;
  }
  return out;
}

/** Whether the capability map (or the engine's own read-only mark) keeps a block as it is. */
export function blockLocked(locked: ReadonlySet<string>, blockIndex: number, engine?: EngineDocBlock | null): boolean {
  return locked.has(`block:${blockIndex}`) || !!engine?.ro;
}

/** The style a new paragraph after this one takes: the same, except after a heading or title (plain text then). */
export function nextParagraphStyle(styleId: string | null | undefined): string | undefined {
  if (!styleId || headingLevel(styleId) > 0) return undefined;
  return styleId;
}

/** The paragraph's text split at a UTF-16 caret: what stays, and what moves to a new paragraph after it. */
export function splitAt(text: string, caret: number): { head: string; tail: string } {
  let at = Math.max(0, Math.min(caret, text.length));
  // Never between the halves of a surrogate pair.
  const c = text.charCodeAt(at);
  if (at > 0 && at < text.length && c >= 0xdc00 && c <= 0xdfff) at -= 1;
  return { head: text.slice(0, at), tail: text.slice(at) };
}

/** The label of a paragraph style id in the style menu. */
export function styleLabel(styleId: string | null | undefined): string {
  const level = headingLevel(styleId ?? undefined);
  if (/^title$/i.test(styleId ?? "")) return t("deliverables.ed.title");
  if (level) return t("deliverables.ed.heading", { level: String(level) });
  return t("deliverables.ed.text");
}

/** Whether more of the texts open with a right-to-left letter than with a left-to-right one; null for as many of each (none). */
export function leansRtl(texts: Iterable<string>): boolean | null {
  let rtl = 0;
  let ltr = 0;
  for (const t of texts) {
    if (!/\p{L}/u.test(t)) continue;
    if (isRtlText(t)) rtl++;
    else ltr++;
  }
  return rtl === ltr ? null : rtl > ltr;
}

/** Whether the document mostly reads right to left, by its paragraphs. */
export function documentRtl(blocks: readonly DocBlock[]): boolean {
  return leansRtl(blocks.filter((b) => b.kind === "paragraph").map((b) => b.text)) === true;
}

export type ParagraphAlignment = "left" | "center" | "right" | "justify";

/**
 * The alignment a paragraph's tools show as on, or null when none is: what the engine says it is ("distribute" and
 * "both" read as justify), and left where it says none. A right-to-left paragraph shows only centre and justify: its
 * "left" is its start, drawn at the right, so neither side's tool is pressed for it. Nor is one for a paragraph with
 * neither a direction nor an alignment of its own that is drawn at the right (`dir`, `textDirection`: Arabic words, or
 * a number alone in an Arabic document); one set to the left stands there, and says so.
 */
export function alignmentShown(engine: EngineDocBlock | null | undefined, dir?: "rtl" | "ltr"): ParagraphAlignment | null {
  if (!engine) return null;
  const a = engine.ps?.align;
  if (a === "center" || a === "justify") return a;
  if (a === "distribute" || a === "both") return "justify";
  if (engine.ps?.bidi) return null;
  if (a === "right") return "right";
  if (a === undefined) return dir === "rtl" ? null : "left";
  return a === "left" ? "left" : null;
}

/**
 * The direction a new paragraph takes from the one it follows: the engine's own word for that paragraph when it has
 * one, else its text, else (an empty paragraph, or none) the document's.
 */
export function paragraphBidi(engine: EngineDocBlock | null | undefined, text: string | undefined, docRtl: boolean): boolean {
  if (typeof engine?.ps?.bidi === "boolean") return engine.ps.bidi;
  if (text && /\p{L}/u.test(text)) return isRtlText(text);
  return docRtl;
}

/** How words are laid out on the page: the side they start from, and whether they are kept left to right within it. */
export interface TextDirection {
  dir: "rtl" | "ltr";
  /** A figure or a sign alone at a right-to-left start: it stands at the right but reads left to right (`-42`, never `42-`). */
  isolate: boolean;
}

/**
 * The direction a paragraph or a table cell is drawn in: the file's own word for it (`bidi`) when it has one, else its
 * letters', else (a number, a sign, nothing yet) `fallbackRtl`, what it stands in: its table, the document.
 */
export function textDirection(bidi: boolean | null | undefined, text: string, fallbackRtl: boolean): TextDirection {
  const letters = /\p{L}/u.test(text);
  const rtl = typeof bidi === "boolean" ? bidi : letters ? isRtlText(text) : fallbackRtl;
  return { dir: rtl ? "rtl" : "ltr", isolate: rtl && !letters && text.trim() !== "" };
}

/** Which edge other than its start a paragraph's words are set against, as the file says: its end, or the middle. */
export function setAside(engine: EngineDocBlock | null | undefined, rtl: boolean): "end" | "center" | null {
  const a = engine?.ps?.align;
  if (a === "center") return "center";
  // Word's `left` is a right-to-left paragraph's start; it is the end of Arabic words with no direction of their own.
  return (rtl ? a === "left" && !engine?.ps?.bidi : a === "right") ? "end" : null;
}

/** A list item's marker as the page draws it: its words, its look as `style` text, and whether it is long (`Article IV.`). */
export interface ListMarker {
  text: string;
  css: string;
  long: boolean;
}

/** A glyph of a symbol font (Wingdings, Symbol) with no character of its own: nothing any other font draws. */
const PRIVATE_USE = /[\uE000-\uF8FF]/g;
const SYMBOL_FONT = /symbol|wingdings|webdings/i;
/** The most characters of a marker that keeps to its item's own gutter and indent (`xviii.`, `10.12.`). */
const MARKER_SHORT = 6;

/**
 * A list item's marker: the drawing engine's own, which says one for every item it reads (the file's numbering read
 * once, so Edit, Text, Compare, a card and Pages all agree). Null for no item, and for a level numbered `none`.
 */
export function listMarker(engine: EngineDocBlock | null | undefined): ListMarker | null {
  const text = engine?.lst ? (engine.marker?.text ?? "").replace(PRIVATE_USE, "•").trim() : "";
  if (!text) return null;
  const s = engine?.marker?.s;
  return { text, css: runCss(s && { b: s.b, i: s.i, color: s.color, sz: s.sz, font: SYMBOL_FONT.test(s.font ?? "") ? undefined : s.font }), long: [...text].length > MARKER_SHORT };
}

/**
 * The file's own word for a table cell's direction (its first paragraph's `bidi`), by its place: read only where the
 * engine's row has as many cells as the row drawn (`cells`), since a merged row's stand at other places. Never by the
 * cell's text, which an open box is ahead of.
 */
export function cellBidi(table: EngineDocBlock | null | undefined, row: number, col: number, cells: number): boolean | undefined {
  const r = table?.rows?.[row];
  return r?.cells.length === cells ? r.cells[col]?.blocks.find((p) => p.t === "p")?.ps?.bidi : undefined;
}

/**
 * The side each of a table's columns reads from, by its first cell with letters in it (a header, as a rule): what a
 * number alone in that column stands under. Undefined for a column with none. Only the rows as long as the widest are
 * read: a merged row's cells stand at other columns.
 */
export function columnsRtl(rows: readonly (readonly string[])[], bidiAt: (row: number, col: number) => boolean | undefined): (boolean | undefined)[] {
  const widest = rows.reduce((n, r) => Math.max(n, r.length), 0);
  const out: (boolean | undefined)[] = Array.from({ length: widest }, () => undefined);
  rows.forEach((row, r) => {
    if (row.length !== widest) return;
    row.forEach((text, c) => {
      if (out[c] === undefined && /\p{L}/u.test(text)) out[c] = textDirection(bidiAt(r, c), text, false).dir === "rtl";
    });
  });
  return out;
}

// ------------------------------------------------------------------------------------------------ Docs / Word parity
//
// What the familiar editor chrome (menu bar, formatting toolbar, status bar) reads from the document, worked out apart
// from the view so it is tested with no page: the file's own paragraph styles and lists (read from its parts, since the
// engine refuses a style or a list the document does not define), a run's size and colour, the word count, the
// keyboard shortcuts Google Docs and Word share, and the text colours and sizes offered.

/** A run's size in points as the engine reads it (`w:sz` halved), when it is one the engine writes (1 to 1,638 pt). */
export function runSizePt(s: EngineRunStyle | undefined): number | null {
  const v = s?.sz;
  return typeof v === "number" && Number.isFinite(v) && v >= 1 && v <= 1638 ? v : null;
}

/** The size and colour the UTF-16 range `from..to` has throughout (all of it when empty): null where it differs or the run says none. */
export function selectionLook(b: EngineDocBlock | null | undefined, from: number, to: number): { sizePt: number | null; color: string | null; mixedSize: boolean } {
  const runs = (b?.runs ?? []).filter((r) => r.t === "text" && r.tc?.k !== "del" && r.text);
  const lo = Math.min(from, to);
  const hi = Math.max(from, to);
  const whole = lo === hi;
  let size: number | null | undefined;
  let color: string | null | undefined;
  let mixedSize = false;
  let at = 0;
  for (const r of runs) {
    const start = at;
    const end = at + r.text!.length;
    at = end;
    if (!whole && (end <= lo || start >= hi)) continue;
    const sz = runSizePt(r.s);
    const m = r.s?.color ? HEX.exec(r.s.color) : null;
    const c = m ? m[1]!.toUpperCase() : null;
    if (size === undefined) size = sz;
    else if (size !== sz) {
      mixedSize = true;
      size = null;
    }
    if (color === undefined) color = c;
    else if (color !== c) color = null;
  }
  return { sizePt: size ?? null, color: color ?? null, mixedSize };
}

/** The sizes the size menu offers, as Google Docs and Word list them. */
export const FONT_SIZES: readonly number[] = [8, 9, 10, 11, 12, 14, 18, 24, 30, 36, 48, 60, 72, 96];

/** One point up or down (Docs' − and +), kept within what the engine writes; whole and half points only. */
export function stepFontSize(current: number, dir: 1 | -1): number {
  const base = Math.round((Number.isFinite(current) ? current : 11) * 2) / 2;
  const next = dir > 0 ? Math.floor(base) + 1 : Math.ceil(base) - 1;
  return Math.min(400, Math.max(1, next));
}

/** A size typed into the size box: a number of points from 1 to 400 (halves kept), else null. */
export function parseFontSize(input: string): number | null {
  const t = input.trim().replace(/\s*pt$/i, "");
  if (!/^\d{1,3}(?:[.,]\d+)?$/.test(t)) return null;
  const n = Math.round(Number(t.replace(",", ".")) * 2) / 2;
  return n >= 1 && n <= 400 ? n : null;
}

/** The text colours offered, Docs' palette in its order: a grey ramp, then the hues. `RRGGBB`. */
export const TEXT_COLORS: readonly { hex: string; name: string }[] = [
  { hex: "000000", get name() { return t("deliverables.colour.black"); } },
  { hex: "434343", get name() { return t("deliverables.colour.darkGrey4"); } },
  { hex: "666666", get name() { return t("deliverables.colour.darkGrey3"); } },
  { hex: "999999", get name() { return t("deliverables.colour.darkGrey2"); } },
  { hex: "B7B7B7", get name() { return t("deliverables.colour.darkGrey1"); } },
  { hex: "CCCCCC", get name() { return t("deliverables.colour.grey"); } },
  { hex: "980000", get name() { return t("deliverables.colour.redBerry"); } },
  { hex: "FF0000", get name() { return t("deliverables.colour.red"); } },
  { hex: "FF9900", get name() { return t("deliverables.colour.orange"); } },
  { hex: "F1C232", get name() { return t("deliverables.colour.yellow"); } },
  { hex: "38761D", get name() { return t("deliverables.colour.green"); } },
  { hex: "45818E", get name() { return t("deliverables.colour.cyan"); } },
  { hex: "1155CC", get name() { return t("deliverables.colour.blue"); } },
  { hex: "0B5394", get name() { return t("deliverables.colour.darkBlue"); } },
  { hex: "674EA7", get name() { return t("deliverables.colour.purple"); } },
  { hex: "A64D79", get name() { return t("deliverables.colour.magenta"); } },
];

/** The paragraph styles the style menu offers, Docs' order and words; each found in the file by its id or its name. */
export const DOC_STYLES = [
  { key: "normal", get label() { return t("deliverables.ed.normalText"); }, id: "Normal", name: "normal" },
  { key: "title", get label() { return t("deliverables.ed.title"); }, id: "Title", name: "title" },
  { key: "subtitle", get label() { return t("deliverables.ed.subtitle"); }, id: "Subtitle", name: "subtitle" },
  { key: "h1", get label() { return t("deliverables.ed.heading1"); }, id: "Heading1", name: "heading 1" },
  { key: "h2", get label() { return t("deliverables.ed.heading2"); }, id: "Heading2", name: "heading 2" },
  { key: "h3", get label() { return t("deliverables.ed.heading3"); }, id: "Heading3", name: "heading 3" },
] as const;
export type DocStyleKey = (typeof DOC_STYLES)[number]["key"];

/** A paragraph style the file defines: its id, its name, what it is based on, and its own run size and colour. */
export interface DocStyleFact {
  id: string;
  name: string;
  basedOn: string | null;
  sizePt: number | null;
  color: string | null;
}

/**
 * What the editor's chrome needs from the file's parts. `styles` null: the file's styles could not be read (too big, an
 * archive this reader does not take), so nothing is held back for want of them; `lists` null likewise. A part the file
 * does not have is read as empty (Word's own default size, no lists): the engine refuses what the file does not define.
 */
export interface DocxFacts {
  styles: Map<string, DocStyleFact> | null;
  /** The style a paragraph with none takes (`w:default="1"`), else `Normal`. */
  defaultStyle: string;
  /** `w:docDefaults`' run size, else Word's own 10 pt. */
  defaultSizePt: number;
  /** The first list (`numId`) the file defines whose top level is a bullet, and the first that is numbered. */
  lists: { bullet: number | null; number: number | null } | null;
  /** Whether each of the body's tables, in order, sets its columns right to left (`parseTableDirections`). */
  rtlTables: readonly boolean[];
}

/** One start, end or empty tag of an XML text: its local name (no prefix) and its attributes, as written. */
interface Tag {
  name: string;
  attrs: string;
  open: boolean;
  close: boolean;
}

/**
 * Every tag of an XML text, in order, in one pass: a tag never spans a `<`, so text without a `>` costs its own length
 * once, never again per tag (the lazy patterns this replaces were quadratic on a part whose tags never close).
 */
function* tags(xml: string): Generator<Tag> {
  // The attributes start with a space or a `/`: the name and what follows it never share a character, so a long name
  // with no `>` after it is read once, not once per letter it could give back.
  const re = /<(\/?)([A-Za-z_][\w.-]*:)?([A-Za-z_][\w.-]*)([\s/][^<>]*)?>/g;
  for (let m = re.exec(xml); m; m = re.exec(xml)) {
    const attrs = m[4] ?? "";
    const empty = attrs.endsWith("/");
    yield { name: m[3]!, attrs, open: !m[1], close: !!m[1] || empty };
  }
}

const ATTR = (attrs: string, name: string): string | null => {
  const m = new RegExp(`(?:^|\\s)(?:[\\w.-]+:)?${name}\\s*=\\s*("([^"]*)"|'([^']*)')`).exec(attrs);
  return m ? (m[2] ?? m[3] ?? null) : null;
};
/** A code point XML 1.0 may hold (`Char`): a reference to any other (NUL, a control, a surrogate, past U+10FFFF) is left as written. */
const xmlChar = (c: number) => c === 0x9 || c === 0xa || c === 0xd || (c >= 0x20 && c <= 0xd7ff) || (c >= 0xe000 && c <= 0xfffd) || (c >= 0x10000 && c <= 0x10ffff);
const NAMED: Readonly<Record<string, string>> = { quot: '"', apos: "'", lt: "<", gt: ">", amp: "&" };
/**
 * An attribute's text as XML means it: the five named entities and character references (`&#10;`, `&#x9;`) decoded in
 * one pass, so what one decodes to is never decoded again (`&amp;#10;` stays the five characters `&#10;`).
 */
export const unxml = (s: string) =>
  s.indexOf("&") < 0
    ? s
    : s.replace(/&(?:#x([0-9A-Fa-f]{1,8})|#([0-9]{1,10})|(quot|apos|lt|gt|amp));/g, (m, hex: string | undefined, dec: string | undefined, name: string | undefined) => {
        if (name) return NAMED[name]!;
        const c = hex !== undefined ? parseInt(hex, 16) : parseInt(dec!, 10);
        return xmlChar(c) ? String.fromCodePoint(c) : m;
      });
const sizeOf = (attrs: string) => {
  const half = Number(ATTR(attrs, "val"));
  return Number.isFinite(half) && half >= 2 ? half / 2 : null;
};
const colorOf = (attrs: string) => {
  const c = ATTR(attrs, "val");
  return c && HEX.test(c) ? c.replace("#", "").toUpperCase() : null;
};

/** The paragraph styles of a styles part, the default one, and the default run size. */
export function parseStylesXml(xml: string): { styles: Map<string, DocStyleFact>; defaultStyle: string; defaultSizePt: number } {
  const styles = new Map<string, DocStyleFact>();
  let defaultStyle = "Normal";
  let defaultSizePt: number | null = null;
  let inDefaults = false;
  let style: DocStyleFact | null = null;
  let inRpr = false;
  for (const t of tags(xml)) {
    if (t.name === "rPrDefault") inDefaults = t.open && !t.close;
    else if (t.name === "style") {
      if (t.open) {
        const id = ATTR(t.attrs, "styleId");
        const paragraph = (ATTR(t.attrs, "type") ?? "paragraph") === "paragraph";
        style = id && paragraph ? { id, name: id, basedOn: null, sizePt: null, color: null } : null;
        if (style) {
          styles.set(style.id, style);
          if (ATTR(t.attrs, "default") === "1" || ATTR(t.attrs, "default") === "true") defaultStyle = style.id;
        }
      }
      if (t.close) style = null;
    } else if (t.name === "rPr") inRpr = t.open && !t.close;
    else if (t.open && style && t.name === "name") style.name = unxml(ATTR(t.attrs, "val") ?? style.id);
    else if (t.open && style && t.name === "basedOn") style.basedOn = ATTR(t.attrs, "val");
    else if (t.open && inRpr && t.name === "sz") {
      if (style) style.sizePt = sizeOf(t.attrs);
      else if (inDefaults) defaultSizePt = sizeOf(t.attrs);
    } else if (t.open && inRpr && style && t.name === "color") style.color = colorOf(t.attrs);
  }
  return { styles, defaultStyle, defaultSizePt: defaultSizePt ?? 10 };
}

/** The first bulleted and the first numbered list a numbering part defines, by the format of their top level. */
export function parseNumberingXml(xml: string): { bullet: number | null; number: number | null } {
  const kinds = new Map<string, "bullet" | "number" | "none">();
  const nums: { id: number; abs: string }[] = [];
  let abs: string | null = null;
  let lvl0 = false;
  let num: number | null = null;
  for (const t of tags(xml)) {
    if (t.name === "abstractNum") {
      if (t.open) abs = ATTR(t.attrs, "abstractNumId");
      if (t.close) abs = null;
    } else if (t.name === "lvl") {
      lvl0 = t.open && !t.close && ATTR(t.attrs, "ilvl") === "0";
    } else if (t.open && t.name === "numFmt" && abs !== null && lvl0 && !kinds.has(abs)) {
      const fmt = ATTR(t.attrs, "val");
      kinds.set(abs, fmt === "bullet" ? "bullet" : !fmt || fmt === "none" ? "none" : "number");
    } else if (t.name === "num") {
      if (t.open) num = Number(ATTR(t.attrs, "numId"));
      if (t.close) num = null;
    } else if (t.open && t.name === "abstractNumId" && num !== null && Number.isInteger(num) && num > 0) nums.push({ id: num, abs: ATTR(t.attrs, "val") ?? "" });
  }
  const out: { bullet: number | null; number: number | null } = { bullet: null, number: null };
  for (const n of nums.sort((x, y) => x.id - y.id)) {
    const kind = kinds.get(n.abs);
    if (kind === "bullet" && out.bullet === null) out.bullet = n.id;
    if (kind === "number" && out.number === null) out.number = n.id;
  }
  return out;
}

/** A style's own value or the nearest it is based on (a loop or a missing base stops the walk). */
function inherited<K extends "sizePt" | "color">(facts: DocxFacts, styleId: string | null | undefined, key: K): DocStyleFact[K] | null {
  const seen = new Set<string>();
  let s = facts.styles?.get(styleId || facts.defaultStyle);
  while (s && !seen.has(s.id)) {
    seen.add(s.id);
    if (s[key] !== null) return s[key];
    s = s.basedOn ? facts.styles?.get(s.basedOn) : undefined;
  }
  return null;
}

/** The size a paragraph's text takes from its style, when the file says (else its default). */
export function styleSizePt(facts: DocxFacts | null, styleId: string | null | undefined): number | null {
  if (!facts) return null;
  return inherited(facts, styleId, "sizePt") ?? facts.defaultSizePt;
}

/**
 * The size an empty paragraph's edit box takes before any words are drawn in it (`paragraphEditStyle`'s `bodySize`):
 * a heading none, so the box keeps the size its `.is-hN` CSS draws the empty paragraph at on the page (the box is
 * always the size drawn: an empty paragraph has no runs, so the page's CSS is what shows); a paragraph in another style
 * of its own (Quote, Caption) the size its style gives, the size the engine draws its words at once typed (the page
 * sizes it by no class of its own); body text the document's body size, as drawn.
 */
export function editBoxStyleSizePt(facts: DocxFacts | null, styleId: string | null | undefined, heading: boolean, bodySize: number | null): number | null | undefined {
  if (heading) return undefined;
  // Only where the file's styles were read: an unreadable styles part knows no style's size (Word's 10pt default is
  // no paragraph's), so the body size holds.
  if (facts?.styles && styleId && styleId !== facts.defaultStyle) return styleSizePt(facts, styleId);
  return bodySize;
}

/** The colour a paragraph's text takes from its style, `RRGGBB`, or black when the file says none. */
export function styleColor(facts: DocxFacts | null, styleId: string | null | undefined): string {
  return (facts && inherited(facts, styleId, "color")) || "000000";
}

/**
 * The style id the file uses for each of the offered styles: its own id when the file defines it, else the style named
 * the same (a document written in another language keeps "heading 1" as the name of `berschrift1`); null when the file
 * defines neither, and the engine would refuse it. Before the file is read, or where its styles could not be read,
 * Word's own ids (the engine says so if one is missing).
 */
export function styleIds(facts: DocxFacts | null): Record<DocStyleKey, string | null> {
  const out = {} as Record<DocStyleKey, string | null>;
  const styles = facts?.styles ?? null;
  for (const s of DOC_STYLES) {
    if (!styles) out[s.key] = s.key === "normal" && facts ? facts.defaultStyle : s.id;
    else if (styles.has(s.id)) out[s.key] = s.id;
    else out[s.key] = [...styles.values()].find((f) => f.name.trim().toLowerCase() === s.name)?.id ?? (s.key === "normal" && styles.has(facts!.defaultStyle) ? facts!.defaultStyle : null);
  }
  return out;
}

/** The style menu's word for a paragraph: Docs' own for the offered styles, else the file's name for it. */
export function docsStyleLabel(styleId: string | null | undefined, facts: DocxFacts | null): string {
  const ids = styleIds(facts);
  const id = styleId || ids.normal || "Normal";
  for (const s of DOC_STYLES) if (ids[s.key] === id || s.id === id) return s.label;
  const level = headingLevel(id);
  if (level) return t("deliverables.ed.heading", { level: String(level) });
  return facts?.styles?.get(id)?.name ?? (styleId ? styleId : t("deliverables.ed.normalText"));
}

// A zip's parts, read with no library: the central directory, then each wanted entry, stored or deflated (the
// browser's own `DecompressionStream`). Names are matched as OPC does, case aside. Bounded: a part bigger than `most`
// once inflated, a ZIP64 entry, or one that will not inflate is said to be unreadable, never taken as absent.

const u16 = (b: Uint8Array, o: number) => b[o]! | (b[o + 1]! << 8);
const u32 = (b: Uint8Array, o: number) => (b[o]! | (b[o + 1]! << 8) | (b[o + 2]! << 16) | (b[o + 3]! << 24)) >>> 0;

/** The most of a styles or numbering part read: real ones are tens of kilobytes. */
export const PART_MOST = 2 << 20;

async function inflateRaw(data: Uint8Array, most: number): Promise<Uint8Array | null> {
  const DS = (globalThis as { DecompressionStream?: typeof DecompressionStream }).DecompressionStream;
  if (!DS) return null;
  const reader = new Blob([data as Uint8Array<ArrayBuffer>]).stream().pipeThrough(new DS("deflate-raw")).getReader();
  const parts: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.byteLength;
    if (size > most) {
      await reader.cancel().catch(() => undefined);
      return null;
    }
    parts.push(value);
  }
  const out = new Uint8Array(size);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.byteLength;
  }
  return out;
}

/** A central directory entry: its name (lower case), how it is stored, its sizes, where its local header is, its CRC. */
interface ZipEntry {
  name: string;
  method: number;
  csize: number;
  usize: number;
  local: number;
  crc: number;
}

/** The wanted parts of a zip: each one's text, the ones it has but that could not be read, and each found one's CRC. */
export interface ZipParts {
  texts: Map<string, string>;
  unreadable: Set<string>;
  crcs: Map<string, number>;
}

/**
 * The central directory's entries for the wanted names (lower case), with what reading them needs. Null when it is not
 * a zip, or its directory cannot be followed to its end (ZIP64's placeholders, a cut or damaged directory): then what
 * it holds is unknown, never "not there".
 */
function zipEntries(bytes: Uint8Array, wanted: ReadonlySet<string> | ((name: string) => boolean)): ZipEntry[] | null {
  const want = typeof wanted === "function" ? wanted : (name: string) => wanted.has(name);
  const n = bytes.byteLength;
  let eocd = -1;
  for (let i = n - 22; i >= Math.max(0, n - 22 - 0xffff); i--) {
    if (u32(bytes, i) === 0x06054b50) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) return null;
  const count = u16(bytes, eocd + 10);
  let p = u32(bytes, eocd + 16);
  if (count === 0xffff || p === 0xffffffff || p > eocd) return null;
  const out: ZipEntry[] = [];
  const decoder = new TextDecoder();
  let k = 0;
  for (; k < count && p + 46 <= n && u32(bytes, p) === 0x02014b50; k++) {
    const nameLen = u16(bytes, p + 28);
    const name = decoder.decode(bytes.subarray(p + 46, Math.min(n, p + 46 + nameLen))).toLowerCase();
    if (want(name)) out.push({ name, method: u16(bytes, p + 10), crc: u32(bytes, p + 16), csize: u32(bytes, p + 20), usize: u32(bytes, p + 24), local: u32(bytes, p + 42) });
    p += 46 + nameLen + u16(bytes, p + 30) + u16(bytes, p + 32);
  }
  return k === count ? out : null;
}

/** The wanted parts of a zip (names in any case). Null when it is not a zip. */
export async function zipTexts(bytes: Uint8Array, wanted: readonly string[], most = PART_MOST): Promise<ZipParts | null> {
  const entries = zipEntries(bytes, new Set(wanted.map((w) => w.toLowerCase())));
  if (!entries) return null;
  const out: ZipParts = { texts: new Map(), unreadable: new Set(), crcs: new Map() };
  for (const e of entries) {
    out.crcs.set(e.name, e.crc);
    const raw = await zipEntryBytes(bytes, e, most);
    if (raw) out.texts.set(e.name, decodeText(raw));
    else out.unreadable.add(e.name);
  }
  return out;
}

/** One entry's bytes, stored or inflated; null when it is ZIP64, bigger than `most` once inflated, or will not inflate. */
async function zipEntryBytes(bytes: Uint8Array, e: ZipEntry, most: number): Promise<Uint8Array | null> {
  const n = bytes.byteLength;
  const zip64 = e.csize === 0xffffffff || e.usize === 0xffffffff || e.local === 0xffffffff;
  if (zip64 || e.usize > most || e.local + 30 > n || u32(bytes, e.local) !== 0x04034b50) return null;
  const start = e.local + 30 + u16(bytes, e.local + 26) + u16(bytes, e.local + 28);
  const data = bytes.subarray(start, Math.min(n, start + e.csize));
  // Stored: its bytes are its size, within `most` as an inflated one is (Track 5A Minor 6); else it is unreadable.
  if (e.method === 0) return e.csize === e.usize && data.byteLength === e.usize ? data : null;
  return e.method === 8 ? inflateRaw(data, most).catch(() => null) : null;
}

/** The document part of a `.docx` as text (Word numbers it in some files: `document2.xml`); null where it cannot be read. */
export async function documentXml(bytes: Uint8Array): Promise<string | null> {
  const found = zipEntries(bytes, (name) => /^word\/document\d*\.xml$/.test(name)) ?? [];
  const xml = found.length === 1 ? await zipEntryBytes(bytes, found[0]!, PICTURES_MOST.document) : null;
  return xml && decodeText(xml);
}

const STYLES_PART = "word/styles.xml";
const NUMBERING_PART = "word/numbering.xml";
const DOCUMENT_PART = "word/document.xml";
/**
 * The last file's facts, by its styles' and lists' CRCs (an edit touches neither, so they are read once per file) and
 * by its document's (`doc`), which its tables' directions are read from.
 */
let lastFacts: { key: string; doc: string; facts: DocxFacts } | null = null;

/**
 * The facts of a `.docx`: its styles and lists from `word/styles.xml` and `word/numbering.xml`, its tables' directions
 * from `word/document.xml`. Null when it is not a zip.
 */
export async function docxFacts(bytes: Uint8Array): Promise<DocxFacts | null> {
  // A zip starts with a local header (`PK\x03\x04`): anything else is not a `.docx`.
  if (bytes.byteLength < 4 || bytes[0] !== 0x50 || bytes[1] !== 0x4b || bytes[2] !== 0x03 || bytes[3] !== 0x04) return null;
  const entries = zipEntries(bytes, new Set([STYLES_PART, NUMBERING_PART, DOCUMENT_PART]));
  if (!entries) return null;
  const keyOf = (list: readonly ZipEntry[]) => list.map((e) => `${e.name}:${e.crc}:${e.usize}`).sort().join("|") || "none";
  const key = keyOf(entries.filter((e) => e.name !== DOCUMENT_PART));
  const document = entries.find((e) => e.name === DOCUMENT_PART);
  const doc = keyOf(document ? [document] : []);
  if (lastFacts && lastFacts.key === key && lastFacts.doc === doc) return lastFacts.facts;
  const xml = document ? await zipEntryBytes(bytes, document, PICTURES_MOST.document) : null;
  const rtlTables = xml ? parseTableDirections(decodeText(xml)) : [];
  if (lastFacts && lastFacts.key === key) {
    const facts: DocxFacts = { ...lastFacts.facts, rtlTables };
    lastFacts = { key, doc, facts };
    return facts;
  }
  const parts = await zipTexts(bytes, [STYLES_PART, NUMBERING_PART]);
  if (!parts) return null;
  const read = parts.texts.has(STYLES_PART) ? parseStylesXml(parts.texts.get(STYLES_PART)!) : null;
  const facts: DocxFacts = {
    styles: parts.unreadable.has(STYLES_PART) ? null : (read?.styles ?? new Map()),
    defaultStyle: read?.defaultStyle ?? "Normal",
    defaultSizePt: read?.defaultSizePt ?? 10,
    lists: parts.unreadable.has(NUMBERING_PART) ? null : parts.texts.has(NUMBERING_PART) ? parseNumberingXml(parts.texts.get(NUMBERING_PART)!) : { bullet: null, number: null },
    rtlTables,
  };
  lastFacts = { key, doc, facts };
  return facts;
}

/** What Tools › Word count says: words, characters with and without spaces, paragraphs, headings, tables. */
export interface WordStats {
  words: number;
  characters: number;
  charactersNoSpaces: number;
  paragraphs: number;
  headings: number;
  tables: number;
}

type Segmenter = { segment(s: string): Iterable<{ index: number; segment: string; isWordLike?: boolean }> };
let segmenter: Segmenter | null | undefined;
const wordSegmenter = (): Segmenter | null => {
  if (segmenter !== undefined) return segmenter;
  const S = (Intl as unknown as { Segmenter?: new (l?: string, o?: { granularity: string }) => Segmenter }).Segmenter;
  segmenter = S ? new S(undefined, { granularity: "word" }) : null;
  return segmenter;
};

/** Words in text as Docs counts them: word-like segments (so "18%" and "don't" are one each, CJK by its words). */
export function countWords(text: string): number {
  if (!text.trim()) return 0;
  const seg = wordSegmenter();
  if (!seg) return text.split(/\s+/).filter((w) => /[\p{L}\p{N}]/u.test(w)).length;
  let n = 0;
  for (const s of seg.segment(text)) if (s.isWordLike) n++;
  return n;
}

/** The document's counts: a table's cells counted with the text, its tabs and line breaks not as characters. */
export function wordStats(blocks: readonly DocBlock[]): WordStats {
  const s: WordStats = { words: 0, characters: 0, charactersNoSpaces: 0, paragraphs: 0, headings: 0, tables: 0 };
  for (const b of blocks) {
    const text = b.kind === "table" ? b.text.replace(/[\t\r\n]+/g, " ") : b.text;
    if (b.kind === "table") s.tables++;
    else if (b.kind === "paragraph") {
      if (b.text.trim()) s.paragraphs++;
      if (headingLevel(b.style_id ?? undefined) > 0 && b.text.trim()) s.headings++;
    } else continue;
    s.words += countWords(text);
    const cps = [...(b.kind === "table" ? b.text.replace(/[\t\r\n]+/g, "") : text)];
    s.characters += cps.length;
    s.charactersNoSpaces += cps.filter((c) => !/\s/u.test(c)).length;
  }
  return s;
}

/** A count as the status bar writes it: grouped digits. */
export const countWord = (n: number) => n.toLocaleString("en-US");

/** The actions a key press runs, as Google Docs and Word bind them. */
export type DocsAction =
  | "bold"
  | "italic"
  | "underline"
  | "strike"
  | "align-left"
  | "align-center"
  | "align-right"
  | "align-justify"
  | "list-number"
  | "list-bullet"
  | "style-normal"
  | "style-h1"
  | "style-h2"
  | "style-h3"
  | "clear"
  | "undo"
  | "redo"
  | "size-up"
  | "size-down"
  | "word-count"
  | "link";

/** The keys of a press, as `KeyboardEvent` has them (`altGraph`: `getModifierState("AltGraph")`). */
export interface KeyPress {
  key: string;
  code?: string;
  metaKey?: boolean;
  ctrlKey?: boolean;
  shiftKey?: boolean;
  altKey?: boolean;
  altGraph?: boolean;
}

/**
 * The action a press asks for, or null. The command key is ⌘ on Apple's systems and Ctrl elsewhere, never the other:
 * on a Mac, Ctrl+B and Ctrl+F move the caret, as they always do. A letter is the letter typed (`key`), so ⌘Z undoes on
 * a German, a French or a Dvorak keyboard alike; only where the letter typed is not a Latin one (Cyrillic, Greek…) is
 * it read from the key's place (`code`). Digits and the size keys are read from the place with Shift, which changes
 * the character; with Alt on Windows and Linux only the digit itself counts, and AltGr (which Windows reports as
 * Ctrl+Alt) is never a shortcut, so `@`, `#`, `|` and `}` are typed on the keyboards that need it.
 *
 * ⌘K insert or edit a link, ⌘B/I/U, ⌘⇧X strike, ⌘⇧L/E/R/J the four alignments, ⌘⇧7 and ⌘⇧8 numbered and bulleted lists, ⌘⌥0..3 Normal text
 * and Headings 1-3, ⌘\ clear formatting, ⌘Z undo and ⌘⇧Z (or ⌘Y) redo, ⌘⇧. and ⌘⇧, size up and down, ⌘⇧C word count.
 */
export function docsShortcut(e: KeyPress, mac = apple()): DocsAction | null {
  if (e.altGraph) return null;
  if (mac ? !e.metaKey || e.ctrlKey : !e.ctrlKey || e.metaKey) return null;
  const code = e.code ?? "";
  const shift = !!e.shiftKey;
  const typed = e.key.length === 1 ? e.key.toLowerCase() : "";
  const latin = /^[a-z]$/.test(typed);
  const letter = latin ? typed : /\p{L}/u.test(typed) || !typed ? (/^Key([A-Z])$/.exec(code)?.[1]?.toLowerCase() ?? "") : "";
  if (e.altKey) {
    if (shift) return null;
    // On a Mac, ⌥ changes the character (⌥1 types ¡): the place says. Elsewhere Ctrl+Alt is also AltGr on many
    // keyboards: only the digit itself is taken.
    const d = mac ? (/^(?:Digit|Numpad)([0-3])$/.exec(code)?.[1] ?? null) : /^[0-3]$/.test(e.key) ? e.key : null;
    return d === null ? null : (["style-normal", "style-h1", "style-h2", "style-h3"] as const)[Number(d)]!;
  }
  if (shift) {
    if (code === "Digit7" || (!code && e.key === "&")) return "list-number";
    if (code === "Digit8" || (!code && e.key === "*")) return "list-bullet";
    if (code === "Period" || e.key === ">") return "size-up";
    if (code === "Comma" || e.key === "<") return "size-down";
    switch (letter) {
      case "x":
        return "strike";
      case "l":
        return "align-left";
      case "e":
        return "align-center";
      case "r":
        return "align-right";
      case "j":
        return "align-justify";
      case "z":
        return "redo";
      case "c":
        return "word-count";
    }
    return null;
  }
  if (e.key === "\\" || (!latin && code === "Backslash")) return "clear";
  switch (letter) {
    case "b":
      return "bold";
    case "i":
      return "italic";
    case "u":
      return "underline";
    case "z":
      return "undo";
    case "y":
      return "redo";
    case "k":
      return "link";
  }
  return null;
}

/** The zoom presets View › Zoom offers, as fractions. */
export const ZOOMS: readonly number[] = [0.5, 0.75, 0.9, 1, 1.25, 1.5, 2];

/** A zoom as the toolbar writes it: `100%`. */
export const zoomWord = (z: number) => `${Math.round(z * 100)}%`;

/**
 * The word a caret is in or touches (UTF-16 offsets), as Word formats it when nothing is selected; null between words,
 * where there is nothing to format.
 */
export function wordAt(text: string, caret: number): { from: number; to: number } | null {
  const seg = wordSegmenter();
  const at = Math.max(0, Math.min(caret, text.length));
  if (seg) {
    let before: { from: number; to: number } | null = null;
    for (const s of seg.segment(text)) {
      const from = s.index;
      const to = from + s.segment.length;
      if (!s.isWordLike) continue;
      if (from <= at && at < to) return { from, to };
      if (to === at) before = { from, to };
      if (from > at) break;
    }
    return before;
  }
  const isWord = (i: number) => i >= 0 && i < text.length && /[\p{L}\p{N}_'’]/u.test(text[i]!);
  let from = at;
  let to = at;
  while (isWord(from - 1)) from--;
  while (isWord(to)) to++;
  return to > from ? { from, to } : null;
}

/**
 * What Clear formatting sends for the UTF-16 range `from..to` (all of it when empty): only the run properties the
 * words actually carry, each turned off. Size and colour are left alone: the engine can only write them, never take
 * them away, so writing the style's own would pin them against a later change of style. Null when nothing is set.
 */
export function clearFormat(b: EngineDocBlock | null | undefined, from: number, to: number): { bold?: false; italic?: false; underline?: false; strike?: false } | null {
  const runs = (b?.runs ?? []).filter((r) => r.t === "text" && r.tc?.k !== "del" && r.text);
  const lo = Math.min(from, to);
  const hi = Math.max(from, to);
  const whole = lo === hi;
  const out: { bold?: false; italic?: false; underline?: false; strike?: false } = {};
  let at = 0;
  for (const r of runs) {
    const start = at;
    const end = at + r.text!.length;
    at = end;
    if (!whole && (end <= lo || start >= hi)) continue;
    const st = r.s ?? {};
    if (st.b) out.bold = false;
    if (st.i) out.italic = false;
    if (st.u && st.u !== "none") out.underline = false;
    if (st.strike || st.dstrike) out.strike = false;
  }
  return Object.keys(out).length ? out : null;
}

export const apple = (): boolean => typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/.test(navigator.platform || navigator.userAgent);

/** A tool's tip with its keys, as the platform writes them: `Bold (⌘B)` on Apple's, `Bold (Ctrl+B)` elsewhere. */
export function keyTip(label: string, keys: string, mac = apple()): string {
  const parts = keys.split("+");
  const key = parts.pop() || "+";
  const k = key.length === 1 ? key.toUpperCase() : key;
  if (mac) return `${label} (${parts.map((m) => ({ mod: "⌘", shift: "⇧", alt: "⌥" })[m] ?? m).join("")}${k})`;
  return `${label} (${[...parts.map((m) => ({ mod: "Ctrl", shift: "Shift", alt: "Alt" })[m] ?? m), k].join("+")})`;
}

// ------------------------------------------------------------------------------------------------ Docs 1E (Iter 2C)
//
// What the 1E tools read and draw: a run's font and highlight, a paragraph's line spacing and left indent (all read back
// from what the drawing engine draws of the bytes, so an edit shows as the file now holds it), and a table's cells as
// `crates/office` gives them: in full once it sends `cells` (Iter 3E), with the cells it cut (`cut_cells`) or left out
// kept as they are, never written back.

/** A font's name as CSS takes it: quoted, with the generic family of its kind after it. Empty for a name not to trust. */
export function fontCss(name: string | null | undefined): string {
  const n = typeof name === "string" ? name.trim() : "";
  if (!n || !/^[\p{L}\p{N} ._-]{1,64}$/u.test(n)) return "";
  const generic = /mono|courier|consolas/i.test(n) ? "monospace" : /times|cambria|georgia|garamond|caladea|tinos|book|(^|[^n])serif/i.test(n) && !/sans/i.test(n) ? "serif" : "sans-serif";
  return `"${n}",${generic}`;
}

/**
 * A run's font as `font-family` text (Review 1 P1-2): the drawing engine gives a CSS stack (`"Times New Roman",
 * "Liberation Serif", Tinos, serif`), the file's family first and its metric twins after. Each family is checked as
 * `fontCss` checks a name and kept quoted, the generic one last; a stack with no family that passes draws nothing.
 */
export function fontStackCss(font: string | null | undefined): string {
  if (typeof font !== "string") return "";
  const names: string[] = [];
  for (const part of font.split(",").slice(0, 8)) {
    const n = part.trim().replace(/^(["'])(.*)\1$/, "$2").trim();
    if (/^(serif|sans-serif|monospace|system-ui)$/i.test(n)) continue;
    if (n && /^[\p{L}\p{N} ._-]{1,64}$/u.test(n) && !names.includes(n)) names.push(n);
  }
  if (!names.length) return "";
  const generic = fontCss(names[0]).split(",").pop()!;
  return `${names.map((n) => `"${n}"`).join(",")},${generic}`;
}

/** The font the UTF-16 range `from..to` is set in throughout (all of it when empty): null where it differs or no run names one. */
export function selectionFont(b: EngineDocBlock | null | undefined, from: number, to: number): string | null {
  return throughout(b, from, to, (s) => familyName(s?.font));
}

/**
 * A run's font as a family's name: the drawing engine gives it as a CSS stack (`"Times New Roman", "Liberation Serif",
 * Tinos, serif`), whose first family is the one the file names.
 */
export function familyName(font: unknown): string | null {
  if (typeof font !== "string") return null;
  const first = font.split(",")[0]?.trim().replace(/^(["'])(.*)\1$/, "$2").trim();
  return first ? first : null;
}

/** The highlights offered (Docs' and Word's own), by the Office name the engine writes and the colour it draws. */
export const HIGHLIGHTS: readonly { name: string; label: string; hex: string }[] = [
  { name: "yellow", get label() { return t("deliverables.colour.yellow"); }, hex: "FFFF00" },
  { name: "green", get label() { return t("deliverables.colour.green"); }, hex: "00FF00" },
  { name: "cyan", get label() { return t("deliverables.colour.cyan"); }, hex: "00FFFF" },
  // Word's "Pink" is Office's `magenta`.
  { name: "magenta", get label() { return t("deliverables.colour.pink"); }, hex: "FF00FF" },
  { name: "lightGray", get label() { return t("deliverables.colour.gray"); }, hex: "C0C0C0" },
];

/** The highlight the range has throughout, by its Office name (`none`: none at all), else null (mixed, or a colour of its own). */
export function selectionHighlight(b: EngineDocBlock | null | undefined, from: number, to: number): string | null {
  const hex = throughout(b, from, to, (s) => {
    const m = s?.hl ? HEX.exec(s.hl) : null;
    return m ? m[1]!.toUpperCase() : "none";
  });
  if (hex === null || hex === "none") return hex;
  return HIGHLIGHTS.find((h) => h.hex === hex)?.name ?? null;
}

/** One value a range's runs share, or null where they differ (or no run covers it). */
function throughout(b: EngineDocBlock | null | undefined, from: number, to: number, pick: (s: EngineRunStyle | undefined) => string | null): string | null {
  const runs = (b?.runs ?? []).filter((r) => r.t === "text" && r.tc?.k !== "del" && r.text);
  const lo = Math.min(from, to);
  const hi = Math.max(from, to);
  const whole = lo === hi;
  let out: string | null | undefined;
  let at = 0;
  for (const r of runs) {
    const start = at;
    const end = at + r.text!.length;
    at = end;
    if (!whole && (end <= lo || start >= hi)) continue;
    const v = pick(r.s);
    if (out === undefined) out = v;
    else if (out !== v) return null;
  }
  return out ?? null;
}

/** The line spacings offered, as multiples of single (`docx_set_paragraph_style`'s `line_spacing`), in Docs' words. */
export const LINE_SPACINGS: readonly { value: number; label: string }[] = [
  { value: 1, get label() { return t("deliverables.ed.single"); } },
  { value: 1.15, label: "1.15" },
  { value: 1.5, label: "1.5" },
  { value: 2, get label() { return t("deliverables.ed.double"); } },
];

/**
 * A paragraph's own formatting as `crates/office` reads it from the bytes (`DocBlock.format`, `ParagraphFormat`): its
 * line spacing, left indent, whether it is drawn as a rule, its runs' own formats and its links (by code point, as
 * `docx_set_run_format` and `docx_set_hyperlink` count). What its style gives is left out.
 */
export type DocBlockFormat = ParagraphFormat;
export type DocBlockWithFormat = DocBlock & { format?: DocBlockFormat | null };

/** A block's own formatting, when `crates/office` gives one. */
export function ownFormat(b: DocBlock | null | undefined): DocBlockFormat | null {
  const f = (b as DocBlockWithFormat | null | undefined)?.format;
  return f && typeof f === "object" ? f : null;
}

const finite = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

/**
 * A paragraph's line spacing as a multiple of single: its own (`crates/office`), else what the drawing engine draws
 * (`auto` spacing only; exact points are not a multiple), else null.
 */
export function lineSpacingOf(engine: EngineDocBlock | null | undefined, own?: DocBlockFormat | null): number | null {
  if (finite(own?.line_spacing) && own.line_spacing > 0) return Math.round(own.line_spacing * 100) / 100;
  const ps = engine?.ps;
  const v = ps?.line;
  if (!finite(v) || v <= 0) return null;
  return ps?.lineRule === undefined || ps.lineRule === "auto" ? Math.round(v * 100) / 100 : null;
}

/** The offered spacing the paragraph has (within a hundredth), else null: no radio is on for one of its own. */
export function lineSpacingShown(engine: EngineDocBlock | null | undefined, own?: DocBlockFormat | null): number | null {
  const v = lineSpacingOf(engine, own);
  return v === null ? null : (LINE_SPACINGS.find((s) => Math.abs(s.value - v) <= 0.011)?.value ?? null);
}

/** Indent and outdent move a paragraph's start by half an inch, as Docs and Word do; the engine takes at most 1,584 pt. */
export const INDENT_STEP_PT = 36;
export const INDENT_MOST_PT = 1584;

/** A paragraph's left indent in points: its own, else as the drawing engine draws it, else 0. */
export function indentOf(engine: EngineDocBlock | null | undefined, own?: DocBlockFormat | null): number {
  if (finite(own?.indent_left_pt)) return own.indent_left_pt;
  const v = engine?.ps?.indL;
  return finite(v) ? v : 0;
}

/** The indent one step in or out: to the next half inch on that side, never below 0 nor past what the engine takes. */
export function stepIndent(currentPt: number, dir: 1 | -1): number {
  const at = Number.isFinite(currentPt) ? Math.max(0, currentPt) : 0;
  const steps = at / INDENT_STEP_PT;
  const next = (dir > 0 ? Math.floor(steps + 1e-6) + 1 : Math.ceil(steps - 1e-6) - 1) * INDENT_STEP_PT;
  return Math.min(INDENT_MOST_PT, Math.max(0, next));
}

/**
 * Whether a paragraph is drawn as a horizontal rule: `crates/office` says so, or an empty one the engine draws a bottom
 * border under. Never one that holds a symbol, which neither counts among its words: the line would run through it.
 */
export function isRule(b: DocBlock | null | undefined, engine?: EngineDocBlock | null): boolean {
  if (holdsSymbol(engine)) return false;
  if (ownFormat(b)?.horizontal_rule) return true;
  const edge = engine?.ps?.bBottom?.style;
  return !!b && b.text === "" && !!edge && edge !== "none" && edge !== "nil";
}

/** The line height CSS draws a multiple of single at: Word's single line is about 1.2 of the font's size. */
const SINGLE_LINE = 1.2;

/**
 * A paragraph's own look as `style` text: its alignment, its line spacing and its left indent. Nothing else. Word's
 * `left` is a right-to-left paragraph's start, which the page gives it already; any other stands at the left, its words
 * Arabic or not.
 */
export function paragraphCss(engine: EngineDocBlock | null | undefined, own?: DocBlockFormat | null): string {
  const parts: string[] = [];
  const a = engine?.ps?.align;
  if (a && !(a === "left" && engine?.ps?.bidi)) parts.push(`text-align:${a === "distribute" || a === "both" ? "justify" : a}`);
  const ps = engine?.ps;
  const m = lineSpacingOf(engine, own);
  if (m !== null) parts.push(`line-height:${Math.round(Math.min(10, Math.max(0.5, m)) * SINGLE_LINE * 1000) / 1000}`);
  else if (ps?.lineRule === "exact" && finite(ps.line) && ps.line > 0 && ps.line <= 1584) parts.push(`line-height:${ps.line}pt`);
  const ind = indentOf(engine, own);
  // A list item's words stand at its indent, its marker before them within it: the stylesheet shares it out (`--_ind`).
  if (ind > 0 && ind <= INDENT_MOST_PT) parts.push(`${engine?.lst ? "--_ind" : "margin-inline-start"}:${ind}pt`);
  return parts.join(";");
}

/**
 * The value most characters have (each item weighing `weigh` of them) and how many that is, the first seen among
 * equals (every item's weight added up first, so an interleaved tie, A2 B5 A3, goes to A: seen first); `unset` counts
 * the items with none. `pick` gives an item's value, null or "" for none.
 */
function tally<R, T>(items: readonly R[], pick: (r: R) => T | null | "", weigh: (r: R) => number): { best: T | null; weight: number; unset: number } {
  const weight = new Map<T, number>();
  let unset = 0;
  for (const r of items) {
    const v = pick(r);
    const n = Math.max(0, weigh(r));
    if (v === null || v === "") unset += n;
    else weight.set(v, (weight.get(v) ?? 0) + n);
  }
  let best: T | null = null;
  let most = 0;
  // A Map keeps the order values were first seen: the first of the greatest wins.
  for (const [v, n] of weight) {
    if (best === null || n > most) {
      best = v;
      most = n;
    }
  }
  return { best, weight: most, unset };
}

/** The value most characters have, the first seen among equals; null where none has one (`tally`'s value). */
function dominant<R, T>(items: readonly R[], pick: (r: R) => T | null | "", weigh: (r: R) => number): T | null {
  return tally(items, pick, weigh).best;
}

/** What `dominantOverDefault` gives where a style's default holds over most of a paragraph. */
const STYLE_DEFAULT: unique symbol = Symbol("style default");

/**
 * The value most drawn characters have, as `dominant` reads it, where the characters with none (a run left at its
 * style's default) count too: more of them than of the leading value gives `STYLE_DEFAULT` (the box is the style's,
 * never a minority run's); as many or fewer, the leading value. Null where no character has one.
 */
function dominantOverDefault<R, T>(items: readonly R[], pick: (r: R) => T | null | "", weigh: (r: R) => number): T | typeof STYLE_DEFAULT | null {
  const { best, weight, unset } = tally(items, pick, weigh);
  if (best === null) return null;
  return unset > weight ? STYLE_DEFAULT : best;
}

/**
 * The look a paragraph's edit box takes so its words stay as they are drawn, never the page's fallback serif: the
 * font and the size most of its drawn characters have (`--dlv-edit-font`, `--dlv-edit-size`, which `.dlv-office-edit`
 * reads; each on its own, so a bold, code or larger lead-in word never sets the whole box), else the first run the
 * engine sets either for (an empty paragraph), else the most of its own run formats (`crates/office`, before the
 * engine has drawn it), else `bodyFont` and `bodySize`: the document's body font and the size the paragraph's style
 * gives (none passed: the box's own CSS for its style holds). Drawn characters the engine leaves at their style's
 * default (no font or size of their own) count as that default: where they outnumber the leading value, the box takes
 * `bodyFont` / `bodySize`, never a minority run's. Bold and italic only where all of it is. Never its colour or highlight (the box draws on its own ground). An object,
 * never `style` text: text would replace the height the box grows to.
 */
export function paragraphEditStyle(engine: EngineDocBlock | null | undefined, own?: DocBlockFormat | null, bodyFont?: string, bodySize?: number | null): Record<string, string> {
  const live = (engine?.runs ?? []).filter((r) => r.t === "text" && r.tc?.k !== "del");
  const worded = live.filter((r) => r.text);
  const chars = (r: EngineRun) => r.text?.length ?? 0;
  const ownRuns = own?.runs ?? [];
  const ownChars = (r: { start: number; end: number }) => (Number.isFinite(r.end - r.start) ? r.end - r.start : 0);
  const firstIn = <T>(pick: (r: EngineRun) => T | null | "") => dominant(live, pick, () => 0);
  const out: Record<string, string> = {};
  const fontOf = (r: EngineRun) => fontStackCss(r.s?.font);
  const drawnFont = dominantOverDefault(worded, fontOf, chars);
  const font = drawnFont === STYLE_DEFAULT ? bodyFont || "" : drawnFont || firstIn(fontOf) || dominant(ownRuns, (r) => fontStackCss(r.format?.font_family), ownChars) || bodyFont || "";
  if (font) out["--dlv-edit-font"] = font;
  const sizeOf = (r: EngineRun) => runSizePt(r.s);
  const styleSize = runSizePt({ sz: bodySize ?? undefined });
  const drawnSize = dominantOverDefault(worded, sizeOf, chars);
  const size = drawnSize === STYLE_DEFAULT ? styleSize : (drawnSize ?? firstIn(sizeOf) ?? dominant(ownRuns, (r) => runSizePt({ sz: r.format?.size_pt }), ownChars) ?? styleSize);
  if (size !== null) out["--dlv-edit-size"] = t("deliverables.ed.pt", { n: String(size) });
  const f = selectionFormat(engine, 0, 0);
  if (f?.bold) out["font-weight"] = "700";
  if (f?.italic) out["font-style"] = "italic";
  return out;
}

/**
 * One of a paragraph's own run formats over the UTF-16 range `from..to` (all of it when empty), as `crates/office`
 * reads it: the value when every character has it, else null. What the tools fall back on where the drawing engine has
 * not drawn the paragraph (yet).
 */
export function ownRunValue(own: DocBlockFormat | null | undefined, text: string, from: number, to: number, key: "font_family" | "highlight_color"): string | null {
  const runs = own?.runs ?? [];
  const total = [...text].length;
  const lo = codePointOffset(text, Math.min(from, to));
  const hi = from === to ? total : codePointOffset(text, Math.max(from, to));
  const [a, z] = from === to ? [0, total] : [lo, hi];
  if (z <= a) return null;
  let out: string | null | undefined;
  for (let k = a; k < z; k++) {
    const r = runs.find((x) => x.start <= k && k < x.end);
    const v = r && typeof r.format[key] === "string" ? (r.format[key] as string) : null;
    if (out === undefined) out = v;
    else if (out !== v) return null;
  }
  return out ?? null;
}

/** The table picker's grid: Insert › Table offers up to this many rows and columns at a press. */
export const TABLE_PICK = { rows: 6, cols: 8 } as const;

/**
 * Where an arrow key takes the keys in the table picker, as a grid: up and down a row, left and right a column (the
 * other way in right to left, where the grid is drawn from the right). `at` is the cell's place in reading order (row by
 * row). Null where the key is not an arrow, or would leave the grid by a side the menu itself answers: left off the first
 * column (a submenu closes back to Insert) and right off the last (the menu bar moves on). Up off the top row and down
 * off the bottom stay where they are: a grid's edge, never a jump to its far end.
 */
export function tablePickStep(at: number, key: string, rtl = false, grid: { rows: number; cols: number } = TABLE_PICK): number | null {
  const row = Math.floor(at / grid.cols);
  const col = at % grid.cols;
  const side = key === "ArrowLeft" || key === "ArrowRight" ? ((key === "ArrowRight") !== rtl ? 1 : -1) : 0;
  if (side) {
    const to = col + side;
    return to < 0 || to >= grid.cols ? null : row * grid.cols + to;
  }
  if (key === "ArrowUp") return Math.max(0, row - 1) * grid.cols + col;
  if (key === "ArrowDown") return Math.min(grid.rows - 1, row + 1) * grid.cols + col;
  return null;
}

/**
 * A table as `crates/office` summarises it, with Iter 3E's full cells where it sends them (`officeTypes.ts` has not
 * named them yet): `cells`, each cell's whole text, row by row as long as the row is; `cells_truncated` when rows were
 * left out; `cut_cells`, the cells whose text it cut short.
 */
export type DocTableWithCells = DocTable & { cells?: string[][]; cells_truncated?: boolean; cut_cells?: [number, number][] };

/** The characters `crates/office` cuts a preview cell to: a preview cell this long may be cut, so it is never written. */
export const PREVIEW_CELL_CHARS = 80;

/** A table's cells as drawn: its full cells once the engine sends them, else its preview. Rows as long as they are. */
export function tableCells(t: DocTableWithCells | undefined): string[][] {
  if (!t) return [];
  return Array.isArray(t.cells) ? t.cells : t.preview;
}

/**
 * Whether a cell is kept as it is: with full cells, one the engine cut (`cut_cells`) or did not send; with the preview
 * alone, one past it or as long as a preview cell is cut to. Its text would be written back short, so it never is.
 */
export function cellReadOnly(t: DocTableWithCells | undefined, r: number, c: number): boolean {
  if (!t) return true;
  if (Array.isArray(t.cells)) {
    if (t.cells[r]?.[c] === undefined) return true;
    return (t.cut_cells ?? []).some(([cr, cc]) => cr === r && cc === c);
  }
  const text = t.preview[r]?.[c];
  return text === undefined || [...text].length >= PREVIEW_CELL_CHARS;
}

/** A cell's text to write against (`expect_text`): the whole of it, or null when it is kept as it is. */
export function editableCellText(t: DocTableWithCells | undefined, r: number, c: number): string | null {
  return cellReadOnly(t, r, c) ? null : (tableCells(t)[r]?.[c] ?? null);
}

/**
 * The table drawn: with full cells, each row as long as it is (no empty sliver past a short row) and only the rows the
 * engine sent (the ones it left out past its bound are counted by `tableOverflow`, never drawn as empty kept rows); with
 * the preview alone, today's grid (`tableGrid`: rows and columns past the preview drawn empty). Each cell says whether
 * it may be edited.
 */
export function tableView(t: DocTableWithCells | undefined): { text: string; readOnly: boolean }[][] {
  if (!t) return [];
  if (!Array.isArray(t.cells)) return tableGrid(t).map((row, r) => row.map((cell, c) => ({ text: cell ?? "", readOnly: cell === null || cellReadOnly(t, r, c) })));
  return t.cells.map((row, r) => row.map((text, c) => ({ text, readOnly: cellReadOnly(t, r, c) })));
}

/** The most rows and columns of a table `crates/office` sends an editor (`EDITOR_MAX_TABLE_ROWS` / `_COLS`, docx.rs). */
export const EDITOR_TABLE_MOST = { rows: 500, cols: 50 } as const;

/**
 * What of a table the editor does not draw, from its full cells: the rows the engine left out past its bound, and the
 * columns it cut each row to. A column is counted only where a drawn row reaches the engine's bound (a ragged or merged
 * row stops short on its own, its cells all there); `cols` counts the table's widest row. Nothing for the preview alone.
 *
 * Case A: a drawn row cut at 50 cells while the table's widest row is one the engine left out (past row 500) counts
 * that row's width too (`cols - 50`): the engine cuts each row at 50 and says `cols` for the whole table, so the cut
 * row's own width is not known. The count is the table's columns past the 50 drawn, never fewer than were cut.
 */
export function tableOverflow(t: DocTableWithCells | undefined): { hiddenRows: number; hiddenCols: number } {
  if (!t || !Array.isArray(t.cells)) return { hiddenRows: 0, hiddenCols: 0 };
  const hiddenRows = Math.max(0, (t.rows ?? 0) - t.cells.length);
  const widest = t.cells.reduce((most, row) => Math.max(most, row.length), 0);
  const hiddenCols = widest >= EDITOR_TABLE_MOST.cols ? Math.max(0, (t.cols ?? 0) - widest) : 0;
  return { hiddenRows, hiddenCols };
}

/** How many rows of a table the editor draws (`tableView`'s length): the rows the engine sent, else the preview grid's. */
export function drawnRowCount(t: DocTableWithCells | undefined): number {
  if (!t) return 0;
  return Array.isArray(t.cells) ? t.cells.length : Math.max(t.rows, t.preview.length);
}

/** Whether the cell a table's tools act on is one the editor draws: never a row (or a column) past the engine's bound. */
export function tableCellDrawn(t: DocTableWithCells | undefined, at: { row: number; col: number }): boolean {
  if (!t || at.row < 0 || at.col < 0 || at.row >= drawnRowCount(t)) return false;
  return !Array.isArray(t.cells) || at.col < EDITOR_TABLE_MOST.cols;
}

/**
 * Where the tools' cell goes once a row or column tool has run on `t` (the table as it was before it), the caret staying
 * in its cell as it moves: a row or column put in before it moves it on one, one taken out at the end moves it back.
 * Null where that is past what the editor then draws: the engine sends at most 500 rows of 50 cells, so Insert row
 * above on the last drawn row of a table it cut moves the cell onto a row it never sends.
 */
export function cellAfterTableTool(
  t: DocTableWithCells | undefined,
  id: "row-above" | "row-below" | "row-delete" | "col-left" | "col-right" | "col-delete",
  at: { row: number; col: number },
): { row: number; col: number } | null {
  const { rows, cols } = tableShape(t);
  const row = Math.max(0, id === "row-above" ? at.row + 1 : id === "row-delete" ? Math.min(at.row, rows - 2) : at.row);
  const col = Math.max(0, id === "col-left" ? at.col + 1 : id === "col-delete" ? Math.min(at.col, cols - 2) : at.col);
  if (!t || !Array.isArray(t.cells)) return { row, col };
  // The rows drawn after it: as many as the table then has, up to the engine's bound (`cells` is that many rows).
  const rowsAfter = rows + (id === "row-above" || id === "row-below" ? 1 : id === "row-delete" ? -1 : 0);
  if (row >= Math.min(EDITOR_TABLE_MOST.rows, rowsAfter) || col >= EDITOR_TABLE_MOST.cols) return null;
  return { row, col };
}

/** The table's overflow footer: one token per axis left undrawn, `1,500 more rows · 12 more columns`; empty for none. */
export function tableOverflowWords(o: { hiddenRows: number; hiddenCols: number }): string {
  const parts: string[] = [];
  if (o.hiddenRows > 0) parts.push(t(o.hiddenRows === 1 ? "deliverables.doc.moreRowOne" : "deliverables.doc.moreRowMany", { n: countWord(o.hiddenRows) }));
  if (o.hiddenCols > 0) parts.push(t(o.hiddenCols === 1 ? "deliverables.doc.moreColumnOne" : "deliverables.doc.moreColumnMany", { n: countWord(o.hiddenCols) }));
  return parts.join(" · ");
}

/** The rows and columns a table has, for its row and column tools: the summary's own counts. */
export function tableShape(t: DocTable | undefined): { rows: number; cols: number } {
  return { rows: Math.max(0, t?.rows ?? 0), cols: Math.max(0, t?.cols ?? 0) };
}

// ------------------------------------------------------------------------------------------------ Docs Iter 3B
//
// Find & Replace across the whole document (its paragraphs and its tables' cells), worked out with no page: where the
// words are, which of them may be written (never a block the capability map keeps, nor a cell the engine cut or left
// out), and what Replace and Replace all stage. A table cell's Tab, Shift+Tab and arrow moves, the keys that open Find,
// and the font a table's cells are drawn in.

/** One place the words searched for are found: in a paragraph's text, or a table cell's (`cell`), at UTF-16 offsets. */
export interface DocMatch {
  block: number;
  cell?: { row: number; col: number };
  from: number;
  to: number;
  /**
   * Whether Replace may write it: not in a block kept as it is, nor in a cell the engine cut or left out, nor through
   * what the drawing shows is more than plain text (`rangeWritable`, `cellMatchPara`).
   */
  editable: boolean;
  /** In a cell: the paragraph of the cell it lies in and its UTF-16 offsets there (what Replace writes, in place). */
  inPara?: { index: number; text: string; from: number; to: number };
}

/**
 * A block as the drawing engine drew it, for Replace: its engine block; `null` when it is drawn but not as the file's
 * text reads (so more than plain runs: kept); `undefined` when nothing is drawn yet (judged by the file alone).
 */
export type DrawnOf = (block: number) => EngineDocBlock | null | undefined;

/** A run Replace writes through: plain text, no link, no field result, no tracked change. */
const plainRun = (r: EngineRun) => r.t === "text" && !r.tc && !r.href && !r.lk && r.fld === undefined && r.fn === undefined;

/**
 * Whether the UTF-16 range `from..to` of a drawn paragraph is plain runs only, so `docx_replace_text_range` takes it: it
 * overlaps no link, field result or tracked insertion, and holds no object (a picture, a note's mark, a field) or
 * tracked deletion inside it. A paragraph drawn otherwise (`null`) is kept; nothing drawn (`undefined`), it may be.
 */
export function rangeWritable(b: EngineDocBlock | null | undefined, from: number, to: number): boolean {
  if (b === undefined) return true;
  if (b === null) return false;
  let at = 0;
  for (const r of b.runs ?? []) {
    const len = r.t === "text" && r.tc?.k !== "del" ? (r.text ?? "").length : 0;
    if (len === 0) {
      if ((r.t !== "text" || r.tc) && from < at && at < to) return false;
      continue;
    }
    if (!plainRun(r) && from < at + len && to > at) return false;
    at += len;
  }
  return true;
}

/** One paragraph of a table cell as Replace writes it: its index in the cell, its text, and (where drawn) its runs. */
export interface CellPara {
  index: number;
  text: string;
  drawn?: EngineDocBlock;
}

/**
 * A table cell's paragraphs, for Replace (`docx_replace_table_cell_text_range` writes inside one, by `para_index`): the
 * drawing's own, which must read as the cell's text (paragraphs joined by `\n`); with nothing drawn, a cell holding no
 * `\n` is its one paragraph. Null where that cannot be told (a `\n` that may be a line break, a nested table, a cell
 * drawn otherwise): its matches are kept.
 */
export function cellParas(table: EngineDocBlock | null | undefined, row: number, col: number, text: string, cells?: number): CellPara[] | null {
  if (table === undefined) return text.includes("\n") ? null : [{ index: 0, text }];
  const cell = engineCell(table, row, col, cells);
  const blocks = cell?.blocks ?? [];
  if (!cell || !blocks.length || blocks.some((p) => p.t !== "p")) return null;
  const paras = blocks.map((p, index) => ({ index, text: textOf(p), drawn: p }));
  return paras.map((p) => p.text).join("\n") === text ? paras : null;
}

/**
 * Where a cell match is in the cell's paragraphs (its UTF-16 offsets within the one it lies in), or null when it runs
 * across two, or crosses what is more than plain text there (a link, a field's result, a tracked change, an object).
 */
export function cellMatchPara(paras: readonly CellPara[] | null, from: number, to: number): { para: CellPara; from: number; to: number } | null {
  if (!paras) return null;
  let at = 0;
  for (const p of paras) {
    const end = at + p.text.length;
    if (from >= at && to <= end) {
      const local = { from: from - at, to: to - at };
      return rangeWritable(p.drawn, local.from, local.to) ? { para: p, ...local } : null;
    }
    at = end + 1;
  }
  return null;
}

/** The most matches Find counts: past it the count reads `5000+`. */
export const DOC_FIND_MOST = 5000;

const reEscape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * Every match of `query` in `text`, in order, never overlapping, at UTF-16 offsets in `text` itself: case aside (simple
 * case folding, which never moves an offset) unless `matchCase`. Nothing for an empty query.
 */
export function matchesIn(text: string, query: string, matchCase: boolean, most = DOC_FIND_MOST): { from: number; to: number }[] {
  if (!query || !text || most <= 0) return [];
  let re: RegExp;
  try {
    re = new RegExp(reEscape(query), matchCase ? "gu" : "giu");
  } catch {
    // A query that is no valid Unicode on its own (half a surrogate pair): matched as its code units.
    re = new RegExp(reEscape(query), matchCase ? "g" : "gi");
  }
  const out: { from: number; to: number }[] = [];
  for (let m = re.exec(text); m && out.length < most; m = re.exec(text)) {
    if (m[0].length === 0) {
      re.lastIndex++;
      continue;
    }
    out.push({ from: m.index, to: m.index + m[0].length });
  }
  return out;
}

/**
 * Every match in the document, in its order: each paragraph's text, then a table's cells row by row as they are drawn
 * (`tableView`). `locked` says which blocks are kept as they are (the capability map, the engine's own mark).
 */
export function findInDocument(
  blocks: readonly DocBlock[],
  tables: ReadonlyMap<number, DocTableWithCells>,
  query: string,
  opts: { matchCase?: boolean; locked?: (block: number) => boolean; most?: number; drawn?: DrawnOf } = {},
): DocMatch[] {
  const most = opts.most ?? DOC_FIND_MOST;
  const matchCase = !!opts.matchCase;
  const out: DocMatch[] = [];
  if (!query) return out;
  for (const b of blocks) {
    if (out.length >= most) break;
    const kept = !!opts.locked?.(b.block_index);
    const drawn = opts.drawn ? opts.drawn(b.block_index) : undefined;
    if (b.kind === "paragraph") {
      for (const m of matchesIn(b.text, query, matchCase, most - out.length)) out.push({ block: b.block_index, from: m.from, to: m.to, editable: !kept && rangeWritable(drawn, m.from, m.to) });
    } else if (b.kind === "table") {
      const view = tableView(tables.get(b.block_index));
      view.forEach((row, r) =>
        row.forEach((cell, c) => {
          if (out.length >= most) return;
          const found = matchesIn(cell.text, query, matchCase, most - out.length);
          if (!found.length) return;
          const paras = !kept && !cell.readOnly ? cellParas(drawn, r, c, cell.text) : null;
          for (const m of found) {
            const at = cellMatchPara(paras, m.from, m.to);
            out.push({ block: b.block_index, cell: { row: r, col: c }, from: m.from, to: m.to, editable: !!at, ...(at ? { inPara: { index: at.para.index, text: at.para.text, from: at.from, to: at.to } } : {}) });
          }
        }),
      );
    }
  }
  return out;
}

/** The count Find shows: `3 / 12`, `5000+` past the most, `0 / 0` for none; empty before anything is typed. */
export function findCountWord(at: number, total: number, query: string): string {
  if (!query) return "";
  const all = total >= DOC_FIND_MOST ? `${countWord(DOC_FIND_MOST)}+` : countWord(total);
  return total === 0 ? "0 / 0" : `${countWord(Math.min(at, total - 1) + 1)} / ${all}`;
}

/** A place in the document Find counts from: a block, a cell of it (a table's), an offset in its text. */
export interface DocPlace {
  block: number;
  cell?: { row: number; col: number };
  from: number;
}

/** Document order: block, then (in a table) row and column, then offset; a paragraph's place is before any cell's. */
function placeOrder(a: DocPlace, b: DocPlace): number {
  return a.block - b.block || (a.cell?.row ?? -1) - (b.cell?.row ?? -1) || (a.cell?.col ?? -1) - (b.cell?.col ?? -1) || a.from - b.from;
}

/**
 * The match Find goes to first: the first at or after a place in the document (block, cell, then offset), round the
 * end. After a Replace, the place just past the words written, so a replacement holding the query is never found again.
 */
export function firstMatchFrom(matches: readonly DocMatch[], at: DocPlace | null): number {
  if (!at || !matches.length) return 0;
  const k = matches.findIndex((m) => placeOrder(m, at) >= 0);
  return k < 0 ? 0 : k;
}

const sameCell = (a: DocMatch, b: DocMatch) => a.block === b.block && a.cell?.row === b.cell?.row && a.cell?.col === b.cell?.col;

/**
 * What Replace (one match) and Replace all (every one) stage, as one step: in a paragraph, each match replaced in place
 * (`docx_replace_text_range`, from its end back to its start, so the offsets before it still hold and the runs around
 * it keep their formatting); in a table cell the same, inside the one paragraph of the cell it lies in
 * (`docx_replace_table_cell_text_range`), so a bold label or a second paragraph keeps its own look. A match that may not be written (a block kept as it is, a cut or absent cell, more than
 * plain text) is counted as skipped, never staged. At most `budget` operations (what the session still takes before a
 * save), in document order: the matches past it are counted as `left`, never staged. Code points, as the engine counts.
 */
export function replaceOps(
  matches: readonly DocMatch[],
  blocks: readonly DocBlock[],
  tables: ReadonlyMap<number, DocTableWithCells>,
  replacement: string,
  budget = Number.POSITIVE_INFINITY,
): { ops: OfficePatch[]; replaced: number; skipped: number; left: number } {
  const ops: OfficePatch[] = [];
  let replaced = 0;
  let skipped = 0;
  let left = 0;
  const byBlock = new Map<number, DocBlock>(blocks.map((b) => [b.block_index, b]));
  const groups: DocMatch[][] = [];
  for (const m of matches) {
    if (!m.editable) {
      skipped++;
      continue;
    }
    const g = groups.find((x) => sameCell(x[0]!, m));
    if (g) g.push(m);
    else groups.push([m]);
  }
  for (const g of groups) {
    const first = g[0]!;
    if (!first.cell) {
      const b = byBlock.get(first.block);
      if (!b || b.kind !== "paragraph") {
        skipped += g.length;
        continue;
      }
      // In document order, as many as the budget takes; then written from the last back.
      const mine: OfficePatch[] = [];
      for (const m of [...g].sort((x, y) => x.from - y.from)) {
        const expect = b.text.slice(m.from, m.to);
        if (m.to > b.text.length || !expect) {
          skipped++;
          continue;
        }
        if (expect === replacement) continue;
        if (ops.length + mine.length >= budget) {
          left++;
          continue;
        }
        mine.push({ op: "docx_replace_text_range", block_index: b.block_index, start: codePointOffset(b.text, m.from), end: codePointOffset(b.text, m.to), expect_text: expect, new_text: replacement });
        replaced++;
      }
      ops.push(...mine.reverse());
      continue;
    }
    const t = tables.get(first.block);
    const before = editableCellText(t, first.cell.row, first.cell.col);
    if (before === null) {
      skipped += g.length;
      continue;
    }
    // Each match in place in its paragraph of the cell, its runs kept; in document order as the budget takes them,
    // then written from the last back, so the offsets before each still hold.
    const mine: OfficePatch[] = [];
    for (const m of [...g].sort((x, y) => x.from - y.from)) {
      const p = m.inPara;
      const expect = before.slice(m.from, m.to);
      if (!p || m.to > before.length || !expect || p.text.slice(p.from, p.to) !== expect) {
        skipped++;
        continue;
      }
      if (expect === replacement) continue;
      if (ops.length + mine.length >= budget) {
        left++;
        continue;
      }
      mine.push(...tableCellRangeOps(first.block, first.cell.row, first.cell.col, p.index, p.text, p.from, p.to, replacement));
      replaced++;
    }
    ops.push(...mine.reverse());
  }
  return { ops, replaced, skipped, left };
}

/** The keys that open Find (⌘F), Find and replace (⌘⇧H on a Mac, Ctrl+H elsewhere) and step it (⌘G, ⌘⇧G). */
export type DocFindKey = "find" | "replace" | "next" | "prev";

/** The Find key a press is, or null: the platform's command key, never AltGr or Alt, the letter typed on any layout. */
export function docFindKey(e: KeyPress, mac = apple()): DocFindKey | null {
  if (e.altGraph || e.altKey) return null;
  if (mac ? !e.metaKey || e.ctrlKey : !e.ctrlKey || e.metaKey) return null;
  const typed = e.key.length === 1 ? e.key.toLowerCase() : "";
  const letter = /^[a-z]$/.test(typed) ? typed : /\p{L}/u.test(typed) || !typed ? (/^Key([A-Z])$/.exec(e.code ?? "")?.[1]?.toLowerCase() ?? "") : "";
  const shift = !!e.shiftKey;
  if (letter === "f") return shift ? null : "find";
  if (letter === "h") return mac ? (shift ? "replace" : null) : "replace";
  if (letter === "g") return shift ? "prev" : "next";
  return null;
}

/** A table drawn as `tableView` draws it: each cell, and whether it may be written. */
type CellGrid = readonly (readonly { readOnly: boolean }[])[];

/** The cell Tab moves to (Shift+Tab, the one before), row by row, past the cells kept as they are; null at an end. */
export function tabCell(grid: CellGrid, row: number, col: number, dir: 1 | -1): { row: number; col: number } | null {
  let r = row;
  let c = col;
  for (;;) {
    c += dir;
    if (c < 0) {
      r -= 1;
      if (r < 0) return null;
      c = (grid[r]?.length ?? 0) - 1;
    } else if (c >= (grid[r]?.length ?? 0)) {
      r += 1;
      c = 0;
      if (r >= grid.length) return null;
    }
    if (c < 0 || !grid[r]?.[c]) continue;
    if (!grid[r]![c]!.readOnly) return { row: r, col: c };
  }
}

/**
 * The cell ArrowUp (`dir` -1) or ArrowDown moves to: the nearest row that way with a cell that may be written at this
 * column (a short row's last cell where it stops before it); null where none is.
 */
export function verticalCell(grid: CellGrid, row: number, col: number, dir: 1 | -1): { row: number; col: number } | null {
  for (let r = row + dir; r >= 0 && r < grid.length; r += dir) {
    const len = grid[r]?.length ?? 0;
    if (!len) continue;
    const c = Math.min(col, len - 1);
    if (!grid[r]![c]!.readOnly) return { row: r, col: c };
  }
  return null;
}

/**
 * Whether Tab in this cell appends a row (Docs' and Word's own): there is no cell to go on to, the cell is in the last
 * row, and the engine sent every row (a table whose rows it left out has rows past the ones drawn, never appended to
 * blind), nor where the table already has the most rows the engine sends (`EDITOR_TABLE_MOST.rows`: the row appended
 * would never be drawn). `cells_truncated` alone is no bar: the engine says it for a cut cell's text too, every row sent.
 */
export function tabAppendsRow(t: DocTableWithCells | undefined, grid: CellGrid, row: number, col: number): boolean {
  if (!t) return false;
  const rows = tableShape(t).rows;
  const sent = Array.isArray(t.cells) ? t.cells.length : t.preview.length;
  // The engine sends at most 500 rows: a table of 500 has no row past it the editor would draw (Review 2 N2).
  if (Array.isArray(t.cells) && rows >= EDITOR_TABLE_MOST.rows) return false;
  return rows > 0 && sent >= rows && row === rows - 1 && tabCell(grid, row, col, 1) === null;
}

/** The font a table's cells are drawn in: the first run of its cells the drawing engine names one for, as CSS. */
export function tableFontCss(engine: EngineDocBlock | null | undefined): string {
  for (const row of engine?.rows ?? []) for (const cell of row.cells ?? []) for (const p of cell.blocks ?? []) for (const r of p.runs ?? []) if (r.t === "text" && r.s?.font) return fontStackCss(r.s.font);
  return "";
}

/**
 * The document's body font as CSS: the family most of its paragraphs' characters are drawn in (the first 400
 * paragraphs read), so a table with no runs of its own (a new one, its cells empty) is set in it too, never the page's
 * fallback serif.
 */
export function bodyFontCss(engine: readonly EngineDocBlock[]): string {
  const weight = new Map<string, number>();
  let seen = 0;
  for (const b of engine) {
    if (b.t !== "p") continue;
    if (++seen > 400) break;
    for (const r of b.runs ?? []) if (r.t === "text" && r.s?.font && r.text) weight.set(r.s.font, (weight.get(r.s.font) ?? 0) + r.text.length);
  }
  let best: string | null = null;
  for (const [f, n] of weight) if (best === null || n > weight.get(best)!) best = f;
  return best ? fontStackCss(best) : "";
}

/**
 * The document's body size in points: the size most of its paragraphs' characters are drawn at (the first 400
 * paragraphs read), so an empty or new paragraph's box opens at it, never the page's own size. Null where no run says one.
 */
export function bodySizePt(engine: readonly EngineDocBlock[]): number | null {
  const runs: EngineRun[] = [];
  let seen = 0;
  for (const b of engine) {
    if (b.t !== "p") continue;
    if (++seen > 400) break;
    for (const r of b.runs ?? []) if (r.t === "text" && r.tc?.k !== "del" && r.text) runs.push(r);
  }
  return dominant(runs, (r) => runSizePt(r.s), (r) => r.text!.length);
}

// ------------------------------------------------------------------------------------------------ links (Track 3B-Link)
//
// A paragraph's links as `crates/office` reads them (`ParagraphFormat.links`, by code point), turned to the UTF-16
// offsets the page and the edit box count in; the link a selection or a caret is on; and the drawn runs split at a
// link's edges, so its words are drawn as a link and only a safe address is ever followed.

/** The UTF-16 offset of code point `cp` of `text` (clamped to its end). */
export function utf16Offset(text: string, cp: number): number {
  let at = 0;
  let n = 0;
  for (const ch of text) {
    if (n >= cp) break;
    at += ch.length;
    n++;
  }
  return at;
}

/** A link over a paragraph's UTF-16 `from..to`: its address as the document holds it, and that address if safe to follow. */
export interface Link16 {
  from: number;
  to: number;
  url: string | null;
  anchor: string | null;
  safe: string | null;
}

/** A paragraph's links in UTF-16 offsets, in order, `safe` the address only where it may be followed. */
export function paragraphLinks(b: DocBlock | null | undefined, safe: (url: string | null | undefined) => string | null): Link16[] {
  const links: LinkSpan[] = ownFormat(b)?.links ?? [];
  const text = b?.text ?? "";
  return links
    .filter((l) => Number.isInteger(l.start) && Number.isInteger(l.end) && l.end > l.start)
    .map((l) => ({ from: utf16Offset(text, l.start), to: utf16Offset(text, l.end), url: l.url ?? null, anchor: l.anchor ?? null, safe: safe(l.url) }))
    .filter((l) => l.to > l.from)
    .sort((a, b) => a.from - b.from);
}

/**
 * The words of a paragraph that stand apart from those round them (`HeldWords`, by code point): its links', and the ones
 * a comment is on, to its end or from its start where the comment goes on in another paragraph. A comment on no words
 * holds none.
 */
export function paragraphHeld(b: DocBlock | null | undefined, comments: readonly DocComment[] | null | undefined): HeldWords[] {
  if (!b) return [];
  const links = (ownFormat(b)?.links ?? []).map(({ start, end }): HeldWords => ({ start, end }));
  const length = [...b.text].length;
  const noted = (comments ?? []).flatMap(({ anchor: a }): HeldWords[] => {
    if (!a || a.row !== undefined) return [];
    const last = a.end_block_index ?? a.block_index;
    if (b.block_index < a.block_index || last < b.block_index) return [];
    const start = b.block_index === a.block_index ? a.start : 0;
    const end = b.block_index === last ? a.end : length;
    return start < end ? [{ start, end, comment: true }] : [];
  });
  return [...links, ...noted];
}

/**
 * The link a selection is on (the first it overlaps) or a caret is on: inside it or at its end, as Docs reads it, else
 * at its start (a link ending there wins, so two links side by side always give the same one). Edit then works on the
 * whole link; null where there is none.
 */
export function linkAt(links: readonly Link16[], from: number, to: number): Link16 | null {
  const lo = Math.min(from, to);
  const hi = Math.max(from, to);
  if (lo === hi) return links.find((l) => l.from < lo && lo <= l.to) ?? links.find((l) => l.from === lo) ?? null;
  return links.find((l) => l.from < hi && l.to > lo) ?? null;
}

/**
 * Whether the Link panel's words are still what it opened on (Track 5A Mi-2): the same words, and, when it edits a
 * link (`edit`), that link still over exactly them (an undo may take the link off and leave the words). Apply and Remove
 * write nothing, and the panel goes, where they are not.
 */
export function linkHeld(b: DocBlock | null | undefined, t: { from: number; to: number; expect: string; edit: boolean }, safe: (url: string | null | undefined) => string | null): boolean {
  if (!b || b.kind !== "paragraph" || b.text.slice(t.from, t.to) !== t.expect) return false;
  return !t.edit || paragraphLinks(b, safe).some((l) => l.from === t.from && l.to === t.to);
}

/** A drawn piece of a paragraph, and the link it lies in (its safe address, or null where it may not be followed). */
export interface LinkedPiece extends DrawnRun {
  link?: { safe: string | null };
}

/**
 * The paragraph's drawn runs (or its plain text) cut at its links' edges, each piece in a link marked as one. Where the
 * pieces do not read as the paragraph's text, they are drawn as they are (no link is guessed at).
 */
export function linkedPieces(runs: readonly DrawnRun[], text: string, links: readonly Link16[]): LinkedPiece[] {
  const pieces = runs.length ? runs : [{ text, css: "" }];
  if (!links.length || pieces.map((p) => p.text).join("") !== text) return [...pieces];
  const cuts = new Set<number>();
  for (const l of links) cuts.add(l.from).add(l.to);
  const out: LinkedPiece[] = [];
  let at = 0;
  for (const p of pieces) {
    if (p.sym) {
      // In a link only with its words on both sides: at its edge, nothing says which side the symbol is on.
      const link = links.find((l) => l.from < at && at < l.to);
      out.push({ ...p, ...(link ? { link: { safe: link.safe } } : {}) });
      continue;
    }
    const end = at + p.text.length;
    const inner = [...cuts].filter((c) => c > at && c < end).sort((a, b) => a - b);
    let from = at;
    for (const c of [...inner, end]) {
      // Never between the halves of a surrogate pair: such a cut is left to the next edge.
      if (c < end && c > 0 && /[\uDC00-\uDFFF]/.test(text[c] ?? "")) continue;
      const link = links.find((l) => l.from <= from && c <= l.to);
      out.push({ text: text.slice(from, c), css: p.css, ...(link ? { link: { safe: link.safe } } : {}) });
      from = c;
    }
    at = end;
  }
  return out.filter((p) => p.sym || p.text.length > 0);
}

// ------------------------------------------------------------------------------------------------ pictures (Track 5A)

/**
 * A picture a body paragraph holds (`w:drawing`, inline or anchored), as the file says it: the media part it shows (a
 * zip name, lower case), its size on the page in EMU (`wp:extent`), what a reader is told it shows (`alt`:
 * `wp:docPr@descr`, else its title) and its own description alone (`descr`, what Alt text edits: never the title, so a
 * description cleared stays cleared), and its place among the paragraph's pictures as `crates/office` counts them
 * (`imageIndex`, `image_ops.rs`: every one with a positive size and an internal part, whatever its format, before a
 * reader leaves out the ones it cannot draw). `drawingId` is the drawing's own id (`wp:docPr@id`): it stays with the
 * drawing as others come and go round it, but a file may leave it out (null) or give one to two drawings.
 */
export interface DocPictureRef {
  part: string;
  cx: number;
  cy: number;
  alt: string;
  descr: string;
  imageIndex: number;
  drawingId: string | null;
}

/** A section of the body: the last block in it, and its text width in EMU (its page less its margins), null if not said. */
export interface DocSection {
  last: number;
  textWidthEmu: number | null;
}

/** What the readback finds in `word/document.xml`: each body paragraph's pictures by block index, and the text width. */
export interface DocDrawings {
  pictures: Map<number, DocPictureRef[]>;
  /** The last section's text width in EMU (`w:sectPr` of the body itself: what the engine fits a new picture to), null if not said. */
  textWidthEmu: number | null;
  /** Every section in order: a file may turn its page (portrait, then landscape), and each is as wide as its own says. */
  sections: DocSection[];
}

/** The text width (EMU) of the section a body block stands in; null where the file says no page for it. */
export function textWidthAt(sections: readonly DocSection[], block: number): number | null {
  return sections.find((s) => block <= s.last)?.textWidthEmu ?? null;
}

/** Elements a body block may sit in and still be one (`crates/office` `push_blocks`): content controls, custom XML. */
const BLOCK_HOSTS = new Set(["sdt", "sdtContent", "customXml"]);

/**
 * Whether each table of the body, in order, sets its columns right to left (`w:bidiVisual` in its own properties): the
 * tables `crates/office` counts as blocks, never one inside a cell or a text box, nor the properties a tracked change
 * keeps from before. Empty where no table says so.
 */
export function parseTableDirections(documentXml: string): boolean[] {
  if (!documentXml.includes("bidiVisual")) return [];
  const out: boolean[] = [];
  const stack: string[] = [];
  let inBody = false;
  /** The depth the table being read opened at; null outside one. */
  let table: number | null = null;
  for (const t of tags(documentXml)) {
    if (!inBody) {
      if (t.open && t.name === "body") inBody = !t.close;
      continue;
    }
    if (!t.open) {
      if (t.name === "body" && stack.length === 0) break;
      stack.pop();
      if (stack.length === table) table = null;
      continue;
    }
    if (t.name === "tbl" && table === null && stack.every((n) => BLOCK_HOSTS.has(n))) {
      out.push(false);
      if (!t.close) table = stack.length;
    } else if (t.name === "bidiVisual" && table !== null && stack.length === table + 2 && stack[table + 1] === "tblPr") {
      out[out.length - 1] = !/^(?:0|false|off)$/i.test(ATTR(t.attrs, "val") ?? "");
    }
    if (!t.close) stack.push(t.name);
  }
  return out;
}

/** A relationship target as a zip name (from `word/`), lower case; null for one outside the package. */
function relPart(target: string): string | null {
  const parts = target.startsWith("/") ? [] : ["word"];
  for (const p of target.split("/")) {
    if (!p || p === ".") continue;
    if (p === "..") {
      if (!parts.length) return null;
      parts.pop();
    } else parts.push(p);
  }
  if (!parts.length) return null;
  try {
    return decodeURIComponent(parts.join("/")).toLowerCase();
  } catch {
    return parts.join("/").toLowerCase();
  }
}

/**
 * The pictures of each body paragraph, counted in the blocks `crates/office` counts (paragraphs and tables of the body,
 * through content controls and custom XML), and the body's text width. A picture in a table, an external one, a
 * fallback's copy (`mc:Fallback`) or one with no part is left out: what is drawn is never guessed at.
 */
export function parseDocxDrawings(documentXml: string, relsXml: string | null): DocDrawings {
  const rels = new Map<string, string>();
  for (const t of tags(relsXml ?? "")) {
    if (!t.open || t.name !== "Relationship") continue;
    const id = ATTR(t.attrs, "Id");
    const target = ATTR(t.attrs, "Target");
    if (!id || !target || /^external$/i.test(ATTR(t.attrs, "TargetMode") ?? "")) continue;
    const part = relPart(unxml(target));
    if (part) rels.set(id, part);
  }
  const pictures = new Map<number, DocPictureRef[]>();
  // Elements open from the body down; -1 until the body opens.
  const stack: string[] = [];
  let inBody = false;
  let blocks = 0;
  /** The paragraph being read (its block index) and the depth it opened at; null outside one or in a table. */
  let para: { index: number; depth: number } | null = null;
  let table: number | null = null;
  let drawing: { depth: number; cx: number; cy: number; alt: string; descr: string; id: string | null; part: string | null } | null = null;
  let fallback: number | null = null;
  let sect: { depth: number; last: number; page: number | null; left: number | null; right: number | null } | null = null;
  let textWidthEmu: number | null = null;
  const sections: DocSection[] = [];
  const num = (attrs: string, name: string) => {
    const raw = ATTR(attrs, name);
    const v = raw === null || raw.trim() === "" ? NaN : Number(raw);
    return Number.isFinite(v) ? v : null;
  };
  for (const t of tags(documentXml)) {
    if (!inBody) {
      if (t.open && t.name === "body") inBody = !t.close;
      continue;
    }
    if (t.open) {
      const depth = stack.length;
      // A block: a paragraph or table of the body itself, or of a content control or custom XML in it.
      if ((t.name === "p" || t.name === "tbl") && para === null && table === null && stack.every((n) => BLOCK_HOSTS.has(n))) {
        const index = blocks++;
        if (!t.close) {
          if (t.name === "p") para = { index, depth };
          else table = depth;
        }
      } else if (t.name === "sectPr" && !sect && (depth === 0 || (para && depth === para.depth + 2 && stack[depth - 1] === "pPr"))) {
        // A section ends with the paragraph whose properties hold it; the last one with the body.
        if (!t.close) sect = { depth, last: para?.index ?? Infinity, page: null, left: null, right: null };
        else if (para) sections.push({ last: para.index, textWidthEmu: null });
      } else if (sect) {
        // Its own page and margins only: never the ones a tracked change to it keeps from before (`sectPrChange`).
        if (depth === sect.depth + 1 && t.name === "pgSz") sect.page = num(t.attrs, "w");
        else if (depth === sect.depth + 1 && t.name === "pgMar") {
          sect.left = num(t.attrs, "left");
          sect.right = num(t.attrs, "right");
        }
      } else if (para && fallback === null) {
        if (t.name === "Fallback") fallback = t.close ? null : depth;
        else if (t.name === "drawing" && !drawing) drawing = t.close ? null : { depth, cx: 0, cy: 0, alt: "", descr: "", id: null, part: null };
        else if (drawing && t.name === "extent" && !drawing.cx) {
          drawing.cx = num(t.attrs, "cx") ?? 0;
          drawing.cy = num(t.attrs, "cy") ?? 0;
        } else if (drawing && t.name === "docPr") {
          drawing.descr = unxml(ATTR(t.attrs, "descr") ?? "");
          drawing.alt = drawing.descr || unxml(ATTR(t.attrs, "title") ?? "");
          drawing.id ??= ATTR(t.attrs, "id")?.trim() || null;
        }
        else if (drawing && t.name === "blip" && !drawing.part) {
          const rid = ATTR(t.attrs, "embed");
          drawing.part = rid ? (rels.get(rid) ?? null) : null;
        }
      }
      if (!t.close) stack.push(t.name);
      continue;
    }
    // A closing tag.
    if (t.name === "body" && stack.length === 0) break;
    stack.pop();
    const depth = stack.length;
    if (fallback !== null && depth === fallback) fallback = null;
    else if (drawing && depth === drawing.depth) {
      if (drawing.part && drawing.cx > 0 && drawing.cy > 0 && para) {
        const list = pictures.get(para.index) ?? [];
        list.push({ part: drawing.part, cx: drawing.cx, cy: drawing.cy, alt: drawing.alt, descr: drawing.descr, imageIndex: list.length, drawingId: drawing.id });
        pictures.set(para.index, list);
      }
      drawing = null;
    } else if (para && depth === para.depth) para = null;
    else if (table !== null && depth === table) table = null;
    else if (sect && depth === sect.depth) {
      // `crates/office` `text_width`: the page less its margins (an inch each when not said), only where it says a page.
      const width = sect.page === null ? null : sect.page - (sect.left ?? 1440) - (sect.right ?? 1440);
      const emu = width === null ? null : (width > 0 ? width : 9_026) * 635;
      sections.push({ last: sect.last, textWidthEmu: emu });
      if (sect.last === Infinity) textWidthEmu = emu;
      sect = null;
    }
  }
  return { pictures, textWidthEmu, sections };
}

/** A picture's bytes and kind, with what it is keyed by (its part, its CRC and size), so a reader may keep its drawing. */
export interface DocPictureData extends DocPictureRef {
  /** The text width (EMU) of the section it stands in: what it is drawn against, and the widest a drag may make it. */
  textWidthEmu: number | null;
  key: string;
  mime: string;
  /** Null where the caller said it already has them (`known`). */
  bytes: Uint8Array | null;
}

/** What Insert › Image says, the same in Docs and Slides. */
export const IMAGE_WORDS = {
  get tooBig() { return t("deliverables.picture.tooLarge"); },
  get kind() { return t("deliverables.picture.wrongType"); },
  get unreadable() { return t("deliverables.picture.unread"); },
  get slideGone() { return t("deliverables.picture.slideGone"); },
  get viewOnly() { return t("deliverables.picture.viewOnly"); },
  get retry() { return t("deliverables.picture.notAdded"); },
  get sideways() { return t("deliverables.picture.sideways"); },
} as const;

/**
 * What is said once a photo that could not be turned upright has gone in. Where the edits are not kept (a large photo
 * past what the journal holds), the host's own warning (`notKept`) is said with it, so neither line hides the other.
 */
export const sidewaysWords = (kept: boolean, notKept: string): string => (kept ? IMAGE_WORDS.sideways : t("deliverables.list.then", { a: `${IMAGE_WORDS.sideways}${t("deliverables.list.stop")}`, b: notKept }));

/**
 * Whether a picked picture can go in now. A save or an edit already on its way (`settled`: the session's queue run
 * out) is waited out once and `ready` read again, so the picture lands after it instead of asking for another try. A
 * file that may not be edited is never waited on; still not ready after the wait, the caller says why.
 */
export async function readyOnceSettled(ready: () => boolean, mayEdit: () => boolean, settled: () => Promise<void>): Promise<boolean> {
  if (ready()) return true;
  if (!mayEdit()) return false;
  await settled();
  return ready();
}

/**
 * The most pixels a canvas holds on iPhone and iPad (WebKit's 4096 × 4096 cap): one past it draws nothing, so a 24 MP
 * camera photo is drawn smaller, never given up on. Every browser keeps to it, so a photo lands the same on all of them.
 */
export const CANVAS_AREA_MOST = 16_777_216;

/** The size a `width` × `height` picture is drawn at to fit `most` pixels of canvas: its proportions kept, never grown. */
export function canvasFit(width: number, height: number, most = CANVAS_AREA_MOST): { width: number; height: number } {
  if (width * height <= most) return { width, height };
  const k = Math.sqrt(most / (width * height));
  return { width: Math.max(1, Math.floor(width * k)), height: Math.max(1, Math.floor(height * k)) };
}

/**
 * How a canvas is set to draw a `w` × `h` picture (as stored) upright for an EXIF `orientation` (`a, b, c, d, e, f` of
 * `setTransform`), on a canvas `w` × `h` (1 to 4) or `h` × `w` (5 to 8, a quarter turn).
 */
export function orientationTransform(orientation: number, w: number, h: number): [number, number, number, number, number, number] {
  switch (orientation) {
    case 2:
      return [-1, 0, 0, 1, w, 0];
    case 3:
      return [-1, 0, 0, -1, w, h];
    case 4:
      return [1, 0, 0, -1, 0, h];
    case 5:
      return [0, 1, 1, 0, 0, 0];
    case 6:
      return [0, 1, -1, 0, h, 0];
    case 7:
      return [0, -1, -1, 0, h, w];
    case 8:
      return [0, -1, 1, 0, 0, w];
    default:
      return [1, 0, 0, 1, 0, 0];
  }
}

/**
 * A photo turned upright (Track 5A P2): decoded as the browser draws it, its EXIF Orientation applied
 * (`createImageBitmap`, `imageOrientation: "from-image"`), drawn on a canvas at its upright size and encoded again as a
 * JPEG with no EXIF of its own, so every reader (the engine, Word, Docs, Pages) shows it upright at its true proportions.
 *
 * `stored`, the photo's own pixel size and Orientation as its bytes say (`imageFacts`, `jpegOrientation`): where the
 * browser hands back a quarter-turned photo at its stored size (it did not apply the tag), it is turned here instead.
 * Past `CANVAS_AREA_MOST` it is drawn smaller to fit (iOS draws nothing on a larger canvas); past `most` bytes it is
 * encoded once more a little lower.
 *
 * Null where the browser cannot (no `createImageBitmap` or canvas), the picture will not decode, or the result is past
 * `most` bytes.
 */
export async function uprightJpeg(photo: Blob, most: number, stored?: { width: number; height: number; orientation: number }, quality = 0.92): Promise<Uint8Array<ArrayBuffer> | null> {
  const g = globalThis as { createImageBitmap?: typeof createImageBitmap; OffscreenCanvas?: typeof OffscreenCanvas; document?: Document };
  if (!g.createImageBitmap) return null;
  let bitmap: ImageBitmap | null = null;
  // The canvas drawn on, emptied once encoded: up to 64 MiB of pixels given back at once (iOS holds them otherwise).
  let canvas: { width: number; height: number } | null = null;
  try {
    bitmap = await g.createImageBitmap(photo, { imageOrientation: "from-image" });
    const { width, height } = bitmap;
    if (!width || !height) return null;
    // Still at its stored size after a quarter-turn tag: the browser drew it as stored, so it is turned here.
    const turn = stored && stored.orientation >= 5 && stored.orientation <= 8 && stored.width !== stored.height && width === stored.width && height === stored.height ? stored.orientation : 1;
    const draw = canvasFit(width, height);
    const quarter = turn >= 5;
    const cw = quarter ? draw.height : draw.width;
    const ch = quarter ? draw.width : draw.height;
    const paint = (ctx: (CanvasDrawImage & CanvasTransform & CanvasImageSmoothing) | null): boolean => {
      if (!ctx || !bitmap) return false;
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = "high";
      const [a, b, c, d, e, f] = orientationTransform(turn, draw.width, draw.height);
      ctx.setTransform(a, b, c, d, e, f);
      ctx.drawImage(bitmap, 0, 0, draw.width, draw.height);
      return true;
    };
    let encode: ((q: number) => Promise<Blob | null>) | null = null;
    if (g.OffscreenCanvas) {
      const c = new g.OffscreenCanvas(cw, ch);
      canvas = c;
      if (!paint(c.getContext("2d"))) return null;
      encode = (q) => c.convertToBlob({ type: "image/jpeg", quality: q });
    } else if (g.document) {
      const c = g.document.createElement("canvas");
      canvas = c;
      c.width = cw;
      c.height = ch;
      if (!paint(c.getContext("2d"))) return null;
      encode = (q) => new Promise<Blob | null>((res) => c.toBlob(res, "image/jpeg", q));
    }
    if (!encode) return null;
    let out = await encode(quality);
    if (out && out.size > most && quality > 0.8) out = await encode(0.8);
    if (!out || !out.size || out.size > most) return null;
    return new Uint8Array(await out.arrayBuffer());
  } catch {
    return null;
  } finally {
    bitmap?.close();
    if (canvas) canvas.width = canvas.height = 0;
  }
}

/** A picture's bytes as an object URL to draw it from (its reader gives the URL back with `URL.revokeObjectURL`). */
export function pictureUrl(bytes: Uint8Array, mime: string): string {
  return URL.createObjectURL(new Blob([bytes as Uint8Array<ArrayBuffer>], { type: mime }));
}

const PICTURE_TYPES: Readonly<Record<string, string>> = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", jpe: "image/jpeg", gif: "image/gif", bmp: "image/bmp", webp: "image/webp" };
/** Bounds on the readback: a part as big as the engine writes, so many pictures, so much in all. */
export const PICTURES_MOST = { part: 16 << 20, count: 64, total: 96 << 20, document: 32 << 20 } as const;
const DOCUMENT_RELS = "word/_rels/document.xml.rels";

const isZip = (bytes: Uint8Array) => bytes.byteLength >= 4 && bytes[0] === 0x50 && bytes[1] === 0x4b && bytes[2] === 0x03 && bytes[3] === 0x04;

/** A `.docx`'s text width in EMU, as `crates/office` fits a picture to it; null where the file says no page size. */
export async function docxTextWidthEmu(bytes: Uint8Array): Promise<number | null> {
  if (!isZip(bytes)) return null;
  const doc = zipEntries(bytes, new Set([DOCUMENT_PART]))?.[0];
  const xml = doc ? await zipEntryBytes(bytes, doc, PICTURES_MOST.document) : null;
  return xml ? parseDocxDrawings(decodeText(xml), null).textWidthEmu : null;
}

/**
 * Every picture a `.docx`'s body paragraphs hold as `crates/office` counts them (`DocPictureRef`: their parts, sizes,
 * descriptions and indexes, no bytes read), by block index: what an edit to a picture is checked against just before
 * it is staged. Null when it is not a zip or has no document part.
 */
export async function docxPictureRefs(bytes: Uint8Array): Promise<Map<number, DocPictureRef[]> | null> {
  if (!isZip(bytes)) return null;
  const all = zipEntries(bytes, (name) => name === DOCUMENT_PART || name === DOCUMENT_RELS);
  const doc = all?.find((e) => e.name === DOCUMENT_PART);
  if (!all || !doc) return null;
  const xml = await zipEntryBytes(bytes, doc, PICTURES_MOST.document);
  if (!xml) return null;
  const relsEntry = all.find((e) => e.name === DOCUMENT_RELS);
  const rels = relsEntry ? await zipEntryBytes(bytes, relsEntry, PART_MOST) : null;
  return parseDocxDrawings(decodeText(xml), rels ? decodeText(rels) : null).pictures;
}

/**
 * The pictures a `.docx`'s body paragraphs show (raster ones a browser draws; never a vector or an unknown kind), by
 * block index. A file with no media is answered from its directory alone, nothing inflated. `known(key)`: the caller
 * has those bytes already, so they are not read again. `every` is told of all of them, those left out here too, as
 * `docxPictureRefs` reads them. Null when it is not a zip.
 */
export async function docxPictures(
  bytes: Uint8Array,
  known: (key: string) => boolean = () => false,
  every?: (refs: ReadonlyMap<number, readonly DocPictureRef[]>) => void,
): Promise<Map<number, DocPictureData[]> | null> {
  if (!isZip(bytes)) return null;
  const all = zipEntries(bytes, (name) => name === DOCUMENT_PART || name === DOCUMENT_RELS || name.startsWith("word/media/"));
  if (!all) return null;
  const byName = new Map(all.map((e) => [e.name, e]));
  const doc = byName.get(DOCUMENT_PART);
  if (!doc || !all.some((e) => e.name.startsWith("word/media/"))) return new Map();
  const xml = await zipEntryBytes(bytes, doc, PICTURES_MOST.document);
  if (!xml) return new Map();
  const relsEntry = byName.get(DOCUMENT_RELS);
  const rels = relsEntry ? await zipEntryBytes(bytes, relsEntry, PART_MOST) : null;
  const found = parseDocxDrawings(decodeText(xml), rels ? decodeText(rels) : null);
  every?.(found.pictures);
  const out = new Map<number, DocPictureData[]>();
  const read = new Map<string, Uint8Array | null>();
  let count = 0;
  let total = 0;
  for (const [block, refs] of found.pictures) {
    const list: DocPictureData[] = [];
    for (const ref of refs) {
      const e = byName.get(ref.part);
      const ending = ref.part.slice(ref.part.lastIndexOf(".") + 1);
      const mime = Object.hasOwn(PICTURE_TYPES, ending) ? PICTURE_TYPES[ending] : undefined;
      if (!e || !mime || count >= PICTURES_MOST.count) continue;
      const key = `${e.name}:${e.crc}:${e.usize}`;
      let data: Uint8Array | null = null;
      if (!known(key)) {
        if (!read.has(e.name)) {
          const fits = e.usize <= PICTURES_MOST.part && total + e.usize <= PICTURES_MOST.total;
          const got = fits ? await zipEntryBytes(bytes, e, PICTURES_MOST.part) : null;
          if (got) total += got.byteLength;
          read.set(e.name, got);
        }
        data = read.get(e.name) ?? null;
        if (!data) continue;
      }
      count++;
      list.push({ ...ref, textWidthEmu: textWidthAt(found.sections, block), key, mime, bytes: data });
    }
    if (list.length) out.set(block, list);
  }
  return out;
}

// ------------------------------------------------------------------------------------------------ the Link tool's state (Track 5A)

/**
 * A UTF-16 offset in the words a box holds now (`draft`) as one in the words the file holds (`saved`): where it lies in
 * the unchanged start or end of the two, else null (it is in what was typed, which holds no link yet).
 */
export function savedOffset(saved: string, draft: string, at: number): number | null {
  if (saved === draft) return at;
  let head = 0;
  const most = Math.min(saved.length, draft.length);
  while (head < most && saved.charCodeAt(head) === draft.charCodeAt(head)) head++;
  if (at <= head) return at;
  let tail = 0;
  while (tail < most - head && saved.charCodeAt(saved.length - 1 - tail) === draft.charCodeAt(draft.length - 1 - tail)) tail++;
  return at >= draft.length - tail ? at - (draft.length - saved.length) : null;
}

/**
 * Whether a drawn paragraph (a table cell's, say) holds a link at UTF-16 `from..to`: a selection overlapping one, or a
 * caret inside one or at either edge, as `linkAt` reads a body paragraph's.
 */
export function drawnLinkAt(b: EngineDocBlock | null | undefined, from: number, to: number): boolean {
  const lo = Math.min(from, to);
  const hi = Math.max(from, to);
  let at = 0;
  for (const r of b?.runs ?? []) {
    const len = r.t === "text" && r.tc?.k !== "del" ? (r.text ?? "").length : 0;
    if (len > 0 && (r.href || r.lk) && (lo === hi ? at <= lo && lo <= at + len : at < hi && lo < at + len)) return true;
    at += len;
  }
  return false;
}
