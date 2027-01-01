// The shapes `pill-office-wasm` speaks (the `crates/office` engine's JSON): the typed operations every built-in editor
// stages (`OfficePatch`), what an inspection says of a document, its capability map, a refusal and a change set. Only
// the fields the editors read are spelled out; the rest pass through untouched.

export type OfficeKind = "xlsx" | "docx" | "pptx" | "unknown";

export type CellValue = { type: "empty" } | { type: "number"; value: number } | { type: "text"; value: string } | { type: "bool"; value: boolean } | { type: "error"; value: string };

export type SheetSelector = { index: number } | { name: string } | { id: number };

/** A formula cell's recalculated result, written as its cached value (`xlsx_set_formula_caches`). */
export interface FormulaCacheEntry {
  sheet: SheetSelector;
  cell: string;
  value: CellValue;
}
export type ShapeSelector = { id: number } | { index: number };

export type HorizontalAlignment = "general" | "left" | "center" | "right" | "justify";

export type VerticalAlignment = "top" | "center" | "bottom";

/** A paragraph's alignment (`crates/office` `Alignment`): a document paragraph's, and every paragraph of a shape's. */
export type ParagraphAlignment = "left" | "center" | "right" | "justify";

/**
 * Cell borders to set (`CellBorderStyle`): `top`, `bottom`, `left`, `right` pick the edges (all four when none is
 * given); `true` draws one in `style` (`thin` by default) and `color` (`RRGGBB`, black by default), `false` clears it.
 */
export interface CellBorderStyle {
  top?: boolean;
  bottom?: boolean;
  left?: boolean;
  right?: boolean;
  style?: "thin" | "medium" | "dashed" | "none";
  color?: string;
}

export interface CellStyle {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  font_color?: string;
  fill_color?: string;
  horizontal?: HorizontalAlignment;
  vertical?: VerticalAlignment;
  wrap_text?: boolean;
  number_format?: string;
  /** The font's name (`"Arial"`). */
  font_family?: string;
  /** In points, 1 to 409. */
  font_size?: number;
  border?: CellBorderStyle;
}

export interface RunFormat {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  color?: string;
  size_pt?: number;
  /** The font's name (`"Georgia"`). */
  font_family?: string;
  /** An Office highlight name (`yellow`, `lightGray`, …), `RRGGBB`, or `"none"`. */
  highlight_color?: string;
}

/**
 * A shape's look, as `pptx_set_shape_style` takes it: `fill` and `line_color` are `RRGGBB` (no `#`) or `"none"`,
 * `line_width` whole EMUs (12,700 a point, at most 20,116,800), `text` a run format applied to all its text. Never
 * empty, nor an empty `text` (the engine refuses both).
 */
export interface ShapeStyle {
  fill?: string;
  line_color?: string;
  line_width?: number;
  text?: RunFormat;
  /** The text's Latin font (`<a:latin typeface>`), every run of the shape. */
  font_family?: string;
  /** Every paragraph's alignment (written `algn="l|ctr|r|just"`). */
  alignment?: ParagraphAlignment;
}

/** The preset geometries `pptx_add_shape` draws (`ShapePreset`; read back as DrawingML's own `rect`, `roundRect`, …). */
export type ShapePreset = "rect" | "round_rect" | "ellipse" | "line" | "right_arrow";

/** Where `pptx_reorder_shape` moves a shape in its slide's stack: the top or bottom of it, or one step up or down. */
export type ZOrder = "front" | "back" | "forward" | "backward";

/** What an `expect_hash` precondition is taken over (`crates/office` `Target`, `kind` tagged). */
export type HashTarget =
  | { kind: "part"; part: string }
  | { kind: "sheet"; sheet: SheetSelector }
  | { kind: "cell"; sheet: SheetSelector; cell: string }
  | { kind: "block"; block_index: number }
  | { kind: "table_cell"; block_index: number; row: number; col: number }
  | { kind: "slide"; slide_index: number }
  | { kind: "shape"; slide_index: number; shape: ShapeSelector };

/** A cell's value and/or formula a write expects to find first. */
export interface CellExpectation {
  value?: CellValue;
  formula?: string;
}

/**
 * One typed surgical edit, as `crates/office` reads it (`OfficePatch`, `op` tagged, unknown fields refused): every
 * operation the engine's capability map lists, one for one.
 */
export type OfficePatch =
  | { op: "expect_hash"; target: HashTarget; hash: string }
  | { op: "xlsx_set_cell"; sheet: SheetSelector; cell: string; value?: CellValue; formula?: string; expect?: CellExpectation }
  | { op: "docx_replace_paragraph"; block_index: number; para_id?: string; expect_text: string; new_text: string; track_changes?: boolean; author?: string; date?: string }
  | { op: "pptx_replace_text"; slide_index: number; shape_index: number; expect_text: string; new_text: string }
  | { op: "pptx_replace_text_range"; slide_index: number; slide_id?: number; shape: ShapeSelector; paragraph_index: number; /** The later paragraph `end` is in; a newline in the texts is a paragraph's end. */ end_paragraph_index?: number; start: number; end: number; expect_text: string; new_text: string; expected_hash?: string }
  | { op: "xlsx_set_cell_value"; sheet: SheetSelector; cell: string; value: CellValue; expected_hash?: string }
  | { op: "xlsx_set_cell_formula"; sheet: SheetSelector; cell: string; formula: string; expected_hash?: string }
  | { op: "xlsx_clear_cell"; sheet: SheetSelector; cell: string }
  | { op: "xlsx_set_cell_style"; sheet: SheetSelector; range: string; style: CellStyle; expected_hash?: string }
  | { op: "xlsx_set_number_format"; sheet: SheetSelector; range: string; format_code: string; expected_hash?: string }
  | { op: "xlsx_add_sheet"; name: string; position?: number }
  | { op: "xlsx_rename_sheet"; sheet: SheetSelector; new_name: string }
  | { op: "xlsx_insert_rows" | "xlsx_delete_rows"; sheet: SheetSelector; row: number; count: number }
  | { op: "xlsx_insert_cols" | "xlsx_delete_cols"; sheet: SheetSelector; col: string; count: number }
  | { op: "xlsx_set_formula_caches"; entries: FormulaCacheEntry[] }
  | { op: "xlsx_merge_cells" | "xlsx_unmerge_cells"; sheet: SheetSelector; range: string; expected_hash?: string }
  | { op: "xlsx_set_col_width"; sheet: SheetSelector; col: string; width: number; expected_hash?: string }
  | { op: "xlsx_set_row_height"; sheet: SheetSelector; row: number; height: number; expected_hash?: string }
  | { op: "xlsx_set_freeze_panes"; sheet: SheetSelector; rows: number; cols: number; expected_hash?: string }
  | { op: "xlsx_delete_sheet"; sheet: SheetSelector; expected_hash?: string }
  | { op: "docx_replace_paragraph_text"; block_index: number; expect_text?: string; new_text: string; expected_hash?: string }
  | { op: "docx_replace_text_range"; block_index: number; start: number; end: number; expect_text: string; new_text: string; expected_hash?: string; track_changes?: boolean; author?: string; date?: string }
  | { op: "docx_set_run_format"; block_index: number; start?: number; end?: number; expect_text?: string; format: RunFormat; expected_hash?: string }
  | { op: "docx_set_paragraph_style"; block_index: number; style_id?: string; alignment?: ParagraphAlignment; bidi?: boolean; numbering?: { num_id: number; level?: number }; line_spacing?: number; indent_left_pt?: number; expected_hash?: string }
  | { op: "docx_insert_paragraph_after"; block_index?: number; text: string; style_id?: string; bidi?: boolean; expected_hash?: string; track_changes?: boolean; author?: string; date?: string }
  | { op: "docx_delete_paragraph"; block_index: number; expect_text?: string; expected_hash?: string; track_changes?: boolean; author?: string; date?: string }
  | { op: "docx_set_table_cell_text"; block_index: number; row: number; col: number; expect_text?: string; new_text: string; expected_hash?: string; track_changes?: boolean; author?: string; date?: string }
  | { op: "docx_insert_table"; after_block?: number; rows: number; cols: number; headers?: string[]; expected_hash?: string }
  | { op: "docx_insert_table_row"; block_index: number; at_row: number; expected_hash?: string }
  | { op: "docx_delete_table_row"; block_index: number; row: number; expected_hash?: string }
  | { op: "docx_insert_table_col"; block_index: number; at_col: number; expected_hash?: string }
  | { op: "docx_delete_table_col"; block_index: number; col: number; expected_hash?: string }
  | { op: "docx_insert_horizontal_rule"; after_block?: number; expected_hash?: string }
  /** A PNG, JPEG or GIF (at most 10 MiB, 16384 px a side) in a paragraph of its own after `after_block` (the start when left out): both sizes exact, one keeps its proportions, neither fits it to the text width. */
  | { op: "docx_insert_image"; after_block?: number; data_base64: string; width_emu?: number; height_emu?: number; name?: string; alt_text?: string; expected_hash?: string }
  /** Picture `image_index` (the first when left out) of a paragraph: both sizes exact, one keeps its proportions; `alt_text: ""` clears it. `expect_part` is the media part it must show (`word/media/image1.png`). */
  | { op: "docx_update_image"; block_index: number; image_index?: number; width_emu?: number; height_emu?: number; alt_text?: string; expect_part?: string; para_id?: string; expected_hash?: string }
  /** That picture, and its paragraph with it when it holds nothing else and may be deleted. */
  | { op: "docx_delete_image"; block_index: number; image_index?: number; expect_part?: string; para_id?: string; expected_hash?: string }
  | { op: "docx_replace_table_cell_text_range"; block_index: number; row: number; col: number; para_index: number; start: number; end: number; expect_text: string; new_text: string; expected_hash?: string; track_changes?: boolean; author?: string; date?: string }
  | { op: "docx_set_hyperlink"; block_index: number; para_id?: string; start: number; end: number; expect_text: string; url: string; expected_hash?: string }
  | { op: "docx_remove_hyperlink"; block_index: number; para_id?: string; start: number; end: number; expect_text?: string; expected_hash?: string }
  /** The body's changes `revision_ids` names, or an `author`'s or `all` (headers, footers and notes too). */
  | { op: "docx_accept_revisions" | "docx_reject_revisions"; revision_ids?: string[]; author?: string; all?: boolean }
  | { op: "docx_set_track_revisions"; enabled: boolean }
  /** On characters `start..end` (code points) of a paragraph, or all of it; in a table, of cell `row`/`col`'s paragraph `para_index` (the first when left out). */
  | { op: "docx_add_comment"; block_index: number; para_id?: string; row?: number; col?: number; para_index?: number; start?: number; end?: number; expect_text?: string; author: string; initials?: string; date?: string; text: string }
  | { op: "docx_reply_comment"; parent_comment_id: string; author: string; initials?: string; date?: string; text: string }
  | { op: "docx_resolve_comment"; comment_id: string; resolved: boolean }
  /** `cascade` deletes its replies too; without it, a comment with replies is refused. */
  | { op: "docx_delete_comment"; comment_id: string; cascade?: boolean }
  | { op: "pptx_replace_shape_text"; slide_index: number; slide_id?: number; shape: ShapeSelector; expect_text?: string; new_text: string; expected_hash?: string }
  | { op: "pptx_set_shape_transform"; slide_index: number; slide_id?: number; shape: ShapeSelector; x?: number; y?: number; cx?: number; cy?: number; rot?: number; expected_hash?: string }
  | { op: "pptx_set_shape_style"; slide_index: number; slide_id?: number; shape: ShapeSelector; style: ShapeStyle; expected_hash?: string }
  | { op: "pptx_set_speaker_notes"; slide_index: number; expect_text?: string; new_text: string }
  | { op: "pptx_add_text_box"; slide_index: number; slide_id?: number; x: number; y: number; cx: number; cy: number; text: string; rtl?: boolean }
  /** A PNG, JPEG or GIF on top of a slide's stack at `x`/`y` EMU: `cx` and `cy` exact, one keeps its proportions, neither fits it to 7.5 × 5 in. */
  | { op: "pptx_insert_image"; slide_index: number; slide_id?: number; data_base64: string; x: number; y: number; cx?: number; cy?: number; name?: string; alt_text?: string; expected_hash?: string }
  | { op: "pptx_delete_shape"; slide_index: number; slide_id?: number; shape: ShapeSelector; expected_hash?: string }
  | { op: "pptx_duplicate_slide"; slide_index: number; slide_id?: number; position?: number }
  /** An empty slide at `position` (0-based; the end when left out) on the deck's blank layout; later ops of the batch address it there. `expected_hash` is the presentation part's. */
  | { op: "pptx_add_slide"; position?: number; expected_hash?: string }
  | { op: "pptx_delete_slide"; slide_index: number; slide_id?: number }
  | { op: "pptx_reorder_slides"; slide_ids: number[] }
  | {
      op: "pptx_add_shape";
      slide_index: number;
      slide_id?: number;
      preset: ShapePreset;
      x: number;
      y: number;
      cx: number;
      cy: number;
      /** `RRGGBB` or `"none"`; left out, the theme's (a `line` takes none). */
      fill?: string;
      outline_color?: string;
      outline_width_pt?: number;
      /** A `line` takes no text. */
      text?: string;
      name?: string;
      expected_hash?: string;
    }
  | { op: "pptx_reorder_shape"; slide_index: number; slide_id?: number; shape: ShapeSelector; order: ZOrder; expected_hash?: string }
  /** A copy on top of the slide's stack with a fresh id, `dx_emu`/`dy_emu` (190,500 each way by default) from it. */
  | { op: "pptx_duplicate_shape"; slide_index: number; slide_id?: number; shape: ShapeSelector; dx_emu?: number; dy_emu?: number; expected_hash?: string }
  /** `RRGGBB`, or `"none"`: the slide follows its layout and master again. */
  | { op: "pptx_set_slide_background"; slide_index: number; slide_id?: number; color: string; expected_hash?: string };

export interface OperationBatch {
  base_hash?: string;
  ops: OfficePatch[];
}

export type RefusalCode = "stale_hash" | "precondition_failed" | "target_not_found" | "unsupported" | "invalid" | "protected" | "kind_mismatch" | "preservation_failed" | "unreadable" | "write_failed" | "limit_exceeded";

/** Why the engine refused: nothing was changed. */
export interface RefusalShape {
  code: RefusalCode;
  op_index?: number | null;
  op?: string | null;
  message: string;
}

export type CapabilityLevel = "editable" | "preview_only" | "unsupported";

export interface Capability {
  feature: string;
  level: CapabilityLevel;
  count: number;
  reason?: string | null;
  parts: string[];
  /** Where it is: `sheet:Sales`, `block:3`, `slide:0/shape:4`. */
  targets: string[];
}

export interface CapabilityMap {
  kind: OfficeKind;
  level: CapabilityLevel;
  reason?: string | null;
  operations: string[];
  features: Capability[];
}

export interface SheetSummary {
  sheet_id: number;
  name: string;
  index: number;
  kind: "worksheet" | "chartsheet" | "dialogsheet" | "macrosheet" | (string & {});
  state: "visible" | "hidden" | "very_hidden" | (string & {});
  row_count: number;
  col_count: number;
  merged_ranges: string[];
  /** The range spanned by cells holding a value or formula (`A1:D20`). */
  used_range?: string | null;
  formula_count?: number;
  freeze_panes?: FreezePanes | null;
  /** Columns with a width of their own (1,000 at most). */
  col_widths?: ColumnWidth[];
  /** Rows with a custom height (1,000 at most). */
  row_heights?: RowHeight[];
}

/** Frozen rows and columns. */
export interface FreezePanes {
  rows: number;
  cols: number;
}

/** A span of columns (1-based, inclusive) with a width of its own, in characters of the default font. */
export interface ColumnWidth {
  min: number;
  max: number;
  width: number;
  hidden?: boolean;
}

/** A row (1-based) with a height of its own, in points. */
export interface RowHeight {
  row: number;
  height: number;
}

/** One drawn border edge: its line style (`thin`, `medium`, `dashed`, …) and `RRGGBB` colour when it has one. */
export interface BorderEdge {
  style: string;
  color?: string;
}

export interface CellBorders {
  top?: BorderEdge;
  bottom?: BorderEdge;
  left?: BorderEdge;
  right?: BorderEdge;
}

/** A cell style's look as the style sheet holds it (`RRGGBB` colours; theme and indexed ones left out). */
export interface CellFormat {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  font_family?: string;
  font_size?: number;
  font_color?: string;
  fill_color?: string;
  horizontal?: string;
  vertical?: string;
  wrap_text?: boolean;
  border?: CellBorders;
}

/** One cell as `read_range` returns it. */
export interface CellSnapshot {
  address: string;
  row: number;
  col: number;
  value: CellValue;
  formula?: string | null;
  shared_formula?: number | null;
  style_index?: number | null;
  number_format?: string | null;
}

/** A range's cells, row-major, and the look of each style they use by its `style_index` (one entry a style). */
export interface RangeSnapshot {
  sheet_id: number;
  sheet_name: string;
  range?: string | null;
  requested_range: string;
  cells: CellSnapshot[];
  styles?: Record<string, CellFormat>;
  truncated: boolean;
}

/**
 * A link over `start..end` (code points) of a paragraph's text (`crates/office` `LinkSpan`): to an address (`url`, as
 * the document holds it: its scheme is checked before it is followed) or to a bookmark (`anchor`), or both.
 */
export interface LinkSpan {
  start: number;
  end: number;
  url?: string;
  anchor?: string;
}

/**
 * A paragraph's own formatting as `crates/office` reads it from the bytes (`ParagraphFormat`): its alignment, line
 * spacing, left indent, whether it is drawn as a rule, its runs' own formats and its links, each by code point.
 */
export interface ParagraphFormat {
  alignment?: string;
  line_spacing?: number;
  indent_left_pt?: number;
  horizontal_rule?: boolean;
  runs?: { start: number; end: number; format: RunFormat }[];
  links?: LinkSpan[];
}

export type RevisionKind =
  | "insertion"
  | "deletion"
  | "move_from"
  | "move_to"
  | "run_format_change"
  | "paragraph_format_change"
  | "table_format_change"
  | "table_row_format_change"
  | "table_cell_format_change"
  | "section_format_change"
  | "table_grid_change"
  | "cell_insertion"
  | "cell_deletion"
  | "cell_merge"
  | "paragraph_mark_insertion"
  | "paragraph_mark_deletion"
  | "paragraph_mark_move_to"
  | "paragraph_mark_move_from";

/** One tracked change (`crates/office` `TrackedRevision`). */
export interface TrackedRevision {
  id: string;
  kind: RevisionKind;
  author?: string;
  date?: string;
  /** What was inserted, deleted or moved; empty for formatting, marks, rows and cells. */
  text: string;
  location: {
    block_index?: number;
    para_id?: string;
    row?: number;
    col?: number;
    para_index?: number;
    /** Code points of the paragraph's current text before it. */
    char_offset?: number;
    /** A header, footer or notes part; left out for the body. */
    part?: string;
  };
  move_name?: string;
}

export interface TrackedChanges {
  insertions_count: number;
  deletions_count: number;
  moves_count: number;
  formatting_changes_count: number;
  authors: string[];
  track_revisions_enabled?: boolean;
  /** At most 2,000 (`revisions_truncated`); the counts cover all. */
  revisions?: TrackedRevision[];
  revisions_truncated?: boolean;
}

/** One margin comment (`crates/office` `Comment`). */
export interface DocComment {
  id: string;
  author?: string | null;
  initials?: string | null;
  date?: string | null;
  text: string;
  para_id?: string;
  /** The comment it replies to. */
  parent_id?: string;
  resolved?: boolean;
  /** Code points `start..end` of a paragraph's current text; `end` is in block `end_block_index`'s when given. */
  anchor?: { block_index: number; para_id?: string; row?: number; col?: number; para_index?: number; start: number; end: number; end_block_index?: number; quoted_text: string };
}

export interface DocBlock {
  block_index: number;
  kind: "paragraph" | "table" | (string & {});
  para_id?: string | null;
  style_id?: string | null;
  text: string;
}

export interface DocTable {
  block_index: number;
  rows: number;
  cols: number;
  /** The first 5 rows × 6 columns, each cell cut to 80 characters. */
  preview: string[][];
  /**
   * Every row and column, each cell's whole text (paragraphs joined by
   * `\n`: a cell's `expect_text`). Given by the editor's (WASM) inspection,
   * not an agent's; bounded at 500 rows × 50 columns × 8192 characters.
   *
   * - A cell not in `cut_cells` is whole: edit it by its exact text as `expect_text`.
   * - A cell in `cut_cells` shows only a prefix: it is READ-ONLY. Never write it back by
   *   `expected_hash` (that replaces the whole cell and drops the tail never shown); its cut
   *   text as `expect_text` is refused.
   * - Rows are indexed by cell (`w:tc`), as the op's `col` counts: merged (`gridSpan`) rows are
   *   shorter, so render ragged. Cells holding a nested table or content control, vertical-merge
   *   continuations, and tables whose rows sit in content controls show their direct text, and
   *   the op may refuse to edit them.
   */
  cells?: string[][];
  /** `cells` was cut to those bounds: rows, columns or a cell's text are missing. */
  cells_truncated?: boolean;
  /** Each `[row, col]` of `cells` whose text was cut at 8192 characters: read-only. */
  cut_cells?: [number, number][];
}

export interface ShapeSummary {
  shape_index: number;
  shape_id?: number | null;
  name?: string | null;
  kind: "shape" | "group" | "picture" | "graphic_frame" | "connector" | "other";
  placeholder?: string | null;
  bounds?: { x: number; y: number; cx: number; cy: number } | null;
  has_text_frame: boolean;
  text: string;
  /** Its preset geometry as DrawingML names it (`rect`, `roundRect`, `ellipse`, `line`, `rightArrow`, …). */
  preset?: string | null;
  /** Its own fill: `RRGGBB`, or `none`; left out when it takes its theme's or its layout's. */
  fill?: string | null;
  /** Its own outline's colour (`<a:ln>`): `RRGGBB`, or `none`. */
  line_color?: string | null;
  /** Its own outline's width, in EMUs (`<a:ln w>`). */
  line_width_emu?: number | null;
  // Its text's style, read from its own text body: a value when every paragraph (alignment) or every run (the rest)
  // says the same one, else its list style's first level; left out when mixed or unset (a theme font or colour too).
  /** DrawingML's `<a:pPr algn>`: `l`, `ctr`, `r`, `just` (or another). */
  alignment?: string | null;
  /** The Latin font's name (`<a:latin typeface>`). */
  font_family?: string | null;
  /** Points (`sz` / 100). */
  font_size_pt?: number | null;
  /** `RRGGBB` (a solid RGB fill of its own). */
  font_color?: string | null;
  bold?: boolean | null;
  italic?: boolean | null;
  /** Any underline. */
  underline?: boolean | null;
  /** Its own text's fields (`<a:fld>`: slide number, date, …), in order; left out when it has none. */
  field_spans?: FieldSpan[];
}

/**
 * A field in a shape's text (`crates/office` `FieldSpan`): paragraph `paragraph_index`, characters `start..end` as
 * `pptx_replace_text_range` counts them (Unicode code points, a line break one; `start === end` for an empty field).
 * A range edit reaching into one is refused; one beside it is not.
 */
export interface FieldSpan {
  paragraph_index: number;
  start: number;
  end: number;
  /** `slidenum`, `datetime1`, … when the field says. */
  field_type?: string;
}

export interface SlideSummary {
  slide_id: number;
  slide_index: number;
  hidden: boolean;
  title?: string | null;
  shapes: ShapeSummary[];
  notes?: string | null;
  /** The slide's own solid background (`RRGGBB`), when it has one. */
  background?: string | null;
}

export interface DocumentInspection {
  kind: OfficeKind;
  base_hash: string;
  audit: { kind: OfficeKind; is_encrypted?: boolean; has_digital_signatures?: boolean; has_macros?: boolean; [k: string]: unknown };
  capabilities: CapabilityMap;
  workbook?: { sheets: SheetSummary[]; full_calc_on_load?: boolean; total_formula_count?: number } | null;
  document?: { blocks: DocBlock[]; tables: DocTable[]; outline: { level: number; text: string; block_index: number }[]; comments?: DocComment[]; tracked_changes?: TrackedChanges } | null;
  deck?: { slide_width?: number | null; slide_height?: number | null; slides: SlideSummary[] } | null;
  targets: {
    sheets: { sheet_id: number; name: string; index: number; hash: string }[];
    blocks: { block_index: number; kind: string; hash: string; cells: string[][] }[];
    slides: { slide_index: number; slide_id: number; hash: string; shapes: { shape_index: number; shape_id?: number | null; hash: string }[] }[];
  };
}

/** One semantic change between two revisions (`crates/office` `OfficeChange`, `type` tagged). */
export type OfficeChange =
  | { type: "sheet_added" | "sheet_removed"; sheet_id: number; name: string }
  | { type: "sheet_renamed"; sheet_id: number; before: string; after: string }
  | { type: "cell_changed"; sheet_id: number; sheet_name: string; cell: string; before_value: CellValue; after_value: CellValue; before_formula?: string | null; after_formula?: string | null }
  | { type: "paragraph_changed"; block_index: number; before: string; after: string }
  | { type: "paragraph_added" | "paragraph_removed"; block_index: number; text: string }
  | { type: "table_changed"; block_index: number; before: string; after: string }
  | { type: "comment_added" | "comment_removed"; id: string; author?: string | null; text: string }
  | { type: "comment_updated"; id: string; author?: string | null; resolved: boolean }
  | { type: "tracked_changes_delta"; insertions_before: number; insertions_after: number; deletions_before: number; deletions_after: number }
  | { type: "slide_added" | "slide_removed"; slide_id: number; slide_index: number; title?: string | null }
  | { type: "slide_moved"; slide_id: number; before_index: number; after_index: number }
  | { type: "slide_text_changed"; slide_id: number; slide_index: number; shape_index: number; shape_name?: string | null; before: string; after: string }
  | { type: "speaker_notes_changed"; slide_id: number; slide_index: number; before?: string | null; after?: string | null }
  | { type: string; [k: string]: unknown };

export interface OfficeChangeSet {
  kind: OfficeKind;
  summary: string;
  changes: OfficeChange[];
  total_changes: number;
  truncated: boolean;
  /** Raw package parts that differ, by name (`crates/office` `PartChanges`): what "N parts differ" counts. */
  parts?: { added?: string[]; removed?: string[]; modified?: string[] };
  [k: string]: unknown;
}

export interface OperationOutcome {
  bytes: Uint8Array;
  base_hash: string;
  result_hash: string;
  modified_parts: string[];
  added_parts: string[];
  removed_parts: string[];
  untouched_verified: number;
  recalc_on_load: boolean;
  changes: OfficeChangeSet;
}

/** The OOXML kinds the built-in editors open and write. */
export const EDITABLE_EXTENSIONS: Readonly<Record<string, Exclude<OfficeKind, "unknown">>> = {
  xlsx: "xlsx",
  xlsm: "xlsx",
  xltx: "xlsx",
  xltm: "xlsx",
  docx: "docx",
  docm: "docx",
  dotx: "docx",
  dotm: "docx",
  pptx: "pptx",
  pptm: "pptx",
  potx: "pptx",
  potm: "pptx",
  ppsx: "pptx",
  ppsm: "pptx",
};

/** The OOXML MIME types, by the kind each writes (templates and macro-enabled files too). */
const EDITABLE_MIME_TYPES: Readonly<Record<string, Exclude<OfficeKind, "unknown">>> = {
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "xlsx",
  "application/vnd.openxmlformats-officedocument.spreadsheetml.template": "xlsx",
  "application/vnd.ms-excel.sheet.macroenabled.12": "xlsx",
  "application/vnd.ms-excel.template.macroenabled.12": "xlsx",
  "application/vnd.openxmlformats-officedocument.wordprocessingml.document": "docx",
  "application/vnd.openxmlformats-officedocument.wordprocessingml.template": "docx",
  "application/vnd.ms-word.document.macroenabled.12": "docx",
  "application/vnd.ms-word.template.macroenabled.12": "docx",
  "application/vnd.openxmlformats-officedocument.presentationml.presentation": "pptx",
  "application/vnd.openxmlformats-officedocument.presentationml.template": "pptx",
  "application/vnd.openxmlformats-officedocument.presentationml.slideshow": "pptx",
  "application/vnd.ms-powerpoint.presentation.macroenabled.12": "pptx",
  "application/vnd.ms-powerpoint.template.macroenabled.12": "pptx",
  "application/vnd.ms-powerpoint.slideshow.macroenabled.12": "pptx",
};

/**
 * The OOXML kind a file writes, or null (legacy Office, OpenDocument, CSV: never the Office adapter's). Its extension
 * decides when it has one; with none (a title written for people), its MIME type does.
 */
export function ooxmlKindOf(ext: string, mediaType?: string | null): Exclude<OfficeKind, "unknown"> | null {
  const e = ext.toLowerCase();
  if (e) return Object.hasOwn(EDITABLE_EXTENSIONS, e) ? EDITABLE_EXTENSIONS[e]! : null;
  const m = (mediaType ?? "").split(";")[0]!.trim().toLowerCase();
  return Object.hasOwn(EDITABLE_MIME_TYPES, m) ? EDITABLE_MIME_TYPES[m]! : null;
}
