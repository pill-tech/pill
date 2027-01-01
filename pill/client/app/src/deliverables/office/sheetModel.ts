// The editors' view logic, apart from the views: cell styles from the engine's formats, the grid's extent, note markers,
// document blocks as text, and the navigator entries for each kind of file.

import type { OutlineItem } from "../adapterContract";
import type { DeliverableNoteRecord, DeliverableRevisionId } from "../types";
import { noteSelectorFor } from "../types";
import { anchorCell } from "./anchors";
import "../../i18n/catalogs/en/deliverables";
import { t as tr } from "../../i18n/t";

/** One cell as the engine sends it: `[col, text, styleIndex, kind, color?, runs?]`. */
export type EngineCell = [number, string, number, number, string?, unknown[]?];
export interface EngineRow {
  r: number;
  cells: EngineCell[];
}

/** The engine's formats are React-style objects; only these properties are taken, each value checked. */
const STYLE_KEYS: Readonly<Record<string, string>> = {
  fontWeight: "font-weight",
  fontStyle: "font-style",
  textDecoration: "text-decoration",
  color: "color",
  backgroundColor: "background-color",
  textAlign: "text-align",
  verticalAlign: "vertical-align",
  fontSize: "font-size",
  fontFamily: "font-family",
  whiteSpace: "white-space",
  // Iter 2C: the projection's own names for a cell's fill (a colour alone: `FILL`) and its four edges (`1px solid
  // #000000`). The edges are custom properties a cell's `::before` draws over the gridlines (sheets-parity.css): as
  // collapsed table borders, a thin edge on a cell's top or left would lose to the gridline of the cell above or before.
  background: "background-color",
  borderTop: "--cb-t",
  borderRight: "--cb-r",
  borderBottom: "--cb-b",
  borderLeft: "--cb-l",
};

/** The projection's vertical alignment (flex's `alignItems`), as a table cell takes it. */
const VERTICAL: Readonly<Record<string, string>> = { "flex-start": "top", start: "top", center: "middle", "flex-end": "bottom", end: "bottom" };

const SAFE_VALUE = /^[#(),.%\-\w\s'"]{1,80}$/;

/** A fill the projection gives as a colour: `#rgb`, `#rrggbb` or `rgb(…)`; never an image, a gradient or a keyword list. */
const FILL = /^(#[0-9a-f]{3}|#[0-9a-f]{6}|rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*(,\s*(0|1|0?\.\d+)\s*)?\))$/i;

/** A cell format as Solid style properties: whitelisted, no `url()`, numbers as px where CSS wants a length. */
export function cellStyle(css: Record<string, string | number> | undefined): Record<string, string> {
  const out: Record<string, string> = {};
  if (!css) return out;
  for (const [key, prop] of Object.entries(STYLE_KEYS)) {
    const v = css[key];
    if (v === undefined || v === null) continue;
    let text = typeof v === "number" ? (key === "fontWeight" ? String(v) : `${v}px`) : String(v);
    text = text.trim();
    // An alignment as CSS matches it, whatever case the engine sent (`Left`): the grid's right-to-left rules read it.
    if (key === "textAlign") text = text.toLowerCase();
    if (!SAFE_VALUE.test(text) || /url\s*\(|expression\s*\(/i.test(text)) continue;
    // A fill is a colour or nothing (Review 1 M3): `image-set(…)`, a gradient or a pattern never reaches the cell.
    if (key === "background" && !FILL.test(text)) continue;
    out[prop] = text;
  }
  const v = VERTICAL[String(css.alignItems ?? "")];
  if (v && !out["vertical-align"]) out["vertical-align"] = v;
  // The grid's cells keep a bottom padding that centres one line at the bottom (deliverables.css): not a cell aligned
  // top or middle, nor a wrapped one, whose lines would stand off centre in a row grown for them.
  if (/^(top|middle)$/.test(out["vertical-align"] ?? "") || /^(normal|pre-wrap|pre-line|break-spaces)$/i.test(out["white-space"] ?? "")) out["--cell-foot"] = "1px";
  return out;
}

/** Style properties as a `style` attribute's text. */
export function styleText(style: Record<string, string>): string {
  return Object.entries(style)
    .map(([k, v]) => `${k}:${v}`)
    .join(";");
}

/** Letters of the scripts written right to left, and the marks that say so (RLM, ALM): a strong R or AL character. */
const RTL_STRONG =
  /[\p{Script=Hebrew}\p{Script=Arabic}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}\p{Script=Samaritan}\p{Script=Mandaic}\p{Script=Adlam}\p{Script=Hanifi_Rohingya}\p{Script=Mende_Kikakui}\p{Script=Yezidi}\p{Script=Imperial_Aramaic}\p{Script=Phoenician}\p{Script=Old_South_Arabian}\p{Script=Old_North_Arabian}\p{Script=Avestan}\u200F\u061C]/u;
/** The first strong character of a text: a letter (of any script) or a direction mark (LRM, RLM, ALM). */
const FIRST_STRONG = /[\p{L}\u200E\u200F\u061C]/u;

/**
 * A text that `dir="auto"` reads right to left: its first strong character is a right-to-left one (the Unicode
 * first-strong rule, as near as a regular expression gets: letters stand for the strong classes, digits and
 * punctuation are passed over). `"שלום"`, `"مرحبا 2024"` and `"2024 مرحبا"` are; `"Gulf"`, `"42"` and `""` are not.
 */
export function startsRightToLeft(text: string | undefined): boolean {
  const m = FIRST_STRONG.exec(text ?? "");
  return !!m && RTL_STRONG.test(m[0]);
}

/** A cell whose words stand on its column's right edge: a number with no alignment of its own, or any cell aligned
 *  right (a word, a number stored as text, a header). Its marker rides the left corner, so a noted one never stands
 *  indented from the unnoted cells beside it (#33968 M1, #35138 Note 2). A number aligned left, centred or justified
 *  (an xlsx format) runs like text: its cell keeps the end corner for a marker, as a text cell does. A word with no
 *  alignment of its own whose text reads right to left (Arabic, Hebrew) starts on the right, as the editor's `dir=auto`
 *  draws it: it stands right too (#46857 Minor 3). */
export function standsRight(cell: EngineCell | undefined, css: Record<string, string | number> | undefined): boolean {
  const a = String(css?.textAlign ?? "").trim().toLowerCase();
  if (a === "right") return true;
  if (cell?.[3] !== 1) return (a === "" || a === "general") && startsRightToLeft(cell?.[1]);
  return !/^(left|center|justify|justify-all|start)$/.test(a);
}

/** A cell whose words stand on its column's left edge whichever way the sheet runs: a word with no alignment of its own
 *  that reads left to right (the editor draws it `dir=auto`). Right to left, its marker takes the right corner, as a
 *  cell's aligned left does, never indenting it from the unnoted words beside it (#52189). */
export function standsLeft(cell: EngineCell | undefined, css: Record<string, string | number> | undefined): boolean {
  const a = String(css?.textAlign ?? "").trim().toLowerCase();
  return !!cell?.[1] && cell[3] !== 1 && (a === "" || a === "general") && !startsRightToLeft(cell[1]);
}

export function isBold(css: Record<string, string | number> | undefined): boolean {
  const w = css?.fontWeight;
  return w === "bold" || w === 700 || w === "700" || (typeof w === "number" && w >= 600);
}

/** Columns a grid draws at most; wider sheets say so (`#10613` minor 9). */
export const GRID_COLS_MOST = 64;

/**
 * Columns and rows a canvas's grid draws at least, whatever the sheet holds (Iter 1.6): it reaches past a screen's
 * edge. A card's crop keeps the screenful it always drew, `GRID_*_CARD`: no cells it never shows, in a thread whose
 * list measures every card.
 */
export const GRID_COLS_LEAST = 18;
export const GRID_ROWS_LEAST = 40;
export const GRID_COLS_CARD = 8;
export const GRID_ROWS_CARD = 30;

/**
 * A default column's narrowest drawn width (`td{min-width:72px}`, deliverables.css: a fixed table draws it ~73px) and a
 * row's height, a finger's taller. Counted at its narrowest, so the columns fitted always reach past the edge.
 */
export const GRID_COL_PX = 72;
export const GRID_ROW_PX = 24;
export const GRID_ROW_PX_COARSE = 34;
/** The row heads' column and the column heads' row, which the cells' room is measured past. */
const GRID_HEAD_W = 40;
const GRID_HEAD_H = 24;

/**
 * How many default columns and rows fill a grid scroller of `width` by `height` px at `zoom` (1 is 100%), one more of
 * each so the last reaches past the edge: what `gridExtent` draws at least (Iter 1.6). 0 by 0 before it is measured.
 */
export function gridFit(width: number, height: number, zoom = 1, coarse = false): { cols: number; rows: number } {
  const z = Number.isFinite(zoom) && zoom > 0 ? zoom : 1;
  const rowPx = (coarse ? GRID_ROW_PX_COARSE : GRID_ROW_PX) * z;
  const cols = width > 0 ? Math.ceil(Math.max(0, width - GRID_HEAD_W * z) / (GRID_COL_PX * z)) + 1 : 0;
  const rows = height > 0 ? Math.ceil(Math.max(0, height - GRID_HEAD_H * z) / rowPx) + 1 : 0;
  return { cols, rows };
}

/**
 * The rows and columns to draw: every row and column up to the last one with a cell; on a canvas (`fit` given) at least
 * `GRID_COLS_LEAST` by `GRID_ROWS_LEAST` and at least as many as fill the grid's scroller (`fit`, measured by the view),
 * so the paper meets both edges (Iter 1.6), else a card's screenful (`GRID_*_CARD`); at most `rowsMost` rows and
 * `GRID_COLS_MOST` columns. `colsCut` is true when the
 * sheet has cells past the last column drawn.
 */
export function gridExtent(rows: readonly EngineRow[], rowsMost: number, fit?: { cols?: number; rows?: number }): { rows: number; cols: number; colsCut: boolean } {
  let lastRow = -1;
  let lastCol = -1;
  for (const row of rows) {
    if (row.r >= rowsMost) continue;
    if (row.cells.length) lastRow = Math.max(lastRow, row.r);
    for (const c of row.cells) lastCol = Math.max(lastCol, c[0]);
  }
  // A canvas (a `fit` given, measured or not yet) draws edge to edge; a card keeps its screenful.
  const canvas = !!fit;
  const fitCols = Number.isFinite(fit?.cols) ? Math.max(0, Math.ceil(fit!.cols!)) : 0;
  const fitRows = Number.isFinite(fit?.rows) ? Math.max(0, Math.ceil(fit!.rows!)) : 0;
  return {
    rows: Math.min(rowsMost, Math.max(lastRow + 1, canvas ? GRID_ROWS_LEAST : GRID_ROWS_CARD, fitRows)),
    cols: Math.min(GRID_COLS_MOST, Math.max(lastCol + 1, canvas ? GRID_COLS_LEAST : GRID_COLS_CARD, fitCols)),
    colsCut: lastCol + 1 > GRID_COLS_MOST,
  };
}

/** Each row's cells by column, made once a row: a row never changes, an edit gives another in its place (`mergeRows`). */
const byColumn = new WeakMap<EngineRow, Map<number, EngineCell>>();

/** Cells by row then column, for drawing: a row that is the same object has the same cells' map. */
export function cellIndex(rows: readonly EngineRow[]): Map<number, ReadonlyMap<number, EngineCell>> {
  const out = new Map<number, ReadonlyMap<number, EngineCell>>();
  for (const row of rows) {
    let m = byColumn.get(row);
    if (!m) {
      m = new Map(row.cells.map((c) => [c[0], c]));
      byColumn.set(row, m);
    }
    out.set(row.r, m);
  }
  return out;
}

/**
 * A row's cells with the one at `c` drawn as it `was` when its editor opened: its words and their kind (so its column's
 * width, its row's height and the side it stands on), in the look it has now. The same row while nothing has changed.
 */
export function keptIn(row: ReadonlyMap<number, EngineCell> | undefined, c: number, was: EngineCell | undefined): ReadonlyMap<number, EngineCell> | undefined {
  const now = row?.get(c);
  if (now === was) return row;
  const out = new Map(row ?? []);
  if (was) {
    const as: EngineCell = [...was];
    if (now) as[2] = now[2];
    out.set(c, as);
  } else out.delete(c);
  return out;
}

/** Note markers on one sheet: `"r:c"` → the notes anchored at that cell (top-left of their range). */
export function sheetMarkers<N extends DeliverableNoteRecord>(notes: readonly N[], sheetName: string, viewing?: DeliverableRevisionId): Map<string, N[]> {
  const out = new Map<string, N[]>();
  for (const n of notes) {
    const s = noteSelectorFor(n, viewing);
    if (s.kind !== "cells" || s.sheet_name !== sheetName) continue;
    const at = anchorCell(s.range);
    if (!at) continue;
    const key = `${at.r}:${at.c}`;
    out.set(key, [...(out.get(key) ?? []), n]);
  }
  return out;
}

/** Notes on one slide (0-based). */
export function slideNotes<N extends DeliverableNoteRecord>(notes: readonly N[], index: number, viewing?: DeliverableRevisionId): N[] {
  return notes.filter((n) => {
    const s = noteSelectorFor(n, viewing);
    return s.kind === "slide" && s.slide_index === index;
  });
}

/**
 * Notes on one paragraph, found by their words (and the words before them, when given): text anchors carry no
 * paragraph id this tier can read (`anchors.ts`).
 */
export function blockNotes<N extends DeliverableNoteRecord>(notes: readonly N[], paragraph: string, viewing?: DeliverableRevisionId): N[] {
  if (!paragraph) return [];
  return notes.filter((n) => {
    const s = noteSelectorFor(n, viewing);
    if (s.kind !== "text" || !s.exact || !paragraph.includes(s.exact)) return false;
    return !s.prefix || paragraph.includes(s.prefix + s.exact);
  });
}

/** A document block as the engine sends it, loosely: paragraphs with text runs, tables of cells of blocks. */
export interface EngineBlock {
  t: string;
  pid?: number;
  sid?: string;
  runs?: { t: string; text?: string; tc?: { k: "ins" | "del" } }[];
  rows?: { cells: { blocks: EngineBlock[] }[] }[];
}

export function blockText(b: EngineBlock): string {
  // A tracked deletion is not the document's text (`#10613` P2-7): it is left out of what is shown and of the
  // offsets text anchors count in.
  if (b.t === "p") return (b.runs ?? []).map((r) => (r.t === "text" && r.tc?.k !== "del" ? (r.text ?? "") : "")).join("");
  if (b.t === "tbl") return (b.rows ?? []).map((row) => row.cells.map((c) => c.blocks.map(blockText).join(" ")).join("\t")).join("\n");
  return "";
}

/** A heading level from a paragraph style id (`Heading2` → 2, `Title` → 1), or 0 for body text. */
export function headingLevel(styleId: string | undefined): number {
  if (!styleId) return 0;
  if (/^title$/i.test(styleId)) return 1;
  const m = /^heading\s*([1-6])$/i.exec(styleId);
  return m ? Number(m[1]) : 0;
}

export function sheetOutline(sheets: readonly { index: number; name: string }[], active: number): OutlineItem[] {
  return sheets.map((s) => ({ id: `sheet${s.index}`, title: s.name, depth: 0, active: s.index === active }));
}

export function slideOutline(titles: readonly string[], active: number): OutlineItem[] {
  return titles.map((t, i): OutlineItem => ({ id: `slide${i}`, title: t.trim() || tr("deliverables.diff.slide", { n: String(i + 1) }), depth: 0, active: i === active, selector: { kind: "slide", slide_index: i } }));
}

/** What the formula bar shows for a cell: its formula with `=`, else its value. */
export function cellInput(detail: { value?: string; formula?: string } | undefined): string {
  if (!detail) return "";
  if (detail.formula) return detail.formula.startsWith("=") ? detail.formula : `=${detail.formula}`;
  return detail.value ?? "";
}
