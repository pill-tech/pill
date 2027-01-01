// What each built-in editor's gestures stage: typed `crates/office` operations (`OfficePatch`), worked out here apart
// from the views so they are tested with no page. Cells are addressed by sheet name and A1; paragraphs by block index
// with the text they must still hold; shapes by their stable id. Text offsets are Unicode scalar values (what the
// engine counts), converted from the UTF-16 offsets the DOM gives.

import type { Capability, CapabilityMap, CellStyle, OfficePatch, ParagraphAlignment, RunFormat, ShapePreset, ShapeSelector, ShapeStyle, SheetSelector, ZOrder } from "./officeTypes";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

// ------------------------------------------------------------------------------------------------- text offsets

/** A UTF-16 offset in `text` as a count of code points (a split surrogate pair counts as before it). */
export function codePointOffset(text: string, utf16: number): number {
  let n = 0;
  for (let i = 0; i < Math.min(utf16, text.length); ) {
    const c = text.codePointAt(i)!;
    const w = c > 0xffff ? 2 : 1;
    if (i + w > utf16) break;
    i += w;
    n += 1;
  }
  return n;
}

const cps = (s: string) => [...s];

/** `start..end` of a text (code points), which reads `expect`, replaced with `insert`. */
export interface TextEdit {
  start: number;
  end: number;
  expect: string;
  insert: string;
}

/**
 * The smallest replacement turning `before` into `after`: the code points they share at both ends are kept, so the
 * runs (and their formatting) around an edit are never rewritten. Null when nothing changed.
 */
export function textDiff(before: string, after: string): TextEdit | null {
  if (before === after) return null;
  const a = cps(before);
  const b = cps(after);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let ea = a.length;
  let eb = b.length;
  while (ea > start && eb > start && a[ea - 1] === b[eb - 1]) {
    ea--;
    eb--;
  }
  return { start, end: ea, expect: a.slice(start, ea).join(""), insert: b.slice(start, eb).join("") };
}

/** How far an edit is slid along letters that repeat, looking for a place of its own. */
const SLIDE_MOST = 200;
/**
 * The places an edit of `text` may have been made, by what is read alone: an `l` typed beside an `l` is the one before or
 * the one after. The one given first, then each a letter earlier.
 */
export function placesOf(text: readonly string[], d: TextEdit): TextEdit[] {
  const out = [d];
  let insert = cps(d.insert);
  let { start, end } = d;
  while (out.length < SLIDE_MOST && start > 0 && (start === end ? insert.length > 0 && text[start - 1] === insert[insert.length - 1] : !insert.length && text[start - 1] === text[end - 1])) {
    if (start === end) insert = [insert[insert.length - 1]!, ...insert.slice(0, -1)];
    start--;
    end--;
    out.push({ start, end, expect: text.slice(start, end).join(""), insert: insert.join("") });
  }
  return out;
}

/** Words of a text that stand apart from those round them (code points): a link's, or ones a comment is on. */
export interface HeldWords {
  start: number;
  end: number;
  /** A comment is on them, and no link: what is typed in them keeps their own look. */
  comment?: true;
}

/** Whether an edit of `text` is made in any of `held`, or reaches into it. One at its edge is beside it, but for letters that carry on its last word. */
export const reachesInto = (text: readonly string[], held: readonly HeldWords[], d: TextEdit): boolean =>
  held.some((h) => (d.start < d.end ? d.start < h.end && h.start < d.end : h.start < d.start && (d.start < h.end || (d.start === h.end && carried(text[h.end - 1]!, cps(d.insert)) > 0))));

/** The words `held` that tell one of the `places` from another: not a comment's with every one of them inside it. */
export const tellingApart = (held: readonly HeldWords[], places: readonly TextEdit[]): HeldWords[] =>
  held.filter((h) => !h.comment || !places.every((p) => (p.start < p.end ? h.start <= p.start && p.end <= h.end : h.start < p.start && p.start < h.end)));

/**
 * Which of the `places` an edit of `text` may have been made in (`placesOf`) it is taken to be: beside the words `held`
 * where one is, else at their edge, else the first. "the " typed before the link "terms" reads as "he t" typed after its
 * first letter, and "planning " before "plan" as "ning plan" typed after its last: neither is any part of the link.
 * Where each of them reaches into held words: what is taken out is all in one link (the whole of it, never part of it and
 * a letter beside it), else in words a comment alone is on, as what is put in is, else the first.
 */
export const placeBeside = (text: readonly string[], held: readonly HeldWords[], places: readonly TextEdit[]): TextEdit => {
  const near = tellingApart(held, places);
  const links = near.filter((h) => !h.comment);
  return (
    places.find((p) => !reachesInto(text, near, p)) ??
    places.find((p) => p.start === p.end && !near.some((h) => h.start < p.start && p.start < h.end)) ??
    places.find((p) => p.start < p.end && links.some((h) => h.start <= p.start && p.end <= h.end)) ??
    places.find((p) => !reachesInto(text, links, p)) ??
    places[0]!
  );
};

/** `textDiff`, beside the words `held` where it may have been made there (`placeBeside`). */
export function diffBeside(before: string, after: string, held: readonly HeldWords[]): TextEdit | null {
  const d = textDiff(before, after);
  const text = cps(before);
  return d && reachesInto(text, held, d) ? placeBeside(text, held, placesOf(text, d)) : d;
}

// ------------------------------------------------------------------------------------------------- spreadsheets

export const sheetByName = (name: string): SheetSelector => ({ name });

const NUMBER = /^[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?$/;

/**
 * What typing `input` into a cell stages: `=…` a formula (its cached result dropped, the workbook recalculating on
 * open), nothing a clear, a plain number a number, TRUE/FALSE a truth value, anything else text. `'` keeps the rest as
 * text, as spreadsheets do.
 */
export function cellInputOps(sheet: string, cell: string, input: string): OfficePatch[] {
  const s = sheetByName(sheet);
  if (input === "") return [{ op: "xlsx_clear_cell", sheet: s, cell }];
  if (input.startsWith("'")) return [{ op: "xlsx_set_cell_value", sheet: s, cell, value: { type: "text", value: input.slice(1) } }];
  if (input.startsWith("=") && input.length > 1) return [{ op: "xlsx_set_cell_formula", sheet: s, cell, formula: input.slice(1) }];
  const t = input.trim();
  if (NUMBER.test(t)) {
    const n = Number(t);
    if (Number.isFinite(n)) return [{ op: "xlsx_set_cell_value", sheet: s, cell, value: { type: "number", value: n } }];
  }
  if (/^(true|false)$/i.test(t)) return [{ op: "xlsx_set_cell_value", sheet: s, cell, value: { type: "bool", value: /^true$/i.test(t) } }];
  return [{ op: "xlsx_set_cell_value", sheet: s, cell, value: { type: "text", value: input } }];
}

export function cellStyleOps(sheet: string, range: string, style: CellStyle): OfficePatch[] {
  return Object.keys(style).length ? [{ op: "xlsx_set_cell_style", sheet: sheetByName(sheet), range, style }] : [];
}

/** A colour as the engine takes it (`RRGGBB`, no `#`), or null. */
export function hexColor(css: string): string | null {
  const m = /^#?([0-9a-f]{6})$/i.exec(css.trim());
  return m ? m[1]!.toUpperCase() : null;
}

export function rowOps(kind: "insert" | "delete", sheet: string, row1: number, count: number): OfficePatch[] {
  return [{ op: kind === "insert" ? "xlsx_insert_rows" : "xlsx_delete_rows", sheet: sheetByName(sheet), row: row1, count }];
}

export function colOps(kind: "insert" | "delete", sheet: string, col: string, count: number): OfficePatch[] {
  return [{ op: kind === "insert" ? "xlsx_insert_cols" : "xlsx_delete_cols", sheet: sheetByName(sheet), col, count }];
}

/** Excel's rules for a sheet's name: 1 to 31 characters, none of `\ / ? * [ ] :`, not starting or ending with `'`. */
export function sheetNameProblem(name: string, taken: readonly string[]): string | null {
  const n = name.trim();
  if (!n) return t("deliverables.sheet.nameEmpty");
  if (n.length > 31) return t("deliverables.sheet.nameLong");
  if (/[\\/?*[\]:]/.test(n) || n.startsWith("'") || n.endsWith("'")) return t("deliverables.sheet.nameChars");
  if (taken.some((t) => t.toLowerCase() === n.toLowerCase())) return t("deliverables.sheet.nameTaken");
  return null;
}

/** The first free `Sheet<n>`. */
export function nextSheetName(taken: readonly string[]): string {
  const lower = new Set(taken.map((t) => t.toLowerCase()));
  for (let n = taken.length + 1; ; n++) if (!lower.has(`sheet${n}`)) return `Sheet${n}`;
}

export function addSheetOps(name: string, position?: number): OfficePatch[] {
  return [{ op: "xlsx_add_sheet", name, ...(position === undefined ? {} : { position }) }];
}

export function renameSheetOps(from: string, to: string): OfficePatch[] {
  return from === to ? [] : [{ op: "xlsx_rename_sheet", sheet: sheetByName(from), new_name: to }];
}

// ------------------------------------------------------------------------------------------------- documents

/**
 * Editing a paragraph's text in place: only the changed span is replaced, the runs around it kept. `held`: its links and
 * the words its comments are on (`paragraphHeld`), which words typed or deleted beside them are no part of (`diffBeside`).
 */
export function paragraphTextOps(blockIndex: number, before: string, after: string, held: readonly HeldWords[] = []): OfficePatch[] {
  const d = diffBeside(before, after, held);
  if (!d) return [];
  return [{ op: "docx_replace_text_range", block_index: blockIndex, start: d.start, end: d.end, expect_text: d.expect, new_text: d.insert }];
}

/**
 * Formatting a selection of a paragraph (UTF-16 offsets from the DOM), checked against the words selected (the engine
 * compares `expect_text` with the range's own characters). No selection formats the whole paragraph.
 */
export function runFormatOps(blockIndex: number, text: string, from16: number, to16: number, format: RunFormat): OfficePatch[] {
  const start = codePointOffset(text, Math.min(from16, to16));
  const end = codePointOffset(text, Math.max(from16, to16));
  if (end <= start) return text ? [{ op: "docx_set_run_format", block_index: blockIndex, expect_text: text, format }] : [];
  return [{ op: "docx_set_run_format", block_index: blockIndex, start, end, expect_text: [...text].slice(start, end).join(""), format }];
}

/** The paragraph styles offered, by their built-in ids. */
export const PARAGRAPH_STYLES: readonly { id: string; label: string }[] = [
  { id: "Normal", get label() { return t("deliverables.ed.text"); } },
  { id: "Title", get label() { return t("deliverables.ed.title"); } },
  { id: "Heading1", get label() { return t("deliverables.ed.heading1"); } },
  { id: "Heading2", get label() { return t("deliverables.ed.heading2"); } },
  { id: "Heading3", get label() { return t("deliverables.ed.heading3"); } },
];

export function paragraphStyleOps(blockIndex: number, styleId: string): OfficePatch[] {
  return [{ op: "docx_set_paragraph_style", block_index: blockIndex, style_id: styleId }];
}

export function alignmentOps(blockIndex: number, alignment: "left" | "center" | "right" | "justify"): OfficePatch[] {
  return [{ op: "docx_set_paragraph_style", block_index: blockIndex, alignment }];
}

/** A list the document already defines (`numId`), at a level: the engine never invents numbering. */
export function listOps(blockIndex: number, numId: number, level = 0): OfficePatch[] {
  return [{ op: "docx_set_paragraph_style", block_index: blockIndex, numbering: { num_id: numId, level } }];
}

/**
 * A new paragraph after `afterBlock` (the start when null). `bidi` carries the direction of the paragraph it follows:
 * without it the engine guesses from the text, and an empty or Latin-led paragraph in an Arabic document comes out
 * left to right.
 */
export function insertParagraphOps(afterBlock: number | null, text = "", styleId?: string, bidi?: boolean): OfficePatch[] {
  return [{ op: "docx_insert_paragraph_after", ...(afterBlock === null ? {} : { block_index: afterBlock }), text, ...(styleId ? { style_id: styleId } : {}), ...(bidi === undefined ? {} : { bidi }) }];
}

const RTL_BLOCK = /[\u0590-\u08FF\uFB1D-\uFDFF\uFE70-\uFEFF\u{10800}-\u{10FFF}\u{1E800}-\u{1EFFF}]/u;
const ALPHABETIC = /\p{Alphabetic}/u;

/**
 * Whether text reads right to left: its first letter is Arabic, Hebrew, Syriac, Thaana, N'Ko (or another right-to-left
 * script). Digits and punctuation, Arabic-Indic ones included, are passed over: "٣. Introduction" reads left to right.
 * The engine's `is_rtl_text` (`crates/office/src/patch/util.rs`), to the character.
 */
export function isRtlText(text: string): boolean {
  for (const ch of text) {
    if (!ALPHABETIC.test(ch)) continue;
    return RTL_BLOCK.test(ch);
  }
  return false;
}

export function deleteParagraphOps(blockIndex: number, text: string): OfficePatch[] {
  return [{ op: "docx_delete_paragraph", block_index: blockIndex, expect_text: text }];
}

export function tableCellOps(blockIndex: number, row: number, col: number, before: string, after: string): OfficePatch[] {
  return before === after ? [] : [{ op: "docx_set_table_cell_text", block_index: blockIndex, row, col, expect_text: before, new_text: after }];
}

/** A stretch of a cell's words with nothing but words in it: the paragraph it is in, and where it starts there (code points). */
export interface CellSpan {
  para: number;
  start: number;
  text: string;
  /** The words of a link, or ones a comment is on: what is typed after them is not theirs. */
  held?: true;
  /** Which link of its paragraph the words are in (from 1): all its stretches have the same. */
  link?: number;
  /** It goes on from the one before it: a comment on no words stands between them. */
  noted?: true;
}

/** The most two texts are compared letter by letter (their lengths multiplied): past it an edit is taken as one. */
const ALIGN_MOST = 4_000_000;
const WORD = /[\p{L}\p{N}]/u;
const BLANK = /\s/;
/** What carries on a word at a link's end, and so goes in the link: the engine's `in_word` (`crates/office/src/patch/docx_ops.rs`), but for a few rare characters the two know from different versions of Unicode. */
const IN_WORD = /^(?![\u0964\u0965\u0E00-\u109F\u1780-\u17FF\u2E80-\u{10FFFF}])[\p{Alphabetic}\p{N}\u0300-\u036F\u0900-\u0DFF\u200C\u200D]$/u;
/** How many of the letters `put` right after `last`, a link's last one, are the link's. */
function carried(last: string, put: readonly string[]): number {
  const to = IN_WORD.test(last) ? put.findIndex((c) => !IN_WORD.test(c)) : 0;
  return to < 0 ? put.length : to;
}

/** The words held in the text `spans` read one after another: held stretches side by side are of one link, or one comment's. */
export function heldWords(spans: readonly Pick<CellSpan, "text" | "held" | "link">[]): HeldWords[] {
  const out: HeldWords[] = [];
  let at = 0;
  let on = false;
  for (const s of spans) {
    const end = at + cps(s.text).length;
    if (s.held && on) out[out.length - 1]!.end = end;
    else if (s.held) out.push({ start: at, end, ...(s.link ? {} : { comment: true }) });
    on = !!s.held;
    at = end;
  }
  return out;
}

/**
 * How `next` falls into the stretches `spans` read, one after another, before it was typed: each keeps its own words, so
 * what stands between two of them (a symbol, a picture, a link's edge, a line's end) stays between the same words. Words
 * put in between two stretches go on from the first; after a `held` one only the letters that carry on its last word do,
 * and the rest is the next one's, as are words put in before all of them where the first is held. Where little of what
 * was there is left, all of it goes in the first stretch changed. An edit that only comes up to the end of a stretch
 * stays on its own side, but where that end stood between two spaces, or the stretch is held and its last letters stay.
 * One that may have been made beside held words was made there (`diffBeside`).
 */
export function restretch(spans: readonly Pick<CellSpan, "text" | "held" | "link">[], next: string): string[] {
  const texts = spans.map((s) => s.text);
  const d = diffBeside(texts.join(""), next, heldWords(spans));
  if (!d) return [...texts];
  const a = cps(texts.join(""));
  const b = cps(next);
  const typed = cps(d.insert).length;
  const [from, to] = [d.start, d.start + typed];
  /**
   * Where each old letter of what changed is in `next` (-1: gone), the most letters both have in the same order, each as
   * early as it may be and as late; null where less than half of all that was there is left.
   */
  const align = (): { early: number[]; late: number[] } | null => {
    const n = d.end - d.start;
    const early: number[] = Array.from({ length: n }, () => -1);
    const late = [...early];
    if (n * typed > ALIGN_MOST) return (a.length - n) * 2 < a.length ? null : { early, late };
    const w = typed + 1;
    const best = new Uint16Array((n + 1) * w);
    for (let i = n - 1; i >= 0; i--) for (let j = typed - 1; j >= 0; j--) best[i * w + j] = a[from + i] === b[from + j] ? best[(i + 1) * w + j + 1]! + 1 : Math.max(best[(i + 1) * w + j]!, best[i * w + j + 1]!);
    if ((best[0]! + a.length - n) * 2 < a.length) return null;
    for (let i = 0, j = 0; i < n && j < typed; ) {
      if (a[from + i] === b[from + j]) early[i++] = from + j++;
      else if (best[(i + 1) * w + j]! >= best[i * w + j + 1]!) i++;
      else j++;
    }
    for (let i = 0, j = 0; i < n && j < typed; ) {
      if (best[i * w + j + 1] === best[i * w + j]) j++;
      else if (a[from + i] === b[from + j]) late[i++] = from + j++;
      else i++;
    }
    return { early, late };
  };
  /** Whether `at` stood between two spaces. Only there does an edit that comes up to it show that its other side changed too. */
  const spaced = (at: number): boolean => BLANK.test(a[at - 1] ?? "") && BLANK.test(a[at] ?? "");
  const across = (at: number, held?: boolean): boolean => (at > d.start && at < d.end) || (d.start < d.end && (((at === d.start || at === d.end) && spaced(at)) || (!!held && at === d.end)));
  let sum = 0;
  const old = spans.slice(0, -1).some((s) => across((sum += cps(s.text).length), s.held)) ? align() : { early: [], late: [] };
  const led = spans.find((s) => s.text)?.held;
  /** Never inside a word. */
  const parts = (k: number): boolean => !(k > 0 && k < b.length && WORD.test(b[k - 1]!) && WORD.test(b[k]!));
  const place = (at: number, held?: boolean): number => {
    if (d.start === d.end && at === d.start && (at ? held : led)) return at ? at + carried(b[at - 1]!, b.slice(at, to)) : to;
    // Where it is with all that was typed on one side of it.
    const own = !at || at < d.start || (at === d.start && at < d.end) ? at : at + typed - (d.end - d.start);
    if (!across(at, held)) return own;
    const touched = at === d.start || at === d.end;
    if (!old) return touched ? own : b.length;
    const lo = old.early.slice(0, at - from).reduce((last, x) => (x < 0 ? last : x + 1), from);
    // Between the two spaces it stood between, where they are side by side still.
    if (spaced(at)) for (let k = old.late.slice(at - from).find((x) => x >= 0) ?? to; k >= lo; k--) if (b[k - 1] === a[at - 1] && b[k] === a[at]) return k;
    if (touched && !(held && at === d.end)) return own;
    const hi = old.early.slice(at - from).find((x) => x >= 0) ?? to;
    // Held, and its last letters still there: no further than their word.
    const now = (i: number): number => (i < from ? i : old.early[i - from]!);
    if (held && now(at - 1) >= 0 && (at < 2 || now(at - 2) === now(at - 1) - 1)) {
      for (let k = lo; k <= hi; k++) if (parts(k)) return k;
      return hi;
    }
    // As far on as it may be.
    for (let k = hi; k >= lo; k--) if (parts(k)) return k;
    return hi;
  };
  let was = 0;
  let cut = 0;
  return texts.map((t, i) => {
    was += cps(t).length;
    const end = i === texts.length - 1 ? b.length : Math.max(cut, place(was, spans[i]!.held));
    const own = b.slice(cut, end).join("");
    cut = end;
    return own;
  });
}

/** What a cell's one-line box holds of its words: no line breaks. */
export const boxLine = (text: string): string => text.replace(/[\r\n]/g, "");

/** What is written in place over a table cell that holds more than plain words: its stretches as it reads (`cellSpans`), and what each is to read. */
export interface CellWrite {
  block: number;
  row: number;
  col: number;
  spans: readonly CellSpan[];
  next: readonly string[];
}

/** `after`, left in the box of a cell of `spans`. The box drops the breaks between the cell's lines: they are kept, never an edit. */
export const cellWrite = (block: number, row: number, col: number, spans: readonly CellSpan[], after: string): CellWrite => ({ block, row, col, spans, next: restretch(spans, boxLine(after)) });

/**
 * What that stages: a stretch at a time, from the end back so each offset still holds. The engine writes no range across
 * a symbol, a picture, a note's mark or a link's edge, and never the whole of a cell that holds one.
 */
export function cellSpanOps({ block, row, col, spans, next }: CellWrite): OfficePatch[] {
  return spans
    .flatMap((s, i): OfficePatch[] => {
      const d = textDiff(s.text, next[i]!);
      return d ? [{ op: "docx_replace_table_cell_text_range", block_index: block, row, col, para_index: s.para, start: s.start + d.start, end: s.start + d.end, expect_text: d.expect, new_text: d.insert }] : [];
    })
    .reverse();
}

/** The same stretches, reading `texts`. */
export function respan(spans: readonly CellSpan[], texts: readonly string[]): CellSpan[] {
  let by = 0;
  return spans.map((s, i) => {
    if (s.para !== spans[i - 1]?.para) by = 0;
    const span = { ...s, start: s.start + by, text: texts[i]! };
    by += cps(span.text).length - cps(s.text).length;
    return span;
  });
}

/** A cell's text by its stretches: a line's end is a letter of its paragraph, and a paragraph's end reads as one. */
export const spansText = (spans: readonly CellSpan[]): string =>
  spans.map((s, i) => (i && (spans[i - 1]!.para !== s.para || spans[i - 1]!.start + cps(spans[i - 1]!.text).length < s.start) ? "\n" : "") + s.text).join("");

/**
 * The cell's stretches once it is written. The engine goes on from the words that end where others are put in, else puts
 * them before the ones that start there: at the edge of a stretch that may be on the other side of its symbol. Beside a
 * link's words they stand between the link and what is next to it, but for the letters that carry on its last word.
 */
export function cellLeft({ spans, next }: CellWrite): CellSpan[] {
  const ends = (s: CellSpan) => s.start + cps(s.text).length;
  /** What is put in at the edge of each stretch: that alone may land in another. */
  const put = spans.map((s, i) => {
    const d = textDiff(s.text, next[i]!);
    return d && d.start === d.end && (!d.start || (s.link && d.start === cps(s.text).length)) ? { at: s.start + d.start, letters: cps(d.insert) } : null;
  });
  const left = spans.map((s, i) => (put[i] ? s.text : next[i]!));
  const [before, after] = [spans.map(() => ""), spans.map(() => "")];
  // As they are written: of two put in at one place, the first stretch's comes first.
  for (let i = spans.length - 1; i >= 0; i--) {
    const p = put[i];
    if (!p) continue;
    const near = (f: (x: CellSpan) => boolean) => spans.findIndex((x) => x.para === spans[i]!.para && f(x));
    const ended = near((x) => !!x.text && ends(x) === p.at);
    const begun = near((x) => !!x.text && x.start === p.at);
    const [link, on] = [spans[ended]?.link, spans[begun]?.link];
    const add = (to: number, words: string, first: string[]) => (first[to < 0 ? i : to] = words + first[to < 0 ? i : to]!);
    if (ended >= 0 && (!link || link === on)) add(ended, p.letters.join(""), after);
    else if (ended < 0 && p.at) add(near((x) => x.start === p.at), p.letters.join(""), before);
    else {
      const own = link ? carried(cps(spans[ended]!.text).at(-1)!, p.letters) : 0;
      if (own) add(ended, p.letters.slice(0, own).join(""), after);
      const rest = p.letters.slice(own).join("");
      if (begun >= 0 && !on) add(begun, rest, before);
      else if (link) add(spans.findIndex((x, k) => k > ended && x.link !== link), rest, before);
      // Before the link it starts with; a paragraph of no words takes them at its end.
      else add(on ? near((x) => x.link === on) - 1 : spans.reduce((last, x, k) => (x.para === spans[i]!.para ? k : last), i), rest, after);
    }
  }
  return respan(spans, left.map((x, i) => before[i]! + x + after[i]!));
}

/**
 * Part of one paragraph of a table cell (`para_index`, its UTF-16 range `from16..to16`) replaced in place
 * (`docx_replace_table_cell_text_range`): the runs around it keep their formatting, the cell's other paragraphs and
 * their properties stay. Code points, as the engine counts.
 */
export function tableCellRangeOps(blockIndex: number, row: number, col: number, paraIndex: number, paraText: string, from16: number, to16: number, newText: string): OfficePatch[] {
  const start = codePointOffset(paraText, Math.min(from16, to16));
  const end = codePointOffset(paraText, Math.max(from16, to16));
  const expect = [...paraText].slice(start, end).join("");
  if (!expect && !newText) return [];
  if (expect === newText) return [];
  return [{ op: "docx_replace_table_cell_text_range", block_index: blockIndex, row, col, para_index: paraIndex, start, end, expect_text: expect, new_text: newText }];
}

/** Characters no address may hold: controls, spaces, and the marks that reverse how text reads (they disguise one). */
const LINK_BAD = /[\p{Cc}\p{Cf}\s\u2028\u2029]/u;

/**
 * The address a link may point at, or null: `https://` or `http://` with a host, or `mailto:` with an address, exactly
 * as the engine takes them (`docx_set_hyperlink`); never `javascript:`, `data:`, `file:` or anything else, and nothing
 * holding a control, a space or a direction mark. Checked before a link is written AND before one is followed.
 */
export function safeLinkUrl(raw: string | null | undefined): string | null {
  if (typeof raw !== "string") return null;
  const url = raw.trim();
  if (!url || url.length > 2048 || LINK_BAD.test(url)) return null;
  const m = /^(https?:\/\/|mailto:)(.+)$/i.exec(url);
  if (!m) return null;
  if (/^mailto:$/i.test(m[1]!)) return /^[^@\/]+@[^@\/]+$/.test(m[2]!.split("?")[0]!) ? url : null;
  // The host as the engine reads it: what follows the `//` up to the first `/`, `?` or `#`, never empty, never a
  // backslash (a browser reads `http:///x` as host `x`; the engine refuses it), and no `@` anywhere in it: a link to
  // `https://pill.dev@evil.example/` goes to evil.example, so a user name in an address is never written or followed.
  const host = m[2]!.split(/[/?#]/)[0]!;
  if (!host || host.includes("@") || host.includes("\\")) return null;
  try {
    const u = new URL(url);
    return (u.protocol === "https:" || u.protocol === "http:") && !!u.hostname ? url : null;
  } catch {
    return null;
  }
}

/**
 * What the Link field's words become as an address: a safe one as typed; a bare address (`pill.dev/docs`,
 * `ana@pill.dev`) given the scheme Docs gives it (`https://`, `mailto:`); else null (Apply stays off).
 */
export function linkFromInput(raw: string): string | null {
  const t = raw.trim();
  if (!t) return null;
  if (/^[a-z][a-z0-9+.-]*:/i.test(t)) return safeLinkUrl(t);
  if (/^[^@\s/]+@[^@\s/]+\.[^@\s/]+$/.test(t)) return safeLinkUrl(`mailto:${t}`);
  if (/^[^\s/]+\.[a-z]{2,}(?:[/?#].*)?$/i.test(t)) return safeLinkUrl(`https://${t}`);
  return null;
}

/** The UTF-16 range `from16..to16` of a paragraph linked to `url` (a safe one only), one step; nothing for no words. */
export function setLinkOps(blockIndex: number, text: string, from16: number, to16: number, url: string): OfficePatch[] {
  const safe = safeLinkUrl(url);
  const start = codePointOffset(text, Math.min(from16, to16));
  const end = codePointOffset(text, Math.max(from16, to16));
  if (!safe || end <= start) return [];
  return [{ op: "docx_set_hyperlink", block_index: blockIndex, start, end, expect_text: [...text].slice(start, end).join(""), url: safe }];
}

/** The link the UTF-16 range `from16..to16` of a paragraph touches taken off (its words and their look kept). */
export function removeLinkOps(blockIndex: number, text: string, from16: number, to16: number): OfficePatch[] {
  const start = codePointOffset(text, Math.min(from16, to16));
  const end = codePointOffset(text, Math.max(from16, to16));
  if (end < start) return [];
  return [{ op: "docx_remove_hyperlink", block_index: blockIndex, start, end, ...(end > start ? { expect_text: [...text].slice(start, end).join("") } : {}) }];
}

/** A link's address changed (or a link laid over words that had one): the old one off, the new one on, one step. */
export function editLinkOps(blockIndex: number, text: string, from16: number, to16: number, url: string): OfficePatch[] {
  const set = setLinkOps(blockIndex, text, from16, to16, url);
  return set.length ? [...removeLinkOps(blockIndex, text, from16, to16), ...set] : [];
}

// ------------------------------------------------------------------------------------------------- decks

export const shapeById = (id: number | null | undefined, index: number): ShapeSelector => (typeof id === "number" ? { id } : { index });

export function shapeTextOps(slideIndex: number, slideId: number, shape: ShapeSelector, before: string, after: string): OfficePatch[] {
  return before === after ? [] : [{ op: "pptx_replace_shape_text", slide_index: slideIndex, slide_id: slideId, shape, expect_text: before, new_text: after }];
}

export function shapeFormatOps(slideIndex: number, slideId: number, shape: ShapeSelector, text: RunFormat): OfficePatch[] {
  return shapeStyleOps(slideIndex, slideId, shape, { text });
}

export function speakerNotesOps(slideIndex: number, before: string, after: string): OfficePatch[] {
  return before === after ? [] : [{ op: "pptx_set_speaker_notes", slide_index: slideIndex, expect_text: before, new_text: after }];
}

export function duplicateSlideOps(slideIndex: number, slideId: number): OfficePatch[] {
  return [{ op: "pptx_duplicate_slide", slide_index: slideIndex, slide_id: slideId }];
}

/** An empty slide at `position` (0-based), or at the end, on the deck's blank layout. */
export function addSlideOps(position?: number): OfficePatch[] {
  return [position === undefined ? { op: "pptx_add_slide" } : { op: "pptx_add_slide", position }];
}

export function deleteSlideOps(slideIndex: number, slideId: number): OfficePatch[] {
  return [{ op: "pptx_delete_slide", slide_index: slideIndex, slide_id: slideId }];
}

/** Moving one slide from `from` to `to` (0-based) as the whole new order, every slide once. */
export function moveSlideOps(slideIds: readonly number[], from: number, to: number): OfficePatch[] {
  if (from === to || from < 0 || to < 0 || from >= slideIds.length || to >= slideIds.length) return [];
  const order = [...slideIds];
  const [moved] = order.splice(from, 1);
  order.splice(to, 0, moved!);
  return [{ op: "pptx_reorder_slides", slide_ids: order }];
}

/** A text box in the middle of the slide, a third of its width; `rtl` from the slide's own text when it reads right to left. */
export function addTextBoxOps(slideIndex: number, slideId: number, slideW: number, slideH: number, text: string, rtl?: boolean): OfficePatch[] {
  const cx = Math.round(slideW / 3);
  const cy = Math.round(slideH / 8);
  return [{ op: "pptx_add_text_box", slide_index: slideIndex, slide_id: slideId, x: Math.round((slideW - cx) / 2), y: Math.round((slideH - cy) / 2), cx, cy, text, ...(rtl === undefined ? {} : { rtl }) }];
}

/** A shape's place and size on its slide, in EMUs. */
export interface EmuBounds {
  x: number;
  y: number;
  cx: number;
  cy: number;
}

/** The engine's bound on a position or a size, in EMUs. */
export const MAX_COORD_EMU = 27_273_042_316_900;
export const EMU_PER_PT = 12_700;
export const EMU_PER_INCH = 914_400;
/** The widest outline the engine takes: 1,584 pt. */
export const MAX_LINE_WIDTH_EMU = 20_116_800;

const whole = (v: number, lo: number) => Math.min(MAX_COORD_EMU, Math.max(lo, Math.round(v)));

/**
 * Moving or resizing a shape: its whole new box, every coordinate a whole number of EMUs and all four always given (a
 * placeholder that takes its place from its layout then gets a whole transform of its own, not an offset alone).
 * Nothing when the box comes out where it was, or is not a box.
 */
export function shapeTransformOps(slideIndex: number, slideId: number, shape: ShapeSelector, before: EmuBounds | null | undefined, after: EmuBounds): OfficePatch[] {
  if (![after.x, after.y, after.cx, after.cy].every(Number.isFinite)) return [];
  const x = whole(after.x, -MAX_COORD_EMU);
  const y = whole(after.y, -MAX_COORD_EMU);
  const cx = whole(after.cx, 0);
  const cy = whole(after.cy, 0);
  if (before && x === Math.round(before.x) && y === Math.round(before.y) && cx === Math.round(before.cx) && cy === Math.round(before.cy)) return [];
  return [{ op: "pptx_set_shape_transform", slide_index: slideIndex, slide_id: slideId, shape, x, y, cx, cy }];
}

/** A shape colour as the engine takes it: `RRGGBB`, or `none`; null when it is neither. */
export function shapeColor(css: string): string | null {
  return /^\s*none\s*$/i.test(css) ? "none" : hexColor(css);
}

/** The longest font name the engine takes (`crates/office` `font_name`), in characters. */
export const MAX_FONT_NAME = 255;

/** A font's name as the engine takes it (it escapes the rest): trimmed, 1 to 255 characters, no control character; else null. */
export function fontName(name: string | null | undefined): string | null {
  if (typeof name !== "string") return null;
  const n = name.trim();
  if (!n || [...n].length > MAX_FONT_NAME || /\p{Cc}/u.test(n)) return null;
  return n;
}

const PARAGRAPH_ALIGNMENTS: ReadonlySet<string> = new Set<ParagraphAlignment>(["left", "center", "right", "justify"]);
export const isParagraphAlignment = (v: unknown): v is ParagraphAlignment => typeof v === "string" && PARAGRAPH_ALIGNMENTS.has(v);

/** A run format with only what the engine takes: truth values, an `RRGGBB` colour, a size of 1 to 4,000 pt, a font name. Null when nothing is left. */
export function cleanRunFormat(f: RunFormat | null | undefined): RunFormat | null {
  if (!f) return null;
  const out: RunFormat = {};
  for (const k of ["bold", "italic", "underline", "strike"] as const) {
    const v = f[k];
    if (typeof v === "boolean") out[k] = v;
  }
  if (typeof f.color === "string") {
    const c = hexColor(f.color);
    if (c) out.color = c;
  }
  if (typeof f.size_pt === "number" && Number.isFinite(f.size_pt) && f.size_pt >= 1 && f.size_pt <= 4000) out.size_pt = f.size_pt;
  const font = fontName(f.font_family);
  if (font) out.font_family = font;
  return Object.keys(out).length ? out : null;
}

/** A shape style with only what the engine takes (see `ShapeStyle`). Null when nothing is left. */
export function cleanShapeStyle(style: ShapeStyle): ShapeStyle | null {
  const out: ShapeStyle = {};
  if (typeof style.fill === "string") {
    const c = shapeColor(style.fill);
    if (c) out.fill = c;
  }
  if (typeof style.line_color === "string") {
    const c = shapeColor(style.line_color);
    if (c) out.line_color = c;
  }
  if (typeof style.line_width === "number" && Number.isFinite(style.line_width)) out.line_width = Math.min(MAX_LINE_WIDTH_EMU, Math.max(0, Math.round(style.line_width)));
  const text = cleanRunFormat(style.text);
  if (text) out.text = text;
  const font = fontName(style.font_family);
  if (font) out.font_family = font;
  if (isParagraphAlignment(style.alignment)) out.alignment = style.alignment;
  return Object.keys(out).length ? out : null;
}

/** Setting a shape's fill, outline or text format; nothing when the style says nothing the engine takes. */
export function shapeStyleOps(slideIndex: number, slideId: number, shape: ShapeSelector, style: ShapeStyle): OfficePatch[] {
  const clean = cleanShapeStyle(style);
  return clean ? [{ op: "pptx_set_shape_style", slide_index: slideIndex, slide_id: slideId, shape, style: clean }] : [];
}

/** Every paragraph of a shape aligned left, centred, right or justified (`pptx_set_shape_style` `alignment`). */
export function shapeAlignmentOps(slideIndex: number, slideId: number, shape: ShapeSelector, alignment: ParagraphAlignment): OfficePatch[] {
  return shapeStyleOps(slideIndex, slideId, shape, { alignment });
}

/** Every run of a shape set in one font (`pptx_set_shape_style` `font_family`); nothing for a name the engine would refuse. */
export function shapeFontOps(slideIndex: number, slideId: number, shape: ShapeSelector, family: string): OfficePatch[] {
  const font = fontName(family);
  return font ? shapeStyleOps(slideIndex, slideId, shape, { font_family: font }) : [];
}

const PRESETS: ReadonlySet<string> = new Set<ShapePreset>(["rect", "round_rect", "ellipse", "line", "right_arrow"]);
export const isShapePreset = (v: unknown): v is ShapePreset => typeof v === "string" && PRESETS.has(v);

/**
 * A preset shape (`pptx_add_shape`) at a box of its own, every coordinate a whole number of EMUs within the engine's
 * range (a size never below 0). A line takes no text and no fill: neither is sent for one. Nothing for an unknown
 * preset or a box that is not one.
 */
export function addShapeOps(slideIndex: number, slideId: number, preset: ShapePreset, box: EmuBounds, opts: { fill?: string; text?: string; name?: string } = {}): OfficePatch[] {
  if (!isShapePreset(preset) || ![box.x, box.y, box.cx, box.cy].every(Number.isFinite)) return [];
  const line = preset === "line";
  const fill = !line && typeof opts.fill === "string" ? shapeColor(opts.fill) : null;
  const text = !line && typeof opts.text === "string" && opts.text ? opts.text : null;
  const name = typeof opts.name === "string" && opts.name.trim() ? opts.name.trim().slice(0, 255) : null;
  return [
    {
      op: "pptx_add_shape",
      slide_index: slideIndex,
      slide_id: slideId,
      preset,
      x: whole(box.x, -MAX_COORD_EMU),
      y: whole(box.y, -MAX_COORD_EMU),
      cx: whole(box.cx, 0),
      cy: whole(box.cy, 0),
      ...(fill ? { fill } : {}),
      ...(text ? { text } : {}),
      ...(name ? { name } : {}),
    },
  ];
}

const Z_ORDERS: ReadonlySet<string> = new Set<ZOrder>(["front", "back", "forward", "backward"]);

/** A shape moved in its slide's stack: to the front or back, or one step forward or backward (`pptx_reorder_shape`). */
export function reorderShapeOps(slideIndex: number, slideId: number, shape: ShapeSelector, order: ZOrder): OfficePatch[] {
  return Z_ORDERS.has(order) ? [{ op: "pptx_reorder_shape", slide_index: slideIndex, slide_id: slideId, shape, order }] : [];
}

/**
 * A shape, picture or connector copied on top of its slide's stack with a fresh id (`pptx_duplicate_shape`), its whole
 * look and text kept, offset by (`dx`, `dy`) EMUs; the engine's own offset (190,500 each way) when they are left out.
 */
export function duplicateShapeOps(slideIndex: number, slideId: number, shape: ShapeSelector, dx?: number, dy?: number): OfficePatch[] {
  const off = (v: number | undefined) => (typeof v === "number" && Number.isFinite(v) ? Math.round(v) : undefined);
  const x = off(dx);
  const y = off(dy);
  return [{ op: "pptx_duplicate_shape", slide_index: slideIndex, slide_id: slideId, shape, ...(x === undefined ? {} : { dx_emu: x }), ...(y === undefined ? {} : { dy_emu: y }) }];
}

/** A slide's own solid background (`RRGGBB`), or `none`: back to its layout's and master's. Nothing for any other colour. */
export function slideBackgroundOps(slideIndex: number, slideId: number, color: string): OfficePatch[] {
  const c = shapeColor(color);
  return c ? [{ op: "pptx_set_slide_background", slide_index: slideIndex, slide_id: slideId, color: c }] : [];
}

/** Deleting a shape (the engine refuses an animated one, or one a connector is attached to). */
export function deleteShapeOps(slideIndex: number, slideId: number, shape: ShapeSelector): OfficePatch[] {
  return [{ op: "pptx_delete_shape", slide_index: slideIndex, slide_id: slideId, shape }];
}

// ------------------------------------------------------------------------------------------------- capability map

/** Targets (`block:3`, `slide:0/shape:4`, `sheet:Sales`) the map says are not editable. */
export function lockedTargets(map: CapabilityMap | null | undefined): Set<string> {
  const out = new Set<string>();
  for (const f of map?.features ?? []) if (f.level !== "editable") for (const t of f.targets) out.add(t);
  return out;
}

/** The plain words for a feature the map names. */
const FEATURE_WORDS: Readonly<Record<string, string>> = {
  get charts() { return t("deliverables.feature.charts"); },
  get pivot_tables() { return t("deliverables.feature.pivots"); },
  get pivots() { return t("deliverables.feature.pivots"); },
  get macros() { return t("deliverables.feature.macros"); },
  get vba() { return t("deliverables.feature.macros"); },
  get protected_sheets() { return t("deliverables.feature.protected"); },
  get sheet_protection() { return t("deliverables.feature.protected"); },
  get comments() { return t("deliverables.feature.comments"); },
  get tracked_changes() { return t("deliverables.diff.trackedChanges"); },
  get content_controls() { return t("deliverables.feature.controls"); },
  get fields() { return t("deliverables.feature.fields"); },
  get media() { return t("deliverables.feature.media"); },
  get animations() { return t("deliverables.feature.animations"); },
  get masters_and_layouts() { return t("deliverables.feature.masters"); },
  get smartart() { return t("deliverables.feature.smartart"); },
  get equations() { return t("deliverables.feature.equations"); },
  get drawings() { return t("deliverables.feature.drawings"); },
  get images() { return t("deliverables.feature.pictures"); },
  get pictures() { return t("deliverables.feature.pictures"); },
  get tables() { return t("deliverables.feature.tables"); },
  get encrypted() { return t("deliverables.feature.encryption"); },
  get signed() { return t("deliverables.feature.signature"); },
};

export function featureWords(feature: string): string {
  if (Object.hasOwn(FEATURE_WORDS, feature)) return FEATURE_WORDS[feature]!;
  const w = feature.replace(/_/g, " ").trim();
  return w ? w[0]!.toUpperCase() + w.slice(1) : t("deliverables.feature.other");
}

export interface DisclosureItem {
  feature: string;
  label: string;
  level: Capability["level"];
  count: number;
  reason: string | null;
}

/**
 * What the engine edits (for agents) and the editor here has no controls for: still said to be kept, except where the
 * hub offers the review of both in `DocumentEditor` (`docx_track_changes_ui`; `disclosureItems`' `redline`).
 */
const NOT_HERE_YET: Readonly<Record<string, string>> = {
  get tracked_changes() { return t("deliverables.feature.keptChanges"); },
  get comments() { return t("deliverables.feature.keptComments"); },
};

/**
 * What the disclosure lists: each feature kept but not editable here, view-only first. Empty when everything in the
 * file is editable (then nothing is shown). `redline`: tracked changes and comments are reviewed here.
 */
export function disclosureItems(map: CapabilityMap | null | undefined, redline = false): DisclosureItem[] {
  const items = (map?.features ?? [])
    .map((f): Capability => (!redline && f.level === "editable" && Object.hasOwn(NOT_HERE_YET, f.feature) ? { ...f, level: "preview_only", reason: NOT_HERE_YET[f.feature] } : f))
    .filter((f) => f.level !== "editable")
    .map((f) => ({ feature: f.feature, label: featureWords(f.feature), level: f.level, count: f.count, reason: f.reason?.trim() || null }));
  return items.sort((a, b) => (a.level === b.level ? a.label.localeCompare(b.label) : a.level === "preview_only" ? -1 : 1));
}

// ------------------------------------------------------------------------------------------------- Docs 1E (Iter 2C)

/** The highlights `crates/office` writes by name (`ST_HighlightColor`); `none` takes one off. */
const HIGHLIGHT_NAMES: ReadonlySet<string> = new Set(["black", "blue", "cyan", "green", "magenta", "red", "yellow", "white", "darkBlue", "darkCyan", "darkGreen", "darkMagenta", "darkRed", "darkYellow", "darkGray", "lightGray", "none"]);

/** A highlight the engine takes, as it writes it (an Office name, or `none`), else null. */
export function highlightName(v: string | null | undefined): string | null {
  if (typeof v !== "string") return null;
  const t = v.trim();
  for (const n of HIGHLIGHT_NAMES) if (n.toLowerCase() === t.toLowerCase()) return n;
  return null;
}

/**
 * A font on the words `from16..to16` (UTF-16), as `runFormatOps` stages any run format. The editor gives the words
 * selected, or the word at the caret (Word's rule; a caret between words formats nothing).
 */
export function runFontOps(blockIndex: number, text: string, from16: number, to16: number, family: string): OfficePatch[] {
  const font = fontName(family);
  return font ? runFormatOps(blockIndex, text, from16, to16, { font_family: font }) : [];
}

/** A highlight (an Office name), or none (`none`), on the words `from16..to16`: the selection, or the caret's word. */
export function runHighlightOps(blockIndex: number, text: string, from16: number, to16: number, highlight: string): OfficePatch[] {
  const name = highlightName(highlight);
  return name ? runFormatOps(blockIndex, text, from16, to16, { highlight_color: name }) : [];
}

/** A paragraph's line spacing, a multiple of single the engine takes (0.5 to 10), to the hundredth. */
export function lineSpacingOps(blockIndex: number, multiple: number): OfficePatch[] {
  if (!Number.isFinite(multiple) || multiple < 0.5 || multiple > 10) return [];
  return [{ op: "docx_set_paragraph_style", block_index: blockIndex, line_spacing: Math.round(multiple * 100) / 100 }];
}

/** A paragraph's left indent in points: never below 0 (Docs' outdent stops at the margin), at most the engine's 1,584. */
export function indentOps(blockIndex: number, pt: number): OfficePatch[] {
  if (!Number.isFinite(pt)) return [];
  return [{ op: "docx_set_paragraph_style", block_index: blockIndex, indent_left_pt: Math.round(Math.min(1584, Math.max(0, pt)) * 2) / 2 }];
}

/** The engine's own bounds on a table it inserts (`crates/office` `MAX_TABLE_ROWS`, `MAX_TABLE_COLS`). */
export const TABLE_MOST = { rows: 1000, cols: 63 } as const;

/** A count or an index the engine takes: a whole number, 0 or more. */
const isIndex = (n: number) => Number.isInteger(n) && n >= 0;

/** An empty `rows` × `cols` table after a block (the start when null), with single borders. */
export function insertTableOps(afterBlock: number | null, rows: number, cols: number): OfficePatch[] {
  if (!isIndex(rows) || !isIndex(cols) || rows < 1 || cols < 1 || rows > TABLE_MOST.rows || cols > TABLE_MOST.cols) return [];
  if (afterBlock !== null && !isIndex(afterBlock)) return [];
  return [{ op: "docx_insert_table", ...(afterBlock === null ? {} : { after_block: afterBlock }), rows, cols }];
}

/** A horizontal rule after a block (the start when null). */
export function horizontalRuleOps(afterBlock: number | null): OfficePatch[] {
  if (afterBlock !== null && !isIndex(afterBlock)) return [];
  return [{ op: "docx_insert_horizontal_rule", ...(afterBlock === null ? {} : { after_block: afterBlock }) }];
}

// ------------------------------------------------------------------------------------------------- pictures (Track 5A)

/**
 * The engine's own bounds on a picture it takes (`crates/office` `MAX_IMAGE_BYTES`, `MAX_IMAGE_BASE64`,
 * `MAX_IMAGE_PIXELS`), and the room it fits one in when no size is given: a document's text width (A4 less inch
 * margins, `DEFAULT_TEXT_WIDTH`, when the file says none) and 9 in down; a slide's 7.5 × 5 in.
 */
export const IMAGE_MOST = { bytes: 10 * 1024 * 1024, base64: 14 * 1024 * 1024, side: 16_384 } as const;
export const EMU_PER_PX = 9_525;
export const EMU_PER_TWIP = 635;
export const DOC_TEXT_WIDTH_EMU = 9_026 * EMU_PER_TWIP;
export const DOC_IMAGE_MAX_HEIGHT_EMU = 8_229_600;
/** The largest EMU coordinate the engine takes (`MAX_COORD`). */
const EMU_MOST = 27_273_042_316_900;

export type ImageMime = "image/png" | "image/jpeg" | "image/gif";

/** A picture's kind and size in pixels, read from its header as the engine reads it (`sniff_image`); null for anything else. */
export function imageFacts(b: Uint8Array): { mime: ImageMime; width: number; height: number } | null {
  const be16 = (at: number) => (b[at]! << 8) | b[at + 1]!;
  const be32 = (at: number) => ((b[at]! << 24) | (b[at + 1]! << 16) | (b[at + 2]! << 8) | b[at + 3]!) >>> 0;
  const ok = (mime: ImageMime, width: number, height: number) =>
    width >= 1 && height >= 1 && width <= IMAGE_MOST.side && height <= IMAGE_MOST.side ? { mime, width, height } : null;
  const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  if (b.length >= 24 && PNG.every((v, i) => b[i] === v)) {
    // IHDR first, 13 bytes long: its width and height.
    if (be32(8) !== 13 || String.fromCharCode(b[12]!, b[13]!, b[14]!, b[15]!) !== "IHDR") return null;
    return ok("image/png", be32(16), be32(20));
  }
  if (b.length >= 10 && b[0] === 0x47 && b[1] === 0x49 && b[2] === 0x46 && b[3] === 0x38 && (b[4] === 0x37 || b[4] === 0x39) && b[5] === 0x61) {
    return ok("image/gif", b[6]! | (b[7]! << 8), b[8]! | (b[9]! << 8));
  }
  if (b.length >= 4 && b[0] === 0xff && b[1] === 0xd8) {
    // Walk the segments to the first start-of-frame (never a DHT, JPG or DAC, which share its range).
    let at = 2;
    while (at + 4 <= b.length) {
      if (b[at] !== 0xff) return null;
      const marker = b[at + 1]!;
      at += 2;
      if (marker === 0xff) {
        at -= 1;
        continue;
      }
      if (marker === 0xd8 || marker === 0x01 || (marker >= 0xd0 && marker <= 0xd7)) continue;
      if (at + 2 > b.length) return null;
      const len = be16(at);
      if (len < 2 || at + len > b.length) return null;
      if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) return len < 7 ? null : ok("image/jpeg", be16(at + 5), be16(at + 3));
      at += len;
    }
  }
  return null;
}

/**
 * A JPEG's EXIF Orientation (1 to 8, `0x0112` of its first IFD), 1 where it says none or is not a JPEG. Phones keep a
 * portrait photo as landscape pixels and Orientation 6: neither the engine (`sniff_image`) nor Word reads the tag, so
 * such a photo is turned upright before it is inserted (Track 5A P2).
 */
export function jpegOrientation(b: Uint8Array): number {
  if (b.length < 4 || b[0] !== 0xff || b[1] !== 0xd8) return 1;
  let at = 2;
  while (at + 4 <= b.length && b[at] === 0xff) {
    const marker = b[at + 1]!;
    if (marker === 0xda || marker === 0xd9) break;
    const len = (b[at + 2]! << 8) | b[at + 3]!;
    if (len < 2 || at + 2 + len > b.length) break;
    // APP1 "Exif\0\0", then a TIFF header (II or MM), then IFD0's entries.
    if (marker === 0xe1 && len >= 16 && b[at + 4] === 0x45 && b[at + 5] === 0x78 && b[at + 6] === 0x69 && b[at + 7] === 0x66 && b[at + 8] === 0 && b[at + 9] === 0) {
      const t = at + 10;
      const end = at + 2 + len;
      const le = b[t] === 0x49 && b[t + 1] === 0x49;
      if (!le && !(b[t] === 0x4d && b[t + 1] === 0x4d)) return 1;
      const u16 = (o: number) => (o + 2 > end ? -1 : le ? b[o]! | (b[o + 1]! << 8) : (b[o]! << 8) | b[o + 1]!);
      const u32 = (o: number) => (o + 4 > end ? -1 : le ? (b[o]! | (b[o + 1]! << 8) | (b[o + 2]! << 16) | (b[o + 3]! << 24)) >>> 0 : ((b[o]! << 24) | (b[o + 1]! << 16) | (b[o + 2]! << 8) | b[o + 3]!) >>> 0);
      if (u16(t + 2) !== 42) return 1;
      const ifd = u32(t + 4);
      if (ifd < 8 || t + ifd + 2 > end) return 1;
      const n = u16(t + ifd);
      for (let k = 0; k < n; k++) {
        const e = t + ifd + 2 + k * 12;
        if (e + 12 > end) return 1;
        if (u16(e) === 0x0112) {
          const v = u16(e + 8);
          return v >= 1 && v <= 8 ? v : 1;
        }
      }
      return 1;
    }
    at += 2 + len;
  }
  return 1;
}

/** Bytes as base64, a chunk at a time (never one call with ten million arguments). */
export function base64Of(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/**
 * A picture's size on the page, as the engine sizes one given none: its pixels at 96 DPI, shrunk (proportions kept) to
 * fit `fit` (EMU) where it is larger, never grown. The same both ways, so what is staged is what the engine would draw.
 */
export function imageFitEmu(px: { width: number; height: number }, fit: { width: number; height: number }): { width_emu: number; height_emu: number } | null {
  if (!isIndex(px.width) || !isIndex(px.height) || px.width < 1 || px.height < 1) return null;
  const w = px.width * EMU_PER_PX;
  const h = px.height * EMU_PER_PX;
  const fw = Math.max(1, Math.round(fit.width));
  const fh = Math.max(1, Math.round(fit.height));
  const scale = (a: number, b: number, c: number) => Math.min(EMU_MOST, Math.max(1, Math.round((a * b) / Math.max(1, c))));
  if (w <= fw && h <= fh) return { width_emu: w, height_emu: h };
  // Wider than the box (for its height): the width limits.
  return w * fh >= h * fw ? { width_emu: fw, height_emu: scale(h, fw, w) } : { width_emu: scale(w, fh, h), height_emu: fh };
}

const emuOk = (v: number | undefined) => v === undefined || (Number.isInteger(v) && v >= 1 && v <= EMU_MOST);
/** A picture's name or alt text as the engine takes it: no control characters, within its length; else left out. */
const pictureWords = (s: string | undefined, most: number) => {
  const t = s?.trim();
  return t && [...t].length <= most && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\ufffe\uffff]/.test(t) ? t : undefined;
};

/**
 * A picture in a paragraph of its own after a block (the start when null), one undo step. Nothing for data that is not
 * base64 of a size the engine takes, or a size it would refuse.
 */
export function insertImageOps(afterBlock: number | null, dataBase64: string, size: { width_emu?: number; height_emu?: number } = {}, words: { name?: string; alt_text?: string } = {}): OfficePatch[] {
  if (afterBlock !== null && !isIndex(afterBlock)) return [];
  if (!dataBase64 || dataBase64.length > IMAGE_MOST.base64 || !/^[A-Za-z0-9+/]+={0,2}$/.test(dataBase64)) return [];
  if (!emuOk(size.width_emu) || !emuOk(size.height_emu)) return [];
  const name = pictureWords(words.name, 255);
  const alt = pictureWords(words.alt_text, 1024);
  return [
    {
      op: "docx_insert_image",
      ...(afterBlock === null ? {} : { after_block: afterBlock }),
      data_base64: dataBase64,
      ...(size.width_emu === undefined ? {} : { width_emu: size.width_emu }),
      ...(size.height_emu === undefined ? {} : { height_emu: size.height_emu }),
      ...(name ? { name } : {}),
      ...(alt ? { alt_text: alt } : {}),
    },
  ];
}

/** A picture on top of a slide's stack at `x`/`y` EMU, sized as `insertImageOps` is (`cx`/`cy`), one undo step. */
export function insertSlideImageOps(slideIndex: number, slideId: number | null, dataBase64: string, x: number, y: number, size: { cx?: number; cy?: number } = {}, words: { name?: string; alt_text?: string } = {}): OfficePatch[] {
  if (!isIndex(slideIndex) || (slideId !== null && !isIndex(slideId))) return [];
  if (!Number.isInteger(x) || !Number.isInteger(y) || Math.abs(x) > EMU_MOST || Math.abs(y) > EMU_MOST) return [];
  if (!dataBase64 || dataBase64.length > IMAGE_MOST.base64 || !/^[A-Za-z0-9+/]+={0,2}$/.test(dataBase64)) return [];
  if (!emuOk(size.cx) || !emuOk(size.cy)) return [];
  const name = pictureWords(words.name, 255);
  const alt = pictureWords(words.alt_text, 1024);
  return [
    {
      op: "pptx_insert_image",
      slide_index: slideIndex,
      ...(slideId === null ? {} : { slide_id: slideId }),
      data_base64: dataBase64,
      x,
      y,
      ...(size.cx === undefined ? {} : { cx: size.cx }),
      ...(size.cy === undefined ? {} : { cy: size.cy }),
      ...(name ? { name } : {}),
      ...(alt ? { alt_text: alt } : {}),
    },
  ];
}

/**
 * The picture an edit acts on: its paragraph (block index, and its `w14:paraId` where the file gives one), its place
 * among that paragraph's counted pictures (`DocPictureRef.imageIndex`: every one the engine counts, drawn here or not)
 * and the media part it shows. The engine checks the part (`expect_part`), so a picture that moved under the edit is
 * refused, never another one changed in its place.
 */
export interface PictureTarget {
  block: number;
  imageIndex: number;
  part: string;
  paraId?: string | null;
  expectedHash?: string | null;
}

/** The most alt text the engine keeps (`image_ops.rs` `check_text`), in characters. */
export const ALT_TEXT_MOST = 1024;
/** The narrowest a picture is dragged to, in CSS pixels: still a picture to see and to press. */
export const PICTURE_MIN_PX = 32;

/**
 * Alt text as the engine takes it: characters XML cannot hold (control characters, lone surrogates, U+FFFE/U+FFFF)
 * dropped, the ends trimmed, cut to 1024 characters. What is left empty clears the picture's description.
 */
export function altTextOf(s: string): string {
  let out = "";
  for (const ch of s) {
    const c = ch.codePointAt(0)!;
    const ok = c === 0x9 || c === 0xa || c === 0xd || (c >= 0x20 && c <= 0xd7ff) || (c >= 0xe000 && c <= 0xfffd) || c >= 0x10000;
    if (ok) out += ch;
  }
  const kept = [...out.trim()];
  return (kept.length > ALT_TEXT_MOST ? kept.slice(0, ALT_TEXT_MOST).join("") : kept.join("")).trim();
}

const pictureOk = (t: PictureTarget) => isIndex(t.block) && isIndex(t.imageIndex) && typeof t.part === "string" && t.part.length > 0;
const pictureWhere = (t: PictureTarget) => ({
  block_index: t.block,
  image_index: t.imageIndex,
  expect_part: t.part,
  ...(t.paraId ? { para_id: t.paraId } : {}),
  ...(t.expectedHash ? { expected_hash: t.expectedHash } : {}),
});

/**
 * A picture resized and its alt text set, one undo step. `alt_text` left out keeps the description as it is; `""` (or
 * words that clean to nothing) clears it, sent as `""`, never dropped. Nothing for a size the engine would refuse, or
 * for no change at all.
 */
export function updateImageOps(t: PictureTarget, change: { width_emu?: number; height_emu?: number; alt_text?: string }): OfficePatch[] {
  if (!pictureOk(t) || !emuOk(change.width_emu) || !emuOk(change.height_emu)) return [];
  const alt = change.alt_text === undefined ? undefined : altTextOf(change.alt_text);
  if (change.width_emu === undefined && change.height_emu === undefined && alt === undefined) return [];
  return [
    {
      op: "docx_update_image",
      ...pictureWhere(t),
      ...(change.width_emu === undefined ? {} : { width_emu: change.width_emu }),
      ...(change.height_emu === undefined ? {} : { height_emu: change.height_emu }),
      ...(alt === undefined ? {} : { alt_text: alt }),
    },
  ];
}

/** A picture of a paragraph as `docModel.ts` reads it: its place there, its part, and its drawing's own id where the file gives one. */
export interface ParagraphPicture {
  imageIndex: number;
  part: string;
  drawingId: string | null;
}

/**
 * A document's pictures as one reading of the file has them (every one the engine counts, drawn here or not), by the
 * paragraph they stand in, with its paragraphs' ids. `hash`: the file read, null where it is no file as it stood.
 */
export interface DocPictures {
  hash: string | null;
  pictures: ReadonlyMap<number, readonly ParagraphPicture[]>;
  blocks: readonly { block_index: number; para_id?: string | null }[];
}

/**
 * Alt text's picture as it was when the words were typed: where it stood, in which document. `sameFileOnly`: its twin
 * has been drawn since (`keptAltTwinned`), so only that very document still says which of the two it is.
 */
export interface KeptPicture {
  at: PictureTarget;
  were: DocPictures;
  sameFileOnly?: boolean;
}

/** A paragraph's own id, null where the file gives none. */
export const paraIdAt = (d: DocPictures, block: number): string | null => d.blocks.find((b) => b.block_index === block)?.para_id ?? null;

/** The paragraph `id` names, where the file gives that id to it alone. */
function paragraphOf(d: DocPictures, id: string | null): number | null {
  const all = id === null ? [] : d.blocks.filter((b) => b.para_id === id);
  return all.length === 1 ? all[0]!.block_index : null;
}

/**
 * Where the picture at `was` in the document as it was (`were`) stands in it as it is (`are`), null where it is gone or
 * there is no telling. Looked for in its own paragraph, wherever that went, where the paragraph's id is its alone in
 * both; else in the whole document. By its drawing's id (`drawing`) where that is one picture's alone there and still
 * is. Else by its place (`place`), and only while every copy of its image stands where it did: a paragraph or a picture
 * come or gone before one of them moves the last of them, and one put in has an id of its own.
 */
function follow(were: DocPictures, was: PictureTarget, are: DocPictures): { block: number; imageIndex: number; by: "drawing" | "place" } | null {
  const a = were.pictures.get(was.block)?.find((p) => p.imageIndex === was.imageIndex && p.part === was.part);
  if (!a) return null;
  const id = was.paraId ?? null;
  const from = paragraphOf(were, id);
  const to = paragraphOf(are, id);
  const own = from === was.block && to !== null;
  const listed = (d: DocPictures, block: number) => (d.pictures.get(block) ?? []).map((p) => ({ ...p, block: own ? to : block }));
  const before = own ? listed(were, from) : [...were.pictures.keys()].flatMap((b) => listed(were, b));
  const after = own ? listed(are, to) : [...are.pictures.keys()].flatMap((b) => listed(are, b));
  const same = after.filter((p) => p.drawingId === a.drawingId);
  let at: { block: number; imageIndex: number; by: "drawing" | "place" };
  if (a.drawingId !== null && same.length === 1 && before.filter((p) => p.drawingId === a.drawingId).length === 1) {
    if (same[0]!.part !== a.part) return null;
    at = { block: same[0]!.block, imageIndex: same[0]!.imageIndex, by: "drawing" };
  } else {
    const copies = before.filter((p) => p.part === a.part);
    const now = after.filter((p) => p.part === a.part);
    const stand = copies.length === now.length && copies.every((p, i) => p.block === now[i]!.block && p.imageIndex === now[i]!.imageIndex && p.drawingId === now[i]!.drawingId);
    if (!stand) return null;
    at = { block: own ? to : was.block, imageIndex: was.imageIndex, by: "place" };
  }
  return paraIdAt(are, at.block) === id ? at : null;
}

/** Where the picture at `was` in the document as it was stands in it as it is (`follow`); null: gone, or no telling. */
export function pictureFollowed(were: DocPictures, was: PictureTarget, are: DocPictures): { block: number; imageIndex: number } | null {
  const at = follow(were, was, are);
  return at && { block: at.block, imageIndex: at.imageIndex };
}

/** The document once paragraph `block` is deleted, before the file is read again: those after it one up. */
export function withoutBlock(d: DocPictures, block: number): DocPictures {
  const up = (b: number) => (b > block ? b - 1 : b);
  return {
    hash: null,
    pictures: new Map([...d.pictures].filter(([b]) => b !== block).map(([b, list]) => [up(b), list])),
    blocks: d.blocks.filter((b) => b.block_index !== block).map((b) => ({ block_index: up(b.block_index), para_id: b.para_id })),
  };
}

/** The drawing's id of the picture alt text was typed for, where it was that picture's alone in its paragraph then; else null. */
function drawingAlone({ at, were }: KeptPicture): string | null {
  const there = were.pictures.get(at.block) ?? [];
  const id = there.find((p) => p.imageIndex === at.imageIndex && p.part === at.part)?.drawingId ?? null;
  return id !== null && there.filter((p) => p.drawingId === id).length === 1 ? id : null;
}

/**
 * Whether the id that told alt text's picture (`kept`) from the others is two pictures' in the document as it is (`are`):
 * in its paragraph, or in any that has its paragraph's id too (a copied one); in the whole document where the paragraph
 * has none. It was its alone only because its twin was deleted, and an Undo has put that back: with one of the two deleted
 * again, nothing in the file says which is left, so the words are the very same file's alone from then on (`sameFileOnly`).
 */
export function keptAltTwinned(kept: KeptPicture, are: DocPictures): boolean {
  const id = drawingAlone(kept);
  if (id === null) return false;
  const para = kept.at.paraId ?? null;
  const blocks = para === null ? [...are.pictures.keys()] : are.blocks.filter((b) => b.para_id === para).map((b) => b.block_index);
  return blocks.flatMap((b) => are.pictures.get(b) ?? []).filter((p) => p.drawingId === id).length > 1;
}

/**
 * Whether alt text kept from a refused save (`kept`) is `now`'s, a picture of the document as it is (`are`). In the very
 * same file its place says so. In one changed since, only its paragraph's id and its drawing's together do, wherever they
 * went: the first where the file gave and gives it to one paragraph alone, the second where it was that picture's alone
 * there. With either missing or shared the words are nobody's any more (`stale`): the first copy of an image deleted, put
 * back and the last one deleted leaves a list just like the one they were typed in, another copy at their picture's place.
 * So they are once its twin has been drawn (`sameFileOnly`), though its id is its alone again.
 * `other` keeps them: an Undo may bring their picture back.
 */
export function keptAltFit(kept: KeptPicture, now: PictureTarget, are: DocPictures): "same" | "other" | "stale" {
  const { at, were } = kept;
  const id = at.paraId ?? null;
  const stands = (to: { block: number; imageIndex: number } | null) => (to?.block === now.block && to.imageIndex === now.imageIndex && at.part === now.part ? "same" : "other");
  if (were.hash !== null && were.hash === are.hash) return stands(at);
  if (kept.sameFileOnly) return "stale";
  if (paragraphOf(were, id) === null || paragraphOf(are, id) === null) return "stale";
  if (drawingAlone(kept) === null) return "stale";
  const to = follow(were, at, are);
  return stands(to?.by === "drawing" ? to : null);
}

/**
 * Whether the picture alt text was typed for still stands at its place in the document as it is, so its panel may open
 * again on the words as they are refused. In a file changed meanwhile its drawing's id has to say so: alone in its
 * paragraph, or in the whole document where the paragraph has no id of its own.
 */
export function altReopens(kept: KeptPicture, are: DocPictures): boolean {
  const { at, were } = kept;
  const fit = keptAltFit(kept, { ...at, paraId: paraIdAt(are, at.block) }, are);
  if (fit !== "stale") return fit === "same";
  if (kept.sameFileOnly) return false;
  const to = follow(were, at, are);
  return to?.by === "drawing" && to.block === at.block && to.imageIndex === at.imageIndex;
}

/** A picture deleted (its paragraph too, where it held nothing else), one undo step. */
export function deleteImageOps(t: PictureTarget): OfficePatch[] {
  return pictureOk(t) ? [{ op: "docx_delete_image", ...pictureWhere(t) }] : [];
}

/**
 * A picture's size once its corner is dragged: drawn `from` pixels wide as the drag began, `to` now, so its size in the
 * file (`cx`/`cy`, EMU) grows or shrinks by that share. The pixels are never the file's own size: a page narrower than
 * its paper (a phone, a side panel) draws a picture smaller than the file has it, and the width drawn there, written
 * as the width in the file, made a 602px photo 331px for a 3px drag. `to` the same as `from` changes nothing at all.
 *
 * Its proportions are kept. It is held between 32px and the page's text width (`maxWidthEmu`, and what the engine
 * takes); one already past either is never pushed back across it by a drag the other way. Null for a picture with no
 * size to scale.
 *
 * `columnPx`, the page's column as measured (`--dlv-pic-col`): the size is then the one `pictureCssWidth` draws `to`
 * pixels wide there, so the corner stays under the pointer. By share alone it did not where that rule is no plain
 * scale: a small picture on a phone (kept at its own size, or held at `PICTURE_KEEPS_PX`), or one wider than the text.
 */
export function pictureSizeEmu(cx: number, cy: number, from: number, to: number, maxWidthEmu: number, columnPx?: number): { width_emu: number; height_emu: number } | null {
  if (!(cx > 0) || !(cy > 0) || !(from > 0) || ![cx, cy, from, to].every(Number.isFinite)) return null;
  if (to === from) return { width_emu: cx, height_emu: cy };
  const page = Math.min(EMU_MOST, Number.isFinite(maxWidthEmu) ? Math.round(maxWidthEmu) : DOC_TEXT_WIDTH_EMU);
  const least = Math.min(cx, PICTURE_MIN_PX * EMU_PER_PX);
  const most = Math.max(cx, page, least);
  let want = Math.round((cx * to) / from);
  if (columnPx !== undefined && Number.isFinite(columnPx) && columnPx > 0) {
    const fit = Math.min(1, columnPx / (page / EMU_PER_PX));
    want = Math.round((to <= PICTURE_KEEPS_PX ? to : to / fit) * EMU_PER_PX);
    // Drawn narrower than the rule says (an indent, a zoomed page's edge): a drag out never shrinks it, nor one in grows it.
    want = to > from ? Math.max(cx, want) : Math.min(cx, want);
  }
  const w = Math.min(most, Math.max(least, want));
  return { width_emu: w, height_emu: Math.min(EMU_MOST, Math.max(1, Math.round((w * cy) / cx))) };
}

/** A picture this narrow (an icon, a bullet) is drawn at its own size however narrow the page is. */
export const PICTURE_KEEPS_PX = 64;

/** The sheet of paper at 100% and the ground kept beside it, as `--dlv-docs-page` has them (docs-parity.css). */
export const PAPER_PX = 816;
export const PAPER_GROUND_PX = 32;

/**
 * The width of the page's text column at 100%, whatever it is zoomed to: `room` is what the page stands in, `margins`
 * its own at its sides (a phone's page; 0 where the stylesheet keeps the ground itself), `padding` its text's. Read off
 * the page as drawn instead, the column narrows as the zoom rises (the page keeps to the room there is), and the
 * pictures shrank as the words round them grew.
 */
export function pictureColumn(room: number, margins: number, padding: number): number {
  return Math.min(PAPER_PX, room - (margins > 0 ? margins : PAPER_GROUND_PX)) - padding;
}

/**
 * The width a picture `widthEmu` wide in the file is drawn at: its own pixels where the page's column (`--dlv-pic-col`,
 * `pictureColumn`) holds the text width of the section it stands in, and its share of that text where the column is
 * narrower (a phone, a narrow panel). One three quarters of the text wide is then three quarters of the column there
 * too, as it prints. Cut to the column instead, every picture wider than it looked the same, and one dragged smaller
 * sprang back to full width as the finger lifted. The share is rounded up, so a column just as wide takes nothing off.
 */
export function pictureCssWidth(widthEmu: number, textWidthEmu: number | null): string {
  const px = Math.max(1, Math.round(widthEmu / EMU_PER_PX));
  if (px <= PICTURE_KEEPS_PX) return `${px}px`;
  const text = (textWidthEmu && textWidthEmu > 0 ? textWidthEmu : DOC_TEXT_WIDTH_EMU) / EMU_PER_PX;
  return `max(${PICTURE_KEEPS_PX}px, min(${px}px, calc(var(--dlv-pic-col, 100000px) * ${Math.ceil((px / text) * 1e5) / 1e5})))`;
}

/** A row or column of a table, inserted before `at` (its count appends) or deleted; nothing for an index past the table. */
export function tableRowOps(kind: "insert" | "delete", blockIndex: number, at: number, rows: number): OfficePatch[] {
  if (!isIndex(blockIndex) || !isIndex(at)) return [];
  if (kind === "insert") return at <= rows ? [{ op: "docx_insert_table_row", block_index: blockIndex, at_row: at }] : [];
  // A table's only row stays (the engine refuses it too).
  return at < rows && rows > 1 ? [{ op: "docx_delete_table_row", block_index: blockIndex, row: at }] : [];
}

export function tableColOps(kind: "insert" | "delete", blockIndex: number, at: number, cols: number): OfficePatch[] {
  if (!isIndex(blockIndex) || !isIndex(at)) return [];
  if (kind === "insert") return at <= cols && cols < TABLE_MOST.cols ? [{ op: "docx_insert_table_col", block_index: blockIndex, at_col: at }] : [];
  return at < cols && cols > 1 ? [{ op: "docx_delete_table_col", block_index: blockIndex, col: at }] : [];
}
