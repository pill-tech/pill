// The JSON boundary of `pill-pdf-wasm` (`pill/crates/pdf-wasm/CONTRACT.md`), as the editor reads and writes it.
// Coordinates are page space: points from the displayed page's top-left (crop box and `/Rotate` applied), y down,
// which is pdf.js's viewport at scale 1. Pages are 0-based. Colours are RGB in 0..1.

export type Rect = [number, number, number, number];
export type Point = [number, number];
export type Rgb = [number, number, number];

export interface PdfPageInfo {
  index: number;
  width: number;
  height: number;
  rotation: number;
}

export interface PdfFieldWidget {
  page: number;
  rect: Rect;
  on_state?: string | null;
}

export type PdfFieldType = "text" | "checkbox" | "radio" | "combo" | "list" | "button" | "signature" | "unknown";

export interface PdfFormField {
  name: string;
  type: PdfFieldType;
  value?: string | string[] | null;
  options?: string[];
  choices?: { export: string; display: string }[];
  read_only?: boolean;
  multiline?: boolean;
  /** Every character of its value counts toward `max_len`, seen or not. */
  password?: boolean;
  max_len?: number | null;
  widgets: PdfFieldWidget[];
}

export interface PdfAnnotation {
  id: string;
  page: number;
  subtype: string;
  rect: Rect;
  contents?: string | null;
  author?: string | null;
  editable: boolean;
}

export type PdfReadOnlyCode = "encrypted" | "signed" | "too_large" | "unreadable";

export interface PdfCapabilities {
  level: "editable" | "readonly";
  code?: PdfReadOnlyCode;
  reason?: string;
}

export interface PdfInspection {
  engine_version: string;
  page_count: number;
  pages: PdfPageInfo[];
  form_fields: PdfFormField[];
  annotations: PdfAnnotation[];
  encrypted: boolean;
  signed: boolean;
  capabilities: PdfCapabilities;
}

export type SignatureInk = { kind: "strokes"; strokes: Point[][]; pad: [number, number]; width?: number } | { kind: "image"; png_base64: string };

/** One staged edit, tagged by `op` (`CONTRACT.md`'s table). */
export type PdfOp =
  | { op: "highlight" | "underline" | "strike"; page: number; rects: Rect[]; color?: Rgb; opacity?: number; contents?: string }
  | { op: "note"; page: number; at: Point; contents: string; color?: Rgb }
  | { op: "ink"; page: number; strokes: Point[][]; color?: Rgb; width?: number; opacity?: number }
  | { op: "rect"; page: number; rect: Rect; color?: Rgb; width?: number; fill?: Rgb }
  | { op: "arrow"; page: number; from: Point; to: Point; color?: Rgb; width?: number }
  | { op: "text_box"; page: number; rect: Rect; text: string; size?: number; color?: Rgb; align?: 0 | 1 | 2 }
  | { op: "stamp"; page: number; center: Point; width: number; text: string; color?: Rgb; angle?: number }
  | { op: "signature"; page: number; rect: Rect; ink: SignatureInk; color?: Rgb }
  | { op: "set_field"; name: string; value: string | boolean | string[] }
  | { op: "move_annot"; page: number; id: string; rect: Rect }
  | { op: "edit_note"; page: number; id: string; contents: string }
  | { op: "delete_annots"; items: { page: number; id: string }[] }
  | { op: "rotate"; pages: number[]; degrees: number }
  | { op: "crop"; page: number; rect: Rect }
  | { op: "uncrop"; pages: number[] }
  | { op: "insert_blank"; at: number; count?: number; size?: [number, number] }
  | { op: "set_pages"; order: number[] }
  | { op: "redact"; areas: { page: number; rects: Rect[] }[]; fill?: Rgb };

export type PdfOpName = PdfOp["op"];

export interface PdfApplied {
  bytes: Uint8Array;
  mode: "incremental" | "rewrite" | "unchanged";
  reason?: string;
  page_count: number;
  applied: number;
  removes_data?: string[];
}

export type PdfPageStatus = "same" | "changed" | "added" | "removed";

export interface PdfDiff {
  pages_before: number;
  pages_after: number;
  pages: { before: number | null; after: number | null; status: PdfPageStatus }[];
  changes: {
    kind: "text" | "annotation" | "form" | "page";
    change?: "insert" | "delete" | "change" | "move";
    label?: string | null;
    page_before: number | null;
    page_after: number | null;
    before?: string | null;
    after?: string | null;
    rect_before?: Rect | null;
    rect_after?: Rect | null;
  }[];
  summary: { changed_pages: number; added_pages: number; removed_pages: number; changes: number };
}

export type PdfRefusalCode = "too_large" | "readonly" | "invalid" | "unreadable" | "op_failed" | "engine_bug";

export interface PdfRefusalShape {
  code: PdfRefusalCode;
  op_index?: number | null;
  message: string;
}

/**
 * Ops that change which pages there are, their order, turn or crop: after one, the file's own marks and fields no longer
 * sit where the inspection put them, so they aren't drawn or moved here until a save.
 */
export const PAGE_STRUCTURE_OPS: ReadonlySet<PdfOpName> = new Set(["insert_blank", "set_pages", "rotate", "crop", "uncrop"]);

/** Ops held back from the live view and applied only when saving (true removal is final). */
export const SAVE_ONLY_OPS: ReadonlySet<PdfOpName> = new Set(["redact"]);

/**
 * A staged op as the editor keeps it. `oid` names the object an op makes across undo steps: a later op with the same
 * `oid` stands in its place (a move, a resize, new words, a new colour) and `drop` takes it away, so one placed mark
 * stays one live, movable object however often it is changed. The engine never sees `oid` or `drop`
 * (`pdfObjects.ts`'s `resolveOps` and `engineOps`).
 */
export type PdfLiveOp = PdfOp & { oid?: string };
export type PdfStagedOp = PdfLiveOp | { op: "drop"; oid: string };

/** Ops that make one mark the editor draws itself and keeps selectable, movable and editable until Save. */
export const LIVE_OBJECT_OPS: ReadonlySet<PdfOpName> = new Set(["highlight", "underline", "strike", "note", "ink", "rect", "arrow", "text_box", "stamp", "signature", "redact"]);
