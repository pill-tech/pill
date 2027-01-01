//! Precondition-checked, non-destructive OOXML patching.
//!
//! [`apply_patches`] applies a batch of typed [`OfficePatch`]es atomically:
//! every precondition is checked against the current content first, and any
//! failure returns an error with no output at all. On success:
//!
//! - every ZIP entry the batch did not touch is copied raw, byte for byte
//!   (its compressed bytes, CRC and metadata), so charts, drawings, styles,
//!   themes, pivot caches, media and custom XML are never re-encoded;
//! - each touched XML part is changed by splicing exact byte spans: unknown
//!   attributes, namespaces, comments and sibling elements stay as written;
//! - spreadsheet strings are written inline (`t="inlineStr"`), so the shared
//!   string table and every other cell's index into it are left alone;
//! - a formula change (or a value change in a workbook with formulas) sets
//!   `fullCalcOnLoad="1"` so Excel and Collabora recalculate on open, and a
//!   removed formula is dropped from the calculation chain;
//! - the result is checked by [`verify_preservation`] before it is returned.
//!
//! Encrypted and digitally signed packages are refused.
//!
//! Beyond the original cell, paragraph and shape-text patches, the same
//! [`OfficePatch`] carries every surgical operation Pill Office's editors and
//! agents emit (see the `xlsx_*`, `docx_*` and `pptx_*` variants and the
//! submodules of this one). Each takes an optional `expected_hash` over its
//! target ([`Target`]); structural operations (inserting or deleting rows,
//! paragraphs, shapes or slides) keep the collateral checks exact by mapping
//! every result block, slide, shape and cell back to its origin.

mod docx_comment_ops;
mod docx_ops;
mod docx_table_ops;
mod docx_track_ops;
mod image_ops;
mod pptx_ops;
mod pptx_shape_ops;
mod pptx_text_ops;
pub(crate) mod util;
mod xlsx_ops;
mod xlsx_sheet_ops;

pub use xlsx_ops::MAX_CACHE_ENTRIES;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Write};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use docx_comment_ops::{Place, Said};
use docx_track_ops::{Chosen, Tracking};
use util::{clipped, clipped_pair, quoted_pair, Quoted};

use crate::a1::{CellRef, RangeRef};
use crate::docx;
use crate::formula::rename_sheet_refs;
use crate::package::{relative_target, rels_part_name, OfficeKind, OfficePackage, PackageLimits};
use crate::pptx;
use crate::shift::Shift;
use crate::xlsx::{self, is_formula_error, CellValue, SheetKind, SheetSelector};
use crate::xml::{self, escape_attr, escape_text, is_xml_safe, Document, Element, Splice};
use crate::OfficeError;

/// What a cell must hold for a patch to apply. `formula: Some("")` asserts
/// the cell has no formula.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellExpectation {
    #[serde(default)]
    pub value: Option<CellValue>,
    #[serde(default)]
    pub formula: Option<String>,
}

/// One recalculated formula result for `xlsx_set_formula_caches`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormulaCacheEntry {
    pub sheet: SheetSelector,
    pub cell: String,
    pub value: CellValue,
}

/// One typed edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// Unknown fields are refused: a misspelled precondition (`expected_hsh`)
// must never let a write go ahead blind.
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum OfficePatch {
    /// Set a cell's value and/or formula. A formula without a value leaves
    /// no cached result (the workbook is marked to recalculate on open).
    XlsxSetCell {
        sheet: SheetSelector,
        cell: String,
        #[serde(default)]
        value: Option<CellValue>,
        #[serde(default)]
        formula: Option<String>,
        #[serde(default)]
        expect: Option<CellExpectation>,
    },
    /// Remove a cell's value and formula (its formatting stays).
    XlsxClearCell {
        sheet: SheetSelector,
        cell: String,
        #[serde(default)]
        expect: Option<CellExpectation>,
    },
    /// Rename a sheet, rewriting formulas, defined names, chart series,
    /// hyperlinks and pivot sources that refer to it.
    XlsxRenameSheet {
        sheet: SheetSelector,
        new_name: String,
    },
    /// Replace a paragraph's text, keeping its paragraph properties, the
    /// first run's formatting, bookmarks and comment anchors.
    ///
    /// Here and in the other text edits below, `track_changes: true` writes
    /// the edit as tracked changes by `author` (`Pill` when left out) at
    /// `date` (`2026-01-31T09:30:00Z`; left out, they carry none): the text
    /// it replaces stays, struck, until it is accepted.
    DocxReplaceParagraph {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        expect_text: String,
        new_text: String,
        #[serde(default, skip_serializing_if = "xlsx::is_false")]
        track_changes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
    },
    /// Replace a shape's text (paragraphs split on `\n`), keeping the text
    /// body's properties and the first paragraph's and run's formatting.
    PptxReplaceText {
        slide_index: usize,
        shape_index: usize,
        expect_text: String,
        new_text: String,
    },
    /// Set a slide's speaker notes, creating the notes page if needed.
    PptxSetSpeakerNotes {
        slide_index: usize,
        #[serde(default)]
        expect_text: Option<String>,
        new_text: String,
    },

    // -- every format -------------------------------------------------------
    /// A precondition only: the target's hash ([`Target`]) must be `hash`.
    ExpectHash {
        target: Target,
        hash: String,
    },

    // -- xlsx ---------------------------------------------------------------
    /// Set a cell to a plain value (any formula is removed). Strings are
    /// written inline: the shared string table is never renumbered.
    XlsxSetCellValue {
        sheet: SheetSelector,
        cell: String,
        value: CellValue,
        #[serde(default)]
        expect: Option<CellExpectation>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Set a cell's formula. Without `cached_value` the stale cached result
    /// is dropped and the workbook recalculates on open; with it, that
    /// (verified) result is written as the cache.
    XlsxSetCellFormula {
        sheet: SheetSelector,
        cell: String,
        formula: String,
        #[serde(default)]
        cached_value: Option<CellValue>,
        #[serde(default)]
        expect: Option<CellExpectation>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Format the cells of a range. Styles are added, never changed in
    /// place: every untouched cell keeps its style index and look.
    XlsxSetCellStyle {
        sheet: SheetSelector,
        range: String,
        style: CellStyle,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Set the number format of a range's cells (added like a style).
    XlsxSetNumberFormat {
        sheet: SheetSelector,
        range: String,
        format_code: String,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Add an empty worksheet, at `position` (zero-based) or at the end.
    XlsxAddSheet {
        name: String,
        #[serde(default)]
        position: Option<usize>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert `count` empty rows before row `row` (one-based).
    XlsxInsertRows {
        sheet: SheetSelector,
        row: u32,
        count: u32,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Delete `count` rows from row `row` on.
    XlsxDeleteRows {
        sheet: SheetSelector,
        row: u32,
        count: u32,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert `count` empty columns before column `col` (`"C"`).
    XlsxInsertCols {
        sheet: SheetSelector,
        col: String,
        count: u32,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Delete `count` columns from column `col` on.
    XlsxDeleteCols {
        sheet: SheetSelector,
        col: String,
        count: u32,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Write recalculated formula results as the cached values (`<v>`) of
    /// existing formula cells, as a calculation engine computed them. Only
    /// the cell's `t` and `<v>` change: its `<f>`, style and every other
    /// byte stay, a cell already holding the value is left alone, and the
    /// workbook's `fullCalcOnLoad` flag is kept. A target that is missing or
    /// holds no formula refuses the batch.
    XlsxSetFormulaCaches {
        entries: Vec<FormulaCacheEntry>,
    },
    /// Merge a range (at least two cells). A range that overlaps merged
    /// cells already there, or a table, is refused. Every cell keeps its
    /// value: Excel shows the first one's.
    XlsxMergeCells {
        sheet: SheetSelector,
        range: String,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Unmerge every merged range that overlaps `range`; refused when none
    /// does.
    XlsxUnmergeCells {
        sheet: SheetSelector,
        range: String,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Set a column's width (`"C"`), in characters of the default font
    /// (Excel's unit), `0 < width <= 255`. A hidden column is shown, as
    /// resizing it does in Excel and Sheets.
    XlsxSetColWidth {
        sheet: SheetSelector,
        col: String,
        width: f64,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Set a row's height (one-based), in points, `0 < height <= 409`. A
    /// hidden row is shown.
    XlsxSetRowHeight {
        sheet: SheetSelector,
        row: u32,
        height: f64,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Freeze the top `rows` rows and the left `cols` columns; `0` and `0`
    /// unfreeze. A freeze scrolls the view back to `A1`.
    XlsxSetFreezePanes {
        sheet: SheetSelector,
        rows: u32,
        cols: u32,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Delete a sheet with the parts only it uses. Refused for the last
    /// (visible) sheet, and while formulas, names, charts or pivot tables
    /// elsewhere refer to it. `expected_hash` is the sheet part's.
    XlsxDeleteSheet {
        sheet: SheetSelector,
        #[serde(default)]
        expected_hash: Option<String>,
    },

    // -- docx ---------------------------------------------------------------
    /// Replace a paragraph's whole text (as `docx_replace_paragraph`, with a
    /// hash precondition instead of, or as well as, the text).
    DocxReplaceParagraphText {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        #[serde(default)]
        expect_text: Option<String>,
        new_text: String,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Replace the characters `start..end` (Unicode scalar values) of a
    /// paragraph's text, keeping every other run and its formatting. The new
    /// text takes the formatting of the run it starts in.
    DocxReplaceTextRange {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        start: usize,
        end: usize,
        expect_text: String,
        new_text: String,
        #[serde(default)]
        expected_hash: Option<String>,
        #[serde(default, skip_serializing_if = "xlsx::is_false")]
        track_changes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
    },
    /// Format the characters `start..end` of a paragraph (all of it when
    /// left out), splitting runs at the edges.
    DocxSetRunFormat {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
        #[serde(default)]
        expect_text: Option<String>,
        format: RunFormat,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Set a paragraph's style, alignment, direction or list.
    DocxSetParagraphStyle {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        #[serde(default)]
        style_id: Option<String>,
        #[serde(default)]
        alignment: Option<Alignment>,
        #[serde(default)]
        bidi: Option<bool>,
        #[serde(default)]
        numbering: Option<ListNumbering>,
        /// Line spacing as a multiple of single (`1.0`, `1.15`, `1.5`,
        /// `2.0`), `0.5` to `10`.
        #[serde(default)]
        line_spacing: Option<f64>,
        /// Left indent in points, `-1584` to `1584`.
        #[serde(default)]
        indent_left_pt: Option<f64>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert a paragraph after block `block_index`, or at the start of the
    /// document when it is left out. Right-to-left text (Arabic, Hebrew) is
    /// marked so unless `bidi` says otherwise.
    DocxInsertParagraphAfter {
        #[serde(default)]
        block_index: Option<usize>,
        text: String,
        #[serde(default)]
        style_id: Option<String>,
        #[serde(default)]
        bidi: Option<bool>,
        /// Hash of the block it goes after.
        #[serde(default)]
        expected_hash: Option<String>,
        #[serde(default, skip_serializing_if = "xlsx::is_false")]
        track_changes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
    },
    DocxDeleteParagraph {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        #[serde(default)]
        expect_text: Option<String>,
        #[serde(default)]
        expected_hash: Option<String>,
        #[serde(default, skip_serializing_if = "xlsx::is_false")]
        track_changes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
    },
    /// Replace one table cell's text (`\n` separates paragraphs), keeping
    /// the cell's and table's properties. `col` counts the row's cells.
    DocxSetTableCellText {
        block_index: usize,
        row: usize,
        col: usize,
        #[serde(default)]
        expect_text: Option<String>,
        new_text: String,
        #[serde(default)]
        expected_hash: Option<String>,
        #[serde(default, skip_serializing_if = "xlsx::is_false")]
        track_changes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
    },
    /// Insert an empty `rows` × `cols` table with single borders after
    /// block `after_block` (or at the start), its first row holding
    /// `headers` (bold, repeated on each page) when given. An empty
    /// paragraph keeps it apart from a neighboring table.
    DocxInsertTable {
        #[serde(default)]
        after_block: Option<usize>,
        rows: usize,
        cols: usize,
        #[serde(default)]
        headers: Option<Vec<String>>,
        /// Hash of the block it goes after.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert an empty row before row `at_row` (zero-based; the row count
    /// appends), shaped like its neighbor.
    DocxInsertTableRow {
        block_index: usize,
        at_row: usize,
        /// Hash of the table.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    DocxDeleteTableRow {
        block_index: usize,
        row: usize,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert an empty column before column `at_col` (the column count
    /// appends). Widths are scaled so the table keeps its width.
    DocxInsertTableCol {
        block_index: usize,
        at_col: usize,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    DocxDeleteTableCol {
        block_index: usize,
        col: usize,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert a horizontal rule (an empty paragraph with a bottom border)
    /// after block `after_block`, or at the start.
    DocxInsertHorizontalRule {
        #[serde(default)]
        after_block: Option<usize>,
        /// Hash of the block it goes after.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert a picture (a base64 PNG, JPEG or GIF of at most 10 MiB and
    /// 16384 px a side) in a paragraph of its own after block
    /// `after_block`, or at the start. Give both sizes in EMU for an exact
    /// size, one to keep the image's proportions, or neither for its size
    /// at 96 DPI fitted to the text width and 9 in.
    DocxInsertImage {
        #[serde(default)]
        after_block: Option<usize>,
        data_base64: String,
        #[serde(default)]
        width_emu: Option<i64>,
        #[serde(default)]
        height_emu: Option<i64>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        alt_text: Option<String>,
        /// Hash of the block it goes after.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Resize picture `image_index` of paragraph `block_index` and set its
    /// alt text (`""` clears it). Give both sizes in EMU for an exact size
    /// or one to keep its proportions. `image_index` counts the
    /// paragraph's drawings, in order, that are outside `mc:Fallback`, have
    /// a positive `wp:extent` and a `blip` embedding a part of the package,
    /// whatever its format (an EMF, WMF, TIFF or SVG one counts too, drawn
    /// by the editor or not). `expect_part`, when given, is the media part
    /// that picture must show (`word/media/image1.png`).
    DocxUpdateImage {
        block_index: usize,
        #[serde(default)]
        image_index: usize,
        #[serde(default)]
        width_emu: Option<i64>,
        #[serde(default)]
        height_emu: Option<i64>,
        #[serde(default)]
        alt_text: Option<String>,
        #[serde(default)]
        expect_part: Option<String>,
        #[serde(default)]
        para_id: Option<String>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Delete picture `image_index` of paragraph `block_index` (counted,
    /// and checked against `expect_part`, as `docx_update_image` does), and
    /// the paragraph with it when it holds nothing else and may be deleted.
    DocxDeleteImage {
        block_index: usize,
        #[serde(default)]
        image_index: usize,
        #[serde(default)]
        expect_part: Option<String>,
        #[serde(default)]
        para_id: Option<String>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Replace the characters `start..end` of paragraph `para_index` of one
    /// table cell (as `docx_replace_text_range` does for a body paragraph),
    /// keeping every other run's formatting, the cell's paragraphs and
    /// their properties, and bookmarks and comment anchors. `\n` becomes a
    /// line break. The hash is the cell's.
    DocxReplaceTableCellTextRange {
        block_index: usize,
        row: usize,
        col: usize,
        para_index: usize,
        start: usize,
        end: usize,
        expect_text: String,
        new_text: String,
        #[serde(default)]
        expected_hash: Option<String>,
        #[serde(default, skip_serializing_if = "xlsx::is_false")]
        track_changes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
    },
    /// Link the characters `start..end` of a paragraph to `url` (`https://`,
    /// `http://` or `mailto:`), keeping the runs' formatting.
    DocxSetHyperlink {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        start: usize,
        end: usize,
        expect_text: String,
        url: String,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Accept tracked changes: those `revision_ids` names (in the body), an
    /// `author`'s, both narrowing each other, or `all`. By author and for
    /// all, headers, footers and notes are included.
    DocxAcceptRevisions {
        #[serde(default)]
        revision_ids: Option<Vec<String>>,
        #[serde(default)]
        author: Option<String>,
        #[serde(default)]
        all: bool,
    },
    /// Reject tracked changes, chosen as `docx_accept_revisions` does.
    DocxRejectRevisions {
        #[serde(default)]
        revision_ids: Option<Vec<String>>,
        #[serde(default)]
        author: Option<String>,
        #[serde(default)]
        all: bool,
    },
    /// Turn on or off Word's recording of new edits as tracked changes.
    DocxSetTrackRevisions {
        enabled: bool,
    },
    /// Comment on characters `start..end` of a paragraph, or on all of it:
    /// a body paragraph, or paragraph `para_index` (the first when left
    /// out) of the table cell `row`/`col`.
    DocxAddComment {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        #[serde(default)]
        row: Option<usize>,
        #[serde(default)]
        col: Option<usize>,
        #[serde(default)]
        para_index: Option<usize>,
        #[serde(default)]
        start: Option<usize>,
        #[serde(default)]
        end: Option<usize>,
        #[serde(default)]
        expect_text: Option<String>,
        author: String,
        #[serde(default)]
        initials: Option<String>,
        #[serde(default)]
        date: Option<String>,
        text: String,
    },
    DocxReplyComment {
        parent_comment_id: String,
        author: String,
        #[serde(default)]
        initials: Option<String>,
        #[serde(default)]
        date: Option<String>,
        text: String,
    },
    DocxResolveComment {
        comment_id: String,
        resolved: bool,
    },
    /// Delete a comment and its anchor; one with replies only with
    /// `cascade`, which deletes them too.
    DocxDeleteComment {
        comment_id: String,
        #[serde(default)]
        cascade: bool,
    },
    /// Remove the link `start..end` touches (the one holding the caret when
    /// `start == end`), keeping its text and formatting.
    DocxRemoveHyperlink {
        block_index: usize,
        #[serde(default)]
        para_id: Option<String>,
        start: usize,
        end: usize,
        #[serde(default)]
        expect_text: Option<String>,
        #[serde(default)]
        expected_hash: Option<String>,
    },

    // -- pptx ---------------------------------------------------------------
    /// Replace a shape's text (as `pptx_replace_text`, by shape id or
    /// position, with a hash precondition).
    PptxReplaceShapeText {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        shape: ShapeSelector,
        #[serde(default)]
        expect_text: Option<String>,
        new_text: String,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Replace the characters `start..end` of one paragraph of a shape,
    /// keeping every other run and its formatting. With
    /// `end_paragraph_index`, `end` is in that later paragraph, and
    /// `expect_text` reads the paragraphs joined by newlines. A newline in
    /// `new_text` starts a paragraph, `\u{b}` breaks a line within one: so
    /// lines are split, joined, added and taken away.
    PptxReplaceTextRange {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        shape: ShapeSelector,
        paragraph_index: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_paragraph_index: Option<usize>,
        start: usize,
        end: usize,
        expect_text: String,
        new_text: String,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Move, resize or rotate a shape (EMUs; `rot` in 60,000ths of a
    /// degree).
    PptxSetShapeTransform {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        shape: ShapeSelector,
        #[serde(default)]
        x: Option<i64>,
        #[serde(default)]
        y: Option<i64>,
        #[serde(default)]
        cx: Option<i64>,
        #[serde(default)]
        cy: Option<i64>,
        #[serde(default)]
        rot: Option<i64>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Set a shape's fill, outline and text formatting.
    PptxSetShapeStyle {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        shape: ShapeSelector,
        style: ShapeStyle,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Add a text box. Right-to-left text is marked so unless `rtl` says
    /// otherwise.
    PptxAddTextBox {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        x: i64,
        y: i64,
        cx: i64,
        cy: i64,
        text: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        rtl: Option<bool>,
        /// Hash of the slide part.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Insert a picture (a base64 PNG, JPEG or GIF of at most 10 MiB and
    /// 16384 px a side) at the top of a slide's stack, at `x`/`y` EMU.
    /// Give `cx` and `cy` for an exact size, one of them to keep the
    /// image's proportions, or neither for its size at 96 DPI fitted to
    /// 7.5 × 5 in.
    PptxInsertImage {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        data_base64: String,
        x: i64,
        y: i64,
        #[serde(default)]
        cx: Option<i64>,
        #[serde(default)]
        cy: Option<i64>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        alt_text: Option<String>,
        /// Hash of the slide part.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    PptxDeleteShape {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        shape: ShapeSelector,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Copy a slide (and its notes) to `position` (zero-based), or right
    /// after it.
    PptxDuplicateSlide {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        #[serde(default)]
        position: Option<usize>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Add an empty slide at `position` (zero-based; at the end when left
    /// out) on the deck's blank layout (`type="blank"`, the master of the
    /// slide before it first), else the layout of the slide before it, else
    /// the first layout of any master. Later operations of the same batch
    /// address it at `position`.
    PptxAddSlide {
        #[serde(default)]
        position: Option<usize>,
        /// Hash of the presentation part.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    PptxDeleteSlide {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Put the slides in this order: every slide id exactly once.
    PptxReorderSlides {
        slide_ids: Vec<u32>,
        /// Hash of the presentation part.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Add a preset shape (EMUs), styled by the theme unless `fill`
    /// (`RRGGBB` or `"none"`), `outline_color` and `outline_width_pt` say
    /// otherwise. A `line` takes no text.
    PptxAddShape {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        preset: ShapePreset,
        x: i64,
        y: i64,
        cx: i64,
        cy: i64,
        #[serde(default)]
        fill: Option<String>,
        #[serde(default)]
        outline_color: Option<String>,
        #[serde(default)]
        outline_width_pt: Option<f64>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        name: Option<String>,
        /// Hash of the slide part.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Move a shape in the slide's stacking order.
    PptxReorderShape {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        shape: ShapeSelector,
        order: ZOrder,
        /// Hash of the shape.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Copy a shape, picture or connector to the top of the slide's stack
    /// with a fresh id, offset by `dx_emu`/`dy_emu` (190500 EMUs, about
    /// 0.21", each way by default). Placeholders, groups, charts, tables
    /// and media are refused.
    PptxDuplicateShape {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        shape: ShapeSelector,
        #[serde(default)]
        dx_emu: Option<i64>,
        #[serde(default)]
        dy_emu: Option<i64>,
        /// Hash of the shape.
        #[serde(default)]
        expected_hash: Option<String>,
    },
    /// Give a slide a solid background (`RRGGBB`), or `"none"` to let it
    /// follow its layout and master again.
    PptxSetSlideBackground {
        slide_index: usize,
        #[serde(default)]
        slide_id: Option<u32>,
        color: String,
        /// Hash of the slide part.
        #[serde(default)]
        expected_hash: Option<String>,
    },
}

/// A preset geometry `pptx_add_shape` draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapePreset {
    Rect,
    RoundRect,
    Ellipse,
    Line,
    RightArrow,
}

/// Where `pptx_reorder_shape` moves a shape: to the top or bottom of the
/// stack, or one step up or down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZOrder {
    Front,
    Back,
    Forward,
    Backward,
}

/// Which shape on a slide: its `cNvPr` id (stable while the slide lives) or
/// its zero-based position among the slide's top-level shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeSelector {
    Id(u32),
    Index(usize),
}

/// What an `expected_hash` is taken over: the SHA-256 (lowercase hex) of
/// the target's XML as stored, element source text in UTF-8 for an element
/// and the part's bytes for a part. [`crate::target_hash`] computes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    /// A part's bytes (as in [`crate::PackageAudit::entry_hashes`]).
    Part { part: String },
    /// A worksheet part.
    Sheet { sheet: SheetSelector },
    /// A cell's `<c>` element; the hash of nothing when the cell is absent.
    Cell { sheet: SheetSelector, cell: String },
    /// A body block (`<w:p>` or `<w:tbl>`).
    Block { block_index: usize },
    /// A table cell (`<w:tc>`).
    TableCell {
        block_index: usize,
        row: usize,
        col: usize,
    },
    /// A slide part.
    Slide { slide_index: usize },
    /// A top-level shape element of a slide.
    Shape {
        slide_index: usize,
        shape: ShapeSelector,
    },
}

impl Target {
    pub(crate) fn kind(&self) -> Option<OfficeKind> {
        match self {
            Target::Part { .. } => None,
            Target::Sheet { .. } | Target::Cell { .. } => Some(OfficeKind::Xlsx),
            Target::Block { .. } | Target::TableCell { .. } => Some(OfficeKind::Docx),
            Target::Slide { .. } | Target::Shape { .. } => Some(OfficeKind::Pptx),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HorizontalAlignment {
    General,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerticalAlignment {
    Top,
    Center,
    Bottom,
}

/// Cell formatting to apply; `None` leaves that property as it is. Colors
/// are `RRGGBB` hex; `fill_color: "none"` removes the fill.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellStyle {
    #[serde(default)]
    pub bold: Option<bool>,
    #[serde(default)]
    pub italic: Option<bool>,
    #[serde(default)]
    pub underline: Option<bool>,
    #[serde(default)]
    pub strike: Option<bool>,
    #[serde(default)]
    pub font_color: Option<String>,
    #[serde(default)]
    pub fill_color: Option<String>,
    #[serde(default)]
    pub horizontal: Option<HorizontalAlignment>,
    #[serde(default)]
    pub vertical: Option<VerticalAlignment>,
    #[serde(default)]
    pub wrap_text: Option<bool>,
    #[serde(default)]
    pub number_format: Option<String>,
    /// The font's name (`"Arial"`).
    #[serde(default)]
    pub font_family: Option<String>,
    /// The font's size in points, `1` to `409`.
    #[serde(default)]
    pub font_size: Option<f64>,
    #[serde(default)]
    pub border: Option<CellBorderStyle>,
}

/// Cell borders. `top`, `bottom`, `left` and `right` pick the edges (all
/// four when none is given): `true` draws the edge in `style` (`thin` by
/// default) and `color` (`RRGGBB`, black by default), `false` clears it.
/// `style: "none"` clears the picked edges.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellBorderStyle {
    #[serde(default)]
    pub top: Option<bool>,
    #[serde(default)]
    pub bottom: Option<bool>,
    #[serde(default)]
    pub left: Option<bool>,
    #[serde(default)]
    pub right: Option<bool>,
    #[serde(default)]
    pub style: Option<BorderLineStyle>,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BorderLineStyle {
    Thin,
    Medium,
    Dashed,
    None,
}

/// Character formatting; `None` leaves that property as it is. `color` is
/// `RRGGBB` hex; `size_pt` in points.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunFormat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_pt: Option<f64>,
    /// The font's name (`"Georgia"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// A highlight: an Office highlight name (`yellow`, `green`, `cyan`,
    /// `magenta`, `blue`, `red`, `lightGray`, …), `RRGGBB`, or `"none"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_color: Option<String>,
}

impl RunFormat {
    pub(crate) fn is_empty(&self) -> bool {
        *self == RunFormat::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    Left,
    Center,
    Right,
    Justify,
}

/// A paragraph's list: a numbering instance (`num_id`, from the document's
/// numbering part) and level; `num_id: 0` takes the paragraph out of any
/// list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListNumbering {
    pub num_id: u32,
    #[serde(default)]
    pub level: u8,
}

/// A shape's look; `None` leaves that property as it is. Colors are
/// `RRGGBB` hex or `"none"`; `line_width` in EMUs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeStyle {
    #[serde(default)]
    pub fill: Option<String>,
    #[serde(default)]
    pub line_color: Option<String>,
    #[serde(default)]
    pub line_width: Option<i64>,
    #[serde(default)]
    pub text: Option<RunFormat>,
    /// The text's Latin font (`<a:latin typeface>`), every run.
    #[serde(default)]
    pub font_family: Option<String>,
    /// Every paragraph's alignment.
    #[serde(default)]
    pub alignment: Option<Alignment>,
}

impl OfficePatch {
    /// The package kind this patch is for (`None`: any).
    pub fn kind(&self) -> Option<OfficeKind> {
        use OfficePatch as P;
        Some(match self {
            P::XlsxSetCell { .. }
            | P::XlsxClearCell { .. }
            | P::XlsxRenameSheet { .. }
            | P::XlsxSetCellValue { .. }
            | P::XlsxSetCellFormula { .. }
            | P::XlsxSetCellStyle { .. }
            | P::XlsxSetNumberFormat { .. }
            | P::XlsxAddSheet { .. }
            | P::XlsxInsertRows { .. }
            | P::XlsxDeleteRows { .. }
            | P::XlsxInsertCols { .. }
            | P::XlsxDeleteCols { .. }
            | P::XlsxSetFormulaCaches { .. }
            | P::XlsxMergeCells { .. }
            | P::XlsxUnmergeCells { .. }
            | P::XlsxSetColWidth { .. }
            | P::XlsxSetRowHeight { .. }
            | P::XlsxSetFreezePanes { .. }
            | P::XlsxDeleteSheet { .. } => OfficeKind::Xlsx,
            P::DocxReplaceParagraph { .. }
            | P::DocxReplaceParagraphText { .. }
            | P::DocxReplaceTextRange { .. }
            | P::DocxSetRunFormat { .. }
            | P::DocxSetParagraphStyle { .. }
            | P::DocxInsertParagraphAfter { .. }
            | P::DocxDeleteParagraph { .. }
            | P::DocxSetTableCellText { .. }
            | P::DocxInsertTable { .. }
            | P::DocxInsertTableRow { .. }
            | P::DocxDeleteTableRow { .. }
            | P::DocxInsertTableCol { .. }
            | P::DocxDeleteTableCol { .. }
            | P::DocxInsertHorizontalRule { .. }
            | P::DocxReplaceTableCellTextRange { .. }
            | P::DocxSetHyperlink { .. }
            | P::DocxRemoveHyperlink { .. }
            | P::DocxAcceptRevisions { .. }
            | P::DocxRejectRevisions { .. }
            | P::DocxSetTrackRevisions { .. }
            | P::DocxAddComment { .. }
            | P::DocxReplyComment { .. }
            | P::DocxResolveComment { .. }
            | P::DocxDeleteComment { .. }
            | P::DocxInsertImage { .. }
            | P::DocxUpdateImage { .. }
            | P::DocxDeleteImage { .. } => OfficeKind::Docx,
            P::PptxReplaceText { .. }
            | P::PptxSetSpeakerNotes { .. }
            | P::PptxReplaceShapeText { .. }
            | P::PptxReplaceTextRange { .. }
            | P::PptxSetShapeTransform { .. }
            | P::PptxSetShapeStyle { .. }
            | P::PptxAddTextBox { .. }
            | P::PptxInsertImage { .. }
            | P::PptxDeleteShape { .. }
            | P::PptxDuplicateSlide { .. }
            | P::PptxAddSlide { .. }
            | P::PptxDeleteSlide { .. }
            | P::PptxReorderSlides { .. }
            | P::PptxAddShape { .. }
            | P::PptxReorderShape { .. }
            | P::PptxDuplicateShape { .. }
            | P::PptxSetSlideBackground { .. } => OfficeKind::Pptx,
            P::ExpectHash { target, .. } => return target.kind(),
        })
    }

    /// The operation's name as written in JSON (`xlsx_set_cell_value`).
    pub fn name(&self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.get("op").and_then(|o| o.as_str()).map(str::to_string))
            .unwrap_or_default()
    }
}

#[derive(Debug, Error, Clone, PartialEq)]
#[non_exhaustive]
pub enum PatchError {
    #[error(transparent)]
    Office(#[from] OfficeError),
    /// Encrypted or digitally signed: rewriting would break it.
    #[error("the package is protected ({0}) and cannot be patched")]
    ProtectedPackage(String),
    #[error("patch {patch_index} is for {expected:?} but the package is {found:?}")]
    KindMismatch {
        patch_index: usize,
        expected: OfficeKind,
        found: OfficeKind,
    },
    /// The content no longer matches what the patch expected; nothing was
    /// changed.
    #[error("patch {patch_index}: precondition failed: {reason}")]
    PreconditionFailed { patch_index: usize, reason: String },
    /// The tracked change or comment the patch names is not there.
    #[error("patch {patch_index}: not found: {reason}")]
    TargetNotFound { patch_index: usize, reason: String },
    /// The target holds content this patcher will not rewrite safely.
    #[error("patch {patch_index}: unsupported: {reason}")]
    Unsupported { patch_index: usize, reason: String },
    #[error("patch {patch_index}: invalid: {reason}")]
    InvalidPatch { patch_index: usize, reason: String },
    #[error("preservation check failed: {}", .0.join("; "))]
    PreservationFailed(Vec<String>),
    #[error("could not write the package: {0}")]
    Write(String),
    /// The result would break the package limits (size, entries,
    /// compression ratio) and so not re-open: nothing was written.
    #[error("the result would exceed the package limits: {0}")]
    LimitExceeded(OfficeError),
}

/// Which parts a patch was allowed to change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreservationExpectations {
    pub modified: BTreeSet<String>,
    pub added: BTreeSet<String>,
    pub removed: BTreeSet<String>,
    /// When set, the only cells (sheet id, A1) whose value or formula may
    /// differ in a rewritten worksheet.
    #[serde(default)]
    pub cells: Option<BTreeSet<(u32, String)>>,
    /// When set, the only document blocks whose text may differ.
    #[serde(default)]
    pub blocks: Option<BTreeSet<usize>>,
    /// When set, the only shapes (slide index, shape index) whose text may
    /// differ.
    #[serde(default)]
    pub shapes: Option<BTreeSet<(usize, usize)>>,
    /// When set, the only slides whose speaker notes may differ.
    #[serde(default)]
    pub notes: Option<BTreeSet<usize>>,
    /// Sheets (by id) the batch added.
    #[serde(default)]
    pub added_sheets: BTreeSet<u32>,
    /// Sheets (by id) the batch deleted.
    #[serde(default)]
    pub removed_sheets: BTreeSet<u32>,
    /// Row and column shifts by sheet id, in order. Cells are compared at
    /// their shifted positions (`cells` holds positions after them), and
    /// formula text, which the shifts rewrite, is not compared.
    #[serde(default)]
    pub sheet_shifts: BTreeMap<u32, Vec<Shift>>,
    /// After paragraphs were inserted or deleted: for each block of the
    /// result, the original block it is (`None`: inserted). `blocks` then
    /// holds original indexes.
    #[serde(default)]
    pub block_map: Option<Vec<Option<usize>>>,
    /// After slides were added, deleted or moved: for each slide of the
    /// result, the original slide it is (`None`: added). `shapes` and
    /// `notes` then hold original indexes.
    #[serde(default)]
    pub slide_map: Option<Vec<Option<usize>>>,
    /// For original slides that gained or lost shapes: for each shape of
    /// the result, the original shape it is (`None`: added).
    #[serde(default)]
    pub shape_maps: BTreeMap<usize, Vec<Option<usize>>>,
}

/// Most collateral-damage issues listed in a report.
const MAX_ISSUES: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreservationReport {
    pub ok: bool,
    /// Entries checked identical (SHA-256) between before and after.
    pub untouched_verified: usize,
    pub modified_parts: Vec<String>,
    pub added_parts: Vec<String>,
    pub removed_parts: Vec<String>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PatchResult {
    pub bytes: Vec<u8>,
    pub modified_parts: Vec<String>,
    pub added_parts: Vec<String>,
    pub removed_parts: Vec<String>,
    /// The workbook was marked to recalculate fully on open.
    pub recalc_on_load: bool,
    pub preservation: PreservationReport,
}

/// Apply patches with the default limits.
pub fn apply_patches(bytes: &[u8], patches: &[OfficePatch]) -> Result<PatchResult, PatchError> {
    apply_patches_with_limits(bytes, patches, &PackageLimits::default())
}

pub fn apply_patches_with_limits(
    bytes: &[u8],
    patches: &[OfficePatch],
    limits: &PackageLimits,
) -> Result<PatchResult, PatchError> {
    let pkg = match OfficePackage::open(bytes, limits) {
        Ok(p) => p,
        Err(OfficeError::Encrypted) => {
            return Err(PatchError::ProtectedPackage("encrypted".into()))
        }
        Err(e) => return Err(e.into()),
    };
    if pkg.audit.is_encrypted {
        return Err(PatchError::ProtectedPackage("encrypted".into()));
    }
    if pkg.audit.has_digital_signatures {
        return Err(PatchError::ProtectedPackage("digitally signed".into()));
    }
    for (i, p) in patches.iter().enumerate() {
        if let Some(kind) = p.kind() {
            if kind != pkg.audit.kind {
                return Err(PatchError::KindMismatch {
                    patch_index: i,
                    expected: kind,
                    found: pkg.audit.kind,
                });
            }
        }
    }
    let kind = pkg.audit.kind;
    let mut w = Patcher::new(pkg);
    for (i, p) in patches.iter().enumerate() {
        w.apply(i, p)?;
    }
    w.finish_workbook()?;

    let out = write_package(bytes, &w, limits)?;
    let expectations = PreservationExpectations {
        modified: w.modified.clone(),
        added: w.added.iter().cloned().collect(),
        removed: w.removed.clone(),
        cells: (kind == OfficeKind::Xlsx && !w.renamed).then(|| w.target_cells.clone()),
        blocks: (kind == OfficeKind::Docx).then(|| w.target_blocks.clone()),
        shapes: (kind == OfficeKind::Pptx).then(|| w.target_shapes.clone()),
        notes: (kind == OfficeKind::Pptx).then(|| w.target_notes.clone()),
        added_sheets: w.added_sheets.clone(),
        removed_sheets: w.removed_sheets.clone(),
        sheet_shifts: w.sheet_shifts.clone(),
        block_map: w.block_map.clone(),
        slide_map: w.slide_map.clone(),
        shape_maps: w.shape_maps.clone(),
    };
    // The working copy is no longer needed: free it before verifying.
    // (Fields skipped by `..` would stay alive until the function returns.)
    let Patcher {
        work,
        modified,
        added,
        removed,
        recalc_on_load,
        ..
    } = w;
    drop(work);
    let report = verify_preservation_with_limits(bytes, &out, &expectations, limits)?;
    if !report.ok {
        return Err(PatchError::PreservationFailed(report.issues));
    }
    Ok(PatchResult {
        bytes: out,
        modified_parts: modified.into_iter().collect(),
        added_parts: added,
        removed_parts: removed.into_iter().collect(),
        recalc_on_load,
        preservation: report,
    })
}

/// A copy of a presentation made only to be drawn, never saved: each slide
/// placeholder a renderer simpler than ECMA-376 inheritance would place
/// elsewhere than [`crate::inspect_document`] bounds it (a partial `a:xfrm`
/// of its own, a centred title on a title-only layout:
/// `pptx::render_boxes`) given that box whole, written as
/// [`OfficePatch::PptxSetShapeTransform`] writes one (every other piece of
/// the transform kept). `None` when there is nothing to write or the
/// package is not a presentation: draw the bytes as they are. A shape the
/// transform cannot be written on is left as it is; no edit is checked or
/// verified, and the copy's inspection bounds every shape as the
/// original's does.
pub fn render_copy(bytes: &[u8]) -> Result<Option<Vec<u8>>, PatchError> {
    let limits = PackageLimits::default();
    let pkg = match OfficePackage::open(bytes, &limits) {
        Ok(p) => p,
        Err(OfficeError::Encrypted) => {
            return Err(PatchError::ProtectedPackage("encrypted".into()))
        }
        Err(e) => return Err(e.into()),
    };
    if pkg.audit.is_encrypted {
        return Err(PatchError::ProtectedPackage("encrypted".into()));
    }
    if pkg.audit.kind != OfficeKind::Pptx {
        return Ok(None);
    }
    let boxes = pptx::render_boxes(&pkg)?;
    if boxes.is_empty() {
        return Ok(None);
    }
    let mut w = Patcher::new(pkg);
    for (i, b) in boxes.iter().enumerate() {
        let pptx::Bounds { x, y, cx, cy } = b.bounds;
        // One shape's refusal (a kind the transform is not written on, a
        // box out of range) leaves that shape as it is, the others written:
        // each transform, and its part's own size, is checked whole before
        // the part is set. Only the package's total size is checked after
        // the part is set (`set_part`), so a refusal on that limit leaves
        // this shape written; `write_package` still bounds the copy.
        let _ = w.pptx_set_transform(
            i,
            b.slide_index,
            b.shape_index,
            [Some(x), Some(y), Some(cx), Some(cy)],
            None,
        );
    }
    if w.modified.is_empty() {
        return Ok(None);
    }
    write_package(bytes, &w, &limits).map(Some)
}

/// Highest compression ratio a rewritten or added entry is written with.
/// Above it (and above the ratio threshold) the entry is stored rather
/// than deflated, so the result re-opens under the default
/// `max_compression_ratio` (100) with headroom for the whole package.
/// A caller with a stricter bound gets 80% of it ([`write_ratio`]).
pub const WRITE_MAX_RATIO: f64 = 80.0;

/// The ratio entries are written under for these limits: at most
/// [`WRITE_MAX_RATIO`], and 80% of a stricter `max_compression_ratio`.
fn write_ratio(limits: &PackageLimits) -> f64 {
    WRITE_MAX_RATIO.min(limits.max_compression_ratio * 0.8)
}

/// Write the result: untouched entries copied raw, rewritten and added ones
/// deflated, or stored when they would compress past [`WRITE_MAX_RATIO`].
/// When the package as a whole would still read as a bomb, every rewritten
/// and added entry is stored.
fn write_package(src: &[u8], w: &Patcher, limits: &PackageLimits) -> Result<Vec<u8>, PatchError> {
    let (out, total) = write_package_with(src, w, limits, false)?;
    let threshold = limits
        .ratio_threshold_bytes
        .min(PackageLimits::default().ratio_threshold_bytes);
    let whole = total as f64 / out.len().max(1) as f64;
    if total > threshold
        && whole > write_ratio(limits)
        && !(w.modified.is_empty() && w.added.is_empty())
    {
        return Ok(write_package_with(src, w, limits, true)?.0);
    }
    Ok(out)
}

/// The package and the uncompressed bytes it declares.
fn write_package_with(
    src: &[u8],
    w: &Patcher,
    limits: &PackageLimits,
    store_all: bool,
) -> Result<(Vec<u8>, u64), PatchError> {
    let werr = |e: zip::result::ZipError| PatchError::Write(e.to_string());
    let mut archive = ZipArchive::new(Cursor::new(src)).map_err(werr)?;
    // The validator already refuses overlapping entries; this bound is a
    // second line, so no input can make the output a multiple of itself.
    let cap = limits.max_total_uncompressed.max(src.len() as u64);
    let mut written: u64 = 0;
    let mut declared: u64 = 0;
    let mut account = |n: u64| -> Result<(), PatchError> {
        written = written.saturating_add(n);
        if written > cap {
            return Err(PatchError::Write(format!(
                "the result would exceed {cap} bytes"
            )));
        }
        Ok(())
    };
    // Entries this small are never ratio-checked on read.
    let threshold = limits
        .ratio_threshold_bytes
        .min(PackageLimits::default().ratio_threshold_bytes);
    let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(src.len() + 4096)));
    for i in 0..archive.len() {
        let name = archive
            .by_index_raw(i)
            .map_err(werr)?
            .name()
            .map_err(werr)?
            .into_owned();
        if w.removed.contains(&name) {
            continue;
        }
        if w.modified.contains(&name) {
            let data = w
                .work
                .part(&name)
                .ok_or_else(|| PatchError::Write(format!("{name} vanished")))?;
            account(data.len() as u64)?;
            declared = declared.saturating_add(data.len() as u64);
            write_entry(
                &mut out,
                &name,
                data,
                threshold,
                write_ratio(limits),
                store_all,
            )?;
        } else {
            let f = archive.by_index_raw(i).map_err(werr)?;
            account(f.compressed_size())?;
            declared = declared.saturating_add(f.size());
            out.raw_copy_file(f).map_err(werr)?;
        }
    }
    for name in &w.added {
        let data = w
            .work
            .part(name)
            .ok_or_else(|| PatchError::Write(format!("{name} vanished")))?;
        account(data.len() as u64)?;
        declared = declared.saturating_add(data.len() as u64);
        write_entry(
            &mut out,
            name,
            data,
            threshold,
            write_ratio(limits),
            store_all,
        )?;
    }
    Ok((out.finish().map_err(werr)?.into_inner(), declared))
}

/// Write one rewritten or added entry: deflated, unless it is over
/// `threshold` bytes and would compress past `max_ratio` (or `store`
/// asks), then stored (ZIP method 0, valid OPC).
fn write_entry(
    out: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: &[u8],
    threshold: u64,
    max_ratio: f64,
    store: bool,
) -> Result<(), PatchError> {
    let werr = |e: zip::result::ZipError| PatchError::Write(e.to_string());
    let ioerr = |e: std::io::Error| PatchError::Write(e.to_string());
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    if store && !data.is_empty() {
        out.start_file(name, stored).map_err(werr)?;
        return out.write_all(data).map_err(ioerr);
    }
    if (data.len() as u64) <= threshold {
        out.start_file(name, deflated).map_err(werr)?;
        return out.write_all(data).map_err(ioerr);
    }
    // Deflate it on the side to learn its ratio, then copy the compressed
    // bytes over (no second compression) or store it.
    let mut scratch = ZipWriter::new(Cursor::new(Vec::new()));
    scratch.start_file(name, deflated).map_err(werr)?;
    scratch.write_all(data).map_err(ioerr)?;
    let buf = scratch.finish().map_err(werr)?.into_inner();
    let mut side = ZipArchive::new(Cursor::new(buf.as_slice())).map_err(werr)?;
    let f = side.by_index_raw(0).map_err(werr)?;
    let ratio = data.len() as f64 / f.compressed_size().max(1) as f64;
    if ratio > max_ratio {
        drop(f);
        out.start_file(name, stored).map_err(werr)?;
        out.write_all(data).map_err(ioerr)
    } else {
        out.raw_copy_file(f).map_err(werr)
    }
}

/// A package bound (size, entry count, compression ratio) the result broke.
fn is_limit_error(e: &OfficeError) -> bool {
    matches!(
        e,
        OfficeError::CompressionRatio { .. }
            | OfficeError::TotalTooLarge { .. }
            | OfficeError::EntryTooLarge { .. }
            | OfficeError::TooManyEntries { .. }
    )
}

/// Check that `after` is a sound package that differs from `before` only
/// in the expected parts: every other entry hashes identically, every
/// modified or added XML part is well-formed, nothing vanished, and (for
/// workbooks) no new broken references appeared.
pub fn verify_preservation(
    before: &[u8],
    after: &[u8],
    expected: &PreservationExpectations,
) -> Result<PreservationReport, OfficeError> {
    match verify_preservation_with_limits(before, after, expected, &PackageLimits::default()) {
        Err(PatchError::LimitExceeded(e)) => {
            let mut report = PreservationReport {
                ok: false,
                untouched_verified: 0,
                modified_parts: expected.modified.iter().cloned().collect(),
                added_parts: expected.added.iter().cloned().collect(),
                removed_parts: expected.removed.iter().cloned().collect(),
                issues: Vec::new(),
            };
            report
                .issues
                .push(format!("the result does not pass validation: {e}"));
            Ok(report)
        }
        Err(PatchError::Office(e)) => Err(e),
        Err(e) => Err(OfficeError::InvalidValue(e.to_string())),
        Ok(r) => Ok(r),
    }
}

fn verify_preservation_with_limits(
    before: &[u8],
    after: &[u8],
    expected: &PreservationExpectations,
    limits: &PackageLimits,
) -> Result<PreservationReport, PatchError> {
    let before_pkg = OfficePackage::open(before, limits)?;
    let mut report = PreservationReport {
        ok: false,
        untouched_verified: 0,
        modified_parts: expected.modified.iter().cloned().collect(),
        added_parts: expected.added.iter().cloned().collect(),
        removed_parts: expected.removed.iter().cloned().collect(),
        issues: Vec::new(),
    };
    // The result is read under the same bounds as any input (ratio
    // included): what this engine writes must re-open. `write_package`
    // stores entries that would compress past them.
    let after_pkg = match OfficePackage::open(after, limits) {
        Ok(p) => p,
        Err(e) if is_limit_error(&e) => return Err(PatchError::LimitExceeded(e)),
        Err(e) => {
            report
                .issues
                .push(format!("the result does not pass validation: {e}"));
            return Ok(report);
        }
    };
    let bh = &before_pkg.audit.entry_hashes;
    let ah = &after_pkg.audit.entry_hashes;
    for (name, hash) in bh {
        if expected.removed.contains(name) {
            if ah.contains_key(name) {
                report
                    .issues
                    .push(format!("{name} should have been removed"));
            }
            continue;
        }
        match ah.get(name) {
            None => report.issues.push(format!("{name} vanished")),
            Some(_) if expected.modified.contains(name) => {}
            Some(h) if h == hash => report.untouched_verified += 1,
            Some(_) => report.issues.push(format!("{name} changed unexpectedly")),
        }
    }
    for name in ah.keys() {
        if !bh.contains_key(name) && !expected.added.contains(name) {
            report.issues.push(format!("{name} appeared unexpectedly"));
        }
    }
    for name in expected.added.iter() {
        if !ah.contains_key(name) {
            report.issues.push(format!("{name} was not added"));
        }
    }
    for name in expected.modified.iter().chain(&expected.added) {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".xml") || lower.ends_with(".rels") {
            match after_pkg.part(name) {
                Some(data) => {
                    if let Err(e) = xml::parse(name, data, limits.bounds()) {
                        report
                            .issues
                            .push(format!("{name} is not well-formed: {e}"));
                    }
                }
                None => report.issues.push(format!("{name} is missing")),
            }
        }
    }
    if before_pkg.audit.kind != after_pkg.audit.kind {
        report.issues.push(format!(
            "package kind changed from {:?} to {:?}",
            before_pkg.audit.kind, after_pkg.audit.kind
        ));
    }
    let both = |k: OfficeKind| before_pkg.audit.kind == k && after_pkg.audit.kind == k;
    let mut collateral = Vec::new();
    if both(OfficeKind::Xlsx) {
        match (broken_refs(&before_pkg), broken_refs(&after_pkg)) {
            (Ok(b), Ok(a)) if a > b => report
                .issues
                .push(format!("{} new broken reference(s) (#REF!)", a - b)),
            (_, Err(e)) => report
                .issues
                .push(format!("the workbook no longer reads: {e}")),
            _ => {}
        }
        if let Some(allowed) = &expected.cells {
            collateral_cells(&before_pkg, &after_pkg, expected, allowed, &mut collateral)?;
        }
    }
    if both(OfficeKind::Docx) {
        if let Some(allowed) = &expected.blocks {
            collateral_blocks(&before_pkg, &after_pkg, expected, allowed, &mut collateral)?;
        }
    }
    if both(OfficeKind::Pptx) && (expected.shapes.is_some() || expected.notes.is_some()) {
        collateral_slides(&before_pkg, &after_pkg, expected, &mut collateral)?;
    }
    let extra = collateral.len().saturating_sub(MAX_ISSUES);
    collateral.truncate(MAX_ISSUES);
    report.issues.extend(collateral);
    if extra > 0 {
        report
            .issues
            .push(format!("and {extra} more untargeted change(s)"));
    }
    report.ok = report.issues.is_empty();
    Ok(report)
}

/// Formulas and defined names that hold `#REF!`, counted one sheet at a
/// time.
fn broken_refs(p: &OfficePackage) -> Result<usize, OfficeError> {
    let wb = xlsx::load_workbook(p)?;
    let mut n = wb
        .doc
        .root
        .child("definedNames")
        .map(|d| {
            d.children_named("definedName")
                .filter(|n| n.text().contains("#REF!"))
                .count()
        })
        .unwrap_or(0);
    for s in wb.sheets.iter().filter(|s| s.kind == SheetKind::Worksheet) {
        if let Some(doc) = p.xml_opt(&s.part)? {
            xlsx::visit_cells(&doc, &[], |c| {
                if c.formula.as_deref().is_some_and(|f| f.contains("#REF!")) {
                    n += 1;
                }
            });
        }
    }
    Ok(n)
}

/// In every rewritten worksheet, only the targeted cells may differ. Sheets
/// are matched by id; shifted sheets are compared through their shifts.
fn collateral_cells(
    before: &OfficePackage,
    after: &OfficePackage,
    expected: &PreservationExpectations,
    allowed: &BTreeSet<(u32, String)>,
    issues: &mut Vec<String>,
) -> Result<(), OfficeError> {
    let bwb = xlsx::load_workbook(before)?;
    let awb = xlsx::load_workbook(after)?;
    let kept: Vec<(u32, String)> = awb
        .sheets
        .iter()
        .filter(|s| !expected.added_sheets.contains(&s.sheet_id))
        .map(|s| (s.sheet_id, s.name.clone()))
        .collect();
    let was: Vec<(u32, String)> = bwb
        .sheets
        .iter()
        .filter(|s| !expected.removed_sheets.contains(&s.sheet_id))
        .map(|s| (s.sheet_id, s.name.clone()))
        .collect();
    let removed = bwb
        .sheets
        .iter()
        .filter(|s| expected.removed_sheets.contains(&s.sheet_id))
        .count();
    if kept != was
        || removed != expected.removed_sheets.len()
        || awb.sheets.len() + removed != bwb.sheets.len() + expected.added_sheets.len()
    {
        issues.push("the sheets changed".into());
        return Ok(());
    }
    // Shifts rewrite formula text across the workbook.
    let formulas_moved = !expected.sheet_shifts.is_empty();
    let is_blank = |c: &xlsx::RawCell| c.value == CellValue::Empty && !c.has_f;
    let key = |c: Option<&xlsx::RawCell>| {
        c.filter(|c| !is_blank(c)).map(|c| {
            (
                c.value.clone(),
                if formulas_moved {
                    None
                } else {
                    c.formula.clone()
                },
                c.formula_type.clone(),
                c.shared_si,
                c.has_f,
            )
        })
    };
    for bs in &bwb.sheets {
        let Some(as_) = awb.sheets.iter().find(|s| s.sheet_id == bs.sheet_id) else {
            continue;
        };
        if bs.kind != SheetKind::Worksheet || !expected.modified.contains(&as_.part) {
            continue;
        }
        let b = xlsx::sheet_cell_map(before, &bwb, bs)?;
        let a = xlsx::sheet_cell_map(after, &awb, as_)?;
        let shifts = expected.sheet_shifts.get(&bs.sheet_id);
        let place = |at: &CellRef| -> Option<CellRef> {
            let mut at = *at;
            for s in shifts.into_iter().flatten() {
                at = s.map_cell(at)?;
            }
            Some(at)
        };
        let ok = |at: &CellRef| allowed.contains(&(bs.sheet_id, at.to_string()));
        let mut seen: BTreeSet<CellRef> = BTreeSet::new();
        for (at, cell) in &b {
            let Some(to) = place(at) else {
                continue;
            };
            seen.insert(to);
            if key(Some(cell)) != key(a.get(&to)) && !ok(&to) {
                issues.push(format!("{}!{to} changed but was not targeted", bs.name));
            }
        }
        for (at, cell) in &a {
            if !seen.contains(at) && key(Some(cell)).is_some() && !ok(at) {
                issues.push(format!("{}!{at} changed but was not targeted", bs.name));
            }
        }
    }
    Ok(())
}

/// Only the targeted blocks may differ. With a block map, each result block
/// is compared with the original it came from.
fn collateral_blocks(
    before: &OfficePackage,
    after: &OfficePackage,
    expected: &PreservationExpectations,
    allowed: &BTreeSet<usize>,
    issues: &mut Vec<String>,
) -> Result<(), OfficeError> {
    let b = docx::blocks_of(&docx::load_document(before)?.doc)?;
    let a = docx::blocks_of(&docx::load_document(after)?.doc)?;
    let identity: Vec<Option<usize>>;
    let map = match &expected.block_map {
        Some(m) => m,
        None => {
            identity = (0..b.len()).map(Some).collect();
            &identity
        }
    };
    if a.len() != map.len() {
        issues.push(format!(
            "the document had {} blocks and now has {}",
            b.len(),
            a.len()
        ));
        return Ok(());
    }
    for (y, origin) in a.iter().zip(map) {
        let Some(x) = origin.and_then(|o| b.get(o)) else {
            continue;
        };
        let same = x.kind == y.kind && x.para_id == y.para_id;
        if !same || (x.text != y.text && !allowed.contains(&x.block_index)) {
            issues.push(format!(
                "block {} changed but was not targeted",
                x.block_index
            ));
        }
    }
    Ok(())
}

/// Only the targeted shapes' text and slides' notes may differ. With slide
/// and shape maps, each result slide and shape is compared with the original
/// it came from.
fn collateral_slides(
    before: &OfficePackage,
    after: &OfficePackage,
    expected: &PreservationExpectations,
    issues: &mut Vec<String>,
) -> Result<(), OfficeError> {
    let b = pptx::inspect_deck(before)?;
    let a = pptx::inspect_deck(after)?;
    let identity: Vec<Option<usize>>;
    let map = match &expected.slide_map {
        Some(m) => m,
        None => {
            identity = (0..b.slides.len()).map(Some).collect();
            &identity
        }
    };
    if a.slides.len() != map.len() {
        issues.push("the slides changed".into());
        return Ok(());
    }
    let none = BTreeSet::new();
    let shapes = expected.shapes.as_ref();
    for (y, origin) in a.slides.iter().zip(map) {
        let Some(x) = origin.and_then(|o| b.slides.get(o)) else {
            continue;
        };
        if x.slide_id != y.slide_id {
            issues.push("the slides changed".into());
            return Ok(());
        }
        let shape_identity: Vec<Option<usize>>;
        let shape_map = match expected.shape_maps.get(&x.slide_index) {
            Some(m) => m,
            None => {
                shape_identity = (0..x.shapes.len()).map(Some).collect();
                &shape_identity
            }
        };
        if y.shapes.len() != shape_map.len() {
            issues.push(format!("slide {} gained or lost shapes", x.slide_index));
            continue;
        }
        for (sy, so) in y.shapes.iter().zip(shape_map) {
            let Some(sx) = so.and_then(|o| x.shapes.get(o)) else {
                continue;
            };
            let allowed = shapes.is_none_or(|s| s.contains(&(x.slide_index, sx.shape_index)));
            if sx.text != sy.text && !allowed {
                issues.push(format!(
                    "slide {} shape {} changed but was not targeted",
                    x.slide_index, sx.shape_index
                ));
            }
        }
        let notes_ok = expected
            .notes
            .as_ref()
            .unwrap_or(&none)
            .contains(&x.slide_index)
            || expected.notes.is_none();
        let norm = |n: &Option<String>| n.clone().filter(|t| !t.is_empty());
        if norm(&x.notes) != norm(&y.notes) && !notes_ok {
            issues.push(format!(
                "slide {} notes changed but were not targeted",
                x.slide_index
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------

struct Patcher {
    work: OfficePackage,
    modified: BTreeSet<String>,
    added: Vec<String>,
    removed: BTreeSet<String>,
    formula_changed: bool,
    values_changed: bool,
    recalc_on_load: bool,
    /// (sheet id, cell) whose formula was removed: dropped from calcChain.
    calc_chain_drops: BTreeSet<(u32, CellRef)>,
    /// What the batch targeted, for the collateral-damage check.
    target_cells: BTreeSet<(u32, String)>,
    target_blocks: BTreeSet<usize>,
    target_shapes: BTreeSet<(usize, usize)>,
    target_notes: BTreeSet<usize>,
    renamed: bool,
    /// Sheets (by id) the batch added.
    added_sheets: BTreeSet<u32>,
    /// Original sheets (by id) the batch deleted.
    removed_sheets: BTreeSet<u32>,
    /// Row and column shifts by sheet id, in order.
    sheet_shifts: BTreeMap<u32, Vec<Shift>>,
    /// Cells moved: the calculation chain no longer matches and is dropped.
    drop_calc_chain: bool,
    /// After structural document edits: each current block's original.
    block_map: Option<Vec<Option<usize>>>,
    /// After structural deck edits: each current slide's original.
    slide_map: Option<Vec<Option<usize>>>,
    /// Original slide index to each current shape's original.
    shape_maps: BTreeMap<usize, Vec<Option<usize>>>,
}

impl Patcher {
    fn new(work: OfficePackage) -> Self {
        Self {
            work,
            modified: BTreeSet::new(),
            added: Vec::new(),
            removed: BTreeSet::new(),
            formula_changed: false,
            values_changed: false,
            recalc_on_load: false,
            calc_chain_drops: BTreeSet::new(),
            target_cells: BTreeSet::new(),
            target_blocks: BTreeSet::new(),
            target_shapes: BTreeSet::new(),
            target_notes: BTreeSet::new(),
            renamed: false,
            added_sheets: BTreeSet::new(),
            removed_sheets: BTreeSet::new(),
            sheet_shifts: BTreeMap::new(),
            drop_calc_chain: false,
            block_map: None,
            slide_map: None,
            shape_maps: BTreeMap::new(),
        }
    }
}

fn invalid(patch_index: usize, reason: impl Into<String>) -> PatchError {
    PatchError::InvalidPatch {
        patch_index,
        reason: reason.into(),
    }
}

fn precondition(patch_index: usize, reason: impl Into<String>) -> PatchError {
    PatchError::PreconditionFailed {
        patch_index,
        reason: reason.into(),
    }
}

fn unsupported(patch_index: usize, reason: impl Into<String>) -> PatchError {
    PatchError::Unsupported {
        patch_index,
        reason: reason.into(),
    }
}

fn check_text(i: usize, what: &str, s: &str, max_chars: usize) -> Result<(), PatchError> {
    if !is_xml_safe(s) {
        return Err(invalid(
            i,
            format!("{what} contains characters XML cannot hold"),
        ));
    }
    if s.chars().count() > max_chars {
        return Err(invalid(
            i,
            format!("{what} is longer than {max_chars} characters"),
        ));
    }
    Ok(())
}

/// Space-preserving `t`-style element for text with significant whitespace.
fn t_element(name: &str, text: &str) -> String {
    let preserve = text.starts_with(char::is_whitespace)
        || text.ends_with(char::is_whitespace)
        || text.contains(['\n', '\t']);
    if preserve {
        format!(
            "<{name} xml:space=\"preserve\">{}</{name}>",
            escape_text(text)
        )
    } else {
        format!("<{name}>{}</{name}>", escape_text(text))
    }
}

impl Patcher {
    fn set_part(&mut self, name: &str, data: Vec<u8>) -> Result<(), PatchError> {
        let canonical = self
            .work
            .canonical_name(name)
            .ok_or_else(|| OfficeError::MissingPart(name.to_string()))?;
        self.check_part_size(&canonical, data.len())?;
        self.work.set_part_data(&canonical, data)?;
        if !self.added.contains(&canonical) {
            self.modified.insert(canonical);
        }
        self.check_total_size()
    }

    fn add_part(&mut self, name: &str, data: Vec<u8>) -> Result<(), PatchError> {
        self.check_part_size(name, data.len())?;
        self.work.add_part_data(name, data);
        self.added.push(name.to_string());
        self.check_total_size()
    }

    /// One part may not outgrow the per-entry limit, checked as it is made
    /// (not after the batch has spent the memory).
    fn check_part_size(&self, name: &str, len: usize) -> Result<(), PatchError> {
        let limit = self.work.limits.max_entry_uncompressed;
        if len as u64 > limit {
            return Err(PatchError::Write(format!(
                "{name} would grow to {len} bytes (limit {limit})"
            )));
        }
        Ok(())
    }

    /// The working copy may not outgrow the package limit: a batch that
    /// keeps copying (slides, cell text) fails closed as it goes.
    fn check_total_size(&self) -> Result<(), PatchError> {
        let limit = self.work.limits.max_total_uncompressed;
        let total: u64 = self.work.entries.iter().map(|e| e.data.len() as u64).sum();
        if total > limit {
            return Err(PatchError::Write(format!(
                "the document would grow past {limit} bytes uncompressed"
            )));
        }
        Ok(())
    }

    fn remove_part(&mut self, name: &str) {
        if let Some(canonical) = self.work.canonical_name(name) {
            self.work.remove_part_data(&canonical);
            self.modified.remove(&canonical);
            if let Some(p) = self.added.iter().position(|a| *a == canonical) {
                self.added.remove(p);
            } else {
                self.removed.insert(canonical);
            }
        }
    }

    fn apply(&mut self, i: usize, p: &OfficePatch) -> Result<(), PatchError> {
        match p {
            OfficePatch::XlsxSetCell {
                sheet,
                cell,
                value,
                formula,
                expect,
            } => {
                let formula = formula
                    .as_deref()
                    .map(|f| f.strip_prefix('=').unwrap_or(f).to_string())
                    .filter(|f| !f.is_empty());
                if value.is_none() && formula.is_none() {
                    return Err(invalid(
                        i,
                        "nothing to set: give a value or a formula (or use xlsx_clear_cell)",
                    ));
                }
                self.set_cell(i, sheet, cell, value.clone(), formula, expect.as_ref())
            }
            OfficePatch::XlsxClearCell {
                sheet,
                cell,
                expect,
            } => self.set_cell(i, sheet, cell, None, None, expect.as_ref()),
            OfficePatch::XlsxRenameSheet { sheet, new_name } => {
                self.renamed = true;
                self.rename_sheet(i, sheet, new_name)
            }
            OfficePatch::DocxReplaceParagraph {
                block_index,
                para_id,
                expect_text,
                new_text,
                track_changes,
                author,
                date,
            } => {
                let tracking = Tracking {
                    on: *track_changes,
                    author: author.as_deref(),
                    date: date.as_deref(),
                };
                if tracking.on || author.is_some() || date.is_some() {
                    return self.docx_track_paragraph(
                        i,
                        *block_index,
                        para_id.as_deref(),
                        expect_text,
                        new_text,
                        tracking,
                    );
                }
                self.mark_block(*block_index);
                self.replace_paragraph(i, *block_index, para_id.as_deref(), expect_text, new_text)
            }
            OfficePatch::PptxReplaceText {
                slide_index,
                shape_index,
                expect_text,
                new_text,
            } => {
                self.mark_shape(*slide_index, *shape_index);
                self.replace_shape_text(
                    i,
                    *slide_index,
                    *shape_index,
                    expect_text,
                    new_text,
                    Blank::AsFirst,
                )
            }
            OfficePatch::PptxSetSpeakerNotes {
                slide_index,
                expect_text,
                new_text,
            } => {
                self.mark_notes(*slide_index);
                self.set_notes(i, *slide_index, expect_text.as_deref(), new_text)
            }
            OfficePatch::ExpectHash { target, hash } => {
                let have = util::target_hash_in(&self.work, target)
                    .map_err(|e| precondition(i, e.to_string()))?;
                util::check_hash(i, Some(hash), &have)
            }
            OfficePatch::XlsxSetCellValue {
                sheet,
                cell,
                value,
                expect,
                expected_hash,
            } => {
                self.check_cell_hash(i, sheet, cell, expected_hash.as_deref())?;
                if *value == CellValue::Empty {
                    self.set_cell(i, sheet, cell, None, None, expect.as_ref())
                } else {
                    self.set_cell(i, sheet, cell, Some(value.clone()), None, expect.as_ref())
                }
            }
            OfficePatch::XlsxSetCellFormula {
                sheet,
                cell,
                formula,
                cached_value,
                expect,
                expected_hash,
            } => {
                let f = formula
                    .strip_prefix('=')
                    .unwrap_or(formula)
                    .trim()
                    .to_string();
                if f.is_empty() {
                    return Err(invalid(i, "the formula is empty (use xlsx_set_cell_value)"));
                }
                self.check_cell_hash(i, sheet, cell, expected_hash.as_deref())?;
                self.set_cell(
                    i,
                    sheet,
                    cell,
                    cached_value.clone(),
                    Some(f),
                    expect.as_ref(),
                )
            }
            OfficePatch::XlsxSetCellStyle {
                sheet,
                range,
                style,
                expected_hash,
            } => self.set_cell_style(i, sheet, range, style, expected_hash.as_deref()),
            OfficePatch::XlsxSetNumberFormat {
                sheet,
                range,
                format_code,
                expected_hash,
            } => {
                let style = CellStyle {
                    number_format: Some(format_code.clone()),
                    ..CellStyle::default()
                };
                self.set_cell_style(i, sheet, range, &style, expected_hash.as_deref())
            }
            OfficePatch::XlsxAddSheet {
                name,
                position,
                expected_hash,
            } => self.add_sheet(i, name, *position, expected_hash.as_deref()),
            OfficePatch::XlsxInsertRows {
                sheet,
                row,
                count,
                expected_hash,
            }
            | OfficePatch::XlsxDeleteRows {
                sheet,
                row,
                count,
                expected_hash,
            } => {
                let delete = matches!(p, OfficePatch::XlsxDeleteRows { .. });
                let shift = Shift {
                    axis: crate::shift::Axis::Rows,
                    at: *row,
                    count: *count,
                    delete,
                };
                self.shift_cells(i, sheet, shift, expected_hash.as_deref())
            }
            OfficePatch::XlsxInsertCols {
                sheet,
                col,
                count,
                expected_hash,
            }
            | OfficePatch::XlsxDeleteCols {
                sheet,
                col,
                count,
                expected_hash,
            } => {
                let delete = matches!(p, OfficePatch::XlsxDeleteCols { .. });
                let at = crate::a1::letters_to_col(col.trim().trim_start_matches('$'))
                    .ok_or_else(|| invalid(i, format!("bad column {col:?}")))?;
                let shift = Shift {
                    axis: crate::shift::Axis::Cols,
                    at,
                    count: *count,
                    delete,
                };
                self.shift_cells(i, sheet, shift, expected_hash.as_deref())
            }
            OfficePatch::XlsxSetFormulaCaches { entries } => self.set_formula_caches(i, entries),
            OfficePatch::XlsxMergeCells {
                sheet,
                range,
                expected_hash,
            } => self.merge_cells(i, sheet, range, true, expected_hash.as_deref()),
            OfficePatch::XlsxUnmergeCells {
                sheet,
                range,
                expected_hash,
            } => self.merge_cells(i, sheet, range, false, expected_hash.as_deref()),
            OfficePatch::XlsxSetColWidth {
                sheet,
                col,
                width,
                expected_hash,
            } => self.set_col_width(i, sheet, col, *width, expected_hash.as_deref()),
            OfficePatch::XlsxSetRowHeight {
                sheet,
                row,
                height,
                expected_hash,
            } => self.set_row_height(i, sheet, *row, *height, expected_hash.as_deref()),
            OfficePatch::XlsxSetFreezePanes {
                sheet,
                rows,
                cols,
                expected_hash,
            } => self.set_freeze_panes(i, sheet, *rows, *cols, expected_hash.as_deref()),
            OfficePatch::XlsxDeleteSheet {
                sheet,
                expected_hash,
            } => self.delete_sheet(i, sheet, expected_hash.as_deref()),
            OfficePatch::DocxReplaceParagraphText {
                block_index,
                para_id,
                expect_text,
                new_text,
                expected_hash,
            } => self.replace_paragraph_text(
                i,
                *block_index,
                para_id.as_deref(),
                expect_text.as_deref(),
                new_text,
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxReplaceTextRange {
                block_index,
                para_id,
                start,
                end,
                expect_text,
                new_text,
                expected_hash,
                track_changes,
                author,
                date,
            } => self.docx_replace_range(
                i,
                *block_index,
                para_id.as_deref(),
                (*start, *end),
                expect_text,
                new_text,
                expected_hash.as_deref(),
                Tracking {
                    on: *track_changes,
                    author: author.as_deref(),
                    date: date.as_deref(),
                },
            ),
            OfficePatch::DocxSetRunFormat {
                block_index,
                para_id,
                start,
                end,
                expect_text,
                format,
                expected_hash,
            } => self.docx_set_run_format(
                i,
                *block_index,
                para_id.as_deref(),
                (*start, *end),
                expect_text.as_deref(),
                format,
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxSetParagraphStyle {
                block_index,
                para_id,
                style_id,
                alignment,
                bidi,
                numbering,
                line_spacing,
                indent_left_pt,
                expected_hash,
            } => self.docx_set_paragraph_style(
                i,
                *block_index,
                para_id.as_deref(),
                docx_ops::ParagraphChange {
                    style_id: style_id.as_deref(),
                    alignment: *alignment,
                    bidi: *bidi,
                    numbering: *numbering,
                    line_spacing: *line_spacing,
                    indent_left_pt: *indent_left_pt,
                },
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxInsertParagraphAfter {
                block_index,
                text,
                style_id,
                bidi,
                expected_hash,
                track_changes,
                author,
                date,
            } => self.docx_insert_paragraph(
                i,
                *block_index,
                text,
                style_id.as_deref(),
                *bidi,
                expected_hash.as_deref(),
                Tracking {
                    on: *track_changes,
                    author: author.as_deref(),
                    date: date.as_deref(),
                },
            ),
            OfficePatch::DocxDeleteParagraph {
                block_index,
                para_id,
                expect_text,
                expected_hash,
                track_changes,
                author,
                date,
            } => self.docx_delete_paragraph(
                i,
                *block_index,
                para_id.as_deref(),
                expect_text.as_deref(),
                expected_hash.as_deref(),
                Tracking {
                    on: *track_changes,
                    author: author.as_deref(),
                    date: date.as_deref(),
                },
            ),
            OfficePatch::DocxSetTableCellText {
                block_index,
                row,
                col,
                expect_text,
                new_text,
                expected_hash,
                track_changes,
                author,
                date,
            } => self.docx_set_table_cell_text(
                i,
                *block_index,
                (*row, *col),
                expect_text.as_deref(),
                new_text,
                expected_hash.as_deref(),
                Tracking {
                    on: *track_changes,
                    author: author.as_deref(),
                    date: date.as_deref(),
                },
            ),
            OfficePatch::DocxInsertTable {
                after_block,
                rows,
                cols,
                headers,
                expected_hash,
            } => self.docx_insert_table(
                i,
                *after_block,
                (*rows, *cols),
                headers.as_deref(),
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxInsertTableRow {
                block_index,
                at_row,
                expected_hash,
            } => self.docx_table_row(i, *block_index, *at_row, false, expected_hash.as_deref()),
            OfficePatch::DocxDeleteTableRow {
                block_index,
                row,
                expected_hash,
            } => self.docx_table_row(i, *block_index, *row, true, expected_hash.as_deref()),
            OfficePatch::DocxInsertTableCol {
                block_index,
                at_col,
                expected_hash,
            } => self.docx_table_col(i, *block_index, *at_col, false, expected_hash.as_deref()),
            OfficePatch::DocxDeleteTableCol {
                block_index,
                col,
                expected_hash,
            } => self.docx_table_col(i, *block_index, *col, true, expected_hash.as_deref()),
            OfficePatch::DocxInsertHorizontalRule {
                after_block,
                expected_hash,
            } => self.docx_insert_rule(i, *after_block, expected_hash.as_deref()),
            OfficePatch::DocxReplaceTableCellTextRange {
                block_index,
                row,
                col,
                para_index,
                start,
                end,
                expect_text,
                new_text,
                expected_hash,
                track_changes,
                author,
                date,
            } => self.docx_replace_table_cell_range(
                i,
                *block_index,
                (*row, *col),
                *para_index,
                (*start, *end),
                expect_text,
                new_text,
                expected_hash.as_deref(),
                Tracking {
                    on: *track_changes,
                    author: author.as_deref(),
                    date: date.as_deref(),
                },
            ),
            OfficePatch::DocxInsertImage {
                after_block,
                data_base64,
                width_emu,
                height_emu,
                name,
                alt_text,
                expected_hash,
            } => self.docx_insert_image(
                i,
                *after_block,
                data_base64,
                (*width_emu, *height_emu),
                name.as_deref(),
                alt_text.as_deref(),
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxUpdateImage {
                block_index,
                image_index,
                width_emu,
                height_emu,
                alt_text,
                expect_part,
                para_id,
                expected_hash,
            } => self.docx_update_image(
                i,
                (*block_index, *image_index),
                (*width_emu, *height_emu),
                alt_text.as_deref(),
                expect_part.as_deref(),
                para_id.as_deref(),
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxDeleteImage {
                block_index,
                image_index,
                expect_part,
                para_id,
                expected_hash,
            } => self.docx_delete_image(
                i,
                (*block_index, *image_index),
                expect_part.as_deref(),
                para_id.as_deref(),
                expected_hash.as_deref(),
            ),
            OfficePatch::PptxInsertImage {
                slide_index,
                slide_id,
                data_base64,
                x,
                y,
                cx,
                cy,
                name,
                alt_text,
                expected_hash,
            } => self.pptx_insert_image(
                i,
                *slide_index,
                *slide_id,
                data_base64,
                (*x, *y),
                (*cx, *cy),
                name.as_deref(),
                alt_text.as_deref(),
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxSetHyperlink {
                block_index,
                para_id,
                start,
                end,
                expect_text,
                url,
                expected_hash,
            } => self.docx_set_hyperlink(
                i,
                *block_index,
                para_id.as_deref(),
                (*start, *end),
                expect_text,
                url,
                expected_hash.as_deref(),
            ),
            OfficePatch::DocxAcceptRevisions {
                revision_ids,
                author,
                all,
            } => self.docx_settle_revisions(
                i,
                true,
                Chosen {
                    ids: revision_ids.as_deref(),
                    author: author.as_deref(),
                    all: *all,
                },
            ),
            OfficePatch::DocxRejectRevisions {
                revision_ids,
                author,
                all,
            } => self.docx_settle_revisions(
                i,
                false,
                Chosen {
                    ids: revision_ids.as_deref(),
                    author: author.as_deref(),
                    all: *all,
                },
            ),
            OfficePatch::DocxSetTrackRevisions { enabled } => {
                self.docx_set_track_revisions(i, *enabled)
            }
            OfficePatch::DocxAddComment {
                block_index,
                para_id,
                row,
                col,
                para_index,
                start,
                end,
                expect_text,
                author,
                initials,
                date,
                text,
            } => self.docx_add_comment(
                i,
                Place {
                    block: *block_index,
                    para_id: para_id.as_deref(),
                    cell: (*row, *col),
                    para_index: *para_index,
                    range: (*start, *end),
                    expect_text: expect_text.as_deref(),
                },
                Said {
                    author,
                    initials: initials.as_deref(),
                    date: date.as_deref(),
                    text,
                },
            ),
            OfficePatch::DocxReplyComment {
                parent_comment_id,
                author,
                initials,
                date,
                text,
            } => self.docx_reply_comment(
                i,
                parent_comment_id,
                Said {
                    author,
                    initials: initials.as_deref(),
                    date: date.as_deref(),
                    text,
                },
            ),
            OfficePatch::DocxResolveComment {
                comment_id,
                resolved,
            } => self.docx_resolve_comment(i, comment_id, *resolved),
            OfficePatch::DocxDeleteComment {
                comment_id,
                cascade,
            } => self.docx_delete_comment(i, comment_id, *cascade),
            OfficePatch::DocxRemoveHyperlink {
                block_index,
                para_id,
                start,
                end,
                expect_text,
                expected_hash,
            } => self.docx_remove_hyperlink(
                i,
                *block_index,
                para_id.as_deref(),
                (*start, *end),
                expect_text.as_deref(),
                expected_hash.as_deref(),
            ),
            OfficePatch::PptxReplaceShapeText {
                slide_index,
                slide_id,
                shape,
                expect_text,
                new_text,
                expected_hash,
            } => {
                let at =
                    self.locate_shape(i, *slide_index, *slide_id, shape, expected_hash.as_deref())?;
                let current = expect_text
                    .clone()
                    .map_or_else(|| self.shape_text(i, *slide_index, at), Ok)?;
                self.mark_shape(*slide_index, at);
                self.replace_shape_text(i, *slide_index, at, &current, new_text, Blank::HoldsLook)
            }
            OfficePatch::PptxReplaceTextRange {
                slide_index,
                slide_id,
                shape,
                paragraph_index,
                end_paragraph_index,
                start,
                end,
                expect_text,
                new_text,
                expected_hash,
            } => {
                let at =
                    self.locate_shape(i, *slide_index, *slide_id, shape, expected_hash.as_deref())?;
                self.mark_shape(*slide_index, at);
                self.pptx_replace_range(
                    i,
                    *slide_index,
                    at,
                    (*paragraph_index, *start),
                    (end_paragraph_index.unwrap_or(*paragraph_index), *end),
                    expect_text,
                    new_text,
                )
            }
            OfficePatch::PptxSetShapeTransform {
                slide_index,
                slide_id,
                shape,
                x,
                y,
                cx,
                cy,
                rot,
                expected_hash,
            } => {
                let at =
                    self.locate_shape(i, *slide_index, *slide_id, shape, expected_hash.as_deref())?;
                self.pptx_set_transform(i, *slide_index, at, [*x, *y, *cx, *cy], *rot)
            }
            OfficePatch::PptxSetShapeStyle {
                slide_index,
                slide_id,
                shape,
                style,
                expected_hash,
            } => {
                let at =
                    self.locate_shape(i, *slide_index, *slide_id, shape, expected_hash.as_deref())?;
                self.pptx_set_shape_style(i, *slide_index, at, style)
            }
            OfficePatch::PptxAddTextBox {
                slide_index,
                slide_id,
                x,
                y,
                cx,
                cy,
                text,
                name,
                rtl,
                expected_hash,
            } => self.pptx_add_text_box(
                i,
                *slide_index,
                *slide_id,
                [*x, *y, *cx, *cy],
                text,
                name.as_deref(),
                *rtl,
                expected_hash.as_deref(),
            ),
            OfficePatch::PptxDeleteShape {
                slide_index,
                slide_id,
                shape,
                expected_hash,
            } => {
                let at =
                    self.locate_shape(i, *slide_index, *slide_id, shape, expected_hash.as_deref())?;
                self.pptx_delete_shape(i, *slide_index, at)
            }
            OfficePatch::PptxDuplicateSlide {
                slide_index,
                slide_id,
                position,
                expected_hash,
            } => self.pptx_duplicate_slide(
                i,
                *slide_index,
                *slide_id,
                *position,
                expected_hash.as_deref(),
            ),
            OfficePatch::PptxAddSlide {
                position,
                expected_hash,
            } => self.pptx_add_slide(i, *position, expected_hash.as_deref()),
            OfficePatch::PptxDeleteSlide {
                slide_index,
                slide_id,
                expected_hash,
            } => self.pptx_delete_slide(i, *slide_index, *slide_id, expected_hash.as_deref()),
            OfficePatch::PptxReorderSlides {
                slide_ids,
                expected_hash,
            } => self.pptx_reorder_slides(i, slide_ids, expected_hash.as_deref()),
            OfficePatch::PptxAddShape {
                slide_index,
                slide_id,
                preset,
                x,
                y,
                cx,
                cy,
                fill,
                outline_color,
                outline_width_pt,
                text,
                name,
                expected_hash,
            } => self.pptx_add_shape(
                i,
                *slide_index,
                *slide_id,
                pptx_shape_ops::NewShape {
                    preset: *preset,
                    xywh: [*x, *y, *cx, *cy],
                    fill: fill.as_deref(),
                    outline_color: outline_color.as_deref(),
                    outline_width_pt: *outline_width_pt,
                    text: text.as_deref(),
                    name: name.as_deref(),
                },
                expected_hash.as_deref(),
            ),
            OfficePatch::PptxReorderShape {
                slide_index,
                slide_id,
                shape,
                order,
                expected_hash,
            } => {
                let at =
                    self.locate_shape(i, *slide_index, *slide_id, shape, expected_hash.as_deref())?;
                self.pptx_reorder_shape(i, *slide_index, at, *order)
            }
            OfficePatch::PptxDuplicateShape {
                slide_index,
                slide_id,
                shape,
                dx_emu,
                dy_emu,
                expected_hash,
            } => {
                let at =
                    self.locate_shape(i, *slide_index, *slide_id, shape, expected_hash.as_deref())?;
                self.pptx_duplicate_shape(
                    i,
                    *slide_index,
                    at,
                    (
                        dx_emu.unwrap_or(pptx_shape_ops::DUPLICATE_OFFSET),
                        dy_emu.unwrap_or(pptx_shape_ops::DUPLICATE_OFFSET),
                    ),
                )
            }
            OfficePatch::PptxSetSlideBackground {
                slide_index,
                slide_id,
                color,
                expected_hash,
            } => self.pptx_set_background(
                i,
                *slide_index,
                *slide_id,
                color,
                expected_hash.as_deref(),
            ),
        }
    }

    // -- xlsx ---------------------------------------------------------------

    fn set_cell(
        &mut self,
        i: usize,
        sheet: &SheetSelector,
        cell: &str,
        value: Option<CellValue>,
        formula: Option<String>,
        expect: Option<&CellExpectation>,
    ) -> Result<(), PatchError> {
        let at =
            CellRef::parse(cell).map_err(|_| invalid(i, format!("bad cell reference {cell:?}")))?;
        let wb = xlsx::load_workbook(&self.work)?;
        let (_, entry) = wb
            .worksheet(sheet)
            .map_err(|e| precondition(i, e.to_string()))?;
        let (sheet_id, part) = (entry.sheet_id, entry.part.clone());
        self.target_cells.insert((sheet_id, at.to_string()));
        let doc = self.work.xml(&part)?;
        let data = doc
            .root
            .child("sheetData")
            .ok_or_else(|| unsupported(i, "worksheet has no sheetData"))?;

        // Locate the row and the cell (honoring omitted `r`).
        let mut row_el: Option<&Element> = None;
        let mut next_row: Option<&Element> = None;
        let mut prev = 0;
        for row in data.children_named("row") {
            let r = xlsx::row_number(row, prev);
            prev = r;
            if r == at.row {
                row_el = Some(row);
                break;
            }
            if r > at.row {
                next_row = Some(row);
                break;
            }
        }
        let mut cell_el: Option<&Element> = None;
        let mut next_cell: Option<&Element> = None;
        if let Some(row) = row_el {
            let mut prev_col = 0;
            for c in row.children_named("c") {
                let Some(pos) = xlsx::cell_position(c, at.row, prev_col) else {
                    continue;
                };
                prev_col = pos.col;
                if pos.col == at.col {
                    cell_el = Some(c);
                    break;
                }
                if pos.col > at.col {
                    next_cell = Some(c);
                    break;
                }
            }
        }
        let current = cell_el.map(|c| xlsx::parse_cell(c, at, &wb.shared_strings));
        let cur_value = current
            .as_ref()
            .map_or(CellValue::Empty, |c| c.value.clone());
        let cur_formula = current.as_ref().and_then(|c| c.formula.clone());
        let cur_has_formula = current.as_ref().is_some_and(|c| c.has_formula());

        if let Some(exp) = expect {
            if let Some(v) = &exp.value {
                if !values_match(v, &cur_value) {
                    let [holds, want] = describe_pair(&cur_value, v);
                    return Err(precondition(
                        i,
                        format!("{at} holds {holds}, expected {want}"),
                    ));
                }
            }
            if let Some(f) = &exp.formula {
                let f = f.strip_prefix('=').unwrap_or(f);
                let cur = cur_formula.as_deref().unwrap_or("");
                // A shared formula's follower or a data table's anchor: an
                // `<f>` with no text of its own.
                let textless = cur_formula.is_none() && cur_has_formula;
                if textless || cur != f {
                    // Where there is no text to compare, `cur` is empty and
                    // `f` is said from its start.
                    let [has, want] = clipped_pair(cur, f);
                    let shown = if textless {
                        "a shared formula or data table".to_string()
                    } else if cur.is_empty() {
                        "no formula".to_string()
                    } else {
                        format!("={has}")
                    };
                    return Err(precondition(
                        i,
                        format!("{at} has {shown}, expected ={want}"),
                    ));
                }
            }
        }

        // Never cut a shared formula's anchor out from under the cells that
        // follow it, and never write into a data table or a multi-cell
        // array formula (Excel would overwrite or repair them).
        if let Some(c) = &current {
            match (c.formula_type.as_deref(), c.formula_ref.as_deref()) {
                (Some("dataTable"), r) => {
                    return Err(unsupported(
                        i,
                        format!("{at} anchors a data table over {}", r.unwrap_or("?")),
                    ));
                }
                (Some("shared"), Some(r))
                    if RangeRef::parse(r)
                        .map(|r| r.cell_count() > 1)
                        .unwrap_or(true) =>
                {
                    return Err(unsupported(
                        i,
                        format!("{at} anchors a shared formula over {r}"),
                    ));
                }
                _ => {}
            }
        }
        let mut blocked: Option<String> = None;
        xlsx::visit_cells(&doc, &[], |c| {
            if blocked.is_some() {
                return;
            }
            let (Some(t), Some(r)) = (c.formula_type.as_deref(), c.formula_ref.as_deref()) else {
                return;
            };
            if t != "array" && t != "dataTable" {
                return;
            }
            match RangeRef::parse(r) {
                Ok(rng) if rng.contains(at) && (t == "dataTable" || rng.cell_count() > 1) => {
                    let what = if t == "array" {
                        "an array formula"
                    } else {
                        "a data table"
                    };
                    blocked = Some(format!("{at} lies inside {what} over {r}"));
                }
                Err(_) if c.at == at => blocked = Some(format!("{at} anchors a {t} over {r:?}")),
                _ => {}
            }
        });
        if let Some(reason) = blocked {
            return Err(unsupported(i, reason));
        }
        // Table header and totals cells carry the column names Excel keeps
        // in the table part: editing them here would make Excel repair it.
        for (name, rng, header_rows, totals_rows) in sheet_tables(&self.work, &part)? {
            if !rng.contains(at) {
                continue;
            }
            if header_rows > 0 && at.row < rng.start.row.saturating_add(header_rows) {
                return Err(unsupported(
                    i,
                    format!("{at} is a header cell of table {name}"),
                ));
            }
            if totals_rows > 0 && at.row.saturating_add(totals_rows) > rng.end.row {
                return Err(unsupported(
                    i,
                    format!("{at} is a totals cell of table {name}"),
                ));
            }
        }

        // Validate the new content.
        if let Some(v) = &value {
            match v {
                CellValue::Number(n) if !n.is_finite() => {
                    return Err(invalid(i, "numbers must be finite"))
                }
                CellValue::Text(t) => check_text(i, "text", t, 32_767)?,
                CellValue::Error(e) if !is_formula_error(e) => {
                    return Err(invalid(i, format!("{e:?} is not an Excel error value")))
                }
                _ => {}
            }
        }
        if let Some(f) = &formula {
            check_text(i, "formula", f, 8_192)?;
        }

        let value = value.filter(|v| *v != CellValue::Empty);
        let clearing = value.is_none() && formula.is_none();
        let c_name = data.qualify("c");
        let new_cell: Option<String> = {
            let (t, body) = cell_body(data, value.as_ref(), formula.as_deref());
            match cell_el {
                Some(old) => {
                    let addr = at.to_string();
                    let mut set: Vec<(&str, &str)> = vec![("r", addr.as_str())];
                    if let Some(t) = t {
                        set.push(("t", t));
                    }
                    // Keep an empty `<c r=…/>` when the cell carries
                    // formatting, or when a later cell in the row omits `r`
                    // (removing this one would shift it left).
                    let later_implicit = row_el.is_some_and(|row| {
                        row.children_named("c")
                            .any(|c| c.start > old.start && c.attr("r").is_none())
                    });
                    let keep_shell = later_implicit
                        || old
                            .attrs
                            .iter()
                            .any(|a| !matches!(a.name.as_str(), "r" | "t" | "cm" | "vm"));
                    if clearing && !keep_shell {
                        None
                    } else {
                        let tag = old.rebuild_start_tag(&set, &["t", "cm", "vm"], body.is_empty());
                        Some(if body.is_empty() {
                            tag
                        } else {
                            format!("{tag}{body}</{}>", old.name)
                        })
                    }
                }
                None if clearing => None,
                None => {
                    // A new cell takes its row's or column's formatting, as
                    // Excel does when you type into an empty cell.
                    let s_attr = inherited_style(&doc, row_el, at.col)
                        .map(|s| format!(" s=\"{}\"", escape_attr(&s)))
                        .unwrap_or_default();
                    let t_attr = t.map(|t| format!(" t=\"{t}\"")).unwrap_or_default();
                    Some(format!(
                        "<{c_name} r=\"{at}\"{s_attr}{t_attr}>{body}</{c_name}>"
                    ))
                }
            }
        };

        let mut edits = Vec::new();
        match (cell_el, row_el) {
            (Some(old), _) => edits.push(Splice::replace(
                old.start,
                old.end,
                new_cell.clone().unwrap_or_default(),
            )),
            (None, Some(row)) => {
                if let Some(nc) = &new_cell {
                    if row.self_closing {
                        let tag = row.rebuild_start_tag(&[], &["spans"], false);
                        edits.push(Splice::replace(
                            row.start,
                            row.end,
                            format!("{tag}{nc}</{}>", row.name),
                        ));
                    } else {
                        if row.attr("spans").is_some() {
                            edits.push(Splice::replace(
                                row.start,
                                row.open_end,
                                row.rebuild_start_tag(&[], &["spans"], false),
                            ));
                        }
                        let at_pos = next_cell.map_or(row.close_start, |c| c.start);
                        edits.push(Splice::insert(at_pos, nc.clone()));
                    }
                }
            }
            (None, None) => {
                if let Some(nc) = &new_cell {
                    let row_name = data.qualify("row");
                    let row_xml = format!("<{row_name} r=\"{}\">{nc}</{row_name}>", at.row);
                    if data.self_closing {
                        let tag = data.rebuild_start_tag(&[], &[], false);
                        edits.push(Splice::replace(
                            data.start,
                            data.end,
                            format!("{tag}{row_xml}</{}>", data.name),
                        ));
                    } else {
                        let at_pos = next_row.map_or(data.close_start, |r| r.start);
                        edits.push(Splice::insert(at_pos, row_xml));
                    }
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        // Keep the declared dimension covering the new cell.
        if !clearing {
            if let Some(dim) = doc.root.child("dimension") {
                if let Some(r) = dim.attr("ref").and_then(|r| RangeRef::parse(r).ok()) {
                    let grown = r.union(&RangeRef { start: at, end: at });
                    if grown != r {
                        let tag = dim.rebuild_start_tag(
                            &[("ref", &grown.to_string())],
                            &[],
                            dim.self_closing,
                        );
                        edits.push(Splice::replace(dim.start, dim.open_end, tag));
                    }
                }
            }
        }
        let new_bytes = doc.splice(edits)?;
        self.set_part(&part, new_bytes)?;

        let new_formula = formula.is_some();
        if cur_has_formula || new_formula {
            if cur_formula.as_deref() != formula.as_deref()
                || (cur_has_formula && cur_formula.is_none())
            {
                self.formula_changed = true;
            }
            if cur_has_formula && !new_formula {
                self.calc_chain_drops.insert((sheet_id, at));
            }
        }
        if value.as_ref().unwrap_or(&CellValue::Empty) != &cur_value {
            self.values_changed = true;
        }
        Ok(())
    }

    fn rename_sheet(
        &mut self,
        i: usize,
        sheet: &SheetSelector,
        new_name: &str,
    ) -> Result<(), PatchError> {
        validate_sheet_name(i, new_name)?;
        let wb = xlsx::load_workbook(&self.work)?;
        let (_, entry) = wb
            .select(sheet)
            .map_err(|e| precondition(i, e.to_string()))?;
        let old = entry.name.clone();
        if old == new_name {
            return Ok(());
        }
        if wb
            .sheets
            .iter()
            .any(|s| s.rel_id != entry.rel_id && s.name.to_lowercase() == new_name.to_lowercase())
        {
            return Err(invalid(
                i,
                format!("a sheet named {new_name:?} already exists"),
            ));
        }
        let rel_id = entry.rel_id.clone();
        let main = wb.main.clone();
        let worksheets: Vec<String> = wb
            .sheets
            .iter()
            .filter(|s| s.kind == SheetKind::Worksheet)
            .map(|s| s.part.clone())
            .collect();

        // workbook.xml: the sheet's name and the defined names.
        let doc = &wb.doc;
        let mut edits = Vec::new();
        if let Some(list) = doc.root.child("sheets") {
            for s in list.children_named("sheet") {
                if s.attr_prefixed("id") == Some(rel_id.as_str()) {
                    edits.push(Splice::replace(
                        s.start,
                        s.open_end,
                        s.rebuild_start_tag(&[("name", new_name)], &[], s.self_closing),
                    ));
                }
            }
        }
        if let Some(names) = doc.root.child("definedNames") {
            for d in names.children_named("definedName") {
                if let Some(f) = rename_sheet_refs(&d.text(), &old, new_name) {
                    edits.push(replace_inner(d, &escape_text(&f)));
                }
            }
        }
        let bytes = doc.splice(edits)?;
        self.set_part(&main, bytes)?;

        // Formulas, validations, conditional formats and hyperlinks.
        for part in worksheets {
            let Some(doc) = self.work.xml_opt(&part)? else {
                continue;
            };
            let mut edits = Vec::new();
            for e in doc.root.descendants() {
                match e.local_name() {
                    "f" | "formula" | "formula1" | "formula2" if !e.self_closing => {
                        if let Some(f) = rename_sheet_refs(&e.text(), &old, new_name) {
                            edits.push(replace_inner(e, &escape_text(&f)));
                        }
                    }
                    "hyperlink" => {
                        if let Some(f) = e
                            .attr("location")
                            .and_then(|l| rename_sheet_refs(l, &old, new_name))
                        {
                            edits.push(Splice::replace(
                                e.start,
                                e.open_end,
                                e.rebuild_start_tag(&[("location", &f)], &[], e.self_closing),
                            ));
                        }
                    }
                    _ => {}
                }
            }
            if !edits.is_empty() {
                let bytes = doc.splice(edits)?;
                self.set_part(&part, bytes)?;
            }
        }

        // Everything else that can name a sheet: chart series, table column
        // formulas, form-control links, shape text links, pivot sources and
        // the document's list of titles. VML and macro sheets cannot be
        // rewritten safely here: a reference in them refuses the rename.
        let names: Vec<String> = self.work.part_names().map(str::to_string).collect();
        let refers = |data: &[u8]| xlsx_ops::mentions_raw(data, &old);
        for part in names {
            let lower = part.to_ascii_lowercase();
            let is_macro = lower.starts_with("xl/macrosheets/")
                || lower.starts_with("xl/internationalmacrosheets/");
            if lower.ends_with(".vml") || is_macro {
                if let Some(data) = self.work.part(&part) {
                    if refers(data) {
                        return Err(unsupported(
                            i,
                            format!("{part} refers to sheet {old:?} and cannot be rewritten here"),
                        ));
                    }
                }
                continue;
            }
            if !lower.ends_with(".xml") {
                continue;
            }
            let is_chart = lower.contains("/charts/");
            let is_table = lower.starts_with("xl/tables/");
            let is_ctrl = lower.starts_with("xl/ctrlprops/");
            let is_drawing = lower.starts_with("xl/drawings/");
            let is_pivot = lower.contains("/pivotcache/");
            let is_app = lower == "docprops/app.xml";
            if !(is_chart || is_table || is_ctrl || is_drawing || is_pivot || is_app) {
                continue;
            }
            let Some(doc) = self.work.xml_opt(&part)? else {
                continue;
            };
            let mut edits = Vec::new();
            for e in doc.root.descendants() {
                let text_formula = match e.local_name() {
                    "f" => is_chart,
                    "calculatedColumnFormula" | "totalsRowFormula" => is_table,
                    _ => false,
                };
                if text_formula && !e.self_closing {
                    if let Some(f) = rename_sheet_refs(&e.text(), &old, new_name) {
                        edits.push(replace_inner(e, &escape_text(&f)));
                    }
                }
                let attrs: &[&str] = if is_ctrl {
                    &["fmlaLink", "fmlaRange", "fmlaTxbx", "fmlaGroup"]
                } else if is_drawing {
                    &["textlink"]
                } else {
                    &[]
                };
                let mut set: Vec<(&str, String)> = Vec::new();
                for a in attrs {
                    if let Some(f) = e.attr(a).and_then(|v| rename_sheet_refs(v, &old, new_name)) {
                        set.push((a, f));
                    }
                }
                if !set.is_empty() {
                    let set: Vec<(&str, &str)> =
                        set.iter().map(|(a, v)| (*a, v.as_str())).collect();
                    edits.push(Splice::replace(
                        e.start,
                        e.open_end,
                        e.rebuild_start_tag(&set, &[], e.self_closing),
                    ));
                }
                if is_pivot
                    && e.local_name() == "worksheetSource"
                    && e.attr("sheet")
                        .is_some_and(|s| s.to_lowercase() == old.to_lowercase())
                {
                    edits.push(Splice::replace(
                        e.start,
                        e.open_end,
                        e.rebuild_start_tag(&[("sheet", new_name)], &[], e.self_closing),
                    ));
                }
                if is_app && e.local_name() == "TitlesOfParts" {
                    for s in e.descendants_named("lpstr") {
                        if s.text() == old && !s.self_closing {
                            edits.push(replace_inner(s, &escape_text(new_name)));
                        }
                    }
                }
            }
            if !edits.is_empty() {
                let bytes = doc.splice(edits)?;
                self.set_part(&part, bytes)?;
            }
        }
        Ok(())
    }

    /// After all patches: recalculation flag and calculation chain.
    fn finish_workbook(&mut self) -> Result<(), PatchError> {
        if self.work.audit.kind != OfficeKind::Xlsx {
            return Ok(());
        }
        let wb = xlsx::load_workbook(&self.work)?;
        if self.drop_calc_chain || !self.calc_chain_drops.is_empty() {
            if let Some(rel) = wb
                .rels
                .iter()
                .find(|r| r.rel_type.ends_with("/calcChain") && !r.external)
            {
                let chain = rel.target.clone();
                if self.drop_calc_chain {
                    // Cells moved: the chain's positions no longer hold.
                    // Excel rebuilds it on the full recalculation.
                    if self.work.part(&chain).is_some() {
                        self.remove_calc_chain(&chain, &wb.main)?;
                    }
                } else {
                    self.prune_calc_chain(&chain, &wb.main)?;
                }
            }
        }
        let has_formulas = || {
            wb.sheets
                .iter()
                .filter(|s| s.kind == SheetKind::Worksheet)
                .any(|s| self.work.part(&s.part).is_some_and(has_cell_formula))
        };
        let recalc = self.formula_changed || (self.values_changed && has_formulas());
        self.recalc_on_load = recalc;
        if !recalc {
            return Ok(());
        }
        let wb = xlsx::load_workbook(&self.work)?;
        let doc = &wb.doc;
        let edit = match doc.root.child("calcPr") {
            Some(c) if matches!(c.attr("fullCalcOnLoad"), Some("1" | "true")) => None,
            Some(c) => Some(Splice::replace(
                c.start,
                c.open_end,
                c.rebuild_start_tag(&[("fullCalcOnLoad", "1")], &[], c.self_closing),
            )),
            None => {
                const AFTER: [&str; 9] = [
                    "oleSize",
                    "customWorkbookViews",
                    "pivotCaches",
                    "smartTagPr",
                    "smartTagTypes",
                    "webPublishing",
                    "fileRecoveryPr",
                    "webPublishObjects",
                    "extLst",
                ];
                let at = doc
                    .root
                    .elements()
                    .find(|e| AFTER.contains(&e.local_name()))
                    .map_or(doc.root.close_start, |e| e.start);
                Some(Splice::insert(
                    at,
                    format!("<{} fullCalcOnLoad=\"1\"/>", doc.root.qualify("calcPr")),
                ))
            }
        };
        if let Some(edit) = edit {
            let bytes = doc.splice(vec![edit])?;
            self.set_part(&wb.main, bytes)?;
        }
        Ok(())
    }

    fn prune_calc_chain(&mut self, chain: &str, workbook: &str) -> Result<(), PatchError> {
        let Some(doc) = self.work.xml_opt(chain)? else {
            return Ok(());
        };
        let mut edits = Vec::new();
        let mut kept = 0usize;
        let mut effective_i = String::from("1");
        let mut last_kept_i: Option<String> = None;
        for c in doc.root.children_named("c") {
            if let Some(v) = c.attr("i") {
                effective_i = v.to_string();
            }
            let drop = c
                .attr("r")
                .and_then(|r| CellRef::parse(r).ok())
                .zip(effective_i.parse::<u32>().ok())
                .is_some_and(|(r, sid)| self.calc_chain_drops.contains(&(sid, r)));
            if drop {
                edits.push(Splice::replace(c.start, c.end, ""));
                continue;
            }
            kept += 1;
            if c.attr("i").is_none() && last_kept_i.as_deref() != Some(effective_i.as_str()) {
                edits.push(Splice::replace(
                    c.start,
                    c.open_end,
                    c.rebuild_start_tag(&[("i", &effective_i)], &[], c.self_closing),
                ));
            }
            last_kept_i = Some(effective_i.clone());
        }
        if edits.is_empty() {
            return Ok(());
        }
        if kept > 0 {
            let bytes = doc.splice(edits)?;
            return self.set_part(chain, bytes);
        }
        // Nothing left: drop the part, its relationship and content type.
        self.remove_calc_chain(chain, workbook)
    }

    /// Drop the calculation chain: its part, relationship and content type.
    fn remove_calc_chain(&mut self, chain: &str, workbook: &str) -> Result<(), PatchError> {
        self.remove_part(chain);
        let rels_name = rels_part_name(workbook);
        if let Some(rels) = self.work.xml_opt(&rels_name)? {
            let edits: Vec<Splice> = rels
                .root
                .children_named("Relationship")
                .filter(|r| {
                    r.attr("Target")
                        .map(|t| crate::package::resolve_target(workbook, t))
                        .is_some_and(|t| t.eq_ignore_ascii_case(chain))
                })
                .map(|r| Splice::replace(r.start, r.end, ""))
                .collect();
            if !edits.is_empty() {
                let bytes = rels.splice(edits)?;
                self.set_part(&rels_name, bytes)?;
            }
        }
        if let Some(ct) = self.work.xml_opt("[Content_Types].xml")? {
            let target = format!("/{chain}");
            let edits: Vec<Splice> = ct
                .root
                .children_named("Override")
                .filter(|o| {
                    o.attr("PartName")
                        .is_some_and(|p| p.eq_ignore_ascii_case(&target))
                })
                .map(|o| Splice::replace(o.start, o.end, ""))
                .collect();
            if !edits.is_empty() {
                let bytes = ct.splice(edits)?;
                self.set_part("[Content_Types].xml", bytes)?;
            }
        }
        Ok(())
    }

    // -- docx ---------------------------------------------------------------

    fn replace_paragraph(
        &mut self,
        i: usize,
        block_index: usize,
        para_id: Option<&str>,
        expect: &str,
        new_text: &str,
    ) -> Result<(), PatchError> {
        check_text(i, "new text", new_text, 1_000_000)?;
        let loaded = docx::load_document(&self.work)?;
        let doc = &loaded.doc;
        let blocks = docx::body_blocks_guarded(docx::body(doc)?);
        let (p, guard) = blocks
            .get(block_index)
            .copied()
            .ok_or_else(|| precondition(i, format!("block {block_index} does not exist")))?;
        if p.local_name() != "p" {
            return Err(precondition(
                i,
                format!("block {block_index} is a table, not a paragraph"),
            ));
        }
        if let Some(want) = para_id {
            let have = docx::para_id(p);
            if have.as_deref() != Some(want) {
                return Err(precondition(
                    i,
                    format!(
                        "block {block_index} has paragraph id {:?}, expected {:?}",
                        have.as_deref().map(Quoted),
                        Quoted(want)
                    ),
                ));
            }
        }
        if let Some(why) = guard {
            return Err(unsupported(
                i,
                format!("block {block_index} is inside {why}; edit it in the full editor"),
            ));
        }
        // Only plain text is rewritten here: every child of the paragraph
        // and of its runs must be one this patch can carry over exactly.
        let refuse = |what: &str| {
            unsupported(
                i,
                format!("block {block_index} holds {what}; edit it in the full editor"),
            )
        };
        let mut text_runs = Vec::new();
        let mut ref_runs = Vec::new();
        if docx::has_tracked_paragraph_mark(p) {
            return Err(refuse("a tracked paragraph mark"));
        }
        // A run's tracked formatting change would be copied onto the merged
        // run from the first run, or dropped from the others.
        if p.children_named("r").any(docx::has_tracked_run_formatting) {
            return Err(refuse("a tracked formatting change"));
        }
        for c in p.elements() {
            match c.local_name() {
                "pPr" | "bookmarkStart" | "bookmarkEnd" | "commentRangeStart"
                | "commentRangeEnd" | "permStart" | "permEnd" | "proofErr" => {}
                "r" => {
                    let is_ref = c
                        .elements()
                        .any(|e| matches!(e.local_name(), "commentReference" | "annotationRef"));
                    for e in c.elements() {
                        let ok = match e.local_name() {
                            "rPr" => true,
                            "commentReference" | "annotationRef" => true,
                            "t" | "tab" | "lastRenderedPageBreak" => !is_ref,
                            "br" => {
                                !is_ref
                                    && e.attr_prefixed("clear").is_none()
                                    && matches!(
                                        e.attr_prefixed("type"),
                                        None | Some("textWrapping")
                                    )
                            }
                            _ => false,
                        };
                        if !ok {
                            let what = if e.local_name() == "br" {
                                "a page or column break".to_string()
                            } else if is_ref {
                                "a comment reference run with text".to_string()
                            } else {
                                e.name.clone()
                            };
                            return Err(refuse(&what));
                        }
                    }
                    if is_ref {
                        ref_runs.push(c);
                    } else {
                        text_runs.push(c);
                    }
                }
                _ => return Err(refuse(&c.name)),
            }
        }
        let current = docx::paragraph_text(p);
        if current != expect {
            let [current, expect] = quoted_pair(&current, expect);
            return Err(precondition(
                i,
                format!("block {block_index} reads {current}, expected {expect}"),
            ));
        }
        let src = &doc.src;
        let ppr = p.child("pPr").map(|e| e.outer(src)).unwrap_or_default();
        let rpr = text_runs
            .first()
            .and_then(|r| r.child("rPr"))
            .map(|e| e.outer(src))
            .unwrap_or_default();
        let mut starts = String::new();
        let mut ends = String::new();
        for c in p.elements() {
            match c.local_name() {
                "bookmarkStart" | "commentRangeStart" | "permStart" => {
                    starts.push_str(c.outer(src))
                }
                "bookmarkEnd" | "commentRangeEnd" | "permEnd" => ends.push_str(c.outer(src)),
                _ => {}
            }
        }
        let refs: String = ref_runs.iter().map(|r| r.outer(src)).collect();
        let r_name = p.qualify("r");
        let mut run = String::new();
        if !new_text.is_empty() {
            run.push_str(&format!("<{r_name}>{rpr}"));
            let mut buf = String::new();
            let flush = |buf: &mut String, run: &mut String| {
                if !buf.is_empty() {
                    run.push_str(&t_element(&p.qualify("t"), buf));
                    buf.clear();
                }
            };
            for ch in new_text.chars() {
                match ch {
                    '\n' => {
                        flush(&mut buf, &mut run);
                        run.push_str(&format!("<{}/>", p.qualify("br")));
                    }
                    '\t' => {
                        flush(&mut buf, &mut run);
                        run.push_str(&format!("<{}/>", p.qualify("tab")));
                    }
                    c => buf.push(c),
                }
            }
            flush(&mut buf, &mut run);
            run.push_str(&format!("</{r_name}>"));
        }
        let content = format!("{ppr}{starts}{run}{ends}{refs}");
        let edit = if p.self_closing {
            Splice::replace(
                p.start,
                p.end,
                format!(
                    "{}{content}</{}>",
                    p.rebuild_start_tag(&[], &[], false),
                    p.name
                ),
            )
        } else {
            Splice::replace(p.open_end, p.close_start, content)
        };
        let bytes = doc.splice(vec![edit])?;
        self.set_part(&loaded.main, bytes)
    }

    // -- pptx ---------------------------------------------------------------

    fn slide_part(&self, i: usize, slide_index: usize) -> Result<String, PatchError> {
        let deck = pptx::load_deck(&self.work)?;
        deck.slides
            .get(slide_index)
            .map(|s| s.part.clone())
            .ok_or_else(|| precondition(i, format!("slide {slide_index} does not exist")))
    }

    fn replace_shape_text(
        &mut self,
        i: usize,
        slide_index: usize,
        shape_index: usize,
        expect: &str,
        new_text: &str,
        blank: Blank,
    ) -> Result<(), PatchError> {
        check_text(i, "new text", &new_text.replace('\u{b}', "\n"), 1_000_000)?;
        let part = self.slide_part(i, slide_index)?;
        let doc = self.work.xml(&part)?;
        let tree = pptx::sp_tree(&doc).ok_or_else(|| unsupported(i, "slide has no shape tree"))?;
        let shapes = pptx::top_shapes(tree);
        let shape = shapes.get(shape_index).copied().ok_or_else(|| {
            precondition(
                i,
                format!("shape {shape_index} does not exist on slide {slide_index}"),
            )
        })?;
        let tx = shape
            .child("txBody")
            .ok_or_else(|| unsupported(i, format!("shape {shape_index} has no text frame")))?;
        let current = pptx::text_body_text(tx);
        if current != expect {
            let [current, expect] = quoted_pair(&current, expect);
            return Err(precondition(
                i,
                format!("shape {shape_index} reads {current}, expected {expect}"),
            ));
        }
        let edit = text_body_edit(i, &doc, tx, new_text, blank)?;
        let bytes = doc.splice(vec![edit])?;
        self.set_part(&part, bytes)
    }

    fn set_notes(
        &mut self,
        i: usize,
        slide_index: usize,
        expect: Option<&str>,
        new_text: &str,
    ) -> Result<(), PatchError> {
        check_text(i, "new text", &new_text.replace('\u{b}', "\n"), 1_000_000)?;
        let slide = self.slide_part(i, slide_index)?;
        if let Some(notes) = pptx::notes_part(&self.work, &slide)? {
            let doc = self.work.xml(&notes)?;
            let shape = pptx::notes_body(&doc)
                .ok_or_else(|| unsupported(i, "the notes page has no notes placeholder"))?;
            let tx = shape.child("txBody");
            let current = tx.map(pptx::text_body_text).unwrap_or_default();
            if let Some(want) = expect {
                if current != want {
                    let [current, want] = quoted_pair(&current, want);
                    return Err(precondition(
                        i,
                        format!("notes read {current}, expected {want}"),
                    ));
                }
            }
            let edit = match tx {
                Some(tx) => text_body_edit(i, &doc, tx, new_text, Blank::AsFirst)?,
                None => {
                    let a = ns_prefix(
                        &doc.root,
                        "http://schemas.openxmlformats.org/drawingml/2006/main",
                    )
                    .unwrap_or_else(|| "a".into());
                    let body = format!(
                        "<{tx}><{a}:bodyPr/><{a}:lstStyle/>{}</{tx}>",
                        paragraphs_xml(&a, "", "", ["", ""], new_text),
                        tx = shape.qualify("txBody")
                    );
                    if shape.self_closing {
                        return Err(unsupported(i, "the notes placeholder is empty"));
                    }
                    // `p:txBody` comes before the shape's `p:extLst`.
                    let at = shape.child("extLst").map_or(shape.close_start, |x| x.start);
                    Splice::insert(at, body)
                }
            };
            let bytes = doc.splice(vec![edit])?;
            return self.set_part(&notes, bytes);
        }
        if let Some(want) = expect {
            if !want.is_empty() {
                return Err(precondition(
                    i,
                    format!(
                        "slide {slide_index} has no notes, expected {:?}",
                        Quoted(want)
                    ),
                ));
            }
        }
        if new_text.is_empty() {
            return Ok(());
        }
        self.create_notes(i, &slide, new_text)
    }

    fn create_notes(&mut self, i: usize, slide: &str, new_text: &str) -> Result<(), PatchError> {
        let deck = pptx::load_deck(&self.work)?;
        let pres_rels = self.work.rels_for(&deck.main)?;
        let master = pres_rels
            .iter()
            .find(|r| r.rel_type.ends_with("/notesMaster") && !r.external)
            .map(|r| r.target.clone())
            .ok_or_else(|| {
                unsupported(i, "the deck has no notes master to base a notes page on")
            })?;
        let slide_rels_name = rels_part_name(slide);
        let slide_rels = self.work.rels_for(slide)?;
        let rel_base = escape_attr(
            &slide_rels
                .iter()
                .find(|r| r.rel_type.ends_with("/slideLayout"))
                .and_then(|r| r.rel_type.rsplit_once('/'))
                .map_or(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                        .to_string(),
                    |(b, _)| b.to_string(),
                ),
        );

        let notes = self.fresh_part_name("ppt/notesSlides/notesSlide", ".xml");
        let paras = paragraphs_xml("a", "", "", ["", ""], new_text);
        let notes_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:notes xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image Placeholder 1"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes Placeholder 2"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"#
        );
        let notes_rels = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel_base}/notesMaster" Target="{}"/><Relationship Id="rId2" Type="{rel_base}/slide" Target="{}"/></Relationships>"#,
            escape_attr(&relative_target(&notes, &master)),
            escape_attr(&relative_target(&notes, slide)),
        );

        // The slide's relationship to its new notes page.
        let used: HashSet<String> = slide_rels.iter().map(|r| r.id.clone()).collect();
        let mut k = 1;
        while used.contains(&format!("rId{k}")) {
            k += 1;
        }
        let rel = format!(
            r#"<Relationship Id="rId{k}" Type="{rel_base}/notesSlide" Target="{}"/>"#,
            escape_attr(&relative_target(slide, &notes))
        );
        match self.work.xml_opt(&slide_rels_name)? {
            Some(doc) => {
                let edit = if doc.root.self_closing {
                    Splice::replace(
                        doc.root.start,
                        doc.root.end,
                        format!(
                            "{}{rel}</{}>",
                            doc.root.rebuild_start_tag(&[], &[], false),
                            doc.root.name
                        ),
                    )
                } else {
                    Splice::insert(doc.root.close_start, rel)
                };
                let bytes = doc.splice(vec![edit])?;
                self.set_part(&slide_rels_name, bytes)?;
            }
            None => {
                let xml = format!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rel}</Relationships>"#
                );
                self.add_part(&slide_rels_name, xml.into_bytes())?;
            }
        }

        let ct = self.work.xml("[Content_Types].xml")?;
        let override_xml = format!(
            r#"<Override PartName="/{}" ContentType="application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml"/>"#,
            escape_attr(&notes)
        );
        let bytes = ct.splice(vec![Splice::insert(ct.root.close_start, override_xml)])?;
        self.set_part("[Content_Types].xml", bytes)?;
        self.add_part(&notes, notes_xml.into_bytes())?;
        self.add_part(&rels_part_name(&notes), notes_rels.into_bytes())?;
        // The new parts must read back as the notes of this slide.
        if pptx::notes_part(&self.work, slide)?.as_deref() != Some(notes.as_str()) {
            return Err(PatchError::Write(
                "the new notes page did not link to its slide".into(),
            ));
        }
        Ok(())
    }
}

/// The links a run's properties may hold.
const LINKS: [&str; 2] = ["hlinkClick", "hlinkMouseOver"];

/// The end mark of a paragraph written with no words.
#[derive(Clone, Copy, PartialEq)]
enum Blank {
    /// The first paragraph's, as every other one's. `pptx_replace_text` and
    /// `pptx_set_speaker_notes` write this and must go on doing so: the hub
    /// keeps an agent's proposal as its patches and the hash of the file
    /// they gave, and refuses it once they give other bytes.
    AsFirst,
    /// The look of the text, for the paragraph's first words: the editor's
    /// own `pptx_replace_shape_text`, which agents are not offered.
    HoldsLook,
}

/// The edit that replaces a text body's paragraphs, keeping `bodyPr`,
/// `lstStyle` and the first paragraph's and run's properties.
fn text_body_edit(
    i: usize,
    doc: &Document,
    tx: &Element,
    new_text: &str,
    blank: Blank,
) -> Result<Splice, PatchError> {
    if tx.self_closing {
        return Err(unsupported(i, "the text frame is empty"));
    }
    // Only plain text is rewritten here: fields (slide numbers, dates),
    // equations and other content are refused rather than lost.
    let refuse = |what: &str| {
        unsupported(
            i,
            format!("the text holds {what}; edit it in the full editor"),
        )
    };
    // Text is flattened into new runs, so a hyperlink on any run would be
    // lost without a word: refuse it. (The end-of-paragraph properties hold
    // no text; a link there is dropped below.)
    let first_p = tx.child("p");
    for c in tx.elements() {
        match c.local_name() {
            "bodyPr" | "lstStyle" => {}
            "p" => {
                for e in c.elements() {
                    match e.local_name() {
                        "pPr" | "br" | "endParaRPr" => {}
                        "r" => {
                            if let Some(x) = e
                                .elements()
                                .find(|x| !matches!(x.local_name(), "rPr" | "t"))
                            {
                                return Err(refuse(&x.name));
                            }
                            let linked = e.child("rPr").is_some_and(|r| {
                                r.elements().any(|l| LINKS.contains(&l.local_name()))
                            });
                            if linked {
                                return Err(refuse("a hyperlink"));
                            }
                        }
                        "fld" => return Err(refuse("a field")),
                        _ => return Err(refuse(&e.name)),
                    }
                }
            }
            _ => return Err(refuse(&c.name)),
        }
    }
    let src = &doc.src;
    let mut head = String::new();
    for c in tx.elements() {
        if matches!(c.local_name(), "bodyPr" | "lstStyle") {
            head.push_str(c.outer(src));
        }
    }
    let a = first_p
        .and_then(|p| p.prefix().map(str::to_string))
        .or_else(|| {
            ns_prefix(
                &doc.root,
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            )
        })
        .unwrap_or_else(|| "a".into());
    let ppr = first_p
        .and_then(|p| p.child("pPr"))
        .map(|e| e.outer(src))
        .unwrap_or_default();
    // The first run's formatting (never linked, see above), in whichever
    // paragraph it is, is copied to every new run. A body with no run at
    // all (an empty, styled placeholder) gives its first paragraph's end
    // mark's instead, as PowerPoint formats text typed into it: every
    // attribute and child (fill, fonts, underline, caps, spacing) but a
    // hyperlink.
    let first_run = tx.children_named("p").find_map(|p| p.child("r"));
    let rpr = match first_run {
        Some(r) => r
            .child("rPr")
            .map(|e| e.outer(src).to_string())
            .unwrap_or_default(),
        None => first_p
            .and_then(|p| p.child("endParaRPr"))
            .map(|e| text_props_as(e, src, "rPr", &LINKS))
            .unwrap_or_default(),
    };
    let end = first_p
        .and_then(|p| p.child("endParaRPr"))
        .map(|e| outer_without(e, src, &LINKS))
        .unwrap_or_default();
    let blank = first_run
        .and_then(|r| r.child("rPr"))
        .filter(|_| blank == Blank::HoldsLook)
        .map_or_else(
            || end.clone(),
            |e| text_props_as(e, src, "endParaRPr", &LINKS),
        );
    Ok(Splice::replace(
        tx.open_end,
        tx.close_start,
        format!(
            "{head}{}",
            paragraphs_xml(&a, ppr, &rpr, [&end, &blank], new_text)
        ),
    ))
}

/// DrawingML paragraphs for text: `\n` separates paragraphs, `\u{b}`
/// breaks a line within one. Each ends with the mark `end`; one with no
/// words with `blank` ([`Blank`]).
fn paragraphs_xml(a: &str, ppr: &str, rpr: &str, [end, blank]: [&str; 2], text: &str) -> String {
    let mut out = String::new();
    for line in text.split('\n') {
        out.push_str(&format!("<{a}:p>{ppr}"));
        for (k, seg) in line.split('\u{b}').enumerate() {
            if k > 0 {
                out.push_str(&format!("<{a}:br>{rpr}</{a}:br>"));
            }
            if !seg.is_empty() {
                out.push_str(&format!(
                    "<{a}:r>{rpr}<{a}:t>{}</{a}:t></{a}:r>",
                    escape_text(seg)
                ));
            }
        }
        out.push_str(if line.is_empty() { blank } else { end });
        out.push_str(&format!("</{a}:p>"));
    }
    out
}

fn ns_prefix(root: &Element, uri: &str) -> Option<String> {
    root.attrs
        .iter()
        .find(|a| a.value() == uri && a.name.starts_with("xmlns:"))
        .map(|a| a.name["xmlns:".len()..].to_string())
}

/// An element's source without the child elements named `drop`.
fn outer_without(e: &Element, src: &str, drop: &[&str]) -> String {
    let mut out = String::from(&src[e.start..e.open_end]);
    let mut cur = e.open_end;
    for c in e.elements() {
        if drop.contains(&c.local_name()) {
            out.push_str(&src[cur..c.start]);
            cur = c.end;
        }
    }
    if !e.self_closing {
        out.push_str(&src[cur..e.end]);
    }
    out
}

/// A run's properties (`a:rPr`) or a paragraph's end mark (`a:endParaRPr`)
/// as the other, or as itself: the same type, so every attribute and child
/// carries over, without the children named `drop` (a hyperlink, which would
/// turn new text into a link). Built from the element's spans (its start
/// tag, its content, a fresh end tag), so any legal spelling of the end tag
/// (`</a:endParaRPr >`) closes cleanly.
fn text_props_as(e: &Element, src: &str, local: &str, drop: &[&str]) -> String {
    let name = e.qualify(local);
    // The start tag is `<{e.name}` then its attributes (no space may come
    // before the name).
    let mut out = format!("<{name}{}", &src[e.start + 1 + e.name.len()..e.open_end]);
    if e.self_closing {
        return out;
    }
    let mut cur = e.open_end;
    for c in e.elements() {
        if drop.contains(&c.local_name()) {
            out.push_str(&src[cur..c.start]);
            cur = c.end;
        }
    }
    out.push_str(&src[cur..e.close_start]);
    out.push_str(&format!("</{name}>"));
    out
}

/// The style a new cell inherits: its row's when the row is custom
/// formatted, else its column's (`cols/col@style`). The default (`0`) is
/// left implicit.
fn inherited_style(doc: &Document, row: Option<&Element>, col: u32) -> Option<String> {
    let from_row = row
        .filter(|r| matches!(r.attr("customFormat"), Some("1" | "true")))
        .and_then(|r| r.attr("s"));
    let from_col = || {
        doc.root.child("cols").and_then(|cols| {
            cols.children_named("col")
                .find(|c| {
                    let min = c.attr("min").and_then(|v| v.parse::<u32>().ok());
                    let max = c.attr("max").and_then(|v| v.parse::<u32>().ok());
                    matches!((min, max), (Some(a), Some(b)) if a <= col && col <= b)
                })
                .and_then(|c| c.attr("style"))
        })
    };
    from_row
        .or_else(from_col)
        .filter(|s| !s.is_empty() && *s != "0")
        .map(str::to_string)
}

/// A worksheet's tables: name, range, header row count, totals row count.
fn sheet_tables(
    pkg: &OfficePackage,
    sheet_part: &str,
) -> Result<Vec<(String, RangeRef, u32, u32)>, OfficeError> {
    let mut out = Vec::new();
    for r in pkg.rels_for(sheet_part)? {
        if !r.rel_type.ends_with("/table") || r.external {
            continue;
        }
        let Some(t) = pkg.xml_opt(&r.target)? else {
            continue;
        };
        let Some(rng) = t.root.attr("ref").and_then(|v| RangeRef::parse(v).ok()) else {
            continue;
        };
        let count = |name: &str, default: u32| {
            t.root
                .attr(name)
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(default)
        };
        out.push((
            t.root
                .attr("displayName")
                .or_else(|| t.root.attr("name"))
                .unwrap_or_default()
                .to_string(),
            rng,
            count("headerRowCount", 1),
            count("totalsRowCount", 0),
        ));
    }
    Ok(out)
}

fn replace_inner(e: &Element, escaped: &str) -> Splice {
    Splice::replace(e.open_end, e.close_start, escaped.to_string())
}

/// The new `t` attribute and content for a cell.
fn cell_body(
    data: &Element,
    value: Option<&CellValue>,
    formula: Option<&str>,
) -> (Option<&'static str>, String) {
    let q = |n: &str| data.qualify(n);
    let f = formula
        .map(|f| format!("<{0}>{1}</{0}>", q("f"), escape_text(f)))
        .unwrap_or_default();
    let v = |s: &str| format!("<{0}>{1}</{0}>", q("v"), escape_text(s));
    match value {
        None | Some(CellValue::Empty) => (None, f),
        Some(CellValue::Number(n)) => (None, format!("{f}{}", v(&format_number(*n)))),
        Some(CellValue::Bool(b)) => (Some("b"), format!("{f}{}", v(if *b { "1" } else { "0" }))),
        Some(CellValue::Error(e)) => (Some("e"), format!("{f}{}", v(e))),
        Some(CellValue::Text(t)) if formula.is_some() => (Some("str"), format!("{f}{}", v(t))),
        Some(CellValue::Text(t)) => (
            Some("inlineStr"),
            format!("<{0}>{1}</{0}>", q("is"), t_element(&q("t"), t)),
        ),
    }
}

/// A number as `xsd:double` text, shortest round-trip form.
pub(crate) fn format_number(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let a = n.abs();
    if (1e-5..1e15).contains(&a) {
        format!("{n}")
    } else {
        format!("{n:e}")
    }
}

/// Whether a worksheet holds a cell formula: an element named `f` under
/// any prefix (`f`, `x:f`, `ns0:f`) outside an `extLst`, where extensions
/// keep their own formulas (`xm:f`). UTF-16 sheets are decoded first. The
/// scan reads XML events, so comments, CDATA and processing instructions
/// never count as tags and the cost is linear in the sheet. When in doubt
/// (a sheet that does not decode or read) it answers yes: a needless full
/// recalculation is harmless, a missed one is not.
fn has_cell_formula(xml: &[u8]) -> bool {
    let Ok((src, _, _)) = crate::xml::decode("", xml) else {
        return true;
    };
    let mut reader = quick_xml::Reader::from_str(&src);
    let mut ext_depth = 0usize;
    loop {
        match reader.read_event() {
            Err(_) => return true,
            Ok(quick_xml::events::Event::Eof) => return false,
            Ok(quick_xml::events::Event::Start(e)) => match e.local_name().as_ref() {
                "f" if ext_depth == 0 => return true,
                "extLst" => ext_depth += 1,
                _ => {}
            },
            Ok(quick_xml::events::Event::Empty(e)) => {
                if e.local_name().as_ref() == "f" && ext_depth == 0 {
                    return true;
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                if e.local_name().as_ref() == "extLst" {
                    ext_depth = ext_depth.saturating_sub(1);
                }
            }
            Ok(_) => {}
        }
    }
}

/// Numbers match when equal to within a relative 1e-12 (the noise of a
/// decimal round trip), never by an absolute margin that would make every
/// tiny number match every other.
fn values_match(expected: &CellValue, actual: &CellValue) -> bool {
    match (expected, actual) {
        (CellValue::Number(a), CellValue::Number(b)) => {
            a == b || (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
        }
        (CellValue::Text(t), CellValue::Empty) | (CellValue::Empty, CellValue::Text(t)) => {
            t.is_empty()
        }
        _ => expected == actual,
    }
}

/// What a cell holds and what was expected of it, as a reason says them: two
/// texts (or two errors) each where they differ.
fn describe_pair(holds: &CellValue, want: &CellValue) -> [String; 2] {
    match (holds, want) {
        (CellValue::Text(a), CellValue::Text(b)) => quoted_pair(a, b),
        (CellValue::Error(a), CellValue::Error(b)) => clipped_pair(a, b),
        _ => [describe(holds), describe(want)],
    }
}

fn describe(v: &CellValue) -> String {
    match v {
        CellValue::Empty => "nothing".into(),
        CellValue::Number(n) => format_number(*n),
        CellValue::Text(t) => format!("{:?}", Quoted(t)),
        CellValue::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        CellValue::Error(e) => clipped(e),
    }
}

fn validate_sheet_name(i: usize, name: &str) -> Result<(), PatchError> {
    // Excel counts UTF-16 code units.
    let n = name.encode_utf16().count();
    if n == 0 || n > 31 {
        return Err(invalid(
            i,
            "sheet names are 1 to 31 characters (UTF-16 units)",
        ));
    }
    if name.contains([':', '\\', '/', '?', '*', '[', ']']) {
        return Err(invalid(i, "sheet names cannot contain : \\ / ? * [ ]"));
    }
    if name.starts_with('\'') || name.ends_with('\'') {
        return Err(invalid(
            i,
            "sheet names cannot start or end with an apostrophe",
        ));
    }
    if name.eq_ignore_ascii_case("History") {
        return Err(invalid(i, "\"History\" is reserved by Excel"));
    }
    if !is_xml_safe(name) || name.chars().any(char::is_control) {
        return Err(invalid(i, "sheet names cannot contain control characters"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(format_number(1.0), "1");
        assert_eq!(format_number(-2.5), "-2.5");
        assert_eq!(format_number(0.1), "0.1");
        assert_eq!(format_number(1e20), "1e20");
        assert_eq!(format_number(-0.0), "0");
        for n in [1.0, 0.1, 1e20, 123456.789, 1e-7, -3.25e-12] {
            assert_eq!(format_number(n).parse::<f64>().unwrap(), n);
        }
    }

    #[test]
    fn cell_formula_scan_ignores_extension_formulas() {
        assert!(has_cell_formula(
            b"<sheetData><row><c><f>1+1</f></c></row></sheetData>"
        ));
        assert!(has_cell_formula(b"<x:c><x:f t=\"shared\" si=\"0\"/></x:c>"));
        assert!(!has_cell_formula(
            b"<extLst><x14:dataValidation><xm:f>Lists!A1</xm:f></x14:dataValidation></extLst>"
        ));
        assert!(!has_cell_formula(b"<font/><fill/>"));
        assert!(!has_cell_formula(b"<c><fill/><v>1</v></c>"));
    }

    #[test]
    fn cell_formula_scan_takes_any_prefix_and_utf16() {
        // Any prefix the main namespace is bound to.
        assert!(has_cell_formula(
            b"<ns0:worksheet><ns0:sheetData><ns0:row><ns0:c r=\"A1\"><ns0:f>B1*2</ns0:f></ns0:c></ns0:row></ns0:sheetData></ns0:worksheet>"
        ));
        assert!(has_cell_formula(b"<s:c><s:f>1</s:f></s:c>"));
        // A formula after an extension list (closed, or self-closing) counts.
        assert!(has_cell_formula(
            b"<a><x:extLst><x:ext><xm:f>A1</xm:f></x:ext></x:extLst><c><f>1</f></c></a>"
        ));
        assert!(has_cell_formula(b"<a><extLst/><c><f>1</f></c></a>"));
        // A `>` inside a quoted attribute does not end the tag early.
        assert!(!has_cell_formula(
            b"<a><extLst a=\"x>y\"><ext><xm:f>A1</xm:f></ext></extLst></a>"
        ));
        // Tags inside comments, CDATA and processing instructions are not tags.
        assert!(has_cell_formula(
            b"<a><!-- <extLst> --><![CDATA[<extLst>]]><?pi <extLst>?><c><f>1</f></c></a>"
        ));
        assert!(!has_cell_formula(
            b"<a><!-- <f>1</f> --><c><v>1</v></c></a>"
        ));
        let utf16 = |s: &str, le: bool| -> Vec<u8> {
            let mut out = if le {
                vec![0xFF, 0xFE]
            } else {
                vec![0xFE, 0xFF]
            };
            for u in s.encode_utf16() {
                out.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
            }
            out
        };
        for le in [true, false] {
            assert!(has_cell_formula(&utf16("<c r=\"A1\"><f>1+1</f></c>", le)));
            assert!(!has_cell_formula(&utf16("<c r=\"A1\"><v>1</v></c>", le)));
        }
    }

    #[test]
    fn cell_formula_scan_is_linear_on_crafted_comments() {
        for unit in ["<extLst ", "<a"] {
            let n = 256 * 1024 / unit.len();
            let mut sheet = String::from("<worksheet><!--");
            sheet.push_str(&unit.repeat(n));
            sheet.push_str("--><sheetData><row><c><f>1</f></c></row></sheetData></worksheet>");
            let t = std::time::Instant::now();
            assert!(has_cell_formula(sheet.as_bytes()), "{unit}");
            let without = sheet.replace("<f>1</f>", "<v>1</v>");
            assert!(!has_cell_formula(without.as_bytes()), "{unit}");
            // Quadratic scans took over a minute here; linear ones take
            // milliseconds, even unoptimized.
            assert!(
                t.elapsed() < std::time::Duration::from_secs(5),
                "{unit}: {:?}",
                t.elapsed()
            );
        }
    }

    #[test]
    fn expectations() {
        assert!(values_match(
            &CellValue::Number(0.1 + 0.2),
            &CellValue::Number(0.3)
        ));
        assert!(!values_match(
            &CellValue::Number(1.0),
            &CellValue::Number(1.001)
        ));
        assert!(!values_match(
            &CellValue::Number(1e-12),
            &CellValue::Number(2e-12)
        ));
        assert!(values_match(
            &CellValue::Text(String::new()),
            &CellValue::Empty
        ));
        assert!(!values_match(
            &CellValue::Text("a".into()),
            &CellValue::Empty
        ));
    }

    #[test]
    fn sheet_names() {
        assert!(validate_sheet_name(0, "Q1 Plan").is_ok());
        for bad in ["", "a/b", "[x]", "'x", "history", &"x".repeat(32)] {
            assert!(validate_sheet_name(0, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn patch_json_shape() {
        let p: OfficePatch = serde_json::from_str(
            r#"{"op":"xlsx_set_cell","sheet":{"name":"Sheet1"},"cell":"B2","value":{"type":"number","value":42},"expect":{"value":{"type":"empty"}}}"#,
        )
        .unwrap();
        assert!(matches!(p, OfficePatch::XlsxSetCell { .. }));
        let back = serde_json::to_value(&p).unwrap();
        assert_eq!(back["op"], "xlsx_set_cell");
    }
}
