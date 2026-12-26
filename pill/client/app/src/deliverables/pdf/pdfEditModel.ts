// What the PDF editor works out with no page: page space from pointer positions, the ops each tool stages, the
// marks and field values the staged ops make, the page orders the organizer stages, and Compare's lines.

import type { CompareChange } from "../notes/notesModel";
import type { DeliverableSelector } from "../types";
import type { NormalizedRect, OutlineItem } from "../adapters/types";
import { boxOf, type PdfObject } from "./pdfObjects";
import { PAGE_STRUCTURE_OPS, type PdfAnnotation, type PdfDiff, type PdfFormField, type PdfOp, type Point, type Rect, type Rgb } from "./pdfTypes";

export type PdfTool = "select" | "highlight" | "underline" | "strike" | "ink" | "rect" | "arrow" | "text" | "note" | "stamp" | "sign" | "redact" | "form";

/**
 * The bar's tools, in Acrobat's order: one button each. A group with more than one tool (Mark text, Draw) shows the
 * tool last used in it and lists all of them in the row under the bar, as Acrobat's markup and shape menus do.
 */
export type PdfToolGroup = "select" | "text" | "note" | "mark" | "draw" | "stamp" | "sign" | "form" | "redact";

export const TOOL_GROUPS: readonly { id: PdfToolGroup; label: string; icon: string; tools: readonly PdfTool[] }[] = [
  { id: "select", label: "Select", icon: "i-pick", tools: ["select"] },
  { id: "text", label: "Text box", icon: "i-text", tools: ["text"] },
  { id: "note", label: "Note", icon: "i-note", tools: ["note"] },
  { id: "mark", label: "Mark text", icon: "i-highlight", tools: ["highlight", "underline", "strike"] },
  { id: "draw", label: "Draw", icon: "i-draw", tools: ["ink", "rect", "arrow"] },
  { id: "stamp", label: "Stamp", icon: "i-stamp", tools: ["stamp"] },
  { id: "sign", label: "Sign", icon: "i-sign", tools: ["sign"] },
  { id: "form", label: "Fill form", icon: "i-form", tools: ["form"] },
  { id: "redact", label: "Redact", icon: "i-redact", tools: ["redact"] },
];

/** Each tool's name, glyph, one-line hint and its key (pressed alone while editing, as in Acrobat and Preview). */
export const TOOL_WORDS: Readonly<Record<PdfTool, { label: string; icon: string; hint: string; key?: string }>> = {
  select: { label: "Select", icon: "i-pick", hint: "Choose a mark to move, resize or delete it", key: "V" },
  highlight: { label: "Highlight", icon: "i-highlight", hint: "Select words to highlight them", key: "H" },
  underline: { label: "Underline", icon: "i-underline", hint: "Select words to underline them", key: "U" },
  strike: { label: "Strike through", icon: "i-strike", hint: "Select words to strike them through", key: "K" },
  ink: { label: "Pen", icon: "i-draw", hint: "Draw on the page", key: "D" },
  rect: { label: "Box", icon: "i-rect", hint: "Drag to draw a box", key: "R" },
  arrow: { label: "Arrow", icon: "i-arrow", hint: "Drag from the tail to the point", key: "A" },
  text: { label: "Text box", icon: "i-text", hint: "Click or drag where the text goes", key: "T" },
  note: { label: "Note", icon: "i-note", hint: "Click where the note goes", key: "N" },
  stamp: { label: "Stamp", icon: "i-stamp", hint: "Click where the stamp goes" },
  sign: { label: "Sign", icon: "i-sign", hint: "Drag where your signature goes" },
  form: { label: "Fill form", icon: "i-form", hint: "Type into the fields on the page" },
  redact: { label: "Redact", icon: "i-redact", hint: "Drag over what to remove. It's removed when you apply redactions." },
};

/** The tool a key chooses (V, T, N, H, U, K, D, R, A), if any. */
export function toolForKey(key: string): PdfTool | null {
  const k = key.toUpperCase();
  for (const [t, w] of Object.entries(TOOL_WORDS)) if (w.key === k) return t as PdfTool;
  return null;
}

/** A tool's tip: its name and its key ("Text box (T)"). */
export const toolTip = (t: PdfTool) => (TOOL_WORDS[t].key ? `${TOOL_WORDS[t].label} (${TOOL_WORDS[t].key})` : TOOL_WORDS[t].label);

/** Stroke widths on offer for the pen, boxes and arrows (points). */
export const STROKE_WIDTHS: readonly number[] = [1, 2, 4];

export const groupOf = (t: PdfTool): PdfToolGroup => TOOL_GROUPS.find((g) => g.tools.includes(t))?.id ?? "select";

/** The editor's ink: one calm set of colours that read on white paper and in print. */
export const PDF_COLORS: readonly { id: string; label: string; rgb: Rgb }[] = [
  { id: "yellow", label: "Yellow", rgb: [1, 0.9, 0.25] },
  { id: "red", label: "Red", rgb: [0.86, 0.2, 0.18] },
  { id: "blue", label: "Blue", rgb: [0.16, 0.4, 0.86] },
  { id: "green", label: "Green", rgb: [0.2, 0.62, 0.32] },
  { id: "ink", label: "Black", rgb: [0.1, 0.1, 0.12] },
];

/** `#rrggbb` (a colour field's value) as RGB in 0..1, and back. */
export function rgbOfHex(hex: string): Rgb | null {
  const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex.trim());
  return m ? ([parseInt(m[1]!, 16) / 255, parseInt(m[2]!, 16) / 255, parseInt(m[3]!, 16) / 255].map((v) => Math.round(v * 1000) / 1000) as Rgb) : null;
}
export const hexOfRgb = (c: Rgb) => `#${c.map((v) => Math.round(Math.max(0, Math.min(1, v)) * 255).toString(16).padStart(2, "0")).join("")}`;

export const STAMP_WORDS: readonly string[] = ["Approved", "Reviewed", "Draft", "Confidential", "Final"];

/** A colour as CSS. */
export const cssOf = (c: Rgb, alpha = 1): string => `rgba(${Math.round(c[0] * 255)}, ${Math.round(c[1] * 255)}, ${Math.round(c[2] * 255)}, ${alpha})`;

const round2 = (n: number) => Math.round(n * 100) / 100;

/** A point on the drawn page (CSS pixels from its top-left) in page space, at `scale` pixels a point. */
export function toPoint(x: number, y: number, scale: number): Point {
  const s = scale > 0 ? scale : 1;
  return [round2(x / s), round2(y / s)];
}

/** Two corners as a rectangle with its smaller corner first, clamped into the page. */
export function rectBetween(a: Point, b: Point, page?: { width: number; height: number }): Rect {
  const clampX = (v: number) => (page ? Math.max(0, Math.min(page.width, v)) : v);
  const clampY = (v: number) => (page ? Math.max(0, Math.min(page.height, v)) : v);
  return [clampX(Math.min(a[0], b[0])), clampY(Math.min(a[1], b[1])), clampX(Math.max(a[0], b[0])), clampY(Math.max(a[1], b[1]))].map(round2) as Rect;
}

export const rectWidth = (r: Rect) => r[2] - r[0];
export const rectHeight = (r: Rect) => r[3] - r[1];
/** Too small to be meant (a click that wobbled). */
export const tooSmall = (r: Rect, least = 4) => rectWidth(r) < least || rectHeight(r) < least;

/** A rectangle moved by `d` points, kept on the page. */
export function shifted(r: Rect, d: Point, page?: { width: number; height: number }): Rect {
  let dx = d[0];
  let dy = d[1];
  if (page) {
    dx = Math.max(-r[0], Math.min(page.width - r[2], dx));
    dy = Math.max(-r[1], Math.min(page.height - r[3], dy));
  }
  return [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy].map(round2) as Rect;
}

/** Page-space rectangles as CSS percentages of the page box. */
export function boxStyle(r: Rect, page: { width: number; height: number }): Record<string, string> {
  const w = page.width || 1;
  const h = page.height || 1;
  return { left: `${(r[0] / w) * 100}%`, top: `${(r[1] / h) * 100}%`, width: `${(rectWidth(r) / w) * 100}%`, height: `${(rectHeight(r) / h) * 100}%` };
}

/** Line boxes of a text selection (client rectangles) in page space, merged where they touch on one line. */
export function selectionRects(clientRects: readonly { left: number; top: number; right: number; bottom: number }[], pageBox: { left: number; top: number }, scale: number): Rect[] {
  const raw = clientRects
    .filter((r) => r.right - r.left > 0.5 && r.bottom - r.top > 0.5)
    .map((r) => rectBetween(toPoint(r.left - pageBox.left, r.top - pageBox.top, scale), toPoint(r.right - pageBox.left, r.bottom - pageBox.top, scale)))
    .sort((a, b) => a[1] - b[1] || a[0] - b[0]);
  const out: Rect[] = [];
  for (const r of raw) {
    const last = out.at(-1);
    const sameLine = last && Math.abs(last[1] - r[1]) < 2 && Math.abs(last[3] - r[3]) < 2 && r[0] <= last[2] + 2;
    if (last && sameLine) out[out.length - 1] = [Math.min(last[0], r[0]), Math.min(last[1], r[1]), Math.max(last[2], r[2]), Math.max(last[3], r[3])];
    else out.push(r);
  }
  return out;
}

/**
 * Words textglide chose (`../adapters/pdfWords.ts`) in page space: one box for each of its own, in its own order. Only
 * the units change: its boxes are whole lines already, column by column, so none is sorted or merged as
 * `selectionRects` does the browser's.
 */
export const pointRects = (rects: readonly NormalizedRect[], page: { width: number; height: number }): Rect[] =>
  rects.map((r) => rectBetween([r.x * page.width, r.y * page.height], [(r.x + r.w) * page.width, (r.y + r.h) * page.height], page)).filter((r) => rectWidth(r) > 0 && rectHeight(r) > 0);

/** Points a stroke keeps: a new one only once the pen moved half a point (a long stroke stays small). */
export function addInkPoint(stroke: Point[], p: Point): Point[] {
  const last = stroke.at(-1);
  if (last && Math.hypot(p[0] - last[0], p[1] - last[1]) < 0.5) return stroke;
  return [...stroke, p];
}

/**
 * A stroke as one smooth SVG path (Acrobat's and Preview's pen): straight to the first midpoint, then a quadratic
 * curve through each midpoint with the point between as its control, and straight to the last point. A pointer's
 * samples drawn this way read as a hand's line, never a chain of corners. One point is a dot (a round cap draws it).
 */
export function inkPath(points: readonly Point[]): string {
  const n = points.length;
  if (n === 0) return "";
  const f = (v: number) => String(round2(v));
  const at = (p: Point) => `${f(p[0])} ${f(p[1])}`;
  const first = points[0]!;
  if (n === 1) return `M${at(first)}l0 0`;
  if (n === 2) return `M${at(first)}L${at(points[1]!)}`;
  const mid = (a: Point, b: Point): Point => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  let d = `M${at(first)}L${at(mid(first, points[1]!))}`;
  for (let i = 1; i < n - 1; i++) d += `Q${at(points[i]!)} ${at(mid(points[i]!, points[i + 1]!))}`;
  return `${d}L${at(points[n - 1]!)}`;
}

/**
 * The Pen's two nibs: solid ink and a marker (Acrobat's highlighter pen, 40%: the page reads through it). The opaque
 * one is "Solid", not "Pen": the tool beside it already is the Pen.
 */
export const INK_NIBS: readonly { id: "solid" | "marker"; label: string; icon: string; opacity: number }[] = [
  { id: "solid", label: "Solid", icon: "i-draw", opacity: 1 },
  { id: "marker", label: "Marker", icon: "i-highlight", opacity: 0.4 },
];
/** The nib an ink opacity is (a marker below full, else solid). */
export const nibOf = (opacity: number | undefined) => ((opacity ?? 1) < 0.99 ? "marker" : "solid");

// ------------------------------------------------------------------------------------------------ outline

/** A row of the rail's Outline: an entry's title, its depth (1 at the top) and the page it opens (null: none). */
export interface PdfOutlineRow {
  id: string;
  title: string;
  depth: number;
  page: number | null;
}

/** The deepest an entry is drawn in from the rail's edge: a deeper one stands with its parent's children. */
export const OUTLINE_INDENT_MOST = 4;

/**
 * A PDF's outline as the rail's rows, in the document's order, each entry before its children. An entry's page is kept
 * only if it is a page of the file (`pageCount`, when known): a destination past the end points nowhere.
 */
export function outlineRows(items: readonly OutlineItem[], pageCount = Infinity): PdfOutlineRow[] {
  const out: PdfOutlineRow[] = [];
  const pageOf = (sel: { kind?: string; page_index?: number } | undefined) => {
    const n = sel?.kind === "page" ? sel.page_index : undefined;
    return typeof n === "number" && Number.isInteger(n) && n >= 0 && n < pageCount ? n : null;
  };
  const walk = (list: readonly OutlineItem[]) => {
    for (const it of list) {
      const sel = it.selector as { kind?: string; page_index?: number } | undefined;
      out.push({ id: it.id, title: it.title, depth: it.depth, page: pageOf(sel) });
      if (it.children?.length) walk(it.children);
    }
  };
  walk(items);
  return out;
}

/** The row the page shown is in: the last entry opening this page or one before it (the chapter being read). */
export function currentOutlineRow(rows: readonly PdfOutlineRow[], page: number): string | null {
  let best: PdfOutlineRow | null = null;
  for (const r of rows) if (r.page !== null && r.page <= page && (!best || r.page >= best.page!)) best = r;
  return best?.id ?? null;
}

// ------------------------------------------------------------------------------------------------ zoom keys

/** Cmd/Ctrl with +, -, 0 or 1 (on the number row or the keypad, any layout): its zoom, else null. */
export function zoomKey(e: Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey">): "in" | "out" | "width" | "actual" | null {
  if (!(e.metaKey || e.ctrlKey) || e.altKey) return null;
  if (e.key === "+" || e.key === "=" || e.code === "NumpadAdd") return "in";
  if (e.key === "-" || e.key === "_" || e.code === "NumpadSubtract") return "out";
  if (e.key === "0" || e.code === "Digit0" || e.code === "Numpad0") return "width";
  if (e.key === "1" || e.code === "Digit1" || e.code === "Numpad1") return "actual";
  return null;
}

/** How far a pinch or a Ctrl+wheel zooms per pixel it scrolls (a wheel's notch, 100px, is about one 1.25 step). */
export const WHEEL_ZOOM_PER_PX = 0.0025;

/** A pinch's or a Ctrl+wheel's zoom from `now`: smooth (a fraction of a percent a pixel), kept within `min`..`max`. */
export function wheelZoom(now: number, deltaY: number, deltaMode = 0, min = 0.25, max = 4): number {
  const px = deltaY * (deltaMode === 1 ? 16 : deltaMode === 2 ? 400 : 1);
  const dy = Math.max(-100, Math.min(100, px));
  return Math.min(max, Math.max(min, now * Math.exp(-dy * WHEEL_ZOOM_PER_PX)));
}

// ------------------------------------------------------------------------------------------------ annotations

/** What an annotation is, as the rail's Annotations list names it. */
export type PdfAnnotKind = "highlight" | "underline" | "strike" | "note" | "text" | "ink" | "shape" | "arrow" | "stamp" | "redact" | "signature" | "file";

/** Each kind's word and glyph in the list (the editor's own tool glyphs). */
export const ANNOT_KINDS: Readonly<Record<PdfAnnotKind, { label: string; icon: string }>> = {
  highlight: { label: "Highlight", icon: "i-highlight" },
  underline: { label: "Underline", icon: "i-underline" },
  strike: { label: "Strike through", icon: "i-strike" },
  note: { label: "Note", icon: "i-note" },
  text: { label: "Text", icon: "i-text" },
  ink: { label: "Ink", icon: "i-draw" },
  shape: { label: "Shape", icon: "i-rect" },
  arrow: { label: "Arrow", icon: "i-arrow" },
  stamp: { label: "Stamp", icon: "i-stamp" },
  redact: { label: "Redact", icon: "i-redact" },
  signature: { label: "Signature", icon: "i-sign" },
  file: { label: "File", icon: "i-pages" },
};

/**
 * A file's own annotation by its PDF subtype: the markup a reader leaves (ISO 32000 §12.5.6). Links, widgets (form
 * fields), popups and media are no one's annotations and are never listed.
 */
const SUBTYPE_KINDS: Readonly<Record<string, PdfAnnotKind>> = {
  Highlight: "highlight",
  Underline: "underline",
  Squiggly: "underline",
  StrikeOut: "strike",
  Text: "note",
  Caret: "note",
  FreeText: "text",
  Ink: "ink",
  Square: "shape",
  Circle: "shape",
  Polygon: "shape",
  PolyLine: "shape",
  Line: "shape",
  Stamp: "stamp",
  Redact: "redact",
  FileAttachment: "file",
};

const OP_KINDS: Readonly<Partial<Record<PdfOp["op"], PdfAnnotKind>>> = {
  highlight: "highlight",
  underline: "underline",
  strike: "strike",
  note: "note",
  text_box: "text",
  ink: "ink",
  rect: "shape",
  arrow: "arrow",
  stamp: "stamp",
  redact: "redact",
  signature: "signature",
};

/**
 * One row of the rail's Annotations list: a mark placed while editing (`object`, by its `oid`), one of the file's own
 * (`mark`, by its object id, as the engine read it), or one pdf.js read while the PDF is only read (`file`). Its page,
 * where it starts on it (page points from the top-left, the list's order), and its words if it has any.
 */
export interface PdfAnnotRow {
  id: string;
  source: "object" | "mark" | "file";
  page: number;
  kind: PdfAnnotKind;
  words: string;
  top: number;
  left: number;
  /** Whether it can be deleted while editing (the file's own marks only where the engine edits them). */
  deletable: boolean;
  /** Its own colour (0..1), where it has one. */
  color?: Rgb;
}

/** One of the file's own annotations as the list reads it: the engine's, or pdf.js's with its colour. */
export type PdfMarkIn = PdfAnnotation & { color?: Rgb | null };

/** The most of an annotation's words the list shows: one or two lines of the rail. */
export const ANNOT_WORDS_MOST = 80;

/** Words as one short run: every space and line break one space, cut at `ANNOT_WORDS_MOST` with an ellipsis. */
export function annotWords(text: string | null | undefined): string {
  const one = (text ?? "").replace(/\s+/g, " ").trim();
  return one.length > ANNOT_WORDS_MOST ? `${one.slice(0, ANNOT_WORDS_MOST - 1).trimEnd()}\u2026` : one;
}

/** A mark placed while editing, as a row (null: one the list doesn't name, which none is). */
export function objectRow(o: PdfObject): PdfAnnotRow | null {
  const kind = OP_KINDS[o.op.op];
  if (!kind) return null;
  const op = o.op;
  const words = op.op === "text_box" || op.op === "stamp" ? op.text : op.op === "note" ? op.contents : "contents" in op ? (op.contents ?? "") : "";
  const box = boxOf(op);
  const color = "color" in op && op.color ? op.color : undefined;
  return { id: o.oid, source: "object", page: o.page, kind, words: annotWords(words), top: box[1], left: box[0], deletable: true, ...(color ? { color } : {}) };
}

/** One of the file's own annotations, as a row (null: a link, a popup or anything else that isn't markup). */
export function markRow(a: PdfMarkIn, source: "mark" | "file" = "mark"): PdfAnnotRow | null {
  const kind = SUBTYPE_KINDS[a.subtype];
  if (!kind) return null;
  const row: PdfAnnotRow = { id: a.id, source, page: a.page, kind, words: annotWords(a.contents), top: Math.min(a.rect[1], a.rect[3]), left: Math.min(a.rect[0], a.rect[2]), deletable: source === "mark" && a.editable };
  return a.color ? { ...row, color: a.color } : row;
}

/** Every annotation, the file's own and those placed while editing, in reading order: by page, then top to bottom. */
export function annotationRows(objects: readonly PdfObject[], marks: readonly PdfMarkIn[], source: "mark" | "file" = "mark"): PdfAnnotRow[] {
  const rows: PdfAnnotRow[] = [];
  for (const a of marks) {
    const r = markRow(a, source);
    if (r) rows.push(r);
  }
  for (const o of objects) {
    const r = objectRow(o);
    if (r) rows.push(r);
  }
  return rows.sort((a, b) => a.page - b.page || a.top - b.top || a.left - b.left);
}

/** The rows by page, each page once, in order. */
export function annotationGroups(rows: readonly PdfAnnotRow[]): { page: number; rows: PdfAnnotRow[] }[] {
  const out: { page: number; rows: PdfAnnotRow[] }[] = [];
  for (const r of rows) {
    const g = out.at(-1);
    if (g && g.page === r.page) g.rows.push(r);
    else out.push({ page: r.page, rows: [r] });
  }
  return out;
}

// ------------------------------------------------------------------------------------------------ form

/** Under this many CSS pixels tall a text or choice field is too small for a finger to press and read: it is filled in a sheet. */
export const FIELD_SHEET_BELOW_PX = 24;
/** Whether a field drawn `heightPx` tall is filled in the sheet (a finger's screen) or in place (a pointer, or tall). */
export const fillsInSheet = (heightPx: number, coarse: boolean) => coarse && heightPx < FIELD_SHEET_BELOW_PX;

/** One widget of a field the sheet fills, in the order Prev and Next walk them. */
export interface PdfFormStep {
  name: string;
  page: number;
  rect: Rect;
}

/**
 * The text and choice widgets of the form in reading order (page, then top to bottom, then left to right), each field
 * once per page it shows on: the order the sheet's Prev and Next walk, as Tab walks Acrobat's form.
 */
export function formSteps(fields: readonly PdfFormField[]): PdfFormStep[] {
  const out: PdfFormStep[] = [];
  for (const f of fields) {
    if (!fillable(f) || f.type === "checkbox" || f.type === "radio") continue;
    const seen = new Set<number>();
    for (const w of f.widgets) {
      if (seen.has(w.page)) continue;
      seen.add(w.page);
      out.push({ name: f.name, page: w.page, rect: w.rect });
    }
  }
  // Lines a point or two apart are one line (fields set side by side rarely share a top to the point).
  return out.sort((a, b) => a.page - b.page || (Math.abs(a.rect[1] - b.rect[1]) > 2 ? a.rect[1] - b.rect[1] : a.rect[0] - b.rect[0]));
}

// ------------------------------------------------------------------------------------------------ staged marks

/** Staged ops include a page reorder, insert, delete, turn or crop: marks the file already had are left alone until a save. */
export const changesPages = (ops: readonly PdfOp[]) => ops.some((o) => PAGE_STRUCTURE_OPS.has(o.op));

/** The file's own marks as the staged ops leave them: deleted ones gone, moved ones where they were moved to. */
export function marksAfter(annots: readonly PdfAnnotation[], ops: readonly PdfOp[]): PdfAnnotation[] {
  const gone = new Set<string>();
  const moved = new Map<string, Rect>();
  for (const o of ops) {
    if (o.op === "delete_annots") for (const it of o.items) gone.add(it.id);
    else if (o.op === "move_annot") moved.set(o.id, o.rect);
  }
  return annots.filter((a) => !gone.has(a.id)).map((a) => (moved.has(a.id) ? { ...a, rect: moved.get(a.id)! } : a));
}

/** Each field's value as the staged ops set it (the file's own where nothing is staged). */
export function fieldValues(fields: readonly PdfFormField[], ops: readonly PdfOp[]): Map<string, string | boolean | string[]> {
  const out = new Map<string, string | boolean | string[]>();
  for (const f of fields) {
    if (f.type === "checkbox") out.set(f.name, f.value != null && f.value !== "Off" && f.value !== "");
    else if (f.type === "radio") out.set(f.name, typeof f.value === "string" ? f.value : "Off");
    else if (f.type === "list" || f.type === "combo") out.set(f.name, Array.isArray(f.value) ? f.value : typeof f.value === "string" ? f.value : "");
    else out.set(f.name, typeof f.value === "string" ? f.value : "");
  }
  for (const o of ops) if (o.op === "set_field") out.set(o.name, o.value);
  return out;
}

/**
 * A field's name as it is said everywhere (the notice, the foot's sheet, assistive tech): its own, without the groups it
 * is filed under, in words and sentence case (`person.address.postal_code` is "Postal code", `dateOfBirth` "Date of birth").
 */
export function fieldLabel(name: string): string {
  const own = (name.split(".").at(-1) ?? "").replace(/\[\d+\]$/, "").replace(/_+/g, " ").trim() || name;
  // A capital inside a word starts another one; a run of them (`companyVAT`) is an initialism and keeps its case.
  const words = own.replace(/([\p{Ll}\d])(\p{Lu})(?=(\p{Ll})?)/gu, (_, before: string, capital: string, after?: string) => `${before} ${after ? capital.toLowerCase() : capital}`);
  const [first = "", ...rest] = words;
  return first.toUpperCase() + rest.join("");
}

/** Marks that stay on their words: chosen and deleted, never moved. */
export const movable = (a: { subtype: string }) => !["Highlight", "Underline", "StrikeOut", "Squiggly"].includes(a.subtype);

/** Fields a person can fill here: not read-only, not a signature or push button, with a widget. */
export const fillable = (f: PdfFormField) => !f.read_only && f.widgets.length > 0 && ["text", "checkbox", "radio", "combo", "list"].includes(f.type);

/**
 * Staged redaction boxes (applied by Save) drawn on `page`, followed through the page ops staged after them: a reorder,
 * repeat or delete moves them with their page, an insert shifts them. A later turn or crop moves what's under a box in
 * a way the box can't show: those are `hidden` (counted, never drawn in the wrong place).
 */
export function redactionPreview(ops: readonly PdfOp[], page: number): { rects: Rect[]; hidden: number } {
  let boxes: { page: number; rect: Rect; hidden: boolean }[] = [];
  const hide = (pages: readonly number[]) => {
    for (const b of boxes) if (pages.includes(b.page)) b.hidden = true;
  };
  for (const o of ops) {
    if (o.op === "redact") for (const a of o.areas) for (const rect of a.rects) boxes.push({ page: a.page, rect, hidden: false });
    else if (o.op === "set_pages") boxes = o.order.flatMap((from, to) => boxes.filter((b) => b.page === from).map((b) => ({ ...b, page: to })));
    else if (o.op === "insert_blank") for (const b of boxes) b.page += b.page >= o.at ? (o.count ?? 1) : 0;
    else if (o.op === "rotate" || o.op === "uncrop") hide(o.pages);
    else if (o.op === "crop") hide([o.page]);
  }
  return { rects: boxes.filter((b) => b.page === page && !b.hidden).map((b) => b.rect), hidden: boxes.filter((b) => b.hidden).length };
}

// ------------------------------------------------------------------------------------------------ page organizer

/** The order that moves page `from` to `to` (both 0-based, of `count`). */
export function movedOrder(count: number, from: number, to: number): number[] {
  const order = Array.from({ length: count }, (_, i) => i);
  if (from < 0 || from >= count || to < 0 || to >= count || from === to) return order;
  const [p] = order.splice(from, 1);
  order.splice(to, 0, p!);
  return order;
}

/** The order without page `at`; null when it is the only one (a PDF keeps one page at least). */
export function deletedOrder(count: number, at: number): number[] | null {
  if (count <= 1 || at < 0 || at >= count) return null;
  return Array.from({ length: count }, (_, i) => i).filter((i) => i !== at);
}

/** The order with page `at` repeated right after itself. */
export function duplicatedOrder(count: number, at: number): number[] {
  const order = Array.from({ length: count }, (_, i) => i);
  if (at >= 0 && at < count) order.splice(at + 1, 0, at);
  return order;
}

export const isIdentity = (order: readonly number[]) => order.every((p, i) => p === i);

/** Pages chosen in the organizer: in range, each once, in page order. */
const chosenPages = (count: number, pages: Iterable<number>) => [...new Set(pages)].filter((p) => Number.isInteger(p) && p >= 0 && p < count).sort((a, b) => a - b);

/**
 * The order that moves the chosen pages, together and in their order, into the gap before page `gap` (0..count, `count`
 * the end). Null when nothing moves.
 */
export function blockMovedOrder(count: number, pages: Iterable<number>, gap: number): number[] | null {
  const moving = chosenPages(count, pages);
  if (moving.length === 0 || moving.length === count) return null;
  const g = Math.max(0, Math.min(count, Math.round(gap)));
  const set = new Set(moving);
  const rest = Array.from({ length: count }, (_, i) => i).filter((i) => !set.has(i));
  // Where the gap lands once the moving pages are taken out.
  const at = rest.filter((i) => i < g).length;
  const order = [...rest.slice(0, at), ...moving, ...rest.slice(at)];
  return isIdentity(order) ? null : order;
}

/** Keep only the chosen pages (Extract), in page order; null when that keeps every page or none. */
export function keptOrder(count: number, pages: Iterable<number>): number[] | null {
  const keep = chosenPages(count, pages);
  return keep.length === 0 || keep.length === count ? null : keep;
}

/** The order without the chosen pages; null when none goes, or every page would (a PDF keeps one page at least). */
export function deletedPagesOrder(count: number, pages: Iterable<number>): number[] | null {
  const drop = new Set(chosenPages(count, pages));
  if (drop.size === 0 || drop.size >= count) return null;
  return Array.from({ length: count }, (_, i) => i).filter((i) => !drop.has(i));
}

/** The zoom presets offered by the view's zoom menu, as Acrobat's and Preview's. */
export const ZOOM_PRESETS: readonly number[] = [0.5, 0.75, 1, 1.25, 1.5, 2];

// ------------------------------------------------------------------------------------------------ ids and labels

/** One step's words in Undo's menu and the edits tray. */
export function stepLabel(op: PdfOp): string {
  switch (op.op) {
    case "highlight":
      return "Highlight";
    case "underline":
      return "Underline";
    case "strike":
      return "Strike through";
    case "note":
      return "Note";
    case "ink":
      return "Drawing";
    case "rect":
      return "Box";
    case "arrow":
      return "Arrow";
    case "text_box":
      return "Text";
    case "stamp":
      return `Stamp ${op.text}`;
    case "signature":
      return "Signature";
    case "set_field":
      return `Fill ${op.name}`;
    case "move_annot":
      return "Move mark";
    case "edit_note":
      return "Edit note";
    case "delete_annots":
      return op.items.length === 1 ? "Delete mark" : `Delete ${op.items.length} marks`;
    case "rotate":
      return "Rotate page";
    case "crop":
      return "Crop page";
    case "uncrop":
      return "Uncrop page";
    case "insert_blank":
      return "Insert page";
    case "set_pages":
      return "Arrange pages";
    case "redact":
      return "Redact";
  }
}

// ------------------------------------------------------------------------------------------------ Compare

const quote = (s: string | null | undefined, most = 48) => {
  const t = (s ?? "").replace(/\s+/g, " ").trim();
  return t.length > most ? `${t.slice(0, most - 1)}…` : t;
};

/** The engine's diff as the stepper's changes, each pointing at its page on this (the newer) side. */
export function pdfCompareChanges(d: PdfDiff): CompareChange[] {
  const out: CompareChange[] = [];
  const pageSel = (i: number | null, r?: Rect | null, size?: { width: number; height: number }): DeliverableSelector | null => {
    if (i === null) return null;
    if (r && size && size.width > 0 && size.height > 0) {
      const x = Math.max(0, Math.min(1, r[0] / size.width));
      const y = Math.max(0, Math.min(1, r[1] / size.height));
      return { kind: "page", page_index: i, rect: { x, y, w: Math.max(0, Math.min(1 - x, rectWidth(r) / size.width)), h: Math.max(0, Math.min(1 - y, rectHeight(r) / size.height)) } };
    }
    return { kind: "page", page_index: i };
  };
  for (const p of d.pages) {
    if (p.status === "added") out.push({ selector: pageSel(p.after), where: `Page ${(p.after ?? 0) + 1}`, how: "added" });
    else if (p.status === "removed") out.push({ selector: null, where: `Page ${(p.before ?? 0) + 1} of the older revision`, how: "removed" });
  }
  for (const c of d.changes) {
    if (c.kind === "page") continue;
    const page = c.page_after ?? c.page_before;
    const where = page === null ? "Whole file" : `Page ${page + 1}`;
    const words = c.kind === "text" ? (c.after ? ` “${quote(c.after)}”` : c.before ? ` “${quote(c.before)}”` : "") : c.kind === "form" ? " form field" : " mark";
    const how = c.change === "insert" ? "added" : c.change === "delete" ? "removed" : c.change === "move" ? "moved" : !c.before && c.after ? "added" : c.before && !c.after ? "removed" : "changed";
    out.push({ selector: pageSel(c.page_after), where: `${where}${words}`, how });
  }
  if (out.length === 0) {
    for (const p of d.pages) if (p.status === "changed") out.push({ selector: pageSel(p.after), where: `Page ${(p.after ?? 0) + 1}`, how: "changed" });
  }
  return out;
}
