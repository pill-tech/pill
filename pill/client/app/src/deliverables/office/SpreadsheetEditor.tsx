// The built-in spreadsheet editor (`.xlsx`): the workbook drawn by `@p10node/office-engine` from the bytes the session's
// view holds, edited through typed `crates/office` operations. Sheet tabs (add, rename), a formula bar and an inline
// cell editor (values and formulas), formatting (bold, italic, underline, alignment, fill and text colour, number
// format), rows and columns inserted or deleted, find in sheet, and cell or range anchors for notes. Undo, Redo and
// Save are the surface bar's (`OfficeView`); every gesture here stages one undo step.
//
// Formula results are recalculated after each edit (IronCalc, `ironcalcBridge.ts`) and written as the cells' cached
// values, so the grid, Save and Export show them at once; a workbook that asks to be recalculated on open is shown
// recalculated without anything being staged. The foot sums the selection; a list rule (data validation) gives its
// cell a dropdown and refuses other values; the sheet's filter filters the view (the file is never changed by it); the
// fill handle, Cmd/Ctrl+D and Cmd/Ctrl+R fill cells as one undo step.
//
// Sheets parity (Track 1B): the chrome people already know from Google Sheets and Excel. A menu bar (File, Edit, View,
// Insert, Format, Data; one Menus button on a narrow screen), a formatting toolbar of direct icons in Sheets' order
// (history, number formats, text style and colour, alignment and wrapping, sorting and `∑`), a right-click menu on
// cells and on row and column heads, column and row edges that drag (a double-click fits a column), the familiar
// keyboard shortcuts with the clipboard as tab-separated text, and a status bar of Sum, Avg, Count, Min and Max. Every
// edit still goes through the session as one undo step; zoom and gridlines are the view's own.
//
// Sheets 1E (Iter 2C): what the file holds is drawn and written through the engine's Track 1E operations. Each cell's
// font, size, fill, borders and alignment as its style sheet says (the projection's own keys, read back after every
// edit), shown on the toolbar for the active cell; column widths and row heights dragged are written to the file
// (`xlsx_set_col_width`, `xlsx_set_row_height`) and read back from it; borders (a preset at a weight), Merge and
// Unmerge, frozen panes (sticky rows and columns with a rule where they meet the rest), the font's family and size, and
// Delete sheet (never the last one shown). Each is one undo step.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import { Toggle } from "@ui-sdk/solid/toggle";
import { Menu, MenuCheckboxItem, MenuContent, MenuContextTrigger, MenuGroup, MenuGroupLabel, MenuItem, MenuItemIndicator, MenuRadioGroup, MenuRadioItem, MenuShortcut, MenuTrigger, createMenuController } from "@ui-sdk/solid/menu";
import { Menubar } from "@ui-sdk/solid/menubar";
import { saveFileData } from "../../files/download";
import { typingIn } from "../../shell/typing";
import { useDeliverableHost } from "../hostContext";
import { Popover, PopoverClose, PopoverContent, PopoverTitle, PopoverTrigger, createPopoverController } from "@ui-sdk/solid/popover";
import { Ic } from "../../ui";
import { FieldClear } from "../adapters/shared";
import type { DeliverableSurfaceNote } from "../adapterContract";
import { commitChain, idleStage } from "./idleStage";
import { IconTool, StripHome, ToolGroup, ToolSep, watchScrollEnds } from "../ChromeTools";
import { noteSelectorFor, selectorKey as placeKey } from "../types";
import { isOptimisticNote } from "../notes/notesModel";
import { anchorCell, anchorFromCells } from "./anchors";
import MobileFind from "./MobileFind";
import { SESSION_MOST_OPS } from "./editSession";
import { a1Of, colName } from "./engineClient";
import { createEngineProjection } from "./engineProjection";
import { FoldedMenus } from "./FoldedMenus";
import { IronCalcBridge, parseRange, wantsProjection } from "./ironcalcBridge";
import { IronCalcClient } from "./ironcalcClient";
import type { OfficeEditorProps } from "./officeEditor";
import { OFFICE_FONT_CHOICES } from "./officeFonts";
import { addSheetOps, cellInputOps, cellStyleOps, hexColor, nextSheetName, renameSheetOps, sheetNameProblem } from "./officeOps";
import type { CellStyle, OfficePatch } from "./officeTypes";
import { deltaInputs, mergeRows, patchSheet, type PatchEngine } from "./sheetDelta";
import type { SessionView } from "./editSession";
import { GRID_COLS_MOST, cellIndex, cellInput, cellStyle, gridExtent, gridFit, isBold, keptIn, sheetMarkers, sheetOutline, standsLeft, standsRight, styleText, type EngineCell, type EngineRow } from "./sheetModel";
import {
  BORDER_PRESETS,
  SHEET_FONT_SIZES,
  bordersOf,
  borderOps,
  cellFont,
  colWidthOps,
  deleteSheetOps,
  fileSizes,
  fillOf,
  freezeChoiceOf,
  freezeOf,
  freezeOffsets,
  freezeOps,
  growToMerges,
  mergeAt,
  mergeLayout,
  drawnMerges,
  freezeMergeRules,
  anchorToMerge,
  fillMeetsMerges,
  styleFromCss,
  replaceInput,
  keptFor,
  bordersFromCss,
  hintPlace,
  clipArea,
  scrollToShow,
  zoomHintPlace,
  matchAfter,
  workbookOrder,
  type FindOpts,
  formulaRefs,
  functionAt,
  functionHints,
  putFunction,
  putRef,
  refSpot,
  resizeCommits,
  RESIZE_SLOP_PX,
  stepTarget,
  mergeOps,
  mergesMet,
  mergesOf,
  rowHeightOps,
  sheetFontPt,
  stepSheetFont,
  valignOfFile,
  type BorderPreset,
  type BorderWeight,
  type FreezeChoice,
  type SheetFacts,
  CLEAR_FORMAT,
  CURRENCY_FORMAT,
  CellDraft,
  FILTER_SEARCH_FROM,
  FORMAT_CHOICES,
  MAX_FILL_CELLS,
  NUMBER_FORMATS,
  PERCENT_FORMAT,
  QUICK_FUNCTIONS,
  SHEET_MENUS,
  STATS_FROM,
  STRUCTURE_ACTIONS,
  ZOOM_LEVELS,
  alignOf,
  autoFitWidth,
  clampSize,
  clipboardKey,
  colorInput,
  contextMenu,
  currentRegion,
  formatChoice,
  hasHeaderRow,
  keyLabel,
  menuSections,
  minMax,
  moveFormula,
  parseTsv,
  pastePlan,
  primaryStat,
  quickFunctionPlan,
  radioRuns,
  reentryInput,
  selShape,
  sheetKeyAction,
  shownNumber,
  sizeStyle,
  sortPlan,
  statsFull,
  stepDecimals,
  strikeOf,
  structureAllowed,
  structureLabel,
  toTsv,
  valignOf,
  wrapOf,
  type FillBox,
  type MenuEntry,
  type QuickFunction,
  type SheetCommand,
  type SortKey,
  type StatKind,
  type Stretch,
  extendSel,
  extendStep,
  stretchActive,
  fillPlan,
  fillTargetAt,
  filterLabel,
  filterMatches,
  filterWords,
  findAcrossWorkbook,
  findPlace,
  type EngineCall,
  findWordsAcross,
  type SheetMatch,
  hiddenRows,
  keyFill,
  ordered,
  startsTyping,
  visibleRuns,
  statsParts,
  statsWords,
  sumStats,
  structureOps,
  type ColumnFilter,
  type Sel,
  type StructureAction,
} from "./sheetEditorModel";
import { sharedOfficeWasm } from "./wasmClient";
import { stepMatch } from "../findInFile";
import { compareTarget, selectorKey } from "../compareMark";
import "../../i18n/catalogs/en/deliverables";
import { t as tr } from "../../i18n/t";
import "./css/sheet.css";
import "./css/sheet-po2b.css";
import "./sheets-parity.css";

/** Rows drawn per step; "Show more rows" adds another step. */
const ROW_STEP = 200;
/** How long the grid rests after edits drawn alone before its rows are read again whole (`settleRows`), ms. */
const SETTLE_AFTER = 600;

type Sheet = { index: number; name: string };
/** The sheet's own filter (`<autoFilter>`): its cells, the first row its header row. */
type SheetFilter = { range: Sel; cols: number[] };
/** A list rule's values for the selected cell, and what each commits. */
type ListRule = { r: number; c: number; values: string[]; inputs: string[] };
/** A filter list being edited: the column's values and those kept. */
type FilterDraft = { col: number; head: string; values: string[]; keep: Set<string>; query: string; capped: boolean };
/** Runs of shown rows the foot sums at most (one engine call each); past them its figures say `Partial`. */
const STATS_RUNS_MOST = 50;
/** Cells the status bar reads at most for Min and Max (one engine call each); past them it shows neither. */
const MINMAX_MOST = 500;
/** Rows read at most so a view filter knows what it hides; rows under the filter past them are never written. */
const FILTER_ROWS_MOST = 5_000;
const cellsWord = (n: number): string => tr(n === 1 ? "deliverables.sheet.cellOne" : "deliverables.sheet.cellMany", { n: n.toLocaleString("en-US") });
const skippedWord = (n: number): string => tr("deliverables.sheet.skipped", { n: n.toLocaleString("en-US") });
const SHEET_WORDS = {
  get hiddenRows() { return tr("deliverables.sheet.hiddenRows"); },
  get busy() { return tr("deliverables.sheet.busy"); },
  get discardAsk() { return tr("deliverables.save.dropYourUnsavedEdits"); },
  pasteKeys: (mac: boolean) => tr("deliverables.sheet.pasteKeys", { keys: mac ? "⌘V" : "Ctrl+V" }),
  get copyFailed() { return tr("deliverables.sheet.copyFailed"); },
  get sortFiltered() { return tr("deliverables.sheet.sortFiltered"); },
  get sortEmpty() { return tr("deliverables.sheet.sortEmpty"); },
  get sortMoreRows() { return tr("deliverables.sheet.sortMoreRows"); },
  get limit() { return tr("deliverables.sheet.limit", { n: MAX_FILL_CELLS.toLocaleString("en-US") }); },
  get hiddenTarget() { return tr("deliverables.sheet.hiddenTarget"); },
  get decimalsKept() { return tr("deliverables.sheet.decimalsKept"); },
  get sortFormats() { return tr("deliverables.sheet.sortFormats"); },
  get fillMerged() { return tr("deliverables.sheet.fillMerged"); },
  get replacedNone() { return tr("deliverables.sheet.replacedNone"); },
  replaced: (n: number, skipped = 0): string => [tr("deliverables.sheet.replaced", { cells: cellsWord(n) }), ...(skipped ? [skippedWord(skipped)] : [])].join(" · "),
  // Each cause said once, in this order (Review 2 nit): what kept the cells is never guessed at as one.
  replaceSkipped: (n: number, why: readonly SkipWhy[]): string => tr("deliverables.sheet.replaceKept", { skipped: skippedWord(n), why: why.map((w) => tr(`deliverables.sheet.why.${w}`)).join(" · ") }),
  // Replace all over a search that has not read every sheet (Review 1 M4a): what it did, and that the rest is still to do.
  replacedPartial: (n: number, skipped = 0): string => `${SHEET_WORDS.replaced(n, skipped)}${SHEET_WORDS.unfinishedTail}`,
  get replaceUnfinished() { return tr("deliverables.sheet.replaceUnfinished"); },
  // A search that has not read every sheet, its matches all kept or unchanged (Wave 5C m3): the rest is still to do.
  get unfinishedTail(): string { return ` · ${tr("deliverables.sheet.unfinished")}`; },
  get sortNumbers() { return tr("deliverables.sheet.sortNumbers"); },
} as const;
/** What keeps a found cell from Replace: a formatted number, a formula with Formulas off, a cell changed since it was found, one not read. */
type SkipWhy = "formatted" | "formula" | "changed" | "unread";
const SKIP_ORDER: readonly SkipWhy[] = ["formatted", "formula", "changed", "unread"];
/** The platform's modifier: the menus show ⌘ on a Mac and an iPad, Ctrl elsewhere. */
const MAC = typeof navigator !== "undefined" && /Mac|iP(hone|ad|od)/.test(navigator.platform || navigator.userAgent);
/**
 * What Cut or Copy put on the clipboard from this sheet: its text, where it came from (`rows`: the rows it took, a
 * view filter's hidden ones left out), its cells as typed, whether it moves on paste, and the edit generation it was
 * taken at (a later edit makes it stale, Review 1 P1-2).
 */
type Clip = { text: string; sheet: string; from: Sel; rows: number[]; inputs: Promise<string[][]>; cut: boolean; gen: number };
/**
 * What one drawn row's cells read of the grid's state, folded to that row (itm_01MABYYD, waves/active #48442): the
 * columns of the selection (`s0..s1`, empty when `s0 > s1`), the cell that takes Tab (`f`), the one typed in (`e`),
 * the one with a list (`l`), the fill handle's (`k`), the refused one (`b`), and the fill's preview (`p0..p1`); -1
 * where none is in this row. For the selection's ring: whether the row is its first (`t`), how many rows drawn are left to
 * its last (`d`, 0 for more than a merge spans) and how far in its sides stand (`i`, `ringAt`). A cell reads only its
 * row's marks, so a pick, a keystroke's commit or a save's busy spell wakes the rows it changes and not every cell of the
 * grid.
 */
type RowMarks = { s0: number; s1: number; f: number; e: number; l: number; k: number; b: number; p0: number; p1: number; t: number; d: number; i: number };
const sameMarks = (a: RowMarks, b: RowMarks) => a.s0 === b.s0 && a.s1 === b.s1 && a.f === b.f && a.e === b.e && a.l === b.l && a.k === b.k && a.b === b.b && a.p0 === b.p0 && a.p1 === b.p1 && a.t === b.t && a.d === b.d && a.i === b.i;
/** One row's cells as the engine drew them, the same while every cell's value, style and kind are. */
const sameRowCells = (a: ReadonlyMap<number, EngineCell> | undefined, b: ReadonlyMap<number, EngineCell> | undefined) => {
  if (a === b) return true;
  if (!a || !b || a.size !== b.size) return false;
  for (const [c, x] of a) {
    const y = b.get(c);
    if (!y || x.length !== y.length) return false;
    for (let i = 0; i < x.length; i++) if (x[i] !== y[i] && JSON.stringify(x[i]) !== JSON.stringify(y[i])) return false;
  }
  return true;
};
/**
 * Plain data read again from the engine after every edit (its styles, formats, sheets, merges): the same while it says
 * the same, so a redraw of equal data never re-runs every cell that reads it.
 */
const sameData = <T,>(a: T, b: T) => a === b || JSON.stringify(a) === JSON.stringify(b);

/** How a cell asked into view is scrolled when it is not: as `scrollIntoView` to its nearest edge, or as a focus does (a
 *  cell's, or a text field's: the inline editor's input). */
type RevealHow = "nearest" | "focus" | "field";
/** How long the grid goes without a scroll event to be at rest, ms: past the gaps a slow page leaves in a coasting one. */
const COAST_REST = 120;
type Edges = { top: number; right: number; bottom: number; left: number };
/**
 * A cell nothing need scroll to show (N1b): its box grown by its scroll margins lies inside its scroller's scrollport
 * (half a pixel spared for rounding), and it shows whole through every scroller around it and the window. What
 * `scrollIntoView` to the nearest edge would leave as it is; anything else is scrolled as before.
 */
const cellInView = (cell: Edges, port: Edges | null, margin: Edges, shown: number) =>
  !!port &&
  shown >= 0.99 &&
  cell.top - margin.top >= port.top - 0.5 &&
  cell.left - margin.left >= port.left - 0.5 &&
  cell.bottom + margin.bottom <= port.bottom + 0.5 &&
  cell.right + margin.right <= port.right + 0.5;
/**
 * A cell's scroll margins (sheet-po2b.css keeps cells clear of the row heads and the far edges), scaled by `zoom`.
 * `settleReveal` passes the zoom drawn floored at 100% (`Math.max(1, zoom / 100)`): below 100% the margins come out
 * larger than drawn, so a cell near an edge may be revealed again (a scroll that moves nothing), never one missed.
 */
const scrollMargins = (el: Element, zoom: number): Edges => {
  const s = getComputedStyle(el);
  const px = (v: string) => (parseFloat(v) || 0) * zoom;
  return { top: px(s.scrollMarginTop), right: px(s.scrollMarginRight), bottom: px(s.scrollMarginBottom), left: px(s.scrollMarginLeft) };
};

/**
 * How far a scroller moves for `box` to stand whole in `clear`, the part of it nothing sticks over: to its nearest edge
 * on each axis. Where it is the larger: to its start with `toStart`, else nowhere. Nothing where `clear` is empty (panes
 * as large as the scroller).
 */
const moveInto = (box: Edges, clear: Edges, toStart = true): { x: number; y: number } => {
  const along = (a: number, b: number, lo: number, hi: number) => {
    const by = hi <= lo ? 0 : b - a > hi - lo ? (toStart ? a - lo : 0) : a < lo ? a - lo : b > hi ? b - hi : 0;
    return Math.abs(by) < 0.5 ? 0 : by;
  };
  return { x: along(box.left, box.right, clear.left, clear.right), y: along(box.top, box.bottom, clear.top, clear.bottom) };
};

/** Where a scroller is scrolled to; the grid's own, how far its table alone (`ends`) lets it go on each axis too. */
type Spot = { left: number; top: number; ends?: { x: number; y: number } };
/**
 * Whether the grid's scroller went from `was` to `now` by the table's own layout, never by anyone's scroll. On each axis
 * it moved: back from past the table's end and no further than to it, as the room past it went (a pixel spared for
 * rounding); or by no more than the table's own size changed, to the whole pixel, where that is a line's rounding (2px at
 * most). At 150% zoom the table stands 0.66px taller with row 1 active, and WebKit moves the grid 1px for it.
 */
const heldBack = (was: Spot | undefined, now: Spot): boolean => {
  if (!was?.ends || !now.ends) return false;
  const axis = (from: number, to: number, endWas: number, end: number) => {
    const [a, b] = [Math.abs(from), Math.abs(to)];
    if (Math.abs(b - a) < 0.5) return "still";
    return (b < a && b >= end - 1) || Math.abs(b - a) <= Math.min(2, Math.ceil(Math.abs(end - endWas))) ? "held" : "moved";
  };
  const [x, y] = [axis(was.left, now.left, was.ends.x, now.ends.x), axis(was.top, now.top, was.ends.y, now.ends.y)];
  return x !== "moved" && y !== "moved" && (x === "held" || y === "held");
};

/** A cell read from the engine: what writes it back, its raw value, its kind (`number`, `string`, `date`, `empty`…). */
type CellRead = { input: string; value: string; type: string };
const EMPTY_CELL: CellRead = { input: "", value: "", type: "empty" };
/** What a scroller shows, in the viewport: its border box less its borders and its scrollbars (`clientLeft`/`clientWidth`). */
function clientBox(el: Element | null | undefined): { left: number; top: number; right: number; bottom: number } | null {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  const left = r.left + el.clientLeft;
  const top = r.top + el.clientTop;
  return { left, top, right: left + el.clientWidth, bottom: top + el.clientHeight };
}

type Box = Edges & { width: number; height: number };
/**
 * What a box the browser tells of `table` (the grid, under its own CSS `zoom`), or of anything in it, is multiplied by to
 * be in the viewport's px, as its scroller's box is: 1, or the zoom in WebKit 18 and before (iOS 17 and 18), which tells
 * every edge there over the zoom (itm_01MAH8C9VPPNSSMJ5YATQEPF5Q). Known by the table's own width, which `offsetWidth`
 * gives unzoomed everywhere. Reads nothing at 100%.
 */
function boxScale(table: HTMLElement | null | undefined): number {
  const z = Number(table?.style.zoom) || 1;
  if (!table || z === 1) return 1;
  const own = table.offsetWidth;
  const told = table.getBoundingClientRect().width;
  return own > 0 && Math.abs(told - own) < Math.abs(told - own * z) ? z : 1;
}
const scaledBox = (b: Box, k: number): Box => (k === 1 ? b : { left: b.left * k, top: b.top * k, right: b.right * k, bottom: b.bottom * k, width: b.width * k, height: b.height * k });
/** The box of `el`, `table` or something in it, in the viewport's px in every browser. */
const boxOf = (el: Element, table: HTMLElement | null | undefined): Box => scaledBox(el.getBoundingClientRect(), boxScale(table));

/** The axes a cell sticks along (`freezeCss`: a frozen pane's, but a merge that runs past it): no scroll moves it there. */
function sticksAlong(cell: Element): { across: boolean; down: boolean } {
  const s = getComputedStyle(cell);
  const sticks = s.position === "sticky";
  return { across: sticks && s.left !== "auto", down: sticks && s.top !== "auto" };
}

/**
 * What of the grid's scroller nothing sticks over: its own box less the column and row heads and the frozen panes, inside
 * the window. `k`: the grid's `boxScale`.
 */
function clearRoom(table: HTMLElement, frozen: { rows: number; cols: number }, k: number): Edges | null {
  const port = clientBox(table.parentElement);
  if (!port) return null;
  const clear = { left: port.left, top: port.top, right: Math.min(port.right, window.innerWidth), bottom: Math.min(port.bottom, window.innerHeight) };
  // Each head's own box, where it sticks now (a hidden row's is empty): the corner's covers both ways, a frozen row's
  // head reaches further down, a frozen column's further across.
  const heads = ["thead th.dlv-corner", ...Array.from({ length: frozen.rows }, (_, r) => `tbody tr[data-r="${r}"]>th`), ...Array.from({ length: frozen.cols }, (_, c) => `thead th[data-col="${c}"]`)];
  for (const head of heads) {
    const b = table.querySelector(head)?.getBoundingClientRect();
    if (!b?.width || !b.height) continue;
    clear.left = Math.max(clear.left, b.right * k);
    clear.top = Math.max(clear.top, b.bottom * k);
  }
  return clear;
}

/**
 * How far the grid's scroller moves for a cell (`el`, or the one an open editor is in) to show whole in its `clearRoom`. A
 * cell that sticks itself is already where it shows on that axis: it never moves the grid. One larger than the room on an
 * axis shows from its start with `toStart`, else moves nothing on it.
 */
function clearOffset(el: HTMLElement, table: HTMLElement | null | undefined, frozen: { rows: number; cols: number }, toStart = true): { x: number; y: number } {
  const cell = el.closest<HTMLElement>("td[data-cell]");
  const k = boxScale(table);
  const clear = table && cell && clearRoom(table, frozen, k);
  if (!clear) return { x: 0, y: 0 };
  const by = moveInto(scaledBox(cell.getBoundingClientRect(), k), clear, toStart);
  const on = sticksAlong(cell);
  return { x: on.across ? 0 : by.x, y: on.down ? 0 : by.y };
}

/** How far a finger goes on the fill handle before it is a drag, not a tap. */
const FILL_SLOP_PX = 8;
/** How far a finger's hold on the fill handle reaches each way from its middle: 44px across, at the zoom. */
const FILL_REACH = 22;
/**
 * Where a finger takes hold of the fill handle, in the viewport's px: `box`, and `rects` in it, never over each other. All
 * of its reach round the handle's middle (`x`, `y`) inside `room`, but for what is seen there and pressed for itself: a
 * badge or a list button of another cell (`others`), and of its own cell's quarter all, where one of that cell's stands in
 * it (`own`): what is left there is a sliver. The handle's own square (`square`) is its own whatever reaches over it. Null
 * where its middle is out of `room`: scrolled under the panes or the heads.
 */
function fillReach(o: { x: number; y: number; z: number; square: Edges; cell: Edges; room: Edges; own: readonly Edges[]; others: readonly Edges[] }): { box: Edges; rects: Edges[] } | null {
  const { x, y, room } = o, by = FILL_REACH * o.z;
  if (x < room.left - 1 || x > room.right + 1 || y < room.top - 1 || y > room.bottom + 1) return null;
  const within = (a: Edges, b: Edges): Edges => ({ left: Math.max(a.left, b.left), top: Math.max(a.top, b.top), right: Math.min(a.right, b.right), bottom: Math.min(a.bottom, b.bottom) });
  const some = (a: Edges) => a.right > a.left && a.bottom > a.top;
  const box = within({ left: x - by, top: y - by, right: x + by, bottom: y + by }, room);
  if (!some(box)) return null;
  // The handle is at the cell's end: its right, or right to left its left.
  const atRight = (o.cell.left + o.cell.right) / 2 < x;
  const quarter = { left: atRight ? x - by : x, top: y - by, right: atRight ? x : x + by, bottom: y };
  const holes = [...o.others, ...(o.own.some((b) => some(within(b, quarter))) ? [quarter] : [])].map((b) => within(b, box)).filter(some);
  const square = within(o.square, box);
  const cuts = (a: "left" | "top", b: "right" | "bottom") => [...new Set([box, square, ...holes].flatMap((e) => [e[a], e[b]]))].sort((m, n) => m - n);
  const [xs, ys] = [cuts("left", "right"), cuts("top", "bottom")];
  const rects: Edges[] = [];
  for (let j = 0; j + 1 < ys.length; j++) {
    let run: Edges | null = null;
    for (let i = 0; i + 1 < xs.length; i++) {
      const [cx, cy] = [(xs[i]! + xs[i + 1]!) / 2, (ys[j]! + ys[j + 1]!) / 2];
      const on = (e: Edges) => cx > e.left && cx < e.right && cy > e.top && cy < e.bottom;
      if (!on(square) && holes.some(on)) run = null;
      else if (run) run.right = xs[i + 1]!;
      else rects.push((run = { left: xs[i]!, top: ys[j]!, right: xs[i + 1]!, bottom: ys[j + 1]! }));
    }
  }
  return { box, rects };
}

/**
 * Calls `then` each time the screen's density changes (the window dragged to another display, no size of its own changed),
 * until the function returned is called. A query answers for one density alone: each change asks anew.
 */
function watchDensity(then: () => void): () => void {
  let query: MediaQueryList | null = null;
  const changed = () => {
    ask();
    then();
  };
  const ask = () => {
    query?.removeEventListener?.("change", changed);
    query = typeof window.matchMedia === "function" ? window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`) : null;
    query?.addEventListener?.("change", changed);
  };
  ask();
  return () => {
    query?.removeEventListener?.("change", changed);
    query = null;
  };
}

/** Whether any of `cell` shows in the grid's `clearRoom` (along an axis it sticks on, it always does). */
function showsClear(cell: HTMLElement | null, table: HTMLElement | null | undefined, frozen: { rows: number; cols: number }): boolean {
  const k = boxScale(table);
  const clear = table && cell && clearRoom(table, frozen, k);
  if (!clear) return false;
  const b = scaledBox(cell.getBoundingClientRect(), k);
  const on = sticksAlong(cell);
  return (on.across || (b.right > clear.left && b.left < clear.right)) && (on.down || (b.bottom > clear.top && b.top < clear.bottom));
}
/**
 * The axes a browser's own scroll to `cell` leaves the grid where it stands on: those it sticks along, and, for a `still`
 * one, those it is larger than its `clearRoom` on while any of it shows there. A browser brings such a cell's far end to the
 * scroller's edge, its scroll margin past it, or in WebKit 18 its start.
 */
function holdsAlong(cell: HTMLElement, table: HTMLElement, frozen: { rows: number; cols: number }, still: boolean): { across: boolean; down: boolean } {
  const on = sticksAlong(cell);
  if (!still) return on;
  const k = boxScale(table);
  const clear = clearRoom(table, frozen, k);
  if (!clear) return on;
  const b = scaledBox(cell.getBoundingClientRect(), k);
  const stays = (from: number, to: number, lo: number, hi: number) => hi > lo && to - from > hi - lo && to > lo && from < hi;
  return { across: on.across || stays(b.left, b.right, clear.left, clear.right), down: on.down || stays(b.top, b.bottom, clear.top, clear.bottom) };
}
/** How far a cell's list hangs from its button, and stays in from the window's edges, px. */
const [LIST_GAP, LIST_EDGE] = [6, 8];
const VALIGNS = [
  { id: "v-top", get label() { return tr("deliverables.ed.top"); }, icon: "i-v-top" },
  { id: "v-center", get label() { return tr("deliverables.ed.middle"); }, icon: "i-v-center" },
  { id: "v-bottom", get label() { return tr("deliverables.ed.bottom"); }, icon: "i-v-bottom" },
] as const;

/**
 * How far to scroll the row of sheet tabs (added to its `scrollLeft`, which runs the same physical way in either direction
 * of writing) so `tab` stands inside the row's own `scroll-padding`: clear of its fades, and of Add sheet and More. One
 * wider than that room is set at its start. 0 when it is in already; the row's own ends stop it short.
 */
function tabShift(row: HTMLElement, tab: Element): number {
  const c = getComputedStyle(row), px = (v: string) => parseFloat(v) || 0;
  const start = px(c.scrollPaddingInlineStart), end = px(c.scrollPaddingInlineEnd), rtl = c.direction === "rtl";
  const r = row.getBoundingClientRect(), t = tab.getBoundingClientRect();
  const lo = r.left + (rtl ? end : start), hi = r.right - (rtl ? start : end);
  if (t.width > hi - lo) return rtl ? t.right - hi : t.left - lo;
  return t.left < lo ? t.left - lo : t.right > hi ? t.right - hi : 0;
}

export default function SpreadsheetEditor(props: OfficeEditorProps) {
  const proj = createEngineProjection();
  const [phase, setPhase] = createSignal<"opening" | "ready" | "error">("opening", { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });
  /** Every sheet of the workbook (hidden ones too): a new sheet's name must be free of all of them. */
  const [allNames, setAllNames] = createSignal<string[]>([], { ownedWrite: true, equals: sameData });
  const [sheets, setSheets] = createSignal<Sheet[]>([], { ownedWrite: true, equals: sameData });
  /** The sheet in view, by name: kept across every reopen after an edit. */
  const [activeName, setActiveName] = createSignal<string | null>(null, { ownedWrite: true });
  const [active, setActive] = createSignal(0, { ownedWrite: true });
  const [rows, setRows] = createSignal<EngineRow[]>([], { ownedWrite: true });
  const [rowsMost, setRowsMost] = createSignal(ROW_STEP, { ownedWrite: true });
  const [styles, setStyles] = createSignal<Record<string, string | number>[]>([], { ownedWrite: true, equals: sameData });
  /** Each style's number format (`formats[i]` for `styles[i]`): what a fill copies with a cell's look (Iter 3B). */
  const [formats, setFormats] = createSignal<string[]>([], { ownedWrite: true, equals: sameData });
  /** The workbook's default font (its first font, as the projection says it): what a cell with no font of its own shows. */
  const [baseFont, setBaseFont] = createSignal<Record<string, string | number>>({}, { ownedWrite: true, equals: sameData });
  /** The Borders tool's line weight (thin or medium), kept across presses. */
  const [borderWeight, setBorderWeight] = createSignal<BorderWeight>("thin", { ownedWrite: true });
  const [sel, setSel] = createSignal<Sel | null>(null, { ownedWrite: true });
  /**
   * The cell being typed into, the text it held and the text typed, read from plain fields (`CellDraft`): the signals
   * below only draw them. An Enter that commits and moves then stages one step, never two (`#18966` P2-4).
   */
  const cd = new CellDraft();
  /** Cell commits not landed yet: the draft flag stays up until the last of them has, as a document's and a deck's do. */
  const landing = commitChain(() => syncDraft());
  /** The formula bar's text (and the inline editor's, while one is open), as drawn. */
  const [draft, setDraft] = createSignal("", { ownedWrite: true });
  const [inline, setInline] = createSignal<{ r: number; c: number } | null>(null, { ownedWrite: true });
  /** Draws what `cd` holds now. */
  const drawDraft = () => {
    setDraft(cd.text);
    setInline(cd.open ? { ...cd.open } : null);
    syncDraft();
  };
  const typeDraft = (text: string) => {
    // Typed into the formula bar (no inline editor open): its edit begins on the active cell, with what it holds now.
    if (!cd.open) {
      const a = untrack(activeAt);
      if (a) cd.barTyped(a.r, a.c);
      opening = null;
    }
    askAgain();
    cd.text = text;
    setDraft(text);
    syncDraft();
    draftStage.poke();
  };
  const [renaming, setRenaming] = createSignal<{ name: string; text: string } | null>(null, { ownedWrite: true });
  const [query, setQuery] = createSignal("", { ownedWrite: true });
  /** Find's matches across the workbook, in its order from the sheet it began on, and which is current. */
  const [found, setFound] = createSignal<{ query: string; view: number; matches: SheetMatch[]; complete: boolean; at: number } | null>(null, { ownedWrite: true });
  const [stats, setStats] = createSignal<{ count: number; sum: number; numericCount: number; partial: boolean } | null>(null, { ownedWrite: true });
  /** Each sheet's own filter, by index, once the engine has read the sheet (null: it has none). */
  const [sheetFilters, setSheetFilters] = createSignal<ReadonlyMap<number, SheetFilter | null>>(new Map(), { ownedWrite: true });
  /** The view filter on the sheet in view: columns limited to some values. It hides rows; the file is never changed. */
  const [viewFilter, setViewFilter] = createSignal<ColumnFilter[]>([], { ownedWrite: true });
  const [filterDraft, setFilterDraft] = createSignal<FilterDraft | null>(null, { ownedWrite: true });
  /** Read again at each redraw: the same list again never draws its items anew under the focus. */
  const [rule, setRule] = createSignal<ListRule | null>(null, { ownedWrite: true, equals: sameData });
  const [ruleOpen, setRuleOpen] = createSignal(false, { ownedWrite: true });
  /** Whether the cell whose list opened last is wider than the room the heads and panes leave (`listAnchor`). */
  const [listWide, setListWide] = createSignal(false, { ownedWrite: true });
  const listMenu = createMenuController();
  /** The cell whose entry a list rule refused last (`aria-invalid`). */
  const [invalid, setInvalid] = createSignal<{ r: number; c: number } | null>(null, { ownedWrite: true });
  const [fillPreview, setFillPreview] = createSignal<Sel | null>(null, { ownedWrite: true });
  const filterPop = createPopoverController<number>();
  /** The surface's host: where a phone's Find goes (`findBarMount`). */
  const host = useDeliverableHost();
  // Sheets parity: the view's own settings (never written to the file), the status bar's lead figure, the right-click
  // menu's target, the clipboard and the session's undo and redo counts (for the menus' Undo and Redo).
  const [gridlines, setGridlines] = createSignal(true, { ownedWrite: true });
  const [formulaBar, setFormulaBar] = createSignal(true, { ownedWrite: true });
  const [zoom, setZoom] = createSignal<number>(100, { ownedWrite: true });
  const [statPick, setStatPick] = createSignal<StatKind>("sum", { ownedWrite: true });
  const [clip, setClip] = createSignal<Clip | null>(null, { ownedWrite: true });
  /** Column widths and row heights a drag set, per sheet (by name): px at 100%. */
  const [sizes, setSizes] = createSignal<ReadonlyMap<string, { cols: ReadonlyMap<number, number>; rows: ReadonlyMap<number, number> }>>(new Map(), { ownedWrite: true });
  const [hist, setHist] = createSignal({ staged: 0, redo: 0 }, { ownedWrite: true });
  /** Min and Max of the selection, from the engine's raw values (null: not every number was read). */
  const [mm, setMm] = createSignal<{ min: number; max: number } | null>(null, { ownedWrite: true });
  /**
   * The session's edit generation: it moves on every edit staged, undone, redone or dropped. A Cut or Copy is stamped
   * with it, and one that no longer matches is stale (Review 1 P1-2): its mark goes, a cut is no longer a move, and its
   * cells as read are never pasted (the clipboard's text still is, as text from elsewhere).
   */
  let editGen = 0;
  /** A copy being pasted clear of its own cells: it stays on (re-stamped), as Excel keeps copy mode across pastes. */
  let keepCopy: Sel | null = null;
  if (props.api.session) {
    const st = props.api.session.state;
    setHist({ staged: st.staged, redo: st.redo });
    onCleanup(
      props.api.session.subscribe((s) => {
        editGen++;
        setHist({ staged: s.staged, redo: s.redo });
        const k = untrack(clip);
        if (k) setClip(keepCopy && k.from === keepCopy && !k.cut ? { ...k, gen: editGen } : null);
      }),
    );
  }
  let findInput: HTMLInputElement | undefined;
  // The toolbar may go (a save, a conflict): Cmd/Ctrl+F never focuses a field no longer drawn (Review 1 M13).
  onCleanup(() => (findInput = undefined));

  // Formula results: recalculated after each staged edit, undo or redo (the session's post-apply pass), and for a
  // read-only view whose file asks for it. The worker starts with the first workbook that has a formula; it is ended,
  // its model freed, when this editor goes (closing the file, another revision).
  const bridge = new IronCalcBridge(sharedOfficeWasm(), () => new IronCalcClient());
  const offPostApply = props.compact ? () => undefined : (props.api.session?.setPostApply(bridge.postApply) ?? (() => undefined));
  onCleanup(() => {
    offPostApply();
    bridge.dispose();
  });

  let grid: HTMLTableElement | undefined;
  let dragFrom: { r: number; c: number } | null = null;
  /**
   * The cell Shift stretches the selection from, and the selection that stretch made: while the selection is still
   * that one, the next Shift+click or Shift+Arrow pivots on the same cell (a merge taken in never moves it).
   */
  let shiftFrom: Stretch | null = null;
  let listening = false;
  let firstOpen = true;
  /** True while Find moves to a match on another sheet: that sheet's load keeps the matches. */
  let finding = false;
  /** The latest request of each kind; an answer to an older one is dropped. */
  const latest = { sheet: 0, cell: 0, stats: 0, list: 0, view: 0, drawn: 0, notedLists: 0, filter: 0 };

  const sheet = () => sheets().find((s) => s.index === active()) ?? { index: active(), name: activeName() ?? "Sheet1" };
  const sheetLocked = () => props.api.locked().has(`sheet:${sheet().name}`);
  /** The tools and the formula bar are drawn. */
  const tooled = () => props.api.canEdit() && !props.compact;
  /**
   * Typing and committing a cell: open even while an edit is being applied (the session stages edits in order), so
   * fast entry never loses keys (`#18966` P2-5).
   */
  const typable = () => tooled() && !sheetLocked();
  /**
   * Which chrome is drawn: the edit strip where the file may be edited here at all, the View-only strip else. Never
   * `tooled`, which a save in flight turns off: a save never flashes View only nor takes Save from under the focus.
   */
  const chromeEdit = () => props.api.mayEdit() && !props.compact;
  /** A structural edit (rows, columns, sheets, formats) may be staged now: not while another is being applied. */
  const editable = () => typable() && !props.api.busy();

  const fail = (e: unknown) => {
    setError(e instanceof Error ? e.message : String(e));
    setPhase("error");
  };

  async function loadSheet(index: number): Promise<boolean> {
    const c = proj.client();
    if (!c) return false;
    const token = ++latest.sheet;
    if (index !== untrack(active)) {
      shiftFrom = null;
      // The refused mark names a cell of the sheet left: the same address here never shows it.
      setInvalid(null);
      setSel(null);
      // Another sheet: a formula bar's edit on the last one is over (its Escape never writes back here).
      cd.barDone();
      // Nor does its text wait there for the first cell picked. An editor still open keeps its words.
      opening = null;
      dropJumpScroll();
      if (!cd.open) {
        cd.leave();
        drawDraft();
      }
      // Find stepping onto another sheet keeps its matches (`runFind` moves there itself).
      if (!finding) setFound(null);
      setViewFilter([]);
      setScan({ rows: [], to: 0 });
      setRule(null);
      setStats(null);
    }
    setActive(index);
    const name = untrack(sheets).find((s) => s.index === index)?.name;
    if (name) setActiveName(name);
    await c.call("xlsx.load", index);
    const from = untrack(proj.opened);
    const block = await c.call("xlsx.block", index, 0, untrack(rowsMost) - 1);
    if (token !== latest.sheet || proj.client() !== c) return false;
    setRows(block.rows as unknown as EngineRow[]);
    rowsDrawn(index);
    rowsLanded(from, block.complete);
    props.onOutlineChange?.(sheetOutline(untrack(sheets), index));
    return true;
  }

  /** The sheet in view read again as the engine parses it (a block read early comes back short). */
  async function refreshSheet(index: number): Promise<void> {
    const c = proj.client();
    if (!c || index !== untrack(active)) return;
    const token = ++latest.sheet;
    const from = untrack(proj.opened);
    const block = await c.call("xlsx.block", index, 0, untrack(rowsMost) - 1);
    if (token !== latest.sheet || proj.client() !== c) return;
    setRows(block.rows as unknown as EngineRow[]);
    rowsDrawn(index);
    rowsLanded(from, block.complete);
  }

  /**
   * The hash of the bytes the engine holds once all asked of it is done: what an edit must have been made on to be typed
   * into it (`drawDelta`). Null while that is not known, and while an open is on its way: the rows drawn are still those of
   * the bytes before it, so an edit made meanwhile is opened whole with it.
   */
  let engineAt: string | null = null;
  /** Opens asked of the engine so far: an edit typed into an earlier one is drawn by the open after it. */
  let opens = 0;
  /** Formulas ran since the rows were last read whole: they are read again once edits rest. */
  let unsettled = false;
  /** Cells changed by edits drawn alone, what follows them (`followDelta`) not read yet. */
  const unfollowed: { r: number; c: number }[] = [];
  let settling: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(settling));

  /** Opens bytes (`hash`: theirs) in the engine and draws the sheet in view; false when a newer open overtook it. */
  async function draw(bytes: Uint8Array, hash: string, turn: number): Promise<boolean> {
    const open = ++opens;
    engineAt = null;
    unsettled = false;
    unfollowed.length = 0;
    clearTimeout(settling);
    const info = await proj.open(bytes, untrack(() => props.deliverable.name));
    if (info && open === opens) engineAt = hash;
    if (turn !== latest.view) return false;
    if (!info) {
      const why = proj.error();
      if (why) fail(new Error(why));
      return false;
    }
    latest.drawn = turn;
    if (info.kind !== "xlsx" || !info.xlsx) throw new Error(tr("deliverables.sheet.notWorkbook"));
    const c = proj.client();
    if (c && !listening) {
      listening = true;
      c.on("xlsx:progress", (p) => {
        const pr = p as { sheet?: number; done?: boolean; filter?: { range: Sel; cols: number[] } | null };
        if (typeof pr.sheet !== "number") return;
        if (pr.done && "filter" in pr) {
          const next = new Map(untrack(sheetFilters));
          next.set(pr.sheet, pr.filter ? { range: ordered(pr.filter.range), cols: [...pr.filter.cols] } : null);
          setSheetFilters(next);
        }
        void refreshSheet(pr.sheet).catch(() => undefined);
      });
    }
    setStyles(info.xlsx.styles as unknown as Record<string, string | number>[]);
    setFormats([...(info.xlsx.formats ?? [])]);
    setBaseFont((info.xlsx.baseFont ?? {}) as unknown as Record<string, string | number>);
    setAllNames(info.xlsx.sheets.map((s) => s.name));
    const shown = info.xlsx.sheets.filter((s) => !s.hidden).map((s) => ({ index: s.index, name: s.name }));
    setSheets(shown);
    const want = untrack(activeName);
    const pick = shown.find((s) => s.name === want) ?? (firstOpen ? shown.find((s) => s.index === info.xlsx!.active) : undefined) ?? shown[0];
    firstOpen = false;
    if (!pick) throw new Error(tr("deliverables.sheet.noSheet"));
    setActiveName(pick.name);
    await loadSheet(pick.index);
    setPhase("ready");
    // The formula bar follows what the cell now holds. Words being typed there stay (edits are applied while typing goes
    // on: a redraw never overwrites a draft not yet sent): what the cell holds now is only kept under them, for Escape.
    // Not once their sheet is renamed: under its new name the cell counts as another (`CellDraft.at`), and they would go.
    // A cell not read yet is always asked for: what is typed over it stays, and what it holds is filled in under that.
    // The foot's figures and the cell's list follow the new values too.
    const s = untrack(sel);
    const a = untrack(activeAt);
    if (a && (!cd.heldKnown || (!cd.open && (cd.text === cd.held || cd.isAt(untrack(sheet).name, a.r, a.c))))) void loadDraft(a.r, a.c, true);
    if (s) {
      void loadStats(s);
      void loadList(s, false);
    }
    // Values may have changed under the filter: what it hides is read again.
    if (untrack(viewFilter).length > 0) void scanFilter();
    return true;
  }

  // The view's bytes, drawn: opened in the engine on first show and again after every staged edit, undo or redo. A
  // view whose file asks to be recalculated on open (formulas written with no results, say) is drawn as it is, then
  // again recalculated: nothing is staged for it, so the session stays clean. Keyed on a memo (effects never compare,
  // `engineering/solid-2-ui-hazards` §1): a session update that keeps the view (a save landing by itself) draws nothing
  // again, and never turns a Find or Replace all still reading the workbook stale, so what it found is still replaced.
  // An edit of a few plain cells is typed into the workbook the engine holds instead, and its rows alone drawn again
  // (`drawDelta`).
  const viewNow = createMemo(() => props.api.view());
  createEffect(
    viewNow,
    (view) => {
      const turn = ++latest.view;
      void (drawDelta(view, turn) ?? drawView(view, turn)).catch(fail);
    },
  );
  /** A view opened in the engine and drawn whole. */
  async function drawView(view: SessionView, turn: number): Promise<void> {
    if (!(await draw(view.bytes, view.inspection.base_hash, turn))) return;
    if (!wantsProjection(view)) {
      viewOpened(view.bytes, view.bytes);
      // An editable workbook with formulas: IronCalc starts now, so the first edit never waits for its module.
      if (!props.compact && untrack(props.api.canEdit)) bridge.warm(view);
      return;
    }
    // A view that will not be edited here (a card, Compare, an old revision) ends its worker once drawn.
    const fresh = await bridge.project(view, { release: props.compact || !untrack(props.api.canEdit) });
    if (fresh && turn === latest.view) await draw(fresh.bytes, fresh.inspection.base_hash, turn);
    if (turn === latest.view) viewOpened(view.bytes, fresh?.bytes ?? view.bytes);
  }
  /**
   * An edit drawn alone (`sheetDelta.ts`): typed into the workbook the engine holds, the rows it changed read back and put
   * among those drawn. Null, with nothing asked of the engine, where it can't be: the view is then opened whole, as it is
   * once the engine is found to hold anything else than the file does. Edits made one after another are each typed in, in
   * order, whichever is the latest by the time they are drawn.
   */
  function drawDelta(view: SessionView, turn: number): Promise<void> | null {
    const delta = view.delta;
    const cl = proj.client();
    // On the very bytes the engine holds, and the sheet in view, its rows all read; a view filter reads every row again.
    if (!delta || !cl || props.compact || engineAt !== delta.from || untrack(phase) !== "ready") return null;
    const index = untrack(active);
    if (untrack(sheet).name !== delta.sheet || rowsOf !== index || !rowsFrom || rowsFrom !== untrack(proj.opened) || untrack(viewFilter).length > 0) return null;
    // The rows drawn end one short of `rowsMost` (`loadSheet`'s block is up to its last row, not with it).
    const to = untrack(rowsMost) - 1;
    const looks = untrack(formats);
    const inputs = deltaInputs(delta, untrack(rows), looks, to);
    if (!inputs) return null;
    engineAt = view.inspection.base_hash;
    clearTimeout(settling);
    const open = opens;
    return patchSheet(cl as unknown as PatchEngine, index, delta, inputs, () => untrack(rows), looks, to).then((got) => {
      // Opened again since: that draws this edit too.
      if (open !== opens || proj.client() !== cl) return;
      // Not as the file has it, or another sheet or more rows asked for meanwhile: the latest view, whole.
      if (!got || untrack(active) !== index || untrack(rowsMost) - 1 !== to) return drawView(untrack(viewNow), latest.view);
      proj.adopt(view.bytes);
      setRows(got.rows as EngineRow[]);
      rowsDrawn(index);
      rowsLanded(view.bytes, true);
      unsettled ||= got.recalc;
      // A newer edit is on its way: what follows an edit is read once, after it, for both.
      unfollowed.push(...delta.cells, ...delta.results);
      if (turn !== latest.view) return;
      latest.drawn = turn;
      followDelta();
      viewOpened(view.bytes, view.bytes);
      if (unsettled) settling = setTimeout(() => void settleRows(index).catch(() => undefined), SETTLE_AFTER);
    });
  }
  /** What `draw` reads again after an edit, as far as the edit reaches it: the bar's text, the foot's figures, the list. */
  function followDelta() {
    const changed = unfollowed.splice(0);
    const s = untrack(sel);
    const a = untrack(activeAt);
    if (a && (!cd.heldKnown || (!cd.open && (cd.text === cd.held || cd.isAt(untrack(sheet).name, a.r, a.c)) && changed.some((x) => x.r === a.r && x.c === a.c)))) void loadDraft(a.r, a.c, true);
    if (!s) return;
    const o = ordered(s);
    if (changed.some((x) => x.r >= o.r0 && x.r <= o.r1 && x.c >= o.c0 && x.c <= o.c1)) void loadStats(s);
    if (hasListRules()) void loadList(s, false);
  }
  /**
   * The sheet's rows read again once edits rest, every row that says the same kept: a formula the engine calculates and
   * IronCalc says did not change (one of the few functions the two differ on) is then drawn as the workbook opened shows it.
   */
  async function settleRows(index: number): Promise<void> {
    const cl = proj.client();
    if (!cl || index !== untrack(active)) return;
    const [token, open, view] = [latest.sheet, opens, latest.view];
    const to = untrack(rowsMost) - 1;
    const block = await cl.call("xlsx.block", index, 0, to);
    // (A newer view settles itself, or opens the workbook again: these rows may be older than it.)
    if (token !== latest.sheet || open !== opens || view !== latest.view || proj.client() !== cl || !block.complete) return;
    unsettled = false;
    const was = untrack(rows);
    const next = mergeRows(was, block.rows as unknown as EngineRow[], [[0, to]]);
    if (next === was) return;
    setRows(next as EngineRow[]);
    rowsDrawn(index);
    const s = untrack(sel);
    if (s) void loadStats(s);
  }
  // A view drawn read-only that may be edited later in the same mount (a proposal accepted in place: the same revision,
  // now the head) warms IronCalc as it turns editable, so the first edit after Accept never waits for its module either.
  createEffect(
    () => !props.compact && props.api.mayEdit(),
    (on, was) => {
      if (on && was === false) bridge.warm(untrack(props.api.view));
    },
  );

  // ------------------------------------------------------------------------------------------------- the grid

  const cells = createMemo(() => cellIndex(rows()));
  /**
   * The cell being typed in, as it was drawn when its editor opened, and drawn so until it closes. A pause saves the
   * words typed so far into the cell (`draftStage`): drawn with them, its column would grow and its words change sides
   * under the keys. After Escape it is kept until what the cell held is drawn again (`letKeptGo`), so the words saved
   * meanwhile never show.
   */
  const [kept, setKept] = createSignal<{ sheet: number; r: number; c: number; cell: EngineCell | undefined } | null>(null, { ownedWrite: true });
  /** Escape's text is written back: the kept cell goes once the rows holding it are drawn. */
  let keptDue = false;
  /** The view last opened in the engine, and the bytes opened for it (with its formulas' results, where it has any). */
  let openedView: { view: Uint8Array; bytes: Uint8Array } | null = null;
  /** The bytes the rows drawn were read from, all of them in. */
  let rowsFrom: Uint8Array | null = null;
  function keepDrawn(r: number, c: number) {
    keptDue = false;
    const index = untrack(active);
    const k = untrack(kept);
    // Opened again before it was let go: what is drawn is what was kept.
    if (k && k.sheet === index && k.r === r && k.c === c) return;
    setKept({ sheet: index, r, c, cell: untrack(() => cellAt(r, c)) });
  }
  function letKeptGo() {
    // The view opened is not its rows drawn: `loadSheet` gives way to a newer read of them, still on its way.
    if (!keptDue || openedView?.view !== untrack(props.api.view).bytes || rowsFrom !== openedView.bytes) return;
    keptDue = false;
    setKept(null);
  }
  function viewOpened(view: Uint8Array, bytes: Uint8Array) {
    openedView = { view, bytes };
    letKeptGo();
  }
  function rowsLanded(from: Uint8Array | null, complete: boolean) {
    rowsFrom = complete ? from : null;
    letKeptGo();
  }
  /** A row's cells as they are drawn: as the engine gives them, but the kept one. */
  const cellsOf = (r: number) => {
    const row = cells().get(r);
    const k = kept();
    return k && k.r === r && k.sheet === active() ? keptIn(row, k.c, k.cell) : row;
  };
  // Edge to edge (Iter 1.6): the grid draws at least as many default columns and rows as fill its scroller at the zoom
  // in force, so the paper meets the canvas's right and bottom edges; empty cells past the data are cells like any other.
  const [gridEl, setGridEl] = createSignal<HTMLTableElement | null>(null, { ownedWrite: true });
  const [wrapW, setWrapW] = createSignal(0, { ownedWrite: true });
  const [wrapH, setWrapH] = createSignal(0, { ownedWrite: true });
  const fingers = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;
  createEffect(
    () => (props.compact ? null : (gridEl()?.parentElement ?? null)),
    (wrap) => {
      if (!wrap || typeof ResizeObserver === "undefined") return;
      // What is in view of the scroller, never its content's size: a scroller a layout lets grow with its table would
      // feed each measure back as more columns and rows (the grid would run away to its caps). Clipped to the window too.
      // Where the scroller's view ended last time: a shrink that cuts off the active cell it showed is undone below.
      let foot: number | null = null;
      const ro = new ResizeObserver(() => {
        const r = wrap.getBoundingClientRect();
        setWrapW(Math.round(Math.min(wrap.clientWidth, Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0)))));
        setWrapH(Math.round(Math.min(wrap.clientHeight, Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0)))));
        const was = foot;
        foot = r.top + wrap.clientTop + wrap.clientHeight;
        if (was !== null && foot < was - 0.5) keepActiveShown(wrap, r.top + wrap.clientTop, was, foot);
      });
      ro.observe(wrap);
      return () => ro.disconnect();
    },
  );
  // Kept while what they say is the same: a file panel's edge dragged resizes the scroller every frame, and a fresh
  // object each time would redraw every row's columns and measure the frozen panes again for nothing (#38683).
  const fit = createMemo(
    () => {
      const z = Math.max(0.25, zoom() / 100);
      return gridFit(wrapW(), wrapH(), z, fingers);
    },
    { equals: (a, b) => a.cols === b.cols && a.rows === b.rows },
  );
  const extent = createMemo(() => gridExtent(rows(), rowsMost(), props.compact ? undefined : fit()), {
    equals: (a, b) => a.rows === b.rows && a.cols === b.cols && a.colsCut === b.colsCut,
  });
  // Kept while every cell holds the same notes (the same records), so notes read again unchanged never re-run every cell.
  const markers = createMemo(() => sheetMarkers(props.notes, sheet().name, props.revision?.id), {
    equals: (a, b) => a === b || (a.size === b.size && [...a].every(([k, ns]) => { const ms = b.get(k); return !!ms && ms.length === ns.length && ns.every((n, i) => n === ms[i]); })),
  });
  /**
   * The noted cells of the sheet in view that have a list rule (`"r:c"`). They keep the list button's room at rest
   * (`has-list-rule`, deliverables.css), so selecting one, which shows the button, never widens its column nor moves
   * the columns beside it (#46857 Minor 1); not in a column with a width of its own, which never moves and would only
   * lose the words that room is taken from (#52189). Read each time the engine has opened new bytes (`proj.version()`:
   * the first open, every edit) and on a sheet switch, a cell at a time, and only on a sheet with notes where cells are
   * typed in: a sheet with none asks the engine nothing. Never before the engine is there: the notes may match first (a
   * first sheet named "Sheet1", `sheet()`'s own fallback), and nothing would ask again (#55880 P2-1). An answer for
   * older bytes or another sheet is dropped.
   */
  const [notedLists, setNotedLists] = createSignal<ReadonlySet<string>>(new Set(), {
    ownedWrite: true,
    equals: (a, b) => a === b || (a.size === b.size && [...a].every((k) => b.has(k))),
  });
  const notedListsAsk = createMemo(() => {
    const keys = typable() && proj.client() ? [...markers().keys()].sort().join(",") : "";
    return keys ? `${proj.version()}|${active()}|${keys}` : "";
  });
  createEffect(notedListsAsk, (ask) => {
    const token = ++latest.notedLists;
    const cl = proj.client();
    if (!ask || !cl) return void setNotedLists(new Set<string>());
    const index = untrack(active);
    void Promise.all(
      [...untrack(markers).keys()].map(async (k) => {
        const [r = -1, c = -1] = k.split(":").map(Number);
        const got = await cl.call("xlsx.listValues", index, r, c).catch(() => null);
        return got && got.values.length > 0 ? k : null;
      }),
    ).then((hits) => {
      if (token !== latest.notedLists || proj.client() !== cl) return;
      setNotedLists(new Set(hits.filter((k): k is string => !!k)));
    });
  });
  const cellAt = (r: number, c: number) => cells().get(r)?.get(c);
  /**
   * The selection's active cell: the cell Shift stretched it from while it is still that stretch (a merge taken in may
   * reach past the anchor both ways, so its first corner is another cell), else its first corner.
   */
  const shiftAnchor = (s: Sel) => stretchActive(s, shiftFrom);
  /** The active cell of the selection, if any: what the formula bar, Enter, F2 and typing act on, and what has focus. */
  const activeAt = () => {
    const s = sel();
    return s ? shiftAnchor(s) : null;
  };
  /**
   * The cell that takes Tab: the selection's active cell (its far corner kept), else the first cell, so the grid is
   * reachable by keyboard.
   */
  const focusCell = (): Sel => {
    const s = sel();
    if (!s) return { r0: 0, c0: 0, r1: 0, c1: 0 };
    const a = shiftAnchor(s);
    return a.r === s.r0 && a.c === s.c0 ? s : { r0: a.r, c0: a.c, r1: s.r1, c1: s.c1 };
  };
  const range = () => {
    const s = sel();
    return s ? ordered(s) : null;
  };
  const rangeA1 = () => {
    const r = range();
    return r ? a1Of(r.r0, r.c0, r.r1, r.c1) : null;
  };
  const selCss = () => {
    const s = sel();
    const a = s ? shiftAnchor(s) : null;
    const cell = a ? cellAt(a.r, a.c) : undefined;
    return cell ? styles()[cell[2]] : undefined;
  };

  // Iter 2C: what the file itself says of the sheet in view (crates/office's summary, read again after every edit,
  // undo and redo): its columns' widths and rows' heights, its merged cells and its frozen panes.
  const facts = createMemo((): SheetFacts | null => {
    const name = sheet().name;
    return props.api.view().inspection.workbook?.sheets.find((x) => x.name === name) ?? null;
  });
  // Read again after every edit: kept while they say the same, so an edit that changed no merge never runs the grid's
  // merge layout again, nor one that changed no frozen pane wakes the panes' measure through `frozen`. That measure still
  // runs after an edit with panes frozen, on purpose: `measureFreeze` tracks `rows()` then, since an edit can change a row's height.
  const merges = createMemo(() => mergesOf(facts()), { equals: sameData });
  const frozen = createMemo(() => freezeOf(facts()), { equals: (a, b) => a.rows === b.rows && a.cols === b.cols });
  /** The active cell's font, as the toolbar reads it back: its own family and size, else the workbook's default. */
  const selFont = () => cellFont(selCss(), baseFont());
  /** The selection meets a merged range: the Merge tool shows pressed and unmerges. */
  const mergedHere = () => mergesMet(range(), merges()).length > 0;


  /** Selects a range and scrolls to `scrollTo` (its far corner by default; null keeps the scroll, as a head's press does). */
  async function pick(picked: Sel, scrollTo: { r: number; c: number } | null = { r: picked.r1, c: picked.c1 }) {
    // A cell a merge covers is never the selection: its merge is, anchored on its top-left (Iter 2C R1), however it came
    // to be picked (Find, a fill, a programmatic pick).
    const next = anchorToMerge(picked, liveMerges());
    opening = null;
    dropJumpScroll();
    if (cd.open) void commitInline();
    else if (cd.dirty) {
      // The formula bar's words not yet staged go into the cell they were typed for (`#52765` P2-1): `commitBar` reads the
      // active cell now, still the one left, and ends the bar's edit and its pause; `take` makes the words what that cell
      // holds at once, so neither a flush nor the page hidden while this pick's `loadDraft` is on its way writes them into
      // the cell picked.
      void commitBar();
      // Not written (the sheet turned view-only meanwhile): the words go with the edit, never into the cell picked. Drawn
      // now: the same cell picked again keeps its text, and the words (and the view's unsaved mark) would stay.
      if (cd.text !== cd.held) {
        cd.text = cd.held;
        drawDraft();
      }
    } else {
      // Nothing typed: the pick still ends the bar's edit, the same cell picked again too (m2), and its armed pause (m3).
      // A save landing redraws through `loadDraft` alone.
      draftStage.cancel();
      cd.barDone();
    }
    setSel(next);
    setInvalid(null);
    closeList({ r: next.r0, c: next.c0 });
    void loadList(next);
    if (!props.compact) {
      const first = cellAt(Math.min(next.r0, next.r1), Math.min(next.c0, next.c1));
      const anchor = anchorFromCells(sheet().name, next.r0, next.c0, next.r1, next.c1, first?.[1] || undefined);
      if (anchor) props.onSelectAnchor(anchor);
    }
    void loadStats(next);
    if (scrollTo) scrollToCell(scrollTo.r, scrollTo.c);
    // The active cell's text: the anchor a Shift stretch keeps, never a far corner a merge pushed the range's first to.
    const a = shiftAnchor(next);
    await loadDraft(a.r, a.c);
  }

  /** The latest read of the active cell's text, while it is on its way. */
  let reading: Promise<unknown> | null = null;
  /**
   * Enter, F2 or a double-click on a cell not read yet: its editor opens as its text lands, whichever read brings it.
   * Nothing waits on it, so nothing hangs: a pick, another sheet, a key typed, Escape or a failed read just clears it.
   */
  let opening: { r: number; c: number } | null = null;
  /** The pause came while the cell was not read yet and saved nothing: it starts again as the read lands. */
  let heldOff = false;
  /**
   * The formula bar's text for a cell, from the engine; an answer for an older pick or another sheet is dropped. The cell
   * before's text goes at once, so it never shows under this cell's address nor opens in its editor. Keys typed while
   * the read was on its way stay, over what the cell held (`CellDraft.loaded`); a redraw's read (`keepTyping`) of a cell
   * already read only brings what the cell holds now under them (`CellDraft.reread`).
   */
  async function loadDraft(r: number, c: number, keepTyping = false): Promise<void> {
    const moved = cd.move(untrack(sheet).name, r, c);
    if (moved) drawDraft();
    const cl = proj.client();
    if (!cl || !tooled()) {
      // Nothing is read while the tools are away (a conflict). A pick still counts: a read for the cell before never lands
      // here, nor is it waited for as if it were this cell's. A redraw of the same cell leaves its pick's read to land.
      if (moved || !keepTyping) {
        latest.cell++;
        reading = null;
      }
      return;
    }
    const token = ++latest.cell;
    // The engine holds everything written so far (every commit landed, and opened in it): only then may this answer
    // replace a text already known.
    const upToDate = !landing.active() && latest.drawn === latest.view;
    const written = commits;
    const sheetIdx = untrack(active);
    const asked = cl.call("xlsx.cell", sheetIdx, r, c).then(
      (detail) => ({ input: cellInput(detail) }),
      () => null,
    );
    reading = asked;
    const got = await asked;
    if (reading === asked) reading = null;
    if (token !== latest.cell || proj.client() !== cl || untrack(active) !== sheetIdx || (cd.open && cd.heldKnown)) return;
    // Not read: the cell is never taken for an empty one. The next Enter, key or redraw asks again.
    if (!got) {
      opening = null;
      return;
    }
    if (keepTyping && cd.heldKnown && cd.text !== cd.held) {
      // An answer from before an entry of ours says what the cell held then: typing that again would read as no change
      // and be dropped. That entry's own redraw reads the cell once more.
      if (upToDate && commits === written) {
        cd.reread(got.input, r, c);
        syncDraft();
      }
      return;
    }
    cd.loaded(got.input, { r, c });
    drawDraft();
    // The pause came before the read landed and held off: now Escape has something true to put back.
    if (heldOff && cd.dirty) draftStage.poke();
    heldOff = false;
    const wanted = opening;
    opening = null;
    if (wanted?.r === r && wanted.c === c && gridKeepsFocus()) startInline(r, c);
  }
  /** Focus is in the grid, or on nothing: an editor that opens late never takes it from the bar, Find, a note or a menu. */
  const gridKeepsFocus = () => {
    const el = document.activeElement;
    return !el || el === document.body || !!grid?.contains(el);
  };
  /** Words typed over a cell whose read failed: it is asked for again, or the pause would wait for it for ever. */
  function askAgain() {
    const a = cd.open ?? untrack(activeAt);
    if (a && !cd.heldKnown && !reading) void loadDraft(a.r, a.c, true);
  }
  // Picked while the tools were away (a conflict, held edits): read as they come back.
  createEffect(
    () => tooled(),
    (on) => {
      const a = on && !cd.heldKnown && !reading ? untrack(activeAt) : null;
      if (a) void loadDraft(a.r, a.c, true);
    },
  );

  /**
   * The list rule of a single selected cell, for its dropdown; an answer for an older pick is dropped. `picked`: just now,
   * not read again as the workbook is redrawn after an edit, which leaves the grid where it is.
   */
  async function loadList(s: Sel, picked = true): Promise<void> {
    const cl = proj.client();
    const token = ++latest.list;
    const r = ordered(s);
    asking = null;
    if (!cl || !typable() || r.r0 !== r.r1 || r.c0 !== r.c1) {
      closeList();
      setRule(null);
      return;
    }
    asking = { r: r.r0, c: r.c0 };
    const got = await cl.call("xlsx.listValues", untrack(active), r.r0, r.c0).catch(() => null);
    if (token !== latest.list) return;
    asking = null;
    const next = got && got.values.length > 0 ? { r: r.r0, c: r.c0, values: got.values, inputs: got.inputs } : null;
    const was = untrack(rule);
    const open = untrack(ruleOpen);
    // Open on a cell left since, or on one with no list any more: closed, never carried over to another cell's.
    if (open && !(next && was && next.r === was.r && next.c === was.c)) closeList();
    const inIt = open && inList(document.activeElement);
    setRule(next);
    // Its dropdown shows whole: the cell is scrolled clear of the edge.
    if (next && picked) scrollToCell(next.r, next.c);
    if (inIt || awaited) flush();
    // Fewer values than there were, the one with the focus gone: the focus stays in the list.
    if (inIt && untrack(ruleOpen) && !inList(document.activeElement)) focusValue(document.querySelector<HTMLElement>(".dlv-list-menu"));
    listRead(r.r0, r.c0, next);
  }

  /** What a list rule says of an entry it refuses: its own title and message, else a short summary. */
  const refusalText = (ref: { title?: string; message: string }) => {
    const message = ref.message.trim() || tr("deliverables.sheet.notInList");
    return ref.title?.trim() ? `${ref.title.trim()} · ${message}` : message;
  };

  /** Count and sum of a range of more than one cell, for the sheet's foot. */
  async function loadStats(s: Sel): Promise<void> {
    const cl = proj.client();
    const r = ordered(s);
    const token = ++latest.stats;
    if (!cl || props.compact || (r.r0 === r.r1 && r.c0 === r.c1)) {
      setStats(null);
      return;
    }
    const index = untrack(active);
    // With the view filter on, only the rows it shows count (as a spreadsheet's status bar counts).
    const runs = untrack(viewFilter).length > 0 ? visibleRuns(r.r0, r.r1, skipRow) : [[r.r0, r.r1] as [number, number]];
    const asked = runs.slice(0, STATS_RUNS_MOST);
    const parts = await Promise.all(asked.map(([a, b]) => cl.call("xlsx.stats", index, { ...r, r0: a, r1: b }).catch(() => null)));
    if (token !== latest.stats) return;
    const summed = sumStats(parts, asked.length < runs.length);
    setStats(summed);
    if (summed && summed.count >= STATS_FROM) void loadMinMax(r, summed, token);
    else setMm(null);
  }

  const stage = (label: string, ops: OfficePatch[]) => (ops.length && editable() ? props.api.stage(label, ops) : Promise.resolve(false));

  /**
   * Writes text into a cell (the sheet fixed now: a tab switch while it runs never redirects it). Not held back while
   * another edit is applied: the session queues it. Resolves once staged (false when nothing was or it was refused).
   * `syncBar`: the text was not typed in the bar (Delete, a value chosen from the cell's list), so the bar's own edit ends
   * and it shows what the cell now holds. Left as it was, it would read as typed, and the next pick, flush or hidden page
   * would write the old value back (`#53387` P1).
   */
  /** Cell commits, in the order they were made: one waiting on its list rule is never overtaken by a later one. */
  let commits: Promise<unknown> = Promise.resolve();
  /** The workbook has list rules at all: only then is an entry checked against them first. */
  const hasListRules = () => (props.api.view().inspection.capabilities?.features ?? []).some((f) => f.feature === "data_validation");

  function commitAt(r: number, c: number, text: string, syncBar = false): Promise<boolean> {
    const was = cd.held;
    const known = cd.heldKnown;
    if (!typable()) return Promise.resolve(false);
    const taken = cd.take(text);
    // An open inline editor keeps its own words: they are committed as it closes.
    if (syncBar && !cd.open) {
      draftStage.cancel();
      cd.barDone();
      cd.text = cd.held;
      drawDraft();
    }
    if (!taken) return Promise.resolve(false);
    // Written before the cell was read: the answer on its way is what it held before, never to be shown over this.
    if (!known) {
      latest.cell++;
      reading = null;
      opening = null;
    }
    // Refused after all: what the cell holds was never read, so it is asked again.
    const reread = () => {
      if (known) return;
      cd.untake(r, c);
      void loadDraft(r, c, true);
    };
    const at = a1Of(r, c);
    const name = sheet().name;
    const index = active();
    const cl = proj.client();
    // Still on the cell written: a refusal landing after a pick or a sheet switch never touches the bar, which is another
    // cell's by then, even one holding the same text (`#52931` m-a).
    const sameCell = () => {
      const a = untrack(activeAt);
      return untrack(active) === index && !!a && a.r === r && a.c === c;
    };
    // Entered now, whatever its rule and the cells before it take: a tool pressed meanwhile is asked after it (Undo).
    const entered = props.api.asked?.();
    // A list rule (data validation that stops other entries) is asked first: a value it refuses is never staged.
    const ask = !!cl && hasListRules() && text !== "" && !text.startsWith("=");
    const run = commits.then(() => (ask ? cl!.call("xlsx.refused", index, [{ r, c, input: text }]).catch(() => null) : null)).then((ref) => {
      if (ref) {
        // The cell keeps what it held: the bar shows it again, unless something new is being typed.
        if (sameCell()) {
          const mine = cd.held === text;
          if (mine) cd.held = was;
          if (!cd.open && cd.text === text) {
            cd.text = was;
            drawDraft();
          }
          if (mine) reread();
        }
        // Refused late, with another sheet in view: its cell of the same address is not the one refused.
        if (untrack(active) === index) setInvalid({ r, c });
        props.api.say(refusalText(ref));
        props.api.refused?.(entered);
        return false;
      }
      setInvalid(null);
      return props.api.stage(`Edit ${at}`, cellInputOps(name, at, text), entered).then((ok) => {
        // Refused: the cell still holds what it did, so the same text may be tried again. After a pick moved on, the bar
        // holds these words as saved (`take`): nothing writes them into the cell picked, whose own text comes with its read.
        if (!ok && cd.held === text && sameCell()) {
          cd.held = was;
          // Nothing typed to try again: the bar goes back too, so the next pick never sends the refused value.
          if (syncBar && !cd.open && cd.text === text) {
            cd.text = was;
            drawDraft();
          }
          reread();
        }
        return ok;
      });
    });
    // Told as it lands, never left to the redraw's read of the cell: Undo meanwhile would take the flag for refused words.
    commits = landing.after(run, () => run).catch(() => undefined);
    syncDraft();
    return run;
  }

  /**
   * The cell's list opened by Alt+ArrowDown, the focus in it (`focusInList`): asked of the menu itself, as `ruleOpen` set
   * alone opens it and leaves the focus on the cell. A wide cell of which any shows stays where it is across.
   */
  function openList(l: { r: number; c: number }) {
    scrollToCell(l.r, l.c, showsClear(cellEl(l.r, l.c), grid, untrack(frozen)));
    listKeyed = true;
    void listMenu.open({ focus: "popup" });
    // Not opened after all: no key waits for it.
    setTimeout(() => {
      if (listKeyed && !listMenu.isOpen()) dropAwaited();
    });
  }
  /** Whether a key opened the list, its focus still to come. */
  let listKeyed = false;
  /** The cell whose list is being read (`loadList`). */
  let asking: { r: number; c: number } | null = null;
  /**
   * The cell whose list Alt+ArrowDown asked for, until the focus is in it: a cell just moved to has its list read first,
   * behind the edit before it. The keys pressed meanwhile (`holdKey`) are the list's, given to it in their order as the
   * focus comes: left to the grid, they moved off the cell and wrote in others. As `opening`, a pick, another field taking
   * the focus or Escape lets it go.
   */
  let awaited: { r: number; c: number; keys: KeyboardEvent[] } | null = null;
  function dropAwaited() {
    listKeyed = false;
    awaited = null;
  }
  /** Alt+ArrowDown: the active cell's own list opened, now or as it is read. False where the cell is known to have none. */
  function askList(): boolean {
    const a = untrack(activeAt);
    const l = untrack(rule);
    if (!a) return false;
    const here = !!l && l.r === a.r && l.c === a.c;
    if (!here && !(asking?.r === a.r && asking.c === a.c)) return false;
    awaited = { r: a.r, c: a.c, keys: [] };
    if (here) openList(l);
    return true;
  }
  /** A cell's list read: the one awaited opens; with none to open, Alt+ArrowDown moves down as it does on any other cell. */
  function listRead(r: number, c: number, l: ListRule | null) {
    if (!awaited || listKeyed) return;
    const a = untrack(activeAt);
    const { keys } = awaited;
    const stays = awaited.r === r && awaited.c === c && a?.r === r && a.c === c && !cd.open && gridKeepsFocus();
    if (stays && l) return openList(l);
    dropAwaited();
    if (!stays) return;
    step(1, 0);
    giveKeys(keys);
  }
  /** Whether a key pressed on the grid waits for the list. One with Ctrl or Cmd goes on to what it does. */
  function holdKey(e: KeyboardEvent): boolean {
    if (!awaited || e.metaKey || e.ctrlKey) return false;
    if (e.key.length !== 1 && !/^(Arrow(Down|Up|Left|Right)|Home|End|PageUp|PageDown|Enter|Escape|Tab|Backspace|Delete|F2)$/.test(e.key)) return false;
    e.preventDefault();
    e.stopPropagation();
    // Nothing chosen yet and the list not opening: it never does. Else in its turn, for what was chosen before it.
    if (e.key === "Escape" && !listKeyed && !awaited.keys.some((k) => k.key === "Enter" || k.key === " ")) dropAwaited();
    else awaited.keys.push(e);
    return true;
  }
  /**
   * Keys that waited, each pressed again where the focus is by then: in the list, then on the cells a value chosen leads
   * to. Those after another Alt+ArrowDown wait for that cell's list in turn; an editor one of them opened takes the rest.
   */
  function giveKeys(keys: KeyboardEvent[]) {
    for (let i = 0; i < keys.length; i++) {
      flush();
      if (awaited) return void awaited.keys.push(...keys.slice(i));
      const { key, code, shiftKey, altKey } = keys[i]!;
      if (cd.open) {
        if (key.length === 1) typeDraft(cd.text + key);
        else if (key === "Escape") cancelInline();
        else if (key === "Enter" || key === "Tab") {
          void commitInline();
          const by = shiftKey ? -1 : 1;
          step(key === "Enter" ? by : 0, key === "Enter" ? 0 : by);
        }
        continue;
      }
      const a = untrack(activeAt);
      const on = document.activeElement;
      const to = on && (inList(on) || grid?.contains(on)) ? on : focusLost() && a ? cellEl(a.r, a.c) : null;
      // Another field has the focus: the keys were never its.
      if (!to) return;
      to.dispatchEvent(new KeyboardEvent("keydown", { key, code, shiftKey, altKey, bubbles: true, cancelable: true }));
    }
  }
  /** The focus on the value the cell holds, else on the first. */
  function focusValue(list: HTMLElement | null) {
    const item = list?.querySelector<HTMLElement>(".mi.is-current") ?? list?.querySelector<HTMLElement>(".mi");
    if (!list || !item) return;
    item.focus({ preventScroll: true });
    // The list alone scrolls to it, never the grid it is drawn in.
    list.scrollTop = item.offsetTop - (list.clientHeight - item.offsetHeight) / 2;
  }
  /** The focus come to a list a key opened goes on to its value, and the keys that waited for it follow. */
  function focusInList(e: FocusEvent & { currentTarget: HTMLElement }) {
    const list = e.currentTarget;
    if (!listKeyed || e.target !== list) return;
    const keys = awaited?.keys;
    dropAwaited();
    focusValue(list);
    // Once the menu is done giving the focus, and before any other key.
    if (keys?.length) queueMicrotask(() => giveKeys(keys));
  }
  const inList = (el: Element | null) => !!el?.closest(".dlv-list-menu");
  /** The focus is on nothing, or in a list closing. */
  const focusLost = () => {
    const el = document.activeElement;
    return !el || el === document.body || inList(el);
  };
  function onListOpen(open: boolean, how?: { reason?: string; event?: Event }) {
    if (!open) return closeList(undefined, how);
    // Opened by its button: the keys go to it by themselves.
    if (!listKeyed) awaited = null;
    setListWide(listCellWide());
    setRuleOpen(true);
  }
  /**
   * The list closed, however it was. Its menu leaves the focus in it after a press elsewhere or a window left, and it went
   * with the list: it goes back to the cell (`to`, else the active one), nothing scrolled, before the press gives it to
   * what was pressed; and once more after, where that was nothing that takes it. A field pressed (the formula bar) has it
   * at once, the caret at its end: the menu keeps a mouse's press from it. A window left may have gone to a frame in the
   * page, which has the focus only a moment later.
   */
  function closeList(to?: { r: number; c: number }, how?: { reason?: string; event?: Event }) {
    dropAwaited();
    if (!untrack(ruleOpen)) return;
    setRuleOpen(false);
    const pressed = how?.reason === "outside-press" ? (how.event?.target as Element | null | undefined) : null;
    const field = pressed?.closest?.<HTMLInputElement>("input, textarea, select, [contenteditable]");
    if (field && field !== document.activeElement) {
      // Before the focus, whose handler reads it. A field with no caret has null here.
      if (typeof field.selectionStart === "number") field.setSelectionRange(field.value.length, field.value.length);
      field.focus({ preventScroll: true });
    }
    const back = (at = untrack(activeAt)) => {
      if (at && !cd.open && focusLost()) cellEl(at.r, at.c)?.focus({ preventScroll: true });
    };
    if (how?.reason !== "window-blur") back(to);
    setTimeout(() => {
      if (!untrack(ruleOpen)) back();
    });
  }

  /** A value chosen from the cell's list: committed as typed. */
  function chooseFromList(i: number) {
    const l = rule();
    const input = l?.inputs[i];
    if (!l || input === undefined || !typable()) return;
    closeList(l);
    const index = active();
    void commitAt(l.r, l.c, input, true).then(() => {
      // Landed late, the next cell may be in hand, its list open, or this one's again: the focus is left to them.
      const a = untrack(activeAt);
      if (untrack(active) !== index || a?.r !== l.r || a.c !== l.c || cd.open || awaited || untrack(ruleOpen)) return;
      if (focusLost() || cellEl(l.r, l.c)?.contains(document.activeElement)) refocusCell(l.r, l.c);
    });
  }

  const commitBar = () => {
    // Nothing typed (Enter in the bar before the cell's text landed): the empty bar is never written over the cell.
    const typed = cd.dirty;
    // Committed: no pause stages the bar's words after it, and a later Escape never undoes it (`#48240` P2-1).
    draftStage.cancel();
    cd.barDone();
    const a = activeAt();
    return a && typed ? commitAt(a.r, a.c, cd.text) : Promise.resolve(false);
  };

  /**
   * Opens the inline editor on a cell: over what it holds (Enter, F2, a double-click), or with `first` typed over it. A
   * key never waits: what the cell held is filled in under it as its read lands. The rest does, while the cell is not
   * read yet: opened at once it would hold nothing, or the cell before's text.
   */
  function startInline(r: number, c: number, first?: string) {
    if (!typable()) return;
    // Not the active cell (a Shift+double-click opens the far corner of its stretch): made so, its own text read.
    if (!cd.isAt(untrack(sheet).name, r, c)) void pick({ r0: r, c0: c, r1: r, c1: c });
    if (first === undefined && !cd.heldKnown) {
      opening = { r, c };
      if (!reading) void loadDraft(r, c, true);
      return;
    }
    opening = null;
    stagedWhileOpen = false;
    keepDrawn(r, c);
    cd.start(r, c, first);
    askAgain();
    drawDraft();
  }

  /** Commits the open inline editor, once (a second call, or its blur after it closed, does nothing). */
  function commitInline(): Promise<boolean> {
    draftStage.cancel();
    endCellFx();
    const done = cd.close();
    drawDraft();
    if (!done) return Promise.resolve(false);
    setKept(null);
    return commitAt(done.r, done.c, done.text);
  }

  /**
   * Escape in the formula bar (`#48240` P2-1): its text goes back to what the cell held before the bar's edit began, and
   * when the pause had saved the bar's words into the cell meanwhile, the cell is written back too. Never `typeDraft`,
   * which would start the pause again on the restored text. A formula (`=…`) is never saved by the pause: nothing to
   * write back.
   */
  function cancelBar() {
    draftStage.cancel();
    const back = cd.barCancel();
    drawDraft();
    if (back) void commitAt(back.r, back.c, back.restore);
  }

  function cancelInline() {
    draftStage.cancel();
    endCellFx();
    const at = cd.cancel();
    drawDraft();
    // The pause had saved newer words: the cell is written back to what it held when editing began (Step 4b P2-C). Only
    // when a pause did save while this editor was open: never a value read for another cell.
    if (at?.restore !== undefined && stagedWhileOpen) {
      const mine = untrack(kept);
      void commitAt(at.r, at.c, at.restore).then((ok) => {
        // Opened again meanwhile, or another cell was: kept for that editor now.
        if (cd.open || untrack(kept) !== mine) return;
        if (!ok) return void setKept(null);
        keptDue = true;
        letKeptGo();
      });
    } else if (at) setKept(null);
    stagedWhileOpen = false;
    if (!at) return;
    focusGridCell(at.r, at.c);
    dropCaret(at.r, at.c);
  }

  /** Tells the view whether a cell's words are typed and not yet staged (leaving the page asks first meanwhile). */
  /** A pause saved the open editor's words (so Escape has a value to write back). */
  let stagedWhileOpen = false;
  function syncDraft() {
    if (landing.active()) return void props.api.draft?.(true);
    // Emptied over a cell not read yet: the placeholder it equals is not what the cell holds.
    if (cd.dirty && cd.text === cd.held) return void props.api.draft?.(true);
    props.api.draft?.(cd.text !== cd.held);
  }
  /**
   * Instant auto-save for a cell still being typed (`idleStage`): the inline editor's (or the formula bar's) words are
   * staged a pause after the last key, the editor left open with its caret. A formula being typed (`=…`) is never sent
   * half-written to the engine: it stays a draft (leaving the page asks) and goes on Enter, leaving the cell or the page.
   */
  const draftStage = idleStage({
    busy: () => untrack(props.api.busy),
    stage: () => {
      const text = cd.text;
      // Not read yet: saved now, Escape would have nothing true to put back. `loadDraft` starts the pause again.
      if (!cd.heldKnown) {
        heldOff = cd.dirty;
        return null;
      }
      if (text.startsWith("=") || text === cd.held) return null;
      // The cell the formula bar acts on (`commitBar`'s): its active cell, never a stretched range's other corner.
      const at = cd.open ?? untrack(activeAt);
      if (!at) return null;
      // A cell with a list rule (data validation) is checked whole, on Enter, leaving it or the page: a pause mid-word
      // ("Appl") is never refused as an entry (Step 4b P2-D). It stays a draft, and leaving the page asks meanwhile.
      const l = untrack(rule);
      if (l && l.r === at.r && l.c === at.c) return null;
      // The grid keys its rows and cells by number, so the editor is never drawn again under its own save: its caret
      // and an input method's word stay where they are.
      if (cd.open) stagedWhileOpen = true;
      else cd.barStaged(at.r, at.c);
      return commitAt(at.r, at.c, text).then((ok) => (syncDraft(), ok));
    },
  });

  // The page hidden: the cell's words staged now (never a formula or a list cell's mid-word), the editor left open.
  // Words typed over a cell not read yet wait for its read, as the pause does.
  const stageOpen = async () => {
    while (cd.dirty && !cd.heldKnown && reading) await reading;
    await draftStage.now();
  };
  onCleanup(props.api.onStageOpen?.(stageOpen) ?? (() => undefined));

  // Cmd/Ctrl+S, leaving the page and closing commit what is being typed first (`#18966` P1-2): the open inline editor, else a
  // formula-bar draft that differs from what the cell holds.
  const commitDraft = () => (cd.open ? commitInline() : cd.dirty ? commitBar() : undefined);
  const offFlush = props.api.onFlush(commitDraft);
  onCleanup(offFlush);
  // And wait for the cells already committed: one asking its list rule is not in the session's queue yet.
  onCleanup(props.api.onFlush(() => commits));

  /** Moves the selection by a step after an entry (Enter down, Tab right). */
  function step(dr: number, dc: number) {
    const s = focusCell();
    // Rows the view filter hides are stepped over, never landed on; a merged range is moved off from its far side and
    // landed on as a whole, at its top-left cell (Review 1 P2-2): never a covered cell, which is not drawn.
    const t = stepTarget({ r: s.r0, c: s.c0 }, dr, dc, liveMerges(), extent(), skipRow);
    void pick(t);
    focusGridCell(t.r0, t.c0);
  }

  /** Formats the selection; rows the view filter hides are left as they are. */
  const format = (style: CellStyle, label: string) => {
    const r = range();
    if (!r) return;
    const ops = visibleRuns(r.r0, r.r1, skipRow).flatMap(([a, b]) => cellStyleOps(sheet().name, a1Of(a, r.c0, b, r.c1), style));
    if (ops.length) void stage(label, ops);
  };

  const structure = (action: StructureAction) => {
    const s = sel();
    if (!s) return;
    const o = ordered(s);
    // Whole columns never delete rows, nor whole rows columns, whatever menu or key asked (Review 1 P1-1).
    if (!structureAllowed(action, selShape(s, extent()))) return;
    // Deleting rows the view filter hides would delete what no one sees: refused, the filter named.
    if (action === "row-delete" && viewFilter().length > 0 && visibleRuns(o.r0, o.r1, skipRow).reduce((n, [a, b]) => n + b - a + 1, 0) !== o.r1 - o.r0 + 1) {
      props.api.say(SHEET_WORDS.hiddenRows);
      return;
    }
    const { ops } = structureOps(action, sheet().name, s);
    const label = structureLabel(action, s);
    // Rows and columns move: the view filter's columns and rows no longer hold, so it is cleared.
    void stage(label, ops).then((ok) => {
      if (ok) {
        setViewFilter([]);
        setScan({ rows: [], to: 0 });
      }
    });
  };

  const history = (redo: boolean) => {
    if (tooled()) void props.api.history(redo);
  };

  // A cell brought into view without a layout forced for it (N1b, itm_01MAE693WA3VB7Z38T7QAKXXJN): a focus that scrolls
  // and an unconditional scrollIntoView each laid out the whole page (8-30 ms) in an Enter's task, though the cell is
  // nearly always in view already. The focus never scrolls; where the cell is is read from the frame the browser draws
  // anyway (IntersectionObserver), and only a cell not in view (past a fold, a jump, Find) is scrolled, the way it was:
  // to its nearest edge, or, where the focus was what brought it, centered if hidden (the browser's own focus scroll).
  // A frozen pane's cell sticks where it shows, yet the browser scrolls it (and focuses it) by where it would sit
  // unstuck, which nothing drawn says: it keeps the old calls, the grid held along the axes it sticks on, where it shows
  // already (`holding`; its scroll margins, wider than the row heads, moved the grid 8px sideways at each). The inline
  // editor's input is focused the same way as it opens (focusEditor, itm_01MAETNKARZCHDNQ5V1MTN9JRF). Every way, the cell
  // ends clear of the heads and the frozen panes, which stick over what the browser counts as in view (`clearOfPanes`,
  // itm_01MAGS8FH0WT2CSFC50VR4RBYR: the arrows up and left stopped under them).
  const cellEl = (r: number, c: number) => grid?.querySelector(`[data-cell="${r}:${c}"]`) as HTMLElement | null;
  const asBefore = (r: number, c: number) => {
    const f = untrack(frozen);
    return !canWatchReveal() || r < f.rows || c < f.cols;
  };
  /** `still`: along an axis the cell is larger than the room on, the grid stays, as for one pressed. */
  const focusGridCell = (r: number, c: number, still = false) =>
    queueMicrotask(() => {
      const el = cellEl(r, c);
      if (!el) return;
      if (asBefore(r, c)) return oldCall(el, () => el.focus(), still);
      el.focus({ preventScroll: true });
      watchReveal(el, "focus", undefined, still);
    });
  /** The focus back in the grid after a menu: a cell of which any shows is `still`; one out of sight is revealed as ever. */
  const refocusCell = (r: number, c: number) => focusGridCell(r, c, showsClear(cellEl(r, c), grid, untrack(frozen)));
  /** `still`: as `focusGridCell`'s. */
  const scrollToCell = (r: number, c: number, still = false) =>
    queueMicrotask(() => {
      const el = cellEl(r, c);
      if (!el) return;
      if (asBefore(r, c)) return oldCall(el, () => el.scrollIntoView({ block: "nearest", inline: "nearest" }), still);
      watchReveal(el, "nearest", undefined, still);
    });
  /**
   * The cell a pointer pressed last (`r:c`, as `data-cell`), or let a fill go on, until a key is pressed anywhere or
   * something else takes the grid to a cell (Find, or by `scrollJumpTo` a note, Compare or a zoom). Along an axis it is
   * larger than the room the heads and panes leave on, the grid stays where it is while any of it shows there (`holding`,
   * `clearOfPanes`): a press far along a wide cell never takes the grid from under the pointer. Along the other it is
   * brought into view as any cell is. Any other cell, and an editor's, shows from its start: an arrow onto a wide cell would
   * else leave its words under the frozen columns.
   */
  let pressed: string | null = null;
  const press = (r: number, c: number) => (pressed = `${r}:${c}`);
  const unpress = () => (pressed = null);
  /**
   * The caret an editor leaves in its cell as Escape closes it, let go once the cell has the focus: WebKit scrolls to a
   * caret a frame late, and one left in a cell with no field takes the grid to its far end (itm_01MAQT0S9YFMEPY934HK71W0BP).
   * Only while that scroll may still come (`caretDue`): with no selection Firefox sends a copy or paste to the page's body,
   * past the cell, and the clipboard is then asked for, which it lets a page read only once the person allows it.
   */
  const dropCaret = (r: number, c: number) => {
    if (!caretDue) return;
    queueMicrotask(() => {
      const s = getSelection();
      if (s?.anchorNode && cellEl(r, c)?.contains(s.anchorNode)) s.removeAllRanges();
    });
  };
  /** The input of the editor last opened, by mouse or touch, while WebKit's scroll to its caret may still come. */
  let caretDue: HTMLElement | null = null;
  const awaitCaret = (el: HTMLElement) => {
    caretDue = el;
    requestAnimationFrame(() => requestAnimationFrame(() => caretDue === el && (caretDue = null)));
  };
  /**
   * The inline editor's input as it opens, in cell `r`:`c`: focused without a scroll (its `focus()` forced style and
   * layout, ~15 ms, in the task that opened it), its own box revealed as that focus did (it has no scroll margins),
   * then its caret put at the end. No observer: the old call. A touch screen too: its keyboard covers the lower part of
   * what shows, and iOS lifts a focused field above it only for a focus that scrolls (preventScroll skips that as well),
   * which nothing read from the frame knows of. There the input is scrolled to first: WebKit's focus of a field scrolls
   * nothing itself, and a frame later brings its caret alone to the nearest edge, the cell around it cut off
   * (itm_01MAQ1WWEEPY8ZV5KVTHJKA3C3); Gecko's leaves a field that shows in part as it is; Chromium's finds it made.
   * Every way, the cell ends clear of the heads and the frozen panes (`clearOfPanes`, itm_01MAFZT0C8DFHAABD1X10AA3FV).
   */
  const focusEditor = (el: HTMLInputElement, r: number, c: number) => {
    const atOnce = fingers || !canWatchReveal();
    if (atOnce) {
      revealNow(el, "field");
      holding(el, () => el.focus());
    } else {
      el.focus({ preventScroll: true });
      watchReveal(el, "field", `${r}:${c}`);
    }
    const end = el.value.length;
    el.setSelectionRange(end, end);
    awaitCaret(el);
    if (atOnce) clearOfPanes(el);
    if (moving) revealAtRest(el);
  };
  const canWatchReveal = () => typeof IntersectionObserver === "function";
  /** Where the grid's scroller and every element around it are scrolled to. */
  type Stand = Map<Element, Spot>;
  /** The cells asked into view in one task, read from the frame drawn next: where each sits in the grid's scroller, and
   *  how much of it shows through every scroller and the window. `caret`: the cell (`r:c`) of an editor it came under.
   *  `still`: it was the cell pressed as it was asked for (a drag has pressed the next by the time the frame is read), or
   *  one a menu gave the focus back to (`refocusCell`).
   *  `before`: where the scrollers were last known to stand before `at`. */
  type RevealItem = { el: HTMLElement; how: RevealHow; still: boolean };
  type RevealBatch = { wrap: Element; ios: IntersectionObserver[]; items: RevealItem[]; port: Map<Element, IntersectionObserverEntry>; view: Map<Element, IntersectionObserverEntry>; left: number; epoch: number; scrolled: boolean; unsure: boolean; before: Stand; at: Stand; caret: string | null };
  let revealing: RevealBatch | null = null;
  /** Counts the scrolls done for a reveal: a batch read before one of them is stale, and reveals as it always did. */
  let revealEpoch = 0;
  const revealIos = new Set<IntersectionObserver | ResizeObserver>();
  /** Batches asked for and not read yet. */
  const waiting = new Set<RevealBatch>();
  /**
   * A scroll event of the grid's scroller (or one around it) dispatched between a batch's request and its read: the
   * old call had scrolled at once, so the scroll that event tells of stands, and the batch is dropped (never read
   * against where it went). Scroll events are dispatched with the frame, so one may tell of a scroll begun just before
   * the request (a wheel's smooth scroll, a trackpad's momentum) that the old call would have overridden: that batch
   * is dropped too, an accepted trade-off (the next key, or the cell's editor opening, reveals it: an editor's own batch
   * is never dropped for a scroll made before the frame it is read from, `watchReveal`). The scroll a reveal
   * makes drops no batch; but one event tells of every scroll of its frame, so while one is due (`ownScroll`) it may be
   * someone else's as well: the batch is `unsure`, and where the scrollers stand decides (`scrolledSince`). Not one of a
   * scroller that scroll never reached (the grid's, drawn anew since): that is someone else's.
   * Nor does one nobody made (`heldBack`): the fill handle's touch area reaches past the table's last row and column, and
   * as the handle moves WebKit lays the table out without that room, so a grid scrolled into it is put back to the table's
   * end. On a phone every second arrow along the last row or column then left its cell unrevealed.
   */
  let ownScroll = false;
  /** Where the last scroll of the grid's own left them. */
  let ownEnd: Stand = new Map();
  /** Where the scrollers stood when last read, for a reveal's frame or after a scroll of the grid's own. */
  let stood: Stand = new Map();
  /**
   * Whether the grid's scroller, or one around it, is on the move: told to have scrolled (but for the grid's own scrolls),
   * or a wheel turned over it (at the sheet's end a trackpad's momentum pushes on with nothing left to scroll), and not at
   * rest since. At rest is no event for a while, then two frames: a slow page alone may take longer than that while.
   */
  let moving = false;
  let restTimer = 0;
  const onMove = (own: boolean) => {
    if (own && !moving && !coast) return;
    if (!own) moving = true;
    window.clearTimeout(restTimer);
    restTimer = window.setTimeout(() => stillAt(restTimer), COAST_REST);
  };
  /** Two frames on from `due`'s while. Where the grid stands is read for an open editor's sake alone (`coast`). */
  const stillAt = (due: number, was?: string) =>
    requestAnimationFrame(() => {
      if (due !== restTimer) return;
      const wrap = coast && grid?.parentElement;
      const at = wrap ? `${wrap.scrollLeft}:${wrap.scrollTop}` : "";
      if (was === undefined) return stillAt(due, at);
      // Moved from one frame to the next, its event still to come (WebKit's come late).
      if (was !== at) return onMove(false);
      moving = false;
      const el = coast;
      coast = null;
      if (!el?.isConnected || !underPanes(el)) return;
      revealNow(el, "field");
      clearOfPanes(el);
    });
  const onAnyScroll = (e: Event) => {
    const at = e.target;
    const wrap = grid?.parentElement;
    if (wrap && (at === document || (at instanceof Node && at.contains(wrap)))) {
      onMove(ownScroll && (at === document || ownEnd.has(at as Element)));
    }
    for (const b of waiting) {
      if (at !== document && !(at instanceof Node && at.contains(b.wrap))) continue;
      if (ownScroll && (at === document || ownEnd.has(at as Element))) b.unsure = true;
      else if (at !== b.wrap || !heldBack((b.at.size ? b.before : stood).get(b.wrap), spotOf(b.wrap))) b.scrolled = true;
    }
  };
  const onAnyWheel = (e: Event) => {
    if (e.target instanceof Node && grid?.parentElement?.contains(e.target)) onMove(false);
  };
  const spotOf = (e: Element): Spot => {
    const at = { left: e.scrollLeft, top: e.scrollTop };
    if (!grid || e !== grid.parentElement) return at;
    const t = boxOf(grid, grid);
    return { ...at, ends: { x: t.width - e.clientWidth, y: t.height - e.clientHeight } };
  };
  const standOf = (wrap: Element) => {
    const at: Stand = new Map();
    for (let e: Element | null = wrap; e; e = e.parentElement) at.set(e, spotOf(e));
    return at;
  };
  /**
   * Whether someone else scrolled the grid, or a scroller around it, since `b` was asked for, with no event of its own to
   * say so: its event came with the grid's own (`unsure`), or is not sent yet (a scroll made after the frame `b` is read
   * from, while the page is busy). It stands, as one whose event came. Asked only as a cell is about to be scrolled to,
   * which lays the page out anyway: never for a cell in view, nor in a key's task. Only the scrollers around `b`'s own
   * grid count, while they are in the page: one drawn anew since stands at 0 once gone, which no one scrolled it to. Nor
   * did anyone put the grid back to the table's end (`heldBack`).
   */
  const scrolledSince = (b: RevealBatch) => {
    const own = b.unsure || b.epoch !== revealEpoch;
    for (let e: Element | null = b.wrap; e; e = e.parentElement) {
      const was = (own && ownEnd.get(e)) || b.at.get(e);
      if (was && e.isConnected && (Math.abs(e.scrollLeft - was.left) >= 1 || Math.abs(e.scrollTop - was.top) >= 1) && !(e === b.wrap && heldBack(was, spotOf(e)))) return true;
    }
    return false;
  };
  /**
   * Whether `el` shows in the grid's scroller, but not whole: cut off at an edge of what the scroller shows, its
   * scrollbars left out, or by what sticks over it. Asked as `scrolledSince` is, and only of a field once it says so.
   */
  const cutOff = (el: HTMLElement, wrap: Element) => {
    const a = boxOf(el, grid);
    const b = clientBox(wrap);
    return !!b && a.bottom > b.top && a.top < b.bottom && a.right > b.left && a.left < b.right && !!underPanes(el);
  };
  /**
   * An open editor whose grid was scrolling as it opened (a wheel's smooth scroll, a trackpad's momentum): told of just
   * before (`focusEditor`), or by the frame it is read from (`watchReveal`). More of it comes after, and a reveal made
   * meanwhile is scrolled away from, or dropped for it. The editor is brought into view once more as the grid comes to rest
   * (itm_01MAS7NS8S82T7JSZFSHSDTTAP), once: a scroll begun after it opened, or after that rest, is someone's and stands.
   */
  let coast: HTMLElement | null = null;
  function revealAtRest(el: HTMLElement) {
    coast = el;
    onMove(false);
  }
  if (typeof window !== "undefined") {
    window.addEventListener("scroll", onAnyScroll, { capture: true, passive: true });
    window.addEventListener("wheel", onAnyWheel, { capture: true, passive: true });
    window.addEventListener("keydown", unpress, true);
  }
  onCleanup(() => {
    for (const io of revealIos) io.disconnect();
    revealIos.clear();
    waiting.clear();
    revealing = null;
    coast = null;
    caretDue = null;
    window.clearTimeout(restTimer);
    restTimer = 0;
    ownEnd = new Map();
    stood = new Map();
    if (typeof window === "undefined") return;
    window.removeEventListener("scroll", onAnyScroll, true);
    window.removeEventListener("wheel", onAnyWheel, true);
    window.removeEventListener("keydown", unpress, true);
  });
  /** `caret`: the cell a field is typed in, `r:c`. `still`: as `focusGridCell`'s. */
  function watchReveal(el: HTMLElement, how: RevealHow, caret?: string, still = false) {
    const wrap = grid?.parentElement;
    if (!wrap) return revealNow(el, how);
    let b = revealing;
    if (!b || b.wrap !== wrap) {
      const batch: RevealBatch = { wrap, ios: [], items: [], port: new Map(), view: new Map(), left: 2, epoch: revealEpoch, scrolled: false, unsure: false, before: new Map(), at: new Map(), caret: null };
      // An editor closed before its own reveal: what is asked for next comes under its caret's late scroll all the same.
      for (const w of waiting) if (w.items.some((i) => i.how === "field")) batch.caret = w.caret;
      waiting.add(batch);
      const seen = (into: Map<Element, IntersectionObserverEntry>) => (entries: IntersectionObserverEntry[], io: IntersectionObserver) => {
        io.disconnect();
        revealIos.delete(io);
        // Closed to more cells here too, where no resize observer closed it as its frame was read.
        if (revealing === batch) revealing = null;
        for (const e of entries) into.set(e.target, e);
        if (--batch.left === 0) settleReveal(batch);
      };
      // Where it sits in the grid's own scroller (its scroll margins kept clear), and how much of it shows at all.
      batch.ios = [new IntersectionObserver(seen(batch.port), { root: wrap }), new IntersectionObserver(seen(batch.view))];
      for (const io of batch.ios) revealIos.add(io);
      // Where the scrollers stand in that same frame: told just after its layout, so reading them forces none. The scrolls
      // for a reveal are counted from there too: one made since the ask, as that frame began, is in what it reads.
      if (typeof ResizeObserver === "function") {
        const ro = new ResizeObserver(() => {
          ro.disconnect();
          revealIos.delete(ro);
          // Closed to more cells from here, not once its answers are told (a task later): one asked for in between (F2
          // right after a click and a scroll) is not in this frame, and is read from the next, in a batch of its own.
          if (revealing === batch) revealing = null;
          batch.epoch = revealEpoch;
          // An open editor is shown wherever the grid was scrolled to before this frame, as its focus always did: the
          // events so far tell of scrolls that are in what it reads, and dropped for one it would be typed into unseen.
          const field = batch.items.find((i) => i.how === "field" && i.el.isConnected);
          const coasting = !!field && (batch.scrolled || (batch.unsure && scrolledSince(batch)));
          if (field) batch.scrolled = batch.unsure = false;
          batch.before = stood;
          batch.at = stood = standOf(wrap);
          if (field && coasting) revealAtRest(field.el);
        });
        revealIos.add(ro);
        ro.observe(wrap);
      }
      revealing = b = batch;
    }
    b.items.push({ el, how, still: still || el.dataset.cell === pressed });
    if (caret) b.caret = caret;
    for (const io of b.ios) io.observe(el);
  }
  /** The cell to reveal for `el`: `el`, or, drawn again since (its row redrawn), the one drawn now, as the old one would
   *  have been. An editor's input gone (closed, or drawn again and focused afresh) has nothing to reveal. */
  const drawnNow = (el: HTMLElement) => (el.isConnected ? el : el.dataset.cell ? ((grid?.querySelector(`[data-cell="${el.dataset.cell}"]`) ?? null) as HTMLElement | null) : null);
  /**
   * A batch read: nothing more for cells in view. One that is not is scrolled to as the next frame begins, still ahead of
   * its paint: a script's scroll in the very frame read (its `requestAnimationFrame`, before the layout read) says so
   * only then, its event sent before that frame's callbacks (itm_01MAQ4JQYHXBWYJG4Q64RH2ZYW), and it stands.
   */
  function settleReveal(b: RevealBatch) {
    // The margins at the zoom drawn, floored at 100% (scrollMargins): too large below it, never too small.
    const z = Math.max(1, untrack(zoom) / 100);
    // The frame's own boxes, as `boxOf` has them.
    const k = boxScale(grid);
    // In view to the browser in the frame read, which counts what lies under a head or a frozen pane as shown.
    const inView = (el: HTMLElement) => {
      const port = b.port.get(el);
      const view = b.view.get(el);
      return !!port && !!view && cellInView(scaledBox(port.boundingClientRect, k), port.rootBounds, scrollMargins(el, z), view.intersectionRatio);
    };
    // One in view to the browser may yet lie under one: read here, the frame's layout still standing.
    const hidden = ({ el, still }: RevealItem) => {
      const now = drawnNow(el);
      return !!now && !(now === el && inView(el) && !underPanes(now, !still));
    };
    const first = b.scrolled && !b.caret ? -1 : b.epoch !== revealEpoch ? 0 : b.items.findIndex(hidden);
    if (first < 0) {
      waiting.delete(b);
      return;
    }
    requestAnimationFrame(() => {
      // Let go with the grid.
      if (!waiting.delete(b)) return;
      // What the first reveal moves, those asked for after it follow; all of them, once the grid scrolled for another.
      const due = b.items.slice(b.epoch !== revealEpoch ? 0 : first).flatMap(({ el, how, still }) => {
        const now = drawnNow(el);
        return now ? [{ el, now, how, still }] : [];
      });
      if (due.length === 0) return;
      if (b.scrolled || scrolledSince(b)) {
        // Someone else's scroll stands. WebKit's to a focused field's caret, which it brings alone to the nearest edge about
        // now, asked not to scroll or not, is undone for the whole field's: it leaves the field cut off. It makes none for a
        // field read in view (one under a pane): that scroll is someone's. A field closed meanwhile (Escape, Enter, within
        // a frame of opening) leaves its cell so, and that scroll comes all the same.
        const field = due.find(({ how }) => how === "field");
        if (field && inView(field.el)) return;
        const cut = field?.now ?? (b.caret ? grid?.querySelector<HTMLElement>(`[data-cell="${b.caret}"]`) : null);
        if (!cut || !cutOff(cut, b.wrap)) return;
        for (const [e, was] of b.at) e.scrollTo(was.left, was.top);
      }
      for (const { now, how, still } of due) {
        revealNow(now, how, still);
        clearOfPanes(now, !still);
      }
    });
  }
  /** A scroll of the grid's own was just made: batches read before it are stale, and none is dropped for it. */
  function markOwnScroll() {
    revealEpoch++;
    const wrap = grid?.parentElement;
    ownEnd = stood = wrap ? standOf(wrap) : new Map();
    if (ownScroll) return;
    ownScroll = true;
    requestAnimationFrame(() => requestAnimationFrame(() => (ownScroll = false)));
  }
  /** The least that moves a cell (`el`, or the one an open editor is in) out from under the heads and the frozen panes, and
   *  in from the scroller's edges; null when it shows whole, or is larger than the room and not to go `toStart`. */
  function underPanes(el: HTMLElement, toStart = true) {
    const by = clearOffset(el, grid, untrack(frozen), toStart);
    return by.x || by.y ? by : null;
  }
  /** That cell moved out from under them: by whole pixels, up, as WebKit scrolls by no part of one and would stop short. */
  function clearOfPanes(el: HTMLElement, toStart = true) {
    const by = underPanes(el, toStart);
    if (!by) return;
    const whole = (px: number) => (px > 0 ? Math.ceil(px - 0.01) : Math.floor(px + 0.01));
    grid?.parentElement?.scrollBy({ left: whole(by.x), top: whole(by.y), behavior: "instant" });
    markOwnScroll();
  }
  /** A focus's scroll: centered if wholly hidden, else to its nearest edge (Chromium's and WebKit's own call). False
   *  where that call is missing (Gecko): nothing scrolled. */
  function scrollIfNeeded(el: HTMLElement) {
    const ifNeeded = (el as HTMLElement & { scrollIntoViewIfNeeded?: (center?: boolean) => void }).scrollIntoViewIfNeeded;
    if (typeof ifNeeded !== "function") return false;
    ifNeeded.call(el, true);
    return true;
  }
  /**
   * `scroll`, a browser's own to `el` (a cell, or the input in one), run with the grid held along the axes its cell sticks
   * on: it shows there already, and the browser would go to where it would sit unstuck, its scroll margins past it. A
   * `still` cell's, along those it is larger than the room on too (`holdsAlong`).
   */
  function holding(el: HTMLElement, scroll: () => void, still = false) {
    const f = untrack(frozen);
    const cell = still || f.rows > 0 || f.cols > 0 ? el.closest<HTMLElement>("td[data-cell]") : null;
    const on = cell && grid && holdsAlong(cell, grid, f, still);
    const wrap = grid?.parentElement;
    if (!wrap || !on || !(on.across || on.down)) return scroll();
    const [left, top] = [wrap.scrollLeft, wrap.scrollTop];
    scroll();
    const to = { left: on.across ? left : wrap.scrollLeft, top: on.down ? top : wrap.scrollTop };
    if (to.left !== wrap.scrollLeft || to.top !== wrap.scrollTop) wrap.scrollTo(to.left, to.top);
  }
  /** The old call for a cell of the grid, `scroll`, run at once: held where it sticks, then clear of what sticks over it. */
  function oldCall(el: HTMLElement, scroll: () => void, still = false) {
    const stays = still || el.dataset.cell === pressed;
    holding(el, scroll, stays);
    clearOfPanes(el, !stays);
  }
  /** The scroll the old call made: `scrollIntoView` to the nearest edge (a focus's too, in Gecko), or a focus's own. */
  function revealNow(el: HTMLElement, how: RevealHow, still = false) {
    holding(el, () => {
      if (how === "nearest" || !scrollIfNeeded(el)) el.scrollIntoView({ block: "nearest", inline: "nearest" });
    }, still);
    markOwnScroll();
  }
  /**
   * Selects a stretch made from `anchor`, kept for the next one (as `pick` will hold it: a merge it lands in, whole).
   * `pointer`: made by one, so the cell `pick` reveals counts as pressed: the far corner, which a merge taken in may have
   * pushed past the cell under the pointer. A key's shows from its start.
   */
  const stretchTo = (made: Sel, anchor: { r: number; c: number }, pointer = false) => {
    const next = anchorToMerge(made, liveMerges());
    if (pointer) press(next.r1, next.c1);
    shiftFrom = { anchor, made: next };
    void pick(next);
  };

  /**
   * The grid's scroller grew shorter under the active cell it showed (itm_01MAETNKQMBY4Q9CRF66W1KFQZ, enter-fold): the
   * first edit saved brings up the tray under the canvas ("Your edits · Send updates to thread"), after an Enter's reveal
   * had scrolled the next row to the old foot, which left it 1px past the new one. The cell is brought back above the
   * foot, its scroll margin kept; one scrolled away before the shrink (not shown at the old foot) is left where it is.
   * Up and down only: a frozen column's cell, sideways, would scroll to where it sits unstuck; a frozen row's never
   * leaves the top. Read in the resize observer, after layout, and kept out of the reveal's own code: never a layout
   * forced in an Enter's task (N1b).
   */
  function keepActiveShown(wrap: Element, top: number, oldFoot: number, newFoot: number) {
    const a = untrack(activeAt);
    const el = a && a.r >= untrack(frozen).rows ? cellEl(a.r, a.c) : null;
    if (!el) return;
    const b = boxOf(el, grid);
    if (b.top < top - 0.5 || b.top >= oldFoot - 0.5 || b.bottom > oldFoot + 0.5) return;
    const past = b.bottom + scrollMargins(el, Math.max(1, untrack(zoom) / 100)).bottom - newFoot;
    if (past <= 0.5) return;
    // A row taller than the view keeps its top in it.
    wrap.scrollTop += Math.min(past, b.top - top);
    markOwnScroll();
  }
  const onGridKey = (e: KeyboardEvent) => {
    // A key in a cell's list is the list's alone: it is drawn in the grid, and lets its keys go on to it.
    if (cd.open || (e.target instanceof Element && e.target.closest(".dlv-list-menu"))) return;
    if (holdKey(e)) return;
    const mod = e.metaKey || e.ctrlKey;
    // Sheets' shortcuts: Cmd/Ctrl+B, I, U, Shift+X; Z, Shift+Z, Y; F; \ (clear formatting).
    // A key the grid acts on is the grid's alone (Review 1 P1-4): never also the Sidebar's Cmd/Ctrl+\, the surface's
    // Find on Cmd/Ctrl+F, or Full screen's Escape.
    const consume = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    const act = sheetKeyAction(e, MAC);
    // Find and replace where none is drawn (Compare's side, a card) is no key of the grid's: left to go on.
    if (act === "find-replace" && !ownsFindReplace()) return;
    if (act && (act !== "find" || findInput?.isConnected)) {
      consume();
      run(act);
      return;
    }
    // Cmd/Ctrl+C, X and V: the clipboard events do the work (`onCopy`, `onCut`, `onPaste` on the grid); a browser that
    // sends none with no text selected (Safari) is answered from the key itself.
    const ck = clipboardKey(e);
    if (ck) {
      armClipboardKey(ck);
      return;
    }
    if (mod && !e.altKey && !e.shiftKey && /^[dr]$/i.test(e.key) && typable()) {
      // Fill down / right (as the fill handle does), for keyboards and touch; never on a read-only or held sheet. The
      // browser's bookmark and reload keys are held back while an edit applies too (Shift+R reloads as ever).
      e.preventDefault();
      if (!editable()) {
        props.api.say(SHEET_WORDS.busy);
        return;
      }
      const cur = sel();
      const k = cur ? keyFill(cur, e.key.toLowerCase() === "d" ? "down" : "right") : null;
      if (k) void runFill(k.source, k.target);
      return;
    }
    if (e.altKey && e.key === "ArrowDown" && typable() && askList()) {
      e.preventDefault();
      return;
    }
    if (e.key === "Escape" && opening) {
      // The editor asked for and not open yet: it never opens.
      consume();
      opening = null;
      return;
    }
    if (e.key === "Escape" && clip()) {
      // A cut or copy's dashed mark goes, as in a spreadsheet; what is on the clipboard stays. Full screen stays too.
      consume();
      setClip(null);
      return;
    }
    const s = focusCell();
    const move: Record<string, [number, number]> = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };
    const d = move[e.key];
    if (d) {
      e.preventDefault();
      const cur = sel();
      if (e.shiftKey && !mod && !e.altKey && cur) {
        // Shift+Arrow stretches the selection: its far corner moves, the anchor stays (Sheets, Excel).
        const anchor = shiftAnchor(cur);
        const next = extendStep(anchor, cur, d[0], d[1], liveMerges(), extent(), skipRow);
        if (next !== cur) stretchTo(next, anchor);
        return;
      }
      step(d[0], d[1]);
      return;
    }
    if (!sel()) {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        void pick({ r0: s.r0, c0: s.c0, r1: s.r0, c1: s.c0 });
      }
      return;
    }
    if (!typable()) return;
    if (e.key === "Enter" || e.key === "F2") {
      e.preventDefault();
      startInline(s.r0, s.c0);
    } else if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      // Pressed for the editor Enter asked for and not open yet: never the whole cell. It opens on its text, untouched.
      if (!opening) clearValues();
    } else if (startsTyping(e)) {
      e.preventDefault();
      startInline(s.r0, s.c0, e.key);
    }
  };

  // ------------------------------------------------------------------------------------------------- filling

  /** The corner the fill handle sits on: the selection's bottom-right, while cells may be edited and none is typed in. */
  const fillCorner = () => {
    const r = range();
    return r && editable() && !inline() ? { r: r.r1, c: r.c1 } : null;
  };

  /**
   * Fills `target` from `source` (inside it) as one undo step: each source cell's formula or value, read from the
   * engine, extended as a series, moved (formulas) or copied; rows the view filter hides are left as they are.
   */
  async function runFill(source: Sel, target: Sel, opts: { increment?: boolean } = {}): Promise<void> {
    const cl = proj.client();
    if (!cl || !editable()) return;
    const s = ordered(source);
    const t = ordered(target);
    // A fill never writes into or across a merged range (Iter 3B): it would split it, or write a cell it covers.
    if (fillMeetsMerges(s, t, merges()).length > 0) {
      props.api.say(SHEET_WORDS.fillMerged);
      return;
    }
    const srcCount = (s.r1 - s.r0 + 1) * (s.c1 - s.c0 + 1);
    const total = (t.r1 - t.r0 + 1) * (t.c1 - t.c0 + 1) - srcCount;
    if (total <= 0) return;
    if (total > MAX_FILL_CELLS || srcCount > MAX_FILL_CELLS) {
      props.api.say(tr("deliverables.sheet.fillLimit", { n: MAX_FILL_CELLS.toLocaleString("en-US") }));
      return;
    }
    const index = active();
    const name = sheet().name;
    const inputs = new Map<string, string>();
    const reads: Promise<void>[] = [];
    for (let r = s.r0; r <= s.r1; r++)
      for (let c = s.c0; c <= s.c1; c++) {
        if (!cellAt(r, c)) {
          inputs.set(`${r}:${c}`, "");
          continue;
        }
        reads.push(
          cl
            .call("xlsx.cell", index, r, c)
            .catch(() => undefined)
            // A text source stays text in the cells filled (`007`, `TRUE`, `=A1` held as text; Review 1 P2-1).
            .then((d) => void inputs.set(`${r}:${c}`, reentryInput(cellInput(d), !!d && !d.formula && d.type === "string"))),
        );
      }
    await Promise.all(reads);
    if (index !== untrack(active)) return;
    const skip = new Set<number>();
    for (let r = t.r0; r <= t.r1; r++) if (skipRow(r)) skip.add(r);
    const plan = fillPlan(s, t, (r, c) => inputs.get(`${r}:${c}`) ?? "", skip, opts);
    // An empty source over an empty cell writes nothing.
    const ops = plan.filter((p) => p.input !== "" || cellAt(p.r, p.c)).flatMap((p) => cellInputOps(name, a1Of(p.r, p.c), p.input));
    // The source's look goes with its values (Iter 3B), in the same undo step: runs of cells taking one style, each one
    // op, written only where a cell's look differs from its source's.
    const down = t.r1 > s.r1 || t.r0 < s.r0;
    const len = down ? s.r1 - s.r0 + 1 : s.c1 - s.c0 + 1;
    const styled = plan
      .map((p) => {
        const off = down ? p.r - s.r0 : p.c - s.c0;
        const k = ((off % len) + len) % len;
        const from = down ? cellAt(s.r0 + k, p.c) : cellAt(p.r, s.c0 + k);
        return { r: p.r, c: p.c, idx: from?.[2] ?? 0, now: cellAt(p.r, p.c)?.[2] ?? 0 };
      })
      .filter((x) => x.idx !== x.now)
      .sort((a, b) => (down ? a.c - b.c || a.r - b.r : a.r - b.r || a.c - b.c));
    for (let i = 0; i < styled.length; ) {
      let j = i;
      while (j + 1 < styled.length && styled[j + 1]!.idx === styled[i]!.idx && (down ? styled[j + 1]!.c === styled[i]!.c && styled[j + 1]!.r === styled[j]!.r + 1 : styled[j + 1]!.r === styled[i]!.r && styled[j + 1]!.c === styled[j]!.c + 1)) j++;
      const a = styled[i]!;
      const b = styled[j]!;
      const range = a1Of(a.r, a.c, b.r, b.c);
      const css = styles()[a.idx];
      // The source's whole look, its font the workbook's own when it names none (Review 1 M2a); each further line its
      // edges are drawn in (dashed, another colour) in an op of its own (Review 1 M2b).
      ops.push(...cellStyleOps(name, range, styleFromCss(css, formats()[a.idx], baseFont())));
      for (const border of bordersFromCss(css).slice(1)) ops.push(...cellStyleOps(name, range, { border }));
      i = j + 1;
    }
    if (ops.length === 0) return;
    // Formats ride on the values: a formatted fill can pass the edit session's own cap (Review 1 M2c), named as a fill's.
    if (ops.length > SESSION_MOST_OPS) {
      props.api.say(tr("deliverables.sheet.fillLimit", { n: MAX_FILL_CELLS.toLocaleString("en-US") }));
      return;
    }
    if (await stage(`Fill ${a1Of(t.r0, t.c0, t.r1, t.c1)}`, ops)) void pick(t);
  }

  /**
   * Drags the fill handle: the target follows the pointer (dashed), the grid scrolls when the pointer nears its edge,
   * and filling happens on release. The target is kept in a plain variable (the signal only draws it): a release in
   * the same tick as the last move still fills (Solid 2 hands a signal's new value back only after the flush). Escape
   * drops it.
   * On the finger's area (`.dlv-fill-area`) a press is a tap until it has gone `FILL_SLOP_PX`: a finger slips a few px, and
   * the next cell's words stand under it. A tap off the square that is drawn is a press on the cell under it.
   */
  function startFill(e: PointerEvent) {
    const from = range();
    if (!from || e.button !== 0 || !editable()) return;
    e.preventDefault();
    e.stopPropagation();
    // A fill drag still under way (a second pointer's press on the handle) ends unfilled first: never two sets of
    // listeners, never two fills on one release.
    fillDrag?.();
    // No cell drag goes on under the fill's (one whose button came up outside the grid picked stray cells as the fill
    // drag passed over them), and no text the browser selected stays: under a finger's tap it does, for the caret of a
    // formula being typed is that too, and the tap puts its reference there.
    dragFrom = null;
    refDrag = null;
    const handle = e.currentTarget as HTMLElement;
    const finger = handle === fillArea;
    let going = !finger;
    const unselect = () => {
      if (going) window.getSelection?.()?.removeAllRanges?.();
    };
    unselect();
    const wrap = grid?.parentElement ?? null;
    const id = e.pointerId;
    let live: Sel | null = null;
    let last: { x: number; y: number } | null = null;
    let frame = 0;
    try {
      handle.setPointerCapture?.(id);
    } catch {
      // A pointer the browser does not track (a synthetic one): the window still hears its moves and release.
    }
    // The cell the handle is on, found again by its address should a redraw replace it (the handle leaves with it).
    const cornerAt = (handle.closest("td") as HTMLElement | null)?.dataset.cell ?? `${from.r1}:${from.c1}`;
    const cornerCell = () => (handle.isConnected ? (handle.closest("td") as HTMLElement | null) : null) ?? (grid?.querySelector(`[data-cell="${cornerAt}"]`) as HTMLElement | null);
    // The source's box on screen now (a scroll or zoom moves it): its top-left cell to the cell the handle is on.
    const sourceBox = (): FillBox | null => {
      const [a, z] = [grid?.querySelector(`[data-cell="${from.r0}:${from.c0}"]`), cornerCell()];
      if (!z) return null;
      const end = boxOf(z, grid);
      const first = a ? boxOf(a, grid) : end;
      return { left: Math.min(first.left, end.left), top: Math.min(first.top, end.top), right: Math.max(first.right, end.right), bottom: Math.max(first.bottom, end.bottom) };
    };
    // The point held inside the cells in view: over a head, past the grid's edge or off it, the edge cell is aimed at.
    const inCells = (x: number, y: number) => {
      if (!wrap || !grid) return { x, y };
      const w = clientBox(wrap)!;
      const t = boxOf(grid, grid);
      const head = grid.querySelector(".dlv-corner");
      const corner = head && boxOf(head, grid);
      const left = Math.max(w.left, t.left, corner?.right ?? -Infinity) + 1;
      const top = Math.max(w.top, t.top, corner?.bottom ?? -Infinity) + 1;
      const right = Math.min(w.right, t.right) - 1;
      const bottom = Math.min(w.bottom, t.bottom) - 1;
      return { x: right < left ? x : Math.min(Math.max(x, left), right), y: bottom < top ? y : Math.min(Math.max(y, top), bottom) };
    };
    // A long press that has opened the menu is no tap: let go, what the menu is for stays picked.
    let menuOpened = false;
    const opened = () => (menuOpened = true);
    if (finger) {
      fillTaps = [fillTaps[1], { of: sel(), onSquare: onFillSquare(e.clientX, e.clientY), cell: cellUnder(e.clientX, e.clientY)?.dataset.cell }];
      handle.addEventListener("contextmenu", opened);
    }
    const aim = (x: number, y: number) => {
      const p = inCells(x, y);
      const at = cellUnder(p.x, p.y)?.dataset.cell?.split(":").map(Number);
      const box = sourceBox();
      if (at && at.length === 2 && box) {
        live = fillTargetAt(from, at[0]!, at[1]!, box, x, y);
        setFillPreview(live);
      }
    };
    // Near an edge of the grid's scroller it scrolls, and the target follows.
    const EDGE = 32;
    const tick = () => {
      frame = 0;
      if (!wrap || !last) return;
      const box = wrap.getBoundingClientRect();
      const dx = last.x > box.right - EDGE ? 1 : last.x < box.left + EDGE ? -1 : 0;
      const dy = last.y > box.bottom - EDGE ? 1 : last.y < box.top + EDGE ? -1 : 0;
      if (!dx && !dy) return;
      wrap.scrollBy(dx * 16, dy * 16);
      aim(last.x, last.y);
      frame = requestAnimationFrame(tick);
    };
    // The drag's own pointer only, heard on the window: WebKit (an iPad's trackpad or finger) may drop the capture
    // mid-drag, and a release off the handle must still fill.
    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      // A mouse whose button is up again (released over another window, a dialog or the OS) ends the drag unfilled.
      if (ev.pointerType === "mouse" && !(ev.buttons & 1)) return abort();
      ev.preventDefault();
      if (!going && Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < FILL_SLOP_PX) return;
      if (!going) {
        going = true;
        unselect();
      }
      last = { x: ev.clientX, y: ev.clientY };
      aim(ev.clientX, ev.clientY);
      if (!frame) frame = requestAnimationFrame(tick);
    };
    const stop = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", drop);
      window.removeEventListener("keydown", cancel, true);
      window.removeEventListener("blur", abort);
      document.removeEventListener("visibilitychange", abort);
      handle.removeEventListener("lostpointercapture", lost);
      handle.removeEventListener("contextmenu", opened);
      if (fillDrag === stop) fillDrag = null;
      if (frame) cancelAnimationFrame(frame);
      frame = 0;
      placeFillSoon();
      setFillPreview(null);
      unselect();
    };
    const drop = (ev: PointerEvent) => {
      if (ev.pointerId === id) stop();
    };
    const up = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      end(ev);
      if (!going && !menuOpened && !fillTaps[1]?.onSquare) passTap(e, "mousedown", "mouseup");
    };
    // Dropped unfilled: nothing is written and the release that follows does nothing.
    const abort = () => {
      live = null;
      stop();
      try {
        if (handle.hasPointerCapture?.(id)) handle.releasePointerCapture(id);
      } catch {
        // Not captured (a synthetic pointer): the listeners are gone already.
      }
    };
    // Escape while dragging drops the fill, and the key goes no further (the grid's own Escape is not run).
    const cancel = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      ev.preventDefault();
      ev.stopPropagation();
      abort();
    };
    // The capture lost only counts once the handle has left the page (a save or busy state redrew the grid mid-drag):
    // WebKit drops it from a handle still there mid-drag, and that drag goes on, heard on the window.
    const lost = () => {
      if (!handle.isConnected) abort();
    };
    // Option (Alt) held at release counts one number up by one (Sheets' increment), else it is copied; off a Mac Ctrl
    // does too, as Sheets has it there (Alt+drag moves the window on many Linux desktops; Review 1 M3).
    const end = (ev: PointerEvent) => {
      const t = live;
      stop();
      if (!t) return;
      const to = ordered(t);
      press(to.r1, to.c1);
      void runFill(from, t, { increment: ev.altKey || (!MAC && ev.ctrlKey) });
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", drop);
    window.addEventListener("keydown", cancel, true);
    // The window losing focus (another app, a dialog) or the page hidden mid-drag drops the fill.
    window.addEventListener("blur", abort);
    document.addEventListener("visibilitychange", abort);
    handle.addEventListener("lostpointercapture", lost);
    fillDrag = stop;
  }
  /** The fill drag under way, ended if the editor goes mid-drag (its window key listener with it). */
  let fillDrag: (() => void) | null = null;
  onCleanup(() => fillDrag?.());

  /**
   * The cell under a point, never the handle: a finger's 44px touch area round it would answer for the cells beside the
   * corner, and they would read as the source's own.
   */
  function cellUnder(x: number, y: number): HTMLElement | null {
    const stack = document.elementsFromPoint ? document.elementsFromPoint(x, y) : [document.elementFromPoint(x, y)];
    for (const el of stack) {
      if (!el || el.closest(".dlv-fill-handle")) continue;
      const td = el.closest("td[data-cell]") as HTMLElement | null;
      if (!td || !grid?.contains(td)) continue;
      const b = boxOf(td, grid);
      if (x >= b.left && x <= b.right && y >= b.top && y <= b.bottom) return td;
    }
    return null;
  }
  /** Whether a point is on the fill handle's square as it is drawn, not in the finger's area round it. */
  function onFillSquare(x: number, y: number): boolean {
    const drawn = grid?.querySelector(".dlv-fill-handle");
    const b = drawn && boxOf(drawn, grid);
    return !!b && x >= b.left && x <= b.right && y >= b.top && y <= b.bottom;
  }

  /**
   * The last two presses on the finger's area: what was picked then, whether it was on the square that is drawn, and the
   * cell under it.
   */
  let fillTaps: ({ of: Sel | null; onSquare: boolean; cell: string | undefined } | undefined)[] = [];
  /** The last of them, as a mouse's events on that cell: it answers as for any press (picked, or a formula's reference). */
  function passTap(at: MouseEvent, ...types: ("mousedown" | "mouseup" | "dblclick")[]) {
    const cell = fillTaps[1]?.cell;
    const td = cell ? grid?.querySelector(`[data-cell="${cell}"]`) : null;
    for (const type of types) td?.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, view: window, clientX: at.clientX, clientY: at.clientY, shiftKey: at.shiftKey, buttons: type === "mousedown" ? 1 : 0, detail: type === "dblclick" ? 2 : 1 }));
  }
  /**
   * A double tap on the finger's area: the fill handle's own where both were on its square, of one pick (the first may have
   * picked the cell whose square the second is on); else the cell's under it.
   */
  function areaTwice(e: MouseEvent) {
    const [a, b] = fillTaps;
    if (a?.onSquare && b?.onSquare && a.of === b.of) void fillToEnd();
    else passTap(e, "dblclick");
  }

  /** A double-click on the fill handle fills down to where the neighbouring data ends. */
  async function fillToEnd() {
    const cl = proj.client();
    const from = range();
    if (!cl || !from) return;
    const last = await cl.call("xlsx.fillTarget", active(), from).catch(() => null);
    if (typeof last !== "number" || last <= from.r1) return;
    press(last, Math.max(from.c0, from.c1));
    await runFill(from, { ...from, r1: last });
  }

  // ------------------------------------------------------------------------------------------------- the view filter

  /** The sheet's own filter, when the sheet in view has one. */
  const sheetFilter = () => sheetFilters().get(active()) ?? null;
  /**
   * Rows under the filter past those drawn, read only to know what the view filter hides (never drawn: the grid
   * keeps paging by `ROW_STEP`), and the first row not read at all.
   */
  const [scan, setScan] = createSignal<{ rows: EngineRow[]; to: number }>({ rows: [], to: 0 }, { ownedWrite: true });
  const scanCells = createMemo(() => cellIndex(scan().rows));
  /** What a cell shows, from the rows drawn or those read for the filter. */
  const shownAt = (r: number, c: number) => cellAt(r, c)?.[1] ?? scanCells().get(r)?.get(c)?.[1] ?? "";
  /** The first row whose value is not known here. */
  const readTo = () => Math.max(rowsMost(), scan().to);
  /** Rows the view filter hides (none without one), among the rows read. */
  const hidden = createMemo(() => {
    const f = sheetFilter();
    return f ? hiddenRows({ r0: f.range.r0, r1: Math.min(f.range.r1, readTo() - 1) }, viewFilter(), shownAt) : new Set<number>();
  });
  /** The rows drawn: the view filter's hidden rows are not in the page at all. */
  const drawnRows = createMemo(() => {
    const h = hidden();
    return Array.from({ length: extent().rows }, (_, i) => i).filter((r) => !h.has(r));
  });
  /**
   * A row no write may touch while the view filter is on: one it hides, or one under the filter not read yet (its
   * value, so whether it is hidden, is not known here).
   */
  const skipRow = (r: number) => {
    if (hidden().has(r)) return true;
    const f = sheetFilter();
    return !!f && viewFilter().length > 0 && r > f.range.r0 && r <= f.range.r1 && r >= readTo();
  };

  // Merged ranges over the rows drawn (Review 1 P2-1): a range whose top-left row the view filter hides is drawn as its
  // own cells; one drawn spans only its rows that are drawn, so no row ever carries another column's cells.
  const liveMerges = createMemo(() => drawnMerges(merges(), (r) => !skipRow(r)), { equals: sameData });
  // Iter 2C R1 (Review 1 P2-5): merges that change under the selection (Undo of an Unmerge, a filter cleared that brings
  // a merge's top-left back) re-anchor it on the merge, never leaving it on a covered cell, which is not drawn.
  createEffect(
    () => liveMerges(),
    (ms) => {
      const s = untrack(sel);
      if (!s) return;
      const next = anchorToMerge(s, ms);
      if (next !== s) void pick(next, null);
    },
  );
  const mergeGrid = createMemo(() => mergeLayout(liveMerges(), extent(), (r) => !skipRow(r)));
  /** The most rows a merge drawn spans: how far up from the selection's foot a cell can reach it. */
  const tallest = createMemo(() => Math.max(1, ...[...mergeGrid().spans.values()].map((x) => x.rows)));
  /** The frozen panes' places and lines as drawn (`measureFreeze`). */
  const [freezeAt, setFreezeAt] = createSignal<{ tops: number[]; lefts: number[]; line: number; rule: number; medium: number }>({ tops: [], lefts: [], line: 1, rule: 2, medium: 2 }, { ownedWrite: true, equals: sameData });
  /** What of a sheet with frozen panes lies over what: the levels `freezeCss` gives its cells, and what `ringAt` stands clear of. Null with none frozen. */
  const paneOrder = createMemo(() => {
    const f = frozen();
    if (f.rows === 0 && f.cols === 0) return null;
    const { tops, lefts } = freezeAt();
    // The panes' last row and column, and the first past them, of those a filter leaves drawn.
    const off = hidden();
    const drawnFrom = (r: number) => {
      while (off.has(r)) r++;
      return r;
    };
    const drawnTo = (r: number) => {
      while (r >= 0 && off.has(r)) r--;
      return r;
    };
    const [firstRow, lastRow, nextRow] = [drawnFrom(0), drawnTo(tops.length - 1), drawnFrom(tops.length)];
    const [lastCol, nextCol] = [lefts.length - 1, lefts.length];
    const { rows: ROWS, cols: COLS } = extent();
    const merges = liveMerges().map((m) => ({ ...m, r1: Math.max(m.r0, drawnTo(m.r1)) }));
    // By a style's number, so read with the styles themselves: an edit may number them anew.
    const [book, looks] = [styles(), new Map<number, Record<string, string>>()];
    const styleAt = (r: number, c: number) => {
      const i = cellAt(r, c)?.[2] ?? -1;
      let own = looks.get(i);
      if (!own) looks.set(i, (own = cellStyle(book[i])));
      return own;
    };
    const parts = new Map<string, Sel>();
    for (const m of merges) for (let r = m.r0; r <= Math.min(m.r1, ROWS - 1); r++) for (let c = m.c0; c <= Math.min(m.c1, COLS - 1); c++) parts.set(`${r}:${c}`, m);
    const whole = (r: number, c: number): Sel => parts.get(`${r}:${c}`) ?? { r0: r, c0: c, r1: r, c1: c };
    // What lies over what, inside the table alone (`isolation`), over all a scrolled cell draws (its fill handle, 3): the
    // frozen columns' cells (4), the frozen rows' (5), then, from 6, what a merge in the frozen columns that runs down out
    // of the frozen rows needs (`tall`); the cells in both, over every other cell, a merge of any height too; the row heads,
    // the column heads, the corner (Review 1 P2-6), under a function's hint (sheet.css, 20).
    //
    // A `tall` merge scrolls up out of the frozen rows and leaves its columns' own cells in its place: those are over the
    // frozen rows' cells too then, or these scroll across it; and so are the cells of the column before one with a left
    // border, whose line shows where the frozen cells there leave theirs clear for that border. A title that runs across
    // out of the frozen columns (`wide`) is over the columns under it, and its rows' cells with it, which take its place as
    // it scrolls; and under the columns before it, which it scrolls across under. So the rows go by the column their title
    // starts in, and the columns between two such starts together: one order serves them all.
    const tall = merges.filter((m) => m.c1 <= lastCol && m.r0 <= lastRow && m.r1 > lastRow);
    const wide = tall.length ? merges.filter((m) => m.c0 <= lastCol && m.c1 > lastCol && m.r1 <= lastRow) : [];
    const starts = [...new Set(wide.map((w) => w.c0))].sort((a, b) => a - b);
    const raised = (a: number, b = a) => tall.some((t) => t.c0 - (styleAt(t.r0, t.c0)["--cb-l"] ? 1 : 0) <= b && t.c1 >= a);
    /** Which title start a row's cells go by, the first 0; -1 for a row with no title. */
    const titled = (r: number) => starts.indexOf(wide.find((w) => w.r0 <= r && w.r1 >= r)?.c0 ?? -1);
    const span = (a: number, b: number) => Array.from({ length: b - a + 1 }, (_, i) => a + i);
    // A merge past the title in some of its rows alone (D1:G2 beside A1:C1) is over the columns' cells, which would show in
    // the title's row, and under the tall merge beside it in the others.
    const partly = merges.filter((m) => m.c0 > lastCol && m.r1 <= lastRow && new Set(span(m.r0, m.r1).map(titled)).size > 1).map((m) => ({ m, by: Math.min(...span(m.r0, m.r1).map(titled).filter((i) => i >= 0)) }));
    const rowRank = (i: number) => (i < 0 ? -1 : 4 * (starts.length - 1 - i) + 3);
    const colRank = (c: number, t = false) => {
      const under = starts.filter((x) => x <= c).length;
      return 4 * (starts.length - under) + (t && partly.some((p) => p.by === under - 1) ? 2 : 0);
    };
    const rankOf = (m: Sel) => {
      if (m.c1 <= lastCol) return m.r1 > lastRow && raised(m.c0, m.c1) ? colRank(m.c1, m.r0 <= lastRow) : -1;
      if (m.r1 > lastRow) return -1;
      const by = partly.find((p) => p.m.r0 === m.r0 && p.m.c0 === m.c0)?.by;
      return by === undefined ? rowRank(titled(m.r0)) : 4 * (starts.length - 1 - by) + 1;
    };
    const ranks = [...new Set([...span(0, lastRow).map((r) => rowRank(titled(r))), ...(tall.length ? span(0, lastCol).filter((c) => raised(c)).map((c) => colRank(c)) : []), ...merges.map(rankOf)])].filter((v) => v >= 0).sort((a, b) => a - b);
    // Eight at most, the lowest sharing one: the heads stay under the hint.
    const zOf = (rank: number, or: number) => (rank < 0 ? or : 6 + Math.max(0, ranks.indexOf(rank) - Math.max(0, ranks.length - 8)));
    const both = 6 + Math.min(8, Math.max(2, ranks.length));
    const Z = { col: 4, row: 5, both, rowHead: both + 1, frozenRowHead: both + 2, colHead: both + 3, frozenColHead: both + 4, corner: both + 5 };
    // The level a cell or a merge lies on (0: it scrolls both ways), and which of two is drawn over the other: the higher,
    // or on one level the later in the page.
    const level = (m: Sel) => (m.c1 <= lastCol ? (m.r1 <= lastRow ? Z.both : zOf(rankOf(m), Z.col)) : m.r1 <= lastRow ? zOf(rankOf(m), Z.row) : 0);
    const over = (a: Sel, b: Sel) => level(a) > level(b) || (level(a) === level(b) && (a.r0 > b.r0 || (a.r0 === b.r0 && a.c0 > b.c0)));
    return { off, drawnFrom, drawnTo, firstRow, lastRow, nextRow, lastCol, nextCol, merges, styleAt, whole, tall, wide, starts, raised, titled, span, rowRank, colRank, zOf, Z, level, over };
  });
  /**
   * The ring round the selection: its first and last rows drawn (a filter may hide the ends of the range), and `inside`, how
   * many px each side stands in from its line, two bits a side (`t r b l`, the first lowest). It lies on the gridline round
   * the range; on a side where the file has a border of its own, or that is the heads', it stands inside that line, all along
   * it, so the border stays in sight and the ring is one line, never stepped from cell to cell. So it does beside a cell of
   * the frozen panes with a border there, and beside one that lies over the range's own (`paneOrder`) and draws on that line:
   * its gridline, or the end of a border across it; a medium border there takes 1px more. `at`: the same of the active cell's
   * own lines, inside the range.
   */
  const ringAt = createMemo(
    () => {
      const s = range();
      if (!s) return null;
      const rows = drawnRows();
      const at = rows.filter((r) => r >= s.r0 && r <= s.r1);
      const [r0, r1] = [at[0], at.at(-1)];
      if (r0 === undefined || r1 === undefined) return null;
      const [f, { spans, covered }] = [frozen(), mergeGrid()];
      const order = paneOrder();
      const whole = (r: number, c: number): Sel => order?.whole(r, c) ?? ((k) => (spans.has(k) || covered.has(k) ? mergeAt(liveMerges(), r, c) : null))(`${r}:${c}`) ?? { r0: r, c0: c, r1: r, c1: c };
      // Right to left the columns run the other way, but a cell's borders and its line stay on their sides: at its right.
      const rtl = !!gridEl()?.closest("[dir=rtl]");
      const lined = (n: Sel, k: number) => styles()[cellAt(n.r0, n.c0)?.[2] ?? -1]?.[(["borderTop", "borderRight", "borderBottom", "borderLeft"] as const)[(rtl && k & 1 ? k + 2 : k) & 3]!];
      /** How far in from its line a cell's side `k` is clear, beside `o`; `own`: whatever its own border is. */
      const clear = (n: Sel, o: Sel, k: number, own = true) => {
        const mine = own && lined(n, k) ? 1 : 0;
        if (!order) return mine;
        const its = lined(o, k + 2);
        // A merge of the panes leaves its whole side clear for a border past them, and the cells beside the rest of it, which may
        // lie over it, draw their line there (`leads`).
        if (o.r1 >= f.rows && o.c1 >= f.cols) return its && order.level(n) > 0 && (n.r0 !== n.r1 || n.c0 !== n.c1) ? 1 : mine;
        // Whose the line between them is: that of the cell above it, or at its left.
        const over = order.over(o, n), theirs = k === 0 || k === (rtl ? 1 : 3);
        if (over && theirs && /^2px/.test(String(its))) return 2;
        const past = o.r1 < f.rows && o.c1 < f.cols && (n.r1 >= f.rows || n.c1 >= f.cols);
        // On the panes' last line it is left clear for what is past them (`freezeCss`).
        const drawn = theirs && !(k === 0 ? o.r1 === order.lastRow : o.c1 === order.lastCol);
        return its || past || (over && (drawn || lined(o, k + 1) || lined(o, k + 3))) ? 1 : mine;
      };
      /** Whether `o`, across the corner where a cell's sides `k` and `j` meet, draws on it over the cell: a border's end, or its own lines' in both panes. */
      const meets = (n: Sel, o: Sel, k: number, j: number) => !!order && (o.r1 < f.rows || o.c1 < f.cols) && order.over(o, n) && !!(lined(o, k + 2) || lined(o, j + 2) || (k === 0 && j === (rtl ? 1 : 3) && o.r1 < f.rows && o.c1 < f.cols));
      /** The sides of a range from `top` to `foot`, packed. */
      const sides = (q: Sel, top: number, foot: number, own = true) => {
        const down = rows.filter((r) => r >= top && r <= foot);
        const across = Array.from({ length: Math.min(q.c1, extent().cols - 1) - q.c0 + 1 }, (_, i) => q.c0 + i);
        const [up, next] = [rows[rows.indexOf(top) - 1], rows[rows.indexOf(foot) + 1]];
        const most = (of: number[]) => of.reduce((a, b) => Math.max(a, b), 0);
        const row = (r: number, o: number | undefined, k: number) => (o === undefined ? (k === 0 ? 1 : most(across.map((c) => (own && lined(whole(r, c), k) ? 1 : 0)))) : most(across.map((c) => clear(whole(r, c), whole(o, c), k, own))));
        const col = (c: number, o: number, k: number) => (o < 0 ? 1 : most(down.map((r) => clear(whole(r, c), whole(r, o), k, own))));
        const by = [row(top, up, 0), col(q.c1, q.c1 + 1, 1), row(foot, next, 2), col(q.c0, q.c0 - 1, 3)];
        // Two sides on their lines meet where the cell across the corner may draw too, over them: the one along the row stands in.
        for (const [k, r, o] of [[0, top, up], [2, foot, next]] as const)
          for (const [j, c, d] of [[1, q.c1, q.c1 + 1], [3, q.c0, q.c0 - 1]] as const) if (!by[k] && !by[j] && o !== undefined && d >= 0 && meets(whole(r, c), whole(o, d), k, j)) by[k] = 1;
        return by.reduce((all, n, k) => all | (n << (2 * k)), 0);
      };
      // The active cell's lines beside a border of its own stand in from it as the stylesheet says (`--cb-`).
      const a = focusCell();
      const n = whole(a.r0, a.c0);
      const held = (f.rows > 0 || f.cols > 0) && at.includes(n.r0);
      return { r0, r1, inside: sides(s, r0, r1), at: held ? sides(n, n.r0, rows.filter((r) => r >= n.r0 && r <= n.r1).at(-1) ?? n.r0, false) : 0 };
    },
    { equals: sameData },
  );
  /** The rows drawn from `r` to the ring's foot, both counted; 0 for more than any merge spans. */
  const toFoot = (r: number, foot: number) => {
    const [off, most] = [hidden(), tallest()];
    let n = 1;
    for (let k = r + 1; k <= foot && n <= most; k++) if (!off.has(k)) n++;
    return n > most ? 0 : n;
  };
  /** A selection taking in every merged range it meets (unchanged, its anchor kept, when it meets none). */
  const grown = (x: Sel): Sel => {
    const g = growToMerges(x, liveMerges());
    const o = ordered(x);
    return g.r0 === o.r0 && g.c0 === o.c0 && g.r1 === o.r1 && g.c1 === o.c1 ? x : g;
  };

  /** Reads the rows under the filter past those drawn (up to `FILTER_ROWS_MOST`), so what it hides is known. */
  async function scanFilter(): Promise<void> {
    const cl = proj.client();
    const f = untrack(sheetFilter);
    const from = untrack(rowsMost);
    const to = f ? Math.min(f.range.r1 + 1, FILTER_ROWS_MOST) : 0;
    if (!cl || !f || untrack(viewFilter).length === 0 || to <= from) {
      setScan({ rows: [], to: 0 });
      return;
    }
    const index = untrack(active);
    const block = await cl.call("xlsx.block", index, from, to - 1).catch(() => null);
    if (index !== untrack(active) || proj.client() !== cl) return;
    setScan({ rows: block ? (block.rows as unknown as EngineRow[]) : [], to: block ? to : 0 });
  }
  const filterable = (c: number) => {
    const f = sheetFilter();
    return !props.compact && !!f && c >= f.range.c0 && c <= f.range.c1;
  };
  /** Some header cell is `filterable`: the filter's range meets the drawn columns (sheet-po2b.css reads it on the grid). */
  const hasFilterHead = () => {
    const f = sheetFilter();
    return !props.compact && !!f && f.range.c0 <= f.range.c1 && f.range.c1 >= 0 && f.range.c0 < extent().cols;
  };
  const filteredCol = (c: number) => viewFilter().some((f) => f.col === c);
  // The foot's figures follow the view filter: a filter applied or cleared counts the selection again.
  createEffect(
    () => viewFilter(),
    () => {
      const s = untrack(sel);
      if (s) void loadStats(s);
    },
  );

  /** Opens a column's filter list: the values it shows, those kept now (all, until filtered). */
  async function openFilter(col: number) {
    const cl = proj.client();
    const token = ++latest.filter;
    setFilterDraft(null);
    if (!cl || !Number.isInteger(col)) return;
    const got = await cl.call("xlsx.filterValues", untrack(active), col).catch(() => null);
    // Another column's list asked for meanwhile, or this one closed.
    if (!got || token !== latest.filter) return;
    const mine = untrack(viewFilter).find((f) => f.col === col);
    const f = untrack(sheetFilter);
    const head = f ? (cellAt(f.range.r0, col)?.[1] ?? "").trim() : "";
    setFilterDraft({ col, head, values: got.values, keep: new Set(mine ? [...mine.keep] : got.values), query: "", capped: got.capped === true });
  }

  function closeFilter() {
    latest.filter++;
    setFilterDraft(null);
  }

  /**
   * What a column's filter list hangs from in WebKit 18 and before, the grid zoomed: its button's box in the viewport's px,
   * where the list is drawn (`boxOf`). Told over the zoom, it took the list up to 277px from the button. Undefined for the
   * button itself, in every other browser and at 100%. The button is looked up each time: another column's, pressed with the
   * list open, takes it over.
   */
  const filterAnchor = () => {
    if (zoom() === 100 || boxScale(grid) === 1) return undefined;
    const button = () => grid?.querySelector(`thead th[data-col="${filterPop.getPayload()}"] .dlv-filter-btn`);
    const btn = button();
    if (!btn) return undefined;
    return {
      getBoundingClientRect: () => {
        const b = boxOf(button() ?? btn, grid);
        return { x: b.left, y: b.top, width: b.width, height: b.height };
      },
    };
  };
  /** Whether the cell with the list is wider than the room the heads and the panes leave. */
  const listCellWide = () => {
    const cell = grid?.querySelector(".dlv-list-btn")?.closest("td[data-cell]");
    const clear = grid && cell && clearRoom(grid, untrack(frozen), boxScale(grid));
    return !!clear && boxOf(cell, grid).width > clear.right - clear.left;
  };
  /**
   * The list's button in the viewport's px. A `wide` cell's stands at an end that may be out of sight: while any of the cell
   * shows, it counts as brought along it to where the cell still shows, `LIST_EDGE` in from the window's sides.
   */
  const listButtonBox = (btn: Element, wide: boolean): Edges => {
    const b = boxOf(btn, grid);
    const cell = wide ? btn.closest("td[data-cell]") : null;
    const port = cell && clientBox(grid?.parentElement);
    if (!port) return b;
    const c = boxOf(cell, grid);
    const [left, right] = [Math.max(port.left, LIST_EDGE), Math.min(port.right, window.innerWidth - LIST_EDGE)];
    const { top, bottom } = b;
    const { x } = c.right > left && c.left < right ? moveInto(b, { left, top, right, bottom }) : { x: 0 };
    // Edge by edge: `b` may be the browser's own DOMRect, of which a spread copies nothing.
    return { left: b.left - x, top, right: b.right - x, bottom };
  };
  /**
   * And what a cell's own list hangs from: a wide cell's, from where the cell shows (`listButtonBox`); in WebKit 18 and
   * before, the grid zoomed, from its button as told below; else from the button itself (undefined). Drawn in the grid
   * there, the list is placed in the grid's own px; but the window is measured in the viewport's, so above 100% a list at
   * the foot ran on past it unseen. With no room for it under the button it hangs from as far above as ends it there. From
   * the button's end alone: held in from that window's side, it would slide along the button below 100%.
   */
  const listAnchor = () => {
    const wide = listWide();
    if (!wide && (zoom() === 100 || boxScale(grid) === 1)) return undefined;
    const btn = grid?.querySelector(".dlv-list-btn");
    if (!btn) return undefined;
    return {
      getBoundingClientRect: () => {
        const b = listButtonBox(btn, wide);
        const k = boxScale(grid);
        if (k === 1) return { x: b.left, y: b.top, width: b.right - b.left, height: b.bottom - b.top };
        const [end, top, bottom] = [b.right / k, b.top / k, b.bottom / k];
        const high = grid?.querySelector<HTMLElement>(".dlv-list-menu")?.offsetHeight ?? 0;
        const above = k > 1 && bottom + LIST_GAP + high > window.innerHeight / k - LIST_EDGE;
        return above ? { x: end, y: top - 2 * LIST_GAP - high, width: 0, height: 0 } : { x: end, y: top, width: 0, height: bottom - top };
      },
    };
  };
  /** The most of the window that list may take there, in the grid's own px: the room over its button or under it. */
  const listRoom = () => {
    const btn = zoom() === 100 ? null : grid?.querySelector(".dlv-list-btn");
    const k = boxScale(grid);
    if (!btn || k <= 1) return undefined;
    const b = btn.getBoundingClientRect();
    return { "--u-pop-room": `${Math.floor(Math.max(b.top, window.innerHeight / k - b.bottom) - LIST_GAP - LIST_EDGE)}px` };
  };

  const editFilter = (fn: (d: FilterDraft) => FilterDraft) => {
    const d = filterDraft();
    if (d) setFilterDraft(fn(d));
  };

  /** Keeps the column's checked values (all of them: no filter on it). */
  async function applyFilter() {
    const d = filterDraft();
    if (!d) return;
    const others = viewFilter().filter((f) => f.col !== d.col);
    const next = d.keep.size >= d.values.length ? others : [...others, { col: d.col, keep: new Set(d.keep) }];
    setViewFilter(next);
    const f = sheetFilter();
    if (!f || next.length === 0) {
      setScan({ rows: [], to: 0 });
      return;
    }
    // Every row under the filter is read (up to `FILTER_ROWS_MOST`), so what it hides is known, never guessed; the
    // grid itself keeps drawing a page of rows at a time.
    await scanFilter();
    // The selection never stays on a row the filter now hides: it moves to the nearest row shown below, or goes.
    const s = untrack(sel);
    if (!s) return;
    const now = hiddenRows({ r0: f.range.r0, r1: Math.min(f.range.r1, untrack(readTo) - 1) }, next, shownAt);
    const o = ordered(s);
    let hit = false;
    for (let r = o.r0; r <= o.r1 && !hit; r++) hit = now.has(r);
    if (!hit) return;
    let r = o.r0;
    while (r <= f.range.r1 && now.has(r)) r++;
    if (r > f.range.r1) setSel(null);
    else void pick({ r0: r, c0: o.c0, r1: r, c1: o.c0 });
  }

  const resetFilter = () => {
    const d = filterDraft();
    if (d) setViewFilter(viewFilter().filter((f) => f.col !== d.col));
  };

  /** The foot's counts: rows under the header row, and those the view filter leaves. */
  const filterCounts = () => {
    const f = sheetFilter();
    if (!f || viewFilter().length === 0) return null;
    const total = Math.max(0, f.range.r1 - f.range.r0);
    // Rows past those read are not counted as shown: their values are not known here.
    const unread = Math.max(0, f.range.r1 - Math.max(f.range.r0, readTo() - 1));
    return { shown: total - hidden().size - unread, total };
  };

  // ------------------------------------------------------------------------------------------------- find

  /**
   * Find across the workbook (DL-2C follow-up R5): every shown sheet, in workbook order from the one in view, read once
   * per query and per drawn workbook (an edit draws it again: the matches are found afresh). Enter steps to the next
   * match, Shift+Enter the one before, round the ends; a match on another sheet opens that sheet first.
   */
  /** Find's latest press: an answer to an older one is dropped, never laid over a newer one. */
  let findGen = 0;
  /** The workbook search in flight, by query and drawn workbook: a press meanwhile waits for it, never a second. */
  let scanning: { key: string; run: Promise<{ matches: SheetMatch[]; complete: boolean }> } | null = null;

  async function runFind(dir: 1 | -1 = 1, land?: (matches: readonly SheetMatch[]) => number) {
    const q = query().trim();
    const cl = proj.client();
    const gen = ++findGen;
    if (!q || !cl) {
      setFound(null);
      return;
    }
    const stale = () => gen !== findGen || query().trim() !== q || proj.client() !== cl;
    const f = found();
    let next = f && f.complete && f.query === q && f.view === latest.view ? { ...f, at: stepMatch(f.at, f.matches.length, dir) } : null;
    if (!next) {
      const view = latest.view;
      const got = await searchFor(q, cl);
      // Typed on, the workbook drawn again, or pressed again meanwhile: this answer is not the one to show.
      if (stale() || latest.view !== view) return;
      // Found again over an incomplete search: kept where it stood, never back at the first.
      const was = f && f.query === q ? f : null;
      const at = land ? land(got.matches) : was ? findPlace(was, got.matches, dir) : dir === 1 || !got.matches.length ? 0 : got.matches.length - 1;
      next = { query: q, view, matches: got.matches, complete: got.complete, at };
    }
    setFound(next);
    const m = next.matches[next.at];
    if (!m) return;
    const growTo = m.r >= rowsMost() ? Math.ceil((m.r + 1) / ROW_STEP) * ROW_STEP : null;
    const redrawn = m.sheet !== active() || growTo !== null;
    if (redrawn) {
      if (growTo !== null) setRowsMost(growTo);
      if (m.sheet !== active()) setActiveName(m.sheetName);
      finding = true;
      try {
        // A load overtaken by the sheet's own progress read (`refreshSheet`) still put the sheet in view.
        await loadSheet(m.sheet);
      } finally {
        finding = false;
      }
      if (stale() || untrack(active) !== m.sheet) return;
    }
    // The match picked on its own sheet: selected, in the formula bar and the steer chip (`Detail!A1`).
    const at = { r0: m.r, c0: m.c, r1: m.r, c1: m.c };
    if (redrawn) {
      // Another sheet drawn under the scroller, which the browser moves to fit: brought into view at once, as a note's
      // cell is. A reveal left to the next frame takes that move for someone's scroll, and lets it stand.
      // Under a merge, the merge is what the pick selects.
      const cell = anchorToMerge(at, untrack(liveMerges));
      const picked = pick(at, null);
      scrollJumpTo(cell.r0, cell.c0);
      return picked;
    }
    unpress();
    await pick(at);
    scrollToCell(m.r, m.c);
  }

  /**
   * The workbook searched for `q` as the view, Find and replace's options and its scope now are (Iter 3B: another set is
   * another search), one search shared by every caller while it runs.
   */
  function searchFor(q: string, cl: NonNullable<ReturnType<typeof proj.client>>) {
    const view = latest.view;
    const fo = untrack(frOpen) ? untrack(frOpts) : undefined;
    const only = untrack(frOpen) && untrack(frScope) === "sheet" ? untrack(active) : undefined;
    const key = `${view}\n${q}\n${fo ? JSON.stringify(fo) : ""}\n${only ?? "all"}`;
    if (scanning?.key !== key) {
      const engine = { call: (cl.call as unknown as EngineCall).bind(cl), on: (event: "xlsx:progress", fn: (data: unknown) => void) => cl.on(event, fn as never) };
      const run = findAcrossWorkbook(engine, untrack(sheets), untrack(active), q, {
        stale: () => query().trim() !== q || latest.view !== view || proj.client() !== cl,
        find: fo,
        only,
      });
      scanning = { key, run };
      void run.finally(() => {
        if (scanning?.run === run) scanning = null;
      });
    }
    return scanning!.run;
  }

  // ------------------------------------------------------------------- Iter 3B: Find and replace

  /** Find and replace's panel (Cmd/Ctrl+Shift+H, Edit › Find and replace): the words to put, its options and scope. */
  const [frOpen, setFrOpen] = createSignal(false, { ownedWrite: true });
  /** How many times this panel was asked for with Replace (`MobileFind`'s `unfoldReplace`); 0 for Find alone. */
  const [replaceAsked, setReplaceAsked] = createSignal(0, { ownedWrite: true });
  const [byText, setByText] = createSignal("", { ownedWrite: true });
  const [frOpts, setFrOpts] = createSignal<FindOpts>({ matchCase: false, whole: false, formulas: false }, { ownedWrite: true });
  const [frScope, setFrScope] = createSignal<"sheet" | "all">("all", { ownedWrite: true });
  let frInput: HTMLInputElement | undefined;
  onCleanup(() => (frInput = undefined));

  /** An option or the scope changed: what was found is found again. */
  const refind = () => {
    setFound(null);
    scanning = null;
  };
  /** `withReplace`: asked for by name (Cmd/Ctrl+Shift+H, Ctrl+H, the menu), so a short bar's Replace unfolds; false for Find alone. */
  const openFindReplace = (withReplace = true) => {
    if (props.compact || props.placement === "compare") return;
    // Opened afresh for Find alone, a short bar's Replace is folded, whatever the last one asked.
    if (withReplace && offersReplace()) setReplaceAsked((n) => n + 1);
    else if (!untrack(frOpen)) setReplaceAsked(0);
    // Already open: its Find field takes the keys again, what was found kept.
    if (!untrack(frOpen)) {
      setFrOpen(true);
      refind();
    }
    // The field drawn now (a menu that closes as it opens it, the panel drawn after the flush), waited for a few frames.
    const focusField = (tries = 0) => {
      if (frInput?.isConnected) {
        frInput.focus({ preventScroll: true });
        frInput.select();
      } else if (tries < 6) requestAnimationFrame(() => focusField(tries + 1));
    };
    queueMicrotask(() => focusField());
  };
  const closeFindReplace = () => {
    setFrOpen(false);
    refind();
    const a = activeAt();
    if (a) focusGridCell(a.r, a.c);
  };
  /** The panel is drawn here: never on a card or Compare's side (their Find is the surface's), and once the book is open. */
  const ownsFindReplace = () => !props.compact && props.placement !== "compare" && phase() === "ready";
  /** While the book may be edited (a save under way holds the buttons, never takes the row away from the keys). */
  const offersReplace = () => chromeEdit() && !sheetLocked();
  /** A phone held upright: Find takes the surface's top bar, and its Replace row the bottom one (`MobileFind`). */
  const mobileFind = () => ownsFindReplace() && !!host?.findBarMount?.();
  /** Find and replace's keys in either phone bar, as the panel's: an input method's Escape keeps it open (Review 2 R3). */
  const onPhoneFindKey = (e: KeyboardEvent) => {
    // An Escape the options menu took (it closes only the menu) is never Find's.
    if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || findKeys(e)) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeFindReplace();
    }
  };
  // Find in file (the surface's More and Cmd/Ctrl+F) opens this panel, never the surface's field beside it.
  createEffect(ownsFindReplace, (on) => (on ? host?.registerFind?.({ open: () => openFindReplace(false), close: closeFindReplace, isOpen: frOpen }) : undefined));
  /**
   * Find and replace's keys where text is typed (Review 1 P2-3): the panel, the formula bar and a cell's editor answer
   * Cmd/Ctrl+Shift+H, Ctrl+H (off a Mac) and Cmd/Ctrl+F themselves, so the browser's Home, History or page find never
   * takes the tab while a cell is typed. Ctrl+F on a Mac is the text field's own (a character forward). True when used.
   */
  function findKeys(e: KeyboardEvent): boolean {
    if (e.isComposing || e.keyCode === 229) return false;
    const act = sheetKeyAction(e, MAC);
    if (act !== "find-replace" && act !== "find") return false;
    if (act === "find" && MAC && !e.metaKey) return false;
    if (act === "find" && !untrack(frOpen) && !findInput?.isConnected) return false;
    // Compare's side draws no Find and replace: its key is never taken with nothing done.
    if (act === "find-replace" && !untrack(ownsFindReplace)) return false;
    e.preventDefault();
    e.stopPropagation();
    run(act);
    return true;
  }
  /** The match counter: `3 / 12` (`12+` while the workbook is still being read), `0` for none. */
  const frCount = () => {
    const f = found();
    if (!f || f.query !== query().trim()) return "";
    return f.matches.length ? `${f.at + 1} / ${f.matches.length}${f.complete ? "" : "+"}` : "0";
  };

  /**
   * The replacements a match list makes: each cell's input read, rewritten (or kept), staged as one undo step. A cell
   * whose shown text is not what it holds (a formatted number or date, Review 1 P2-2; a text changed since it was
   * found), a formula with Formulas off, or one on another sheet that cannot be read (Review 1 M4b) is skipped, never
   * rewritten from a guess, and said by its cause (`keptFor`). `complete` false: the search behind the matches has not
   * read every sheet, so a pass that changes nothing still says the rest is to do (Wave 5C m3).
   */
  async function replaceIn(matches: readonly SheetMatch[], label: string, complete = true): Promise<{ cells: number; skipped: number }> {
    const none = { cells: 0, skipped: 0 };
    const cl = proj.client();
    const q = query().trim();
    if (!cl || !q || !editable()) return none;
    if (matches.length > MAX_FILL_CELLS) {
      props.api.say(SHEET_WORDS.limit);
      return none;
    }
    const here = untrack(active);
    const reads = await Promise.all(matches.map((m) => readCell(cl, m.sheet, m.r, m.c, m.sheet === here).then((d) => ({ m, input: d?.input ?? null }))));
    const opts = frOpts();
    let skipped = 0;
    let cells = 0;
    const why = new Set<SkipWhy>();
    const skip = (w: SkipWhy) => {
      skipped++;
      why.add(w);
    };
    // What the sheet in view draws for each cell now: a number drawn otherwise than Find matched it was edited since
    // (Review 1 P2-1); another sheet's has no drawn text, so its numbers are only ever formatted.
    const inView = untrack(active) === here;
    const ops = reads.flatMap(({ m, input }) => {
      const kept = keptFor(input, m.text, inView && m.sheet === here ? cellAt(m.r, m.c)?.[1] : undefined);
      if (kept || input === null) {
        skip(kept ?? "unread");
        return [];
      }
      const out = replaceInput(input, q, byText(), opts);
      if (out === null) {
        if (input.startsWith("=") && input.length > 1 && !opts.formulas) skip("formula");
        return [];
      }
      cells++;
      return cellInputOps(m.sheetName, a1Of(m.r, m.c), out);
    });
    if (!ops.length) {
      const said = skipped ? SHEET_WORDS.replaceSkipped(skipped, SKIP_ORDER.filter((w) => why.has(w))) : SHEET_WORDS.replacedNone;
      props.api.say(complete ? said : `${said}${SHEET_WORDS.unfinishedTail}`);
      return { cells: 0, skipped };
    }
    return (await stage(label, ops)) ? { cells, skipped } : none;
  }

  /**
   * Replace: the match in view (found first when none is), then on to the match after it (Review 1 P2-4): the one that
   * followed, else the first after the replaced cell in workbook order; a match it cannot replace is stepped past.
   */
  async function replaceOne() {
    const f = found();
    const m = f && f.query === query().trim() ? f.matches[f.at] : undefined;
    if (!m) return runFind(1).catch(fail);
    const following = f!.matches.length > 1 ? f!.matches[(f!.at + 1) % f!.matches.length] : undefined;
    const done = await replaceIn([m], "Replace");
    if (!done.cells) return runFind(1).catch(fail);
    const order = workbookOrder(untrack(sheets), m.sheet).map((x) => x.index);
    refind();
    void runFind(1, (matches) => matchAfter(matches, m, following, order)).catch(fail);
  }

  /** Replace all: every match in the scope (searched afresh), one undo step. The selection and the sheet in view stay
   * where they are (Review 1 M4c: never first sent to a match on another sheet); a search that could not read every
   * sheet in time replaces what it found and says the rest is still to do (Review 1 M4a).
   */
  async function replaceAll() {
    refind();
    const q = query().trim();
    const cl = proj.client();
    if (!q || !cl) return;
    const gen = ++findGen;
    const view = latest.view;
    const got = await searchFor(q, cl).catch((e: unknown) => (fail(e), null));
    if (!got || gen !== findGen || query().trim() !== q || latest.view !== view) return;
    if (!got.matches.length) {
      // The counter says `0`; nothing to move to.
      setFound({ query: q, view, matches: [], complete: got.complete, at: 0 });
      if (!got.complete) props.api.say(SHEET_WORDS.replaceUnfinished);
      return;
    }
    const n = await replaceIn(got.matches, "Replace all", got.complete);
    if (n.cells) props.api.say(got.complete ? SHEET_WORDS.replaced(n.cells, n.skipped) : SHEET_WORDS.replacedPartial(n.cells, n.skipped));
    refind();
  }

  // ----------------------------------------------------- Iter 2C: borders, merges, panes, fonts and deleting a sheet

  /** Whether rows the view filter hides lie in the selection (a range-shaped edit would reach them unseen). */
  const hidesRows = (r: Sel) => viewFilter().length > 0 && visibleRuns(r.r0, r.r1, skipRow).reduce((n, [a, b]) => n + b - a + 1, 0) !== r.r1 - r.r0 + 1;

  /** Borders: a preset at the weight in force, on the selection; one undo step. */
  function setBorders(preset: BorderPreset) {
    const r = range();
    if (!r || off()) return;
    if (hidesRows(r)) {
      props.api.say(SHEET_WORDS.hiddenTarget);
      return;
    }
    const label = BORDER_PRESETS.find((b) => b.id === preset)?.label ?? tr("deliverables.sheet.borders");
    void stage(label, borderOps(sheet().name, r, preset, untrack(borderWeight)));
  }

  /** Merge or unmerge: Unmerge when the selection meets a merged range, else Merge its cells (one undo step). */
  function toggleMerge() {
    const r = range();
    if (!r || off()) return;
    if (hidesRows(r)) {
      props.api.say(SHEET_WORDS.hiddenTarget);
      return;
    }
    const plan = mergeOps(sheet().name, r, merges());
    if (!plan) return;
    void stage(plan.label, plan.ops);
  }

  /** View › Freeze: the panes written to the file (`xlsx_set_freeze_panes`), one undo step. */
  function freeze(choice: FreezeChoice) {
    if (!editable()) return;
    // The active cell (a Shift stretch's anchor, else the selection's first corner), as Excel's Freeze Panes and the
    // menu line's own enabled state take it.
    const ops = freezeOps(sheet().name, choice, activeAt(), frozen());
    if (ops.length) void stage(choice === "freeze-none" ? "Unfreeze" : "Freeze", ops);
  }

  /** A font family or size from the toolbar, on the selection. */
  const setFontFamily = (family: string) => {
    if (OFFICE_FONT_CHOICES.includes(family)) format({ font_family: family }, "Font");
  };
  const setFontSize = (pt: number | null) => {
    const v = pt === null ? null : sheetFontPt(pt);
    if (v !== null) format({ font_size: v }, "Font size");
  };

  /** Delete sheet (`xlsx_delete_sheet`): never the workbook's last shown sheet; the view moves to a neighbour. */
  const deleteSheet = () => {
    if (!editable()) return;
    const list = sheets();
    const name = sheet().name;
    const ops = deleteSheetOps(name, list.length);
    if (!ops.length) return;
    const at = list.findIndex((x) => x.name === name);
    const next = list[at + 1] ?? list[at - 1];
    const was = activeName();
    // What the sheet had in view, put back if the engine refuses the delete (Iter 2C R2).
    const kept = { sel: sel(), found: found(), viewFilter: viewFilter(), scan: scan(), rule: rule(), stats: stats(), invalid: invalid() };
    // The next sheet takes the deleted one's index (Review 1 P2-4): what was the deleted sheet's own (the selection,
    // the view filter, Find's matches, the list rule, the foot's figures, a refused entry's mark) goes with it, never onto
    // the next.
    setSel(null);
    setFound(null);
    setViewFilter([]);
    setScan({ rows: [], to: 0 });
    setRule(null);
    setStats(null);
    setInvalid(null);
    if (next) setActiveName(next.name);
    void stage(`Delete sheet ${name}`, ops).then((ok) => {
      if (ok) return;
      setActiveName(was);
      setSel(kept.sel);
      setFound(kept.found);
      setViewFilter(kept.viewFilter);
      setScan(kept.scan);
      setRule(kept.rule);
      setStats(kept.stats);
      setInvalid(kept.invalid);
    });
  };

  // ------------------------------------------------------------------------------------------------- sheets

  const addSheet = () => {
    if (!editable()) return;
    const name = nextSheetName(allNames());
    const was = activeName();
    setActiveName(name);
    void stage("Add sheet", addSheetOps(name)).then((ok) => {
      if (!ok) setActiveName(was);
    });
  };

  const commitRename = () => {
    const r = renaming();
    if (!r) return;
    const to = r.text.trim();
    if (to === r.name) {
      setRenaming(null);
      return;
    }
    const problem = sheetNameProblem(to, allNames().filter((n) => n !== r.name));
    if (problem) {
      props.api.say(problem);
      return;
    }
    setRenaming(null);
    const wasActive = activeName() === r.name;
    if (wasActive) setActiveName(to);
    void stage("Rename sheet", renameSheetOps(r.name, to)).then((ok) => {
      if (!ok && wasActive) setActiveName(r.name);
    });
  };

  // ------------------------------------------------------------------------------------ going to a selected note

  /**
   * A jump's cell still to be brought into view (a note's, Compare's step, Find's match on another sheet, the active cell
   * at a new zoom): a sheet not opened yet draws its first rows, then the rest as it is parsed, so the cell's row may come
   * after the jump. One at a time, and scrolled to once: another pick, jump or sheet forgets it, and so does a person
   * scrolling or pressing in the grid meanwhile, so no later read or save ever takes them back to it.
   */
  let jumpScroll: { sheet: number; r: number; c: number } | null = null;
  /** The sheet whose rows are drawn: just after a switch, still the last one's. */
  let rowsOf = -1;
  const GRID_HANDLED = ["wheel", "touchmove", "pointerdown", "keydown"] as const;
  const onGridHandled = (e: Event) => {
    if (e.target instanceof Node && grid?.parentElement?.contains(e.target)) dropJumpScroll();
  };
  function dropJumpScroll() {
    if (!jumpScroll) return;
    jumpScroll = null;
    for (const t of GRID_HANDLED) window.removeEventListener(t, onGridHandled, true);
  }
  onCleanup(dropJumpScroll);
  /** Brings the cell a jump selected into view: now, or once its row is drawn. */
  function scrollJumpTo(r: number, c: number) {
    dropJumpScroll();
    unpress();
    jumpScroll = { sheet: untrack(active), r, c };
    for (const t of GRID_HANDLED) window.addEventListener(t, onGridHandled, { capture: true, passive: true });
    landJumpScroll();
  }
  /** Rows of a sheet were set: a jump waiting for one of them goes on. */
  function rowsDrawn(index: number) {
    rowsOf = index;
    landJumpScroll();
  }
  function landJumpScroll() {
    const due = jumpScroll;
    if (!due) return;
    const land = () => {
      if (jumpScroll !== due) return;
      const a = untrack(activeAt);
      if (untrack(active) !== due.sheet || a?.r !== due.r || a.c !== due.c) return dropJumpScroll();
      const el = rowsOf === due.sheet ? cellEl(due.r, due.c) : null;
      if (!el) return;
      dropJumpScroll();
      revealNow(el, "nearest");
      clearOfPanes(el);
    };
    // After the flush that draws the rows and the selection just set. The frozen panes stick only once measured, a frame
    // after their sheet is drawn: measured now, and stuck by the flush that comes before the landing, or the cell would
    // land where they then cover it.
    queueMicrotask(() => {
      if (jumpScroll !== due) return;
      const f = untrack(frozen);
      if (f.rows > 0 || f.cols > 0) measureFreeze();
      queueMicrotask(land);
    });
  }

  /**
   * The note last gone to, and its own place. The notes are read again after every save and on a timer, and an effect
   * never compares what it is handed: only another note selected moves the selection, never the same one read again, moved
   * to another revision, or named by the hub (a draft's own id giving way to its real one).
   */
  let wentTo: { id: string; place: string } | null = null;
  createEffect(
    () => {
      const id = props.selectedNoteId ?? null;
      const note = id && phase() === "ready" ? props.notes.find((n) => n.id === id) : undefined;
      return { id, target: note ? noteSelectorFor(note, props.revision?.id) : null, place: note ? placeKey(note.selector) : "" };
    },
    ({ id, target, place }) => {
      if (wentTo?.id === id) return;
      if (!id || !target) {
        // None selected, or one not read yet: gone to once it is. The last one is another note again; a draft being named
        // is kept, for its real id to be known by.
        if (!id || !isOptimisticNote(wentTo?.id)) wentTo = null;
        return;
      }
      const was = wentTo;
      if (was && isOptimisticNote(was.id) && was.place === place && !untrack(() => props.notes).some((n) => n.id === was.id)) {
        // The same jump under its new name: one still waiting on its sheet goes on.
        was.id = id;
        return;
      }
      const jump = (wentTo = { id, place });
      if (target.kind !== "cells") return;
      const at = anchorCell(target.range);
      const s = untrack(sheets).find((x) => x.name === target.sheet_name);
      if (!at || !s) return;
      // As a pick: words being typed go into their own cell, while its sheet is still the one in view.
      void commitDraft();
      const go = () => {
        shiftFrom = null;
        setSel({ r0: at.r, c0: at.c, r1: at.r, c1: at.c });
        void loadDraft(at.r, at.c);
        scrollJumpTo(at.r, at.c);
      };
      // A load overtaken by the sheet's own progress read (`refreshSheet`) still put the sheet in view. One that took long
      // never takes the selection back from another note, nor from a cell picked there meanwhile.
      if (s.index !== untrack(active)) void loadSheet(s.index).then(() => untrack(active) === s.index && wentTo === jump && !untrack(sel) && go()).catch(fail);
      else go();
    },
  );

  // Compare's stepper on the main side (R8): the change's cells picked on their own sheet and brought into view.
  // As words, in a memo (effects never compare): a re-read handing the same change never selects and scrolls to it again,
  // nor writes what is being typed (P2-3).
  const compareKey = createMemo(() => {
    const target = compareTarget(props);
    return target?.kind === "cells" && phase() === "ready" ? selectorKey(target) : null;
  });
  createEffect(
    compareKey,
    (key, was) => {
      if (!key) {
        // Stepped onto a change with no cells of its own (a sheet's new name): the last one's mark goes, on both sides.
        // Out of Compare, what is picked is the reader's.
        if (was && untrack(() => props.placement) === "compare") {
          void commitDraft();
          shiftFrom = null;
          setSel(null);
        }
        return;
      }
      const target = JSON.parse(key) as { sheet_name: string; range: string };
      // `parseRange` counts from 1, the grid from 0; a whole row or column marks its first cell (`anchorCell`).
      const whole = parseRange(target.range);
      const at = anchorCell(target.range);
      const range = whole ? { r0: whole.r0 - 1, c0: whole.c0 - 1, r1: whole.r1 - 1, c1: whole.c1 - 1 } : at ? { r0: at.r, c0: at.c, r1: at.r, c1: at.c } : null;
      const s = untrack(sheets).find((x) => x.name === target.sheet_name) ?? (target.sheet_name ? undefined : untrack(sheet));
      if (!range) return;
      void commitDraft();
      // A sheet this side has not (renamed, or added since): nothing here is the change, so the last one's mark goes.
      if (!s) {
        shiftFrom = null;
        return void setSel(null);
      }
      const go = () => {
        shiftFrom = null;
        setSel({ r0: range.r0, c0: range.c0, r1: range.r1, c1: range.c1 });
        void loadDraft(range.r0, range.c0);
        scrollJumpTo(range.r0, range.c0);
      };
      const grow = range.r0 >= untrack(rowsMost) ? Math.ceil((range.r0 + 1) / ROW_STEP) * ROW_STEP : null;
      if (grow !== null) setRowsMost(grow);
      // Overtaken or late, as a note's jump: the step still goes, unless Compare has moved on.
      if (s.index !== untrack(active) || grow !== null) void loadSheet(s.index).then(() => untrack(active) === s.index && untrack(compareKey) === key && go()).catch(fail);
      else go();
    },
  );

  const markerButton = (list: readonly DeliverableSurfaceNote[]) => (
    <For each={list}>
      {(n) => (
        <button
          type="button"
          class={["dlv-marker", { "is-selected": props.selectedNoteId === n.id, "is-draft": n.batch_state === "draft" }]}
          aria-label={tr("deliverables.note.numbered", { n: String(n.number) })}
          onClick={(e) => {
            e.stopPropagation();
            props.onNoteSelect(n.id);
          }}
        >
          {n.number}
        </button>
      )}
    </For>
  );

  const align = () => alignOf(selCss());
  const off = () => !editable() || !sel();

  // ------------------------------------------------------------------------------- Sheets parity: the commands

  const valign = () => valignOfFile(selCss());
  const wrapped = () => wrapOf(selCss());
  /** The selection's first cell, as drawn. */
  const activeCell = () => {
    const s = sel();
    return s ? cellAt(Math.min(s.r0, s.r1), Math.min(s.c0, s.c1)) : undefined;
  };
  /** The decimal steps need a number in the active cell. */
  const numericActive = () => activeCell()?.[3] === 1;

  /** Clears the selection's values (Delete, Backspace, Edit › Clear values); formats stay. */
  function clearValues() {
    const s = sel();
    if (!s || !typable()) return;
    opening = null;
    const r = ordered(s);
    if (r.r0 === r.r1 && r.c0 === r.c1) {
      void commitAt(r.r0, r.c0, "", true);
      return;
    }
    if (!editable()) return;
    const ops: OfficePatch[] = [];
    for (let row = r.r0; row <= r.r1; row++) {
      // Rows the view filter hides keep what they hold.
      if (skipRow(row)) continue;
      for (let col = r.c0; col <= r.c1; col++) if (cellAt(row, col)) ops.push(...cellInputOps(sheet().name, a1Of(row, col), ""));
    }
    if (ops.length) void stage(`Clear ${rangeA1()}`, ops);
  }

  /** `.0←` and `.0→`: the active cell's format with a decimal place fewer or more, over the selection. */
  function stepDecimalsBy(delta: 1 | -1) {
    const c = activeCell();
    if (!c || c[3] !== 1) return;
    // Only a format the step can draw again exactly (Review 1 P2-3): `€`, `£`, bracketed negatives and the like are
    // left as they are, and said, until the engine sends the cell's own code.
    const code = stepDecimals(null, c[1], delta);
    if (code) format({ number_format: code }, delta > 0 ? "Increase decimal places" : "Decrease decimal places");
    else props.api.say(SHEET_WORDS.decimalsKept);
  }

  /** `∑`: the function of the selection (or of the numbers above the cell), written as one undo step. */
  function quickFunction(fn: QuickFunction) {
    const s = sel();
    if (!s || !editable()) return;
    const plan = quickFunctionPlan(fn, s, (r, c) => cellAt(r, c)?.[3] === 1);
    if (plan.edit) {
      startInline(plan.edit.r, plan.edit.c, plan.edit.text);
      return;
    }
    const first = plan.writes[0];
    const last = plan.writes[plan.writes.length - 1];
    if (!first || !last) return;
    // Never a write into a row the view filter hides (Review 1 P2-2).
    if (plan.writes.some((w) => skipRow(w.r))) {
      props.api.say(SHEET_WORDS.hiddenTarget);
      return;
    }
    const name = sheet().name;
    void stage(`Insert ${fn}`, plan.writes.flatMap((w) => cellInputOps(name, a1Of(w.r, w.c), w.input))).then((ok) => {
      if (ok) void pick({ r0: first.r, c0: first.c, r1: last.r, c1: last.c });
    });
  }

  // ------------------------------------------------------------------------------------------------- sorting

  const kindAt = (r: number, c: number): "number" | "text" | "empty" => {
    const x = cellAt(r, c);
    return !x || x[1] === "" ? "empty" : x[3] === 1 ? "number" : "text";
  };

  /**
   * Data › Sort sheet A → Z (Z → A): by the active cell's column. A range of rows is sorted as selected; one cell sorts
   * the sheet's filter range, else the block of data around it, its header row kept in place. Formulas move with their
   * rows; formats stay where they are.
   */
  async function sortBy(dir: "asc" | "desc") {
    const cl = proj.client();
    const s = sel();
    if (!cl || !editable()) return;
    if (!s) {
      props.api.say(SHEET_WORDS.sortEmpty);
      return;
    }
    if (viewFilter().length > 0) {
      props.api.say(SHEET_WORDS.sortFiltered);
      return;
    }
    const o = ordered(s);
    const col = Math.min(s.c0, s.c1);
    // A whole column (its head pressed) sorts the data it holds, from its first filled cell, never its header into it.
    const whole = o.r0 === 0 && o.r1 >= extent().rows - 1;
    let at = o.r0;
    if (whole) while (at <= o.r1 && kindAt(at, col) === "empty") at++;
    let body: Sel;
    if (o.r1 > o.r0 && !whole) body = o;
    else {
      const f = sheetFilter();
      const inFilter = !!f && col >= f.range.c0 && col <= f.range.c1 && at >= f.range.r0 && at <= f.range.r1;
      const region = inFilter ? f!.range : at <= o.r1 ? currentRegion(at, col, (r, c) => kindAt(r, c) !== "empty", extent()) : null;
      if (!region) {
        props.api.say(SHEET_WORDS.sortEmpty);
        return;
      }
      const head = inFilter || hasHeaderRow(region, kindAt, (r, c) => isBold(styles()[cellAt(r, c)?.[2] ?? -1]));
      body = head ? { ...region, r0: region.r0 + 1 } : region;
    }
    if (body.r1 <= body.r0) return;
    if (body.r1 >= rowsMost() - 1 && extent().rows >= rowsMost()) {
      props.api.say(SHEET_WORDS.sortMoreRows);
      return;
    }
    if ((body.r1 - body.r0 + 1) * (body.c1 - body.c0 + 1) > MAX_FILL_CELLS) {
      props.api.say(SHEET_WORDS.limit);
      return;
    }
    // Sort moves values, never formats (no engine sort op yet): rows formatted differently would come apart from their
    // formats, so the sort is refused and said (Review 1 P2-4).
    for (let c = body.c0; c <= body.c1; c++) {
      const seen = new Set<number>();
      for (let r = body.r0; r <= body.r1; r++) {
        const x = cellAt(r, c);
        if (x) seen.add(x[2]);
      }
      if (seen.size > 1) {
        props.api.say(SHEET_WORDS.sortFormats);
        return;
      }
    }
    const index = active();
    const name = sheet().name;
    const cells = await Promise.all(
      Array.from({ length: body.r1 - body.r0 + 1 }, (_, i) =>
        Promise.all(Array.from({ length: body.c1 - body.c0 + 1 }, (_, j) => (cellAt(body.r0 + i, body.c0 + j) ? readCell(cl, index, body.r0 + i, body.c0 + j) : Promise.resolve(EMPTY_CELL)))),
      ),
    );
    if (index !== untrack(active)) return;
    // Keys are the engine's raw values (a number by its digits, a date by its serial), never what a format shows
    // (Review 1 P2-1); a number that does not read is refused, never sorted as text.
    const keys: SortKey[] = [];
    for (const row of cells) {
      const k = row[col - body.c0]!;
      if (k.type === "empty" || (k.value === "" && !k.input)) keys.push(null);
      else if (k.type === "number" || k.type === "date") {
        const n = Number(k.value);
        if (!Number.isFinite(n) || k.value.trim() === "") {
          props.api.say(SHEET_WORDS.sortNumbers);
          return;
        }
        keys.push(n);
      } else keys.push(k.value);
    }
    const plan = sortPlan(body.r0, body.c0, cells.map((row) => row.map((x) => x.input)), keys, dir);
    if (plan.length === 0) return;
    void stage(`Sort ${a1Of(body.r0, body.c0, body.r1, body.c1)}`, plan.flatMap((p) => cellInputOps(name, a1Of(p.r, p.c), p.input)));
  }

  /**
   * A cell as the engine holds it: its input to write back (its formula with `=`, else its value; a text that would
   * read as a number, TRUE or a formula keeps a leading `'`, Review 1 P2-7), its raw value and its kind.
   */
  function readCell(cl: NonNullable<ReturnType<typeof proj.client>>, index: number, r: number, c: number): Promise<CellRead>;
  function readCell(cl: NonNullable<ReturnType<typeof proj.client>>, index: number, r: number, c: number, drawn: boolean): Promise<CellRead | null>;
  function readCell(cl: NonNullable<ReturnType<typeof proj.client>>, index: number, r: number, c: number, drawn = true): Promise<CellRead | null> {
    return cl.call("xlsx.cell", index, r, c).then(
      (d) => ({ input: reentryInput(cellInput(d), !!d && !d.formula && d.type === "string"), value: d?.value ?? "", type: d?.type ?? "empty" }),
      () => {
        // The cells drawn are the sheet in view's alone: a cell elsewhere that cannot be read is no read (Review 1 M4b).
        if (!drawn) return null;
        const shown = cellAt(r, c)?.[1] ?? "";
        return { input: reentryInput(shown, cellAt(r, c)?.[3] !== 1), value: shown, type: "string" };
      },
    );
  }

  // ------------------------------------------------------------------------------------------------- the clipboard

  /** The selection on the clipboard: its shown values as tab-separated text, and its cells as typed (read meanwhile). */
  function clipOf(cut: boolean): Clip | null {
    const s = range();
    const cl = proj.client();
    if (!s) return null;
    // Rows the view filter hides are left out, as a spreadsheet copies a filtered range.
    const rowsShown = visibleRuns(s.r0, s.r1, skipRow).flatMap(([a, b]) => Array.from({ length: b - a + 1 }, (_, i) => a + i));
    const width = s.c1 - s.c0 + 1;
    if (rowsShown.length * width > MAX_FILL_CELLS) {
      props.api.say(SHEET_WORDS.limit);
      return null;
    }
    const index = active();
    const shown = rowsShown.map((r) => Array.from({ length: width }, (_, j) => cellAt(r, s.c0 + j)?.[1] ?? ""));
    const inputs = Promise.all(
      rowsShown.map((r) =>
        Promise.all(
          Array.from({ length: width }, (_, j) => {
            const c = s.c0 + j;
            return cellAt(r, c) && cl ? readCell(cl, index, r, c).then((x) => x.input) : Promise.resolve("");
          }),
        ),
      ),
    );
    // A cut under a view filter would leave its hidden rows behind: it is a copy (a move takes every row it marks).
    const whole = rowsShown.length === s.r1 - s.r0 + 1;
    return { text: toTsv(shown), sheet: sheet().name, from: s, rows: rowsShown, inputs, cut: cut && whole, gen: editGen };
  }

  /** A clipboard key the grid's clipboard event has not answered yet (Safari sends none with no text selected). */
  let armed: { key: "c" | "x" | "v"; timer: ReturnType<typeof setTimeout> } | null = null;
  function armClipboardKey(key: "c" | "x" | "v") {
    if (armed) clearTimeout(armed.timer);
    const timer = setTimeout(() => {
      if (armed?.timer !== timer) return;
      armed = null;
      if (key === "v") pasteFromSystem();
      else copyToSystem(key === "x");
    }, 80);
    armed = { key, timer };
  }
  const disarm = () => {
    if (armed) clearTimeout(armed.timer);
    armed = null;
  };

  /** Cmd/Ctrl+C and X on the grid: the shown values go on the clipboard as text; a cut moves the cells once pasted. */
  function onClipCopy(e: ClipboardEvent, cut: boolean) {
    if (cd.open || typingIn(e.target, { anyField: true })) return;
    disarm();
    const c = clipOf(cut && typable());
    if (!c) return;
    e.preventDefault();
    e.clipboardData?.setData("text/plain", c.text);
    setClip(c);
  }

  function onClipPaste(e: ClipboardEvent) {
    if (cd.open || typingIn(e.target, { anyField: true })) return;
    disarm();
    const text = e.clipboardData?.getData("text/plain") ?? "";
    e.preventDefault();
    if (text) void pasteText(text);
  }

  /** Edit › Copy and Cut (and a key no clipboard event answered): written through the async clipboard. */
  function copyToSystem(cut: boolean) {
    const c = clipOf(cut && typable());
    if (!c) return;
    setClip(c);
    const write = navigator.clipboard?.writeText?.(c.text);
    if (!write) props.api.say(SHEET_WORDS.copyFailed);
    else write.catch(() => props.api.say(SHEET_WORDS.copyFailed));
  }

  /** Edit › Paste: read through the async clipboard, where the browser allows it; else the keys are named. */
  function pasteFromSystem() {
    const read = navigator.clipboard?.readText?.();
    if (!read) {
      props.api.say(SHEET_WORDS.pasteKeys(MAC));
      return;
    }
    read.then(
      (t) => (t ? pasteText(t) : undefined),
      () => props.api.say(SHEET_WORDS.pasteKeys(MAC)),
    );
  }

  /**
   * Pastes text at the selection as one undo step. Cells copied here keep their formulas, moved by how far they went;
   * cells cut here move: their formulas keep pointing where they did, but for references into the moved block, which
   * follow it, and the cells they left are cleared in the same step (Review 1 P1-3). Text from elsewhere (or a cut or
   * copy an edit has made stale, P1-2) is read as tab-separated cells, and one value fills a larger selection. Never
   * onto rows the view filter hides (P2-2).
   */
  async function pasteText(text: string): Promise<void> {
    const s = sel();
    if (!s || !typable()) return;
    if (!editable()) {
      props.api.say(SHEET_WORDS.busy);
      return;
    }
    const c = untrack(clip);
    const norm = (t: string) => t.replace(/\r\n?/g, "\n").replace(/\n$/, "");
    const mine = c && c.gen === editGen && norm(c.text) === norm(text) ? c : null;
    const grid = mine ? await mine.inputs : parseTsv(text);
    // An edit while the clipboard's cells were read: what was read is no longer what the sheet holds.
    if (mine && mine.gen !== editGen) return;
    const name = sheet().name;
    const o = ordered(s);
    let plan: { r: number; c: number; input: string }[];
    if (mine?.cut) {
      // A move lands at the selection's corner, its own size, never filling a larger selection.
      const dr = o.r0 - mine.from.r0;
      const dc = o.c0 - mine.from.c0;
      plan = grid.flatMap((row, i) => row.map((v, j) => ({ r: o.r0 + i, c: o.c0 + j, input: v.startsWith("=") && v.length > 1 ? `=${moveFormula(v.slice(1), mine.from, dr, dc, mine.sheet !== name ? mine.sheet : undefined)}` : v })));
    } else plan = pastePlan(s, grid, mine ? { r: mine.from.r0, c: mine.from.c0, rows: mine.rows } : undefined);
    if (plan.some((p) => skipRow(p.r))) {
      props.api.say(SHEET_WORDS.hiddenTarget);
      return;
    }
    if (plan.length > MAX_FILL_CELLS) {
      props.api.say(SHEET_WORDS.limit);
      return;
    }
    const ops = plan.filter((p) => p.input !== "" || cellAt(p.r, p.c)).flatMap((p) => cellInputOps(name, a1Of(p.r, p.c), p.input));
    if (mine?.cut) {
      // Every cut cell was written (none dropped): the ones the paste did not land on are cleared where they were.
      const written = new Set(mine.sheet === name ? plan.map((p) => `${p.r}:${p.c}`) : []);
      grid.forEach((row, i) =>
        row.forEach((v, j) => {
          const r = mine.from.r0 + i;
          const col = mine.from.c0 + j;
          if (v !== "" && !written.has(`${r}:${col}`)) ops.push(...cellInputOps(mine.sheet, a1Of(r, col), ""));
        }),
      );
    }
    if (ops.length === 0) return;
    const first = plan[0];
    const last = plan[plan.length - 1];
    const at = first && last ? a1Of(first.r, first.c, last.r, last.c) : rangeA1();
    // A copy pasted clear of its own cells stays on for the next paste; one pasted over them, or a cut, goes.
    const overlaps = !!mine && !!first && !!last && mine.sheet === name && first.r <= mine.from.r1 && last.r >= mine.from.r0 && first.c <= mine.from.c1 && last.c >= mine.from.c0;
    keepCopy = mine && !mine.cut && !overlaps ? mine.from : null;
    const ok = await stage(mine?.cut ? `Move to ${at}` : `Paste ${at}`, ops).finally(() => (keepCopy = null));
    if (!ok) return;
    if (first && last) void pick({ r0: first.r, c0: first.c, r1: last.r, c1: last.c });
  }

  /**
   * The edges of the range a Cut or Copy marked on this sheet that cell (r, c) carries (`t r b l`), so one dashed border
   * goes round the range until it is pasted or Escape is pressed; undefined for a cell outside it.
   */
  const clipEdges = (r: number, c: number) => {
    const k = clip();
    if (!k || k.sheet !== sheet().name || r < k.from.r0 || r > k.from.r1 || c < k.from.c0 || c > k.from.c1) return undefined;
    return [r === k.from.r0 && "t", c === k.from.c1 && "r", r === k.from.r1 && "b", c === k.from.c0 && "l"].filter(Boolean).join(" ") || "in";
  };

  // ------------------------------------------------------------------------------------- column and row sizes

  /**
   * The sheet's sizes drawn: the file's own (its `<col>` widths and `<row>` heights, read back after every edit) under
   * any a drag set here that the file has not taken yet (a view-only sheet keeps a drag as the view's own).
   */
  const sheetSizes = createMemo(() => {
    const file = fileSizes(facts(), GRID_COLS_MOST);
    const mine = sizes().get(sheet().name);
    if (!mine) return file.cols.size || file.rows.size ? file : undefined;
    return { cols: new Map([...file.cols, ...mine.cols]), rows: new Map([...file.rows, ...mine.rows]) };
  });
  /**
   * The sheet's sizes as one stylesheet scoped to this grid (Review 1 M11): a drag rewrites one rule, never every cell's
   * style. A column's head and its cells take its width; a row's cells its height, and the plain 1px under their words
   * (`--cell-foot`, deliverables.css): a short row has no room for more, and a tall one keeps them at its foot.
   */
  const sizeId = `sz${Math.random().toString(36).slice(2, 9)}`;
  const sizeCss = createMemo(() => {
    const sz = sheetSizes();
    if (!sz) return "";
    const at = `.dlv-grid[data-sizes="${sizeId}"]`;
    let out = "";
    for (const [c, w] of sz.cols) out += `${at} :is(th[data-col="${c}"],td[data-cell$=":${c}"]:not([colspan])){${sizeStyle(w, undefined)}}`;
    for (const [r, h] of sz.rows) out += `${at} tr[data-r="${r}"]>*{${sizeStyle(undefined, h)}--cell-foot:1px}`;
    return out;
  });
  // Frozen panes (Iter 2C): the file's frozen rows stick under the column heads and its frozen columns right of the
  // row heads, each at the sizes drawn (measured, at the zoom in force), with a quiet rule where the panes meet.
  const measureFreeze = () => {
    const f = untrack(frozen);
    const t = grid;
    const z = Math.max(0.25, untrack(zoom) / 100);
    if (!t || (f.rows === 0 && f.cols === 0)) {
      // Nothing to measure: a line is 1px, or the one device pixel a zoom out leaves of it.
      setFreezeAt({ tops: [], lefts: [], line: Math.max(1, 1 / (z * (window.devicePixelRatio || 1))), rule: 2, medium: 2 });
      return;
    }
    const k = boxScale(t);
    const h = (el: Element | null | undefined) => (el ? (el.getBoundingClientRect().height * k) / z : 0);
    const w = (el: Element | null | undefined) => (el ? (el.getBoundingClientRect().width * k) / z : 0);
    const head = { w: w(t.querySelector("thead th.dlv-corner")), h: h(t.querySelector("thead tr")) };
    // A line's width as drawn: 1px at the zoom, cut down to whole device pixels (what a cell's box has past its padding).
    const v = t.querySelector<HTMLElement>("tbody td>.dlv-cell-v");
    const cell = v?.parentElement;
    // The padding taken off as it is laid out, cut down to 1/64px at the zoom: at 90% its 6px are 5.390625, and taken as
    // 5.4 the line came out 1/64px short, which put a file's own border a device pixel off the gridline it covers.
    const pad = (px: number) => Math.floor(px * z * 64 + 1e-6) / 64;
    const line = v && cell ? ((cell.getBoundingClientRect().right - v.getBoundingClientRect().right) * k - pad(parseFloat(getComputedStyle(cell).paddingRight))) / z : 1;
    // The panes' rule, 2px at the zoom, in whole device pixels: a part of one is drawn on some cells and not on others.
    const dot = z * (window.devicePixelRatio || 1);
    // A medium border's 2px as drawn: cut down to whole pixels as a line's 1px is, the device's, or the page's in Chromium
    // at a density it emulates, whichever the line measured says.
    const unit = Math.abs(line * dot - Math.max(1, Math.floor(dot + 1e-6))) < 0.25 ? dot : z;
    setFreezeAt({
      ...freezeOffsets(f, head, (r) => h(t.querySelector(`tbody tr[data-r="${r}"]`)), (c) => w(t.querySelector(`thead th[data-col="${c}"]`))),
      line: line > 0.2 && line < 2 ? Math.round(line * 1e4) / 1e4 : 1,
      rule: Math.max(1, Math.round(2 * dot)) / dot,
      medium: Math.max(1, Math.floor(2 * unit + 1e-6)) / unit,
    });
  };
  createEffect(
    () => {
      const f = frozen();
      // With nothing frozen the measure reads the zoom alone: an edit's new rows never lay the grid out for it.
      return [f, sheetSizes(), zoom(), f.rows > 0 || f.cols > 0 ? rows() : null, extent(), gridEl()] as const;
    },
    ([, , , , , el]) => {
      const raf = requestAnimationFrame(measureFreeze);
      if (!el || typeof ResizeObserver === "undefined") return () => cancelAnimationFrame(raf);
      const ro = new ResizeObserver(() => measureFreeze());
      ro.observe(el);
      return () => {
        cancelAnimationFrame(raf);
        ro.disconnect();
      };
    },
  );
  // Measured again on another display: a line's device px are others there, and the table's size may be the same.
  createEffect(
    () => gridEl(),
    (el) => (el ? watchDensity(measureFreeze) : undefined),
  );
  // What a finger takes the fill handle by (`.dlv-fill-area`, sheet-po2b.css): a layer of its own over the grid, unseen, its
  // shape cut round every badge and list button in sight there (`fillReach`). In the cell it could not be told from them: a
  // frozen cell and all in it is one layer, so either the handle's area lay over the next cell's marker or that marker's
  // over the handle. Placed after the page is drawn, and as the grid scrolls: a frozen cell stands still over the others.
  let fillArea: HTMLElement | undefined;
  const touch = typeof matchMedia === "function" ? matchMedia("(pointer: coarse)") : null;
  const placeFillArea = () => {
    const [area, table, wrap] = [fillArea, grid, grid?.parentElement];
    // Left as it is while a drag goes on, which may be the finger's on it (`stop` in `startFill` asks again).
    if (!area?.isConnected || fillDrag) return;
    const at = touch?.matches ? untrack(fillCorner) : null;
    const cell = at && cellEl(at.r, at.c);
    const handle = cell?.querySelector(".dlv-fill-handle");
    const port = clientBox(wrap);
    if (!table || !wrap || !port || !cell || !handle) return void (area.hidden = true);
    const k = boxScale(table);
    const box = (el: Element) => scaledBox(el.getBoundingClientRect(), k);
    const square = box(handle);
    const [x, y] = [(square.left + square.right) / 2, (square.top + square.bottom) / 2];
    const f = untrack(frozen);
    // Where a cell shows: clear of the heads, and of the panes on an axis it does not stick along. A head stands at the side
    // of the handle it is found on: right to left, its row's is at the right. In the grid's scroller, whatever of that the
    // window shows: the page round it scrolls too, and nothing here hears of it.
    const roomFor = (el: Element): Edges => {
      const on = sticksAlong(el);
      const room = { left: port.left, top: port.top, right: port.right, bottom: port.bottom };
      const heads = ["thead th.dlv-corner", ...(on.down ? [] : Array.from({ length: f.rows }, (_, r) => `tbody tr[data-r="${r}"]>th`)), ...(on.across ? [] : Array.from({ length: f.cols }, (_, c) => `thead th[data-col="${c}"]`))];
      for (const head of heads) {
        const el = table.querySelector(head);
        const b = el && box(el);
        if (!b?.width || !b.height) continue;
        room.top = Math.max(room.top, b.bottom);
        if ((b.left + b.right) / 2 < x) room.left = Math.max(room.left, b.right);
        else room.right = Math.min(room.right, b.left);
      }
      return room;
    };
    const by = FILL_REACH * (untrack(zoom) / 100) + 1;
    const [own, others]: [Edges[], Edges[]] = [[], []];
    for (const el of table.querySelectorAll(".dlv-marker,.dlv-list-btn")) {
      const b = box(el);
      if (b.right < x - by || b.left > x + by || b.bottom < y - by || b.top > y + by) continue;
      const td = el.closest("td");
      if (td === cell) own.push(b);
      else if (td) {
        // As much of it as is not under the panes.
        const r = roomFor(td);
        others.push({ left: Math.max(b.left, r.left), top: Math.max(b.top, r.top), right: Math.min(b.right, r.right), bottom: Math.min(b.bottom, r.bottom) });
      }
    }
    const got = fillReach({ x, y, z: untrack(zoom) / 100, square, cell: box(cell), room: roomFor(cell), own, others });
    if (!got) return void (area.hidden = true);
    const px = (v: number) => +v.toFixed(2);
    const { left, top, right, bottom } = got.box;
    const style = {
      left: `${px(left - port.left + wrap.scrollLeft)}px`,
      top: `${px(top - port.top + wrap.scrollTop)}px`,
      width: `${px(right - left)}px`,
      height: `${px(bottom - top)}px`,
      // Each a hair over the next, so no line between two is anyone else's.
      clipPath: `path("${got.rects.map((r) => `M${px(r.left - left)} ${px(r.top - top)}H${px(r.right - left + 0.05)}V${px(r.bottom - top + 0.05)}H${px(r.left - left)}Z`).join("")}")`,
    };
    for (const [name, v] of Object.entries(style) as [keyof typeof style, string][]) if (area.style[name] !== v) area.style[name] = v;
    area.hidden = false;
  };
  let fillFrame = 0;
  const placeFillSoon = () => {
    if (fillFrame || (!touch?.matches && fillArea?.hidden !== false)) return;
    fillFrame = requestAnimationFrame(() => {
      fillFrame = 0;
      placeFillArea();
    });
  };
  createEffect(
    () => [fillCorner(), markers(), mergeGrid(), sheetSizes(), zoom(), rows(), extent(), drawnRows(), rule(), frozen(), freezeAt(), gridEl()] as const,
    () => placeFillSoon(),
  );
  createEffect(
    () => gridEl(),
    (el) => {
      const wrap = el?.parentElement;
      if (!el || !wrap) return;
      const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(placeFillSoon);
      ro?.observe(el);
      ro?.observe(wrap);
      wrap.addEventListener("scroll", placeFillSoon, { passive: true });
      touch?.addEventListener?.("change", placeFillSoon);
      return () => {
        ro?.disconnect();
        wrap.removeEventListener("scroll", placeFillSoon);
        touch?.removeEventListener?.("change", placeFillSoon);
        cancelAnimationFrame(fillFrame);
        fillFrame = 0;
      };
    },
  );
  // Scrolled at all, across or down (`data-scrolled-x`, `-y` on the table): the lines the panes leave clear at rest for a
  // border of the cells past them close then (`freezeCss`), or what goes by under the panes shows through that 1px. An
  // attribute, written as it changes alone, never a signal: no cell's bindings run as the grid scrolls.
  createEffect(
    () => [gridEl(), frozen()] as const,
    ([t, f]) => {
      const wrap = t?.parentElement;
      if (!t || !wrap) return;
      const mark = () => {
        const held = f.rows > 0 || f.cols > 0;
        for (const [name, on] of [["data-scrolled-x", held && wrap.scrollLeft !== 0], ["data-scrolled-y", held && wrap.scrollTop !== 0]] as const) if (t.hasAttribute(name) !== on) t.toggleAttribute(name, on);
      };
      mark();
      if (f.rows === 0 && f.cols === 0) return;
      wrap.addEventListener("scroll", mark, { passive: true });
      return () => wrap.removeEventListener("scroll", mark);
    },
  );
  const freezeCss = createMemo(() => {
    const [f, order] = [frozen(), paneOrder()];
    const { tops, lefts, line, rule: thick, medium } = freezeAt();
    const at = `.dlv-grid[data-sizes="${sizeId}"]`;
    // Each offset a hair over its size (sizes are whole 1/64px, and a browser cuts a length down to one): it lands on the
    // very edge the row or column before it ends on, so both round to the same pixel and no gap opens between them.
    const px = (y: number) => +(y + 0.002).toFixed(4);
    // The ring's white line is as wide as a line is drawn, never under 1px (`--_rm`, `--_rx` its number: sheets-parity.css):
    // on whole pixels, WebKit leaves out a shadow of a part of one (75% and 90% at 1x). With nothing frozen that is all.
    const rim = px(Math.max(1, line));
    if (!order) return line > 1 ? `${at}{--_rm:${rim}px;--_rx:${rim}}` : "";
    // Every line is a cell's own here: collapsed, the gridlines are the table's and stay behind as its cells stick (what
    // scrolls under showed through the 1px left there). Apart, each cell and head draws the line after it and the one
    // below it, inside its own box: they stick with it, and at any zoom are as wide as the rest of the grid's. The pitch
    // is the collapsed grid's (one line a cell); the heads' outer lines, the table's own there, are drawn in the heads.
    let out = `${at}{isolation:isolate;border-collapse:separate;border-spacing:0}${at} :is(th,td){border-width:0 1px 1px 0}`;
    out += `${at} th::before{content:"";position:absolute;inset:0;border:0 solid var(--sheet-seam-head);pointer-events:none}${at} thead th::before{border-top-width:1px}${at} :is(tbody th,.dlv-corner)::before{border-left-width:1px}`;
    const { off, drawnFrom, drawnTo, firstRow, lastRow, nextRow, lastCol, nextCol, merges, styleAt, whole, tall, wide, starts, raised, titled, span, rowRank, colRank, zOf, Z, level, over } = order;
    const { rows: ROWS, cols: COLS } = extent();
    out += `${at} thead th{z-index:${Z.colHead}}${at} tbody th{z-index:${Z.rowHead}}${at} thead th.dlv-corner{z-index:${Z.corner}}`;
    // The next cell of the panes lies over what is drawn past this one, and would cut its fill handle: there the handle ends on
    // the cell's own line, small enough to leave a number at the cell's end its last digit (`--_fh`, `--_fs`: sheet-po2b.css).
    const held = "--_fh:var(--_ln);--_fs:6px";
    tops.map(px).forEach((y, r) => {
      out += `${at} tr[data-r="${r}"]>td{position:sticky;top:${y}px;z-index:${Z.row};${held}}:where(${at} tr[data-r="${r}"]>td){background-color:var(--dlv-paper)}${at} tr[data-r="${r}"]>th{top:${y}px;z-index:${Z.frozenRowHead}}`;
    });
    lefts.map(px).forEach((x, c) => {
      out += `${at} :is(thead th[data-col="${c}"]){left:${x}px;z-index:${Z.frozenColHead}}${at} td[data-cell$=":${c}"]{position:sticky;left:${x}px;z-index:${Z.col};${held}}:where(${at} td[data-cell$=":${c}"]){background-color:var(--dlv-paper)}`;
      // Its rule names the row too: with the column alone the row's own (`tr[data-r]>td`) weighs more, and the column's
      // scrolled cells, later in the page and level with it, were drawn over it.
      tops.forEach((_, r) => (out += `${at} tr[data-r="${r}"]>td[data-cell="${r}:${c}"]{z-index:${Z.both}}`));
    });
    // The file's own borders lie on those lines (sheets-parity.css draws them 1px past the cell, which a zoom leaves part
    // of a pixel off the line: a gap, or two lines where neighbours both have one). On the first row's top or the first
    // column's left they would lie under the heads: drawn inside the cell.
    out += `${at} td[style*="--cb-"]::before{inset:${-px(line)}px}`;
    // The selection's ring too (sheets-parity.css): a part of a pixel past the line, it went under the next cell.
    out += `${at}{--_ln:${-px(line)}px;--_md:${-px(medium)}px;--_rm:${rim}px;--_rx:${rim}}`;
    // A medium one (2px) at the right or the bottom lies half in the next cell, as one at the top or the left does: two cells
    // share one 2px line, never 3px (sheets-parity.css). But where the next cell is drawn over this one and has none of its
    // own there, its ground would hide that half: the edge stays whole inside this cell (`inward`).
    const MEDIUM = /^2px/;
    const inward = (n: Sel, side: "right" | "bottom") => {
      const [mine, its] = side === "right" ? (["--cb-r", "--cb-l"] as const) : (["--cb-b", "--cb-t"] as const);
      if (!MEDIUM.test(styleAt(n.r0, n.c0)[mine] ?? "")) return true;
      const next = side === "right" ? span(n.r0, n.r1).filter((r) => !off.has(r)).map((r) => whole(r, n.c1 + 1)) : span(n.c0, n.c1).map((c) => whole(drawnFrom(n.r1 + 1), c));
      return next.some((x) => level(x) > 0 && over(x, n) && !MEDIUM.test(styleAt(x.r0, x.c0)[its] ?? ""));
    };
    for (const [k, side] of [["r", "right"], ["b", "bottom"]] as const) out += `${at} td:is([style*="--cb-${k}:2px"],[style*="--cb-${k}: 2px"])::before{${side}:${-px(medium)}px}`;
    out += `${at} td[data-cell^="${firstRow}:"]::before{top:0}${at} td[data-cell$=":0"]::before{left:0}`;
    // Where the panes meet the rest, the line after them is the next cell's to draw while it stands there (its own border
    // stays in sight at rest): a cell on that edge with no border of its own there leaves it clear (`bare`), and the next
    // draws the gridline under it (`lead`, a shadow). The panes' own rule lies inside, a strip of the cell's ground (`rule`)
    // that runs on under the cell's line and is cut off there: WebKit left it out at some zooms as a shadow inside the
    // cell, and a pixel short of a taller cell's edge as a strip that ends on it. `--_x` and `--_lx` are a cell's for its
    // column, `--_y` and `--_ly` for its row.
    const [seam, none] = ["var(--sheet-seam)", "0 0 transparent"];
    const rule = "linear-gradient(var(--sheet-freeze),var(--sheet-freeze))";
    const deep = px(thick + line);
    const lead = { x: `-2px 0 0 ${seam}`, y: `0 -2px 0 ${seam}` };
    const ruled = `background-image:var(--_x,none),var(--_y,none),none;background-position:100% 0,0 100%,0 0;background-size:${deep}px 100%,100% ${deep}px,auto;background-repeat:no-repeat;background-origin:border-box;--_cut:padding-box,padding-box,border-box`;
    const led = `box-shadow:var(--_ref,${none}),var(--_lx,${none}),var(--_ly,${none})`;
    // The rule runs on over the line each of those cells ends on, which cut it at every row and column: a piece of it laid
    // from the cell's own edge past that line, so both round to the same pixels, over the cell's lines and under all else
    // (its words, an outline, the file's borders, which cross the rule whole). The cell on both sides carries both ways.
    // Never where a Cut or Copy is marked, whose dashes are drawn there, nor over a formula's reference (`refCss`).
    const onward = (cells: string, side: { right?: boolean; bottom?: boolean }) => {
      const [past, wide] = [-px(line), px(thick)];
      const piece =
        side.right && side.bottom
          ? `right:${past}px;bottom:${past}px;width:${deep}px;height:${deep}px;background:var(--_x,none) 0 0/${wide}px 100% no-repeat,var(--_y,none) 0 0/100% ${wide}px no-repeat`
          : side.right
            ? `right:0;bottom:${past}px;width:${wide}px;height:${deep}px;background:var(--_x,none)`
            : `right:${past}px;bottom:0;width:${deep}px;height:${wide}px;background:var(--_y,none)`;
      return `${cells}{overflow:visible}${cells}:not([data-clip])::after{content:"";position:absolute;z-index:-1;display:var(--_on,block);${piece};pointer-events:none}`;
    };
    // The ground of a cell with a clear side ends at its lines, so every line has its colour said: with Gridlines off the
    // paper's, but under a fill (or the selection's tint), which runs on under its lines (the last rule).
    const bare = (cell: string, side: { right?: boolean; bottom?: boolean }) =>
      `${cell}{background-clip:padding-box}${Object.entries(side).map(([k, on]) => (on ? `${cell}:not([style*="--cb-${k[0]}"]){border-${k}-color:transparent}` : `${cell}{border-${k}-color:${seam}}`)).join("")}`;
    out += `${at} td{border-color:${seam}}`;
    // Scrolled, that border has gone with its cell: the line is this cell's own again (`data-scrolled-x`, `-y` above).
    const shut = (cell: string, side: { right?: boolean; bottom?: boolean }) =>
      `${side.right ? `${cell.replace(at, `${at}[data-scrolled-x]`)}:not([style*="--cb-r"]){border-right-color:${seam}}` : ""}${side.bottom ? `${cell.replace(at, `${at}[data-scrolled-y]`)}:not([style*="--cb-b"]){border-bottom-color:${seam}}` : ""}`;
    // A cell that leads with a line of its own, on its top, its left or both, in that line's colour: one with a clear side
    // (the two about the panes' corner; one before or above a merge's own border, below), as a shadow is drawn behind the
    // clear line too, where it stood still while the rest scrolled, or lay over that border; and one past a merge that
    // leaves its whole side clear. The lines are borders of a box laid as the file's own borders are, in the shadow's place.
    const leading = new Map<string, { t?: string; l?: string }>();
    const leadWith = (key: string, side: "t" | "l", ink = seam) => leading.set(key, { ...leading.get(key), [side]: ink });
    const leads = (key: string, { t, l }: { t?: string; l?: string }) => {
      const [r, c] = key.split(":").map(Number) as [number, number];
      const cell = `${at} tr[data-r="${r}"]>td[data-cell="${key}"]`;
      const n = whole(r, c);
      const reach = { right: inward(n, "right") ? line : medium, bottom: inward(n, "bottom") ? line : medium };
      // Its line stops short of the corner where a border of the cell beside it goes by under its own clear side, or it cut
      // that border there; at rest on that axis alone, as the border scrolls away. Never one with a border of its own to end.
      const own = styleAt(n.r0, n.c0);
      const plain = !["--cb-t", "--cb-r", "--cb-b", "--cb-l"].some((k) => own[k]);
      const short = (edge: "right" | "bottom", axis: string) => `${cell.replace(at, `${at}:not([data-scrolled-${axis}])`)}::before{${edge}:0}`;
      const beside = (x: Sel, side: "--cb-l" | "--cb-t") => plain && !!styleAt(x.r0, x.c0)[side] && level(n) > 0 && over(n, x);
      const ends = `${t && !l && beside(whole(r, n.c1 + 1), "--cb-l") ? short("right", "x") : ""}${l && !t && beside(whole(drawnFrom(n.r1 + 1), c), "--cb-t") ? short("bottom", "y") : ""}`;
      const inside = (side: "t" | "l", edge: string, underHead: boolean) => `${cell}${underHead ? "" : `:not([style*="--cb-${side}"])`}::before{${edge}:0}`;
      return `${cell}{overflow:visible${t ? `;--_ly:${none}` : ""}${l ? `;--_lx:${none}` : ""}}${cell}::before{content:"";position:absolute;inset:${-px(line)}px;right:${-px(reach.right)}px;bottom:${-px(reach.bottom)}px;z-index:1;box-sizing:border-box;${t ? `border-top:var(--cb-t,1px solid ${t});` : ""}${l ? `border-left:var(--cb-l,1px solid ${l});` : ""}pointer-events:none}${t && r !== firstRow ? "" : inside("t", "top", r === firstRow)}${l && c !== 0 ? "" : inside("l", "left", c === 0)}${l && c === nextCol ? `${cell.replace(at, `${at}[data-scrolled-x]`)}::before{border-left:var(--cb-l,0 none)}` : ""}${t && r === nextRow ? `${cell.replace(at, `${at}[data-scrolled-y]`)}::before{border-top:var(--cb-t,0 none)}` : ""}${ends}`;
    };
    // Where a line drawn meets one left clear, a browser gives half of their corner to each: that half cut the border seen
    // through the clear one, a dot at every row or column (Review 4). The one drawn is then an image of its side alone, which
    // leaves the corner out. `goes`: a clear line that closes once scrolled (`shut`), the corner with it.
    const joint = (cell: string, side: { right?: boolean; bottom?: boolean }, goes = side) =>
      ([[false, false], [true, false], [false, true], [true, true]] as const)
        .map(([x, y]) => {
          const [right, bottom] = [!!side.right && !(x && goes.right), !!side.bottom && !(y && goes.bottom)];
          return `${cell.replace(at, `${at}${x ? "[data-scrolled-x]" : ""}${y ? "[data-scrolled-y]" : ""}`)}{border-image:${right === bottom ? "none" : `linear-gradient(${seam},${seam}) ${right ? "0 0 1 0" : "0 1 0 0"}`}}`;
        })
        .join("");
    if (lastCol >= 0) {
      out += `${at} :is(td[data-cell$=":${lastCol}"],thead th[data-col="${lastCol}"]){--_x:${rule};${ruled}}${bare(`${at} td[data-cell$=":${lastCol}"]`, { right: true })}${shut(`${at} td[data-cell$=":${lastCol}"]`, { right: true })}`;
      // Scrolled, the panes draw that line (`shut`), and what leads goes by under them, across their clear lines.
      out += `${at} td[data-cell$=":${nextCol}"]{--_lx:${lead.x};${led}}${at}[data-scrolled-x] td[data-cell$=":${nextCol}"]{--_lx:${none}}`;
      out += joint(`${at} td[data-cell$=":${lastCol}"]`, { right: true });
      out += onward(`${at} :is(td[data-cell$=":${lastCol}"],thead th[data-col="${lastCol}"])`, { right: true });
    }
    if (lastRow >= 0) {
      out += `${at} tr[data-r="${lastRow}"]>*{--_y:${rule};${ruled}}${bare(`${at} tr[data-r="${lastRow}"]>td`, { bottom: true })}${shut(`${at} tr[data-r="${lastRow}"]>td`, { bottom: true })}`;
      out += `${at} tr[data-r="${nextRow}"]>td{--_ly:${lead.y};${led}}${at}[data-scrolled-y] tr[data-r="${nextRow}"]>td{--_ly:${none}}`;
      out += joint(`${at} tr[data-r="${lastRow}"]>td`, { bottom: true });
      out += onward(`${at} tr[data-r="${lastRow}"]>*`, { bottom: true });
    }
    if (lastCol >= 0 && lastRow >= 0) {
      out += joint(`${at} tr[data-r="${lastRow}"]>td[data-cell="${lastRow}:${lastCol}"]`, { right: true, bottom: true });
      out += onward(`${at} tr[data-r="${lastRow}"]>td[data-cell="${lastRow}:${lastCol}"]`, { right: true, bottom: true });
      leadWith(`${nextRow}:${lastCol}`, "t");
      leadWith(`${lastRow}:${nextCol}`, "l");
    }
    // Merged ranges against the panes (Review 1 P2-3): one running past them scrolls with the rest on that axis (never a
    // tall or wide block stuck over the grid) and carries no rule; one wholly inside them sticks, its rule drawn on the
    // edge it shares with the panes' last row or column. One rule a merge, however many share a boundary (Iter 2C R3).
    // Each lies where it still sticks: with the frozen rows, the frozen columns, both, or neither.
    if (tall.length) {
      for (let c = 0; c <= lastCol; c++) if (raised(c)) out += `${at} td[data-cell$=":${c}"]{z-index:${zOf(colRank(c), Z.col)}}`;
      for (let r = 0; r <= lastRow; r++) if (titled(r) >= 0) out += `${at} tr[data-r="${r}"]>td{z-index:${zOf(rowRank(titled(r)), Z.row)}}`;
    }
    // The cells (a merge by its first) that leave a line clear for a border of the cell after them. A merge does only where
    // it would cover that border: its line is one, along every row or column it spans, the others' too (Review 3 P2-1).
    // `goes`: each such border scrolls away from under its line, which closes then (`shut`).
    type Left = { n: Sel; right: boolean; bottom: boolean; goes: { right: boolean; bottom: boolean } };
    const left = new Map<string, Left>();
    const clear = (r: number, c: number, side: "right" | "bottom", by?: Sel) => {
      const n = whole(r, c);
      if (by && (n.r0 !== n.r1 || n.c0 !== n.c1) && !over(n, by)) return;
      const key = `${n.r0}:${n.c0}`;
      const was = left.get(key) ?? { n, right: false, bottom: false, goes: { right: true, bottom: true } };
      const goes = side === "right" ? n.c1 <= lastCol && (by?.c1 ?? nextCol) > lastCol : n.r1 <= lastRow && (by?.r1 ?? nextRow) > lastRow;
      left.set(key, { ...was, [side]: true, goes: { ...was.goes, [side]: was.goes[side] && goes } });
    };
    // A title with a left border in every row it scrolls across: the cells of the column before it, over it, all leave their
    // line clear, not those of its own rows alone, as others come up into them (Review 4). So do a row's, over a tall merge
    // with a top border, which pass over it as the row scrolls. The next cells draw that line meanwhile; it closes, scrolled, in the title's own
    // rows (or the merge's own columns) alone (`clear`): the other cells past it stay where they are, borders and all.
    const lineLead = { x: `${-px(line)}px 0 0 ${seam}`, y: `0 ${-px(line)}px 0 ${seam}` };
    const besideTitle = new Set(wide.filter((w) => w.c0 > 0 && raised(w.c0 - 1) && styleAt(w.r0, w.c0)["--cb-l"]).map((w) => w.c0 - 1));
    const overTall = new Set(tall.filter((t) => t.r0 > firstRow && styleAt(t.r0, t.c0)["--cb-t"] && starts[titled(drawnTo(t.r0 - 1))]! <= t.c1).map((t) => drawnTo(t.r0 - 1)));
    for (const [key, loose] of freezeMergeRules(merges, { rows: lastRow + 1, cols: lefts.length })) {
      const [r0, c0] = key.split(":").map(Number) as [number, number];
      const m = merges.find((x) => x.r0 === r0 && x.c0 === c0);
      if (!m) continue;
      const cell = `${at} tr[data-r="${r0}"]>td[data-cell="${key}"]`;
      const z = level(m);
      const edge = { right: m.c1 === lastCol, bottom: m.r1 === lastRow };
      const ends = loose.shadow !== "none";
      out += `${cell}{${z ? "" : "position:relative;"}${loose.top ? "top:auto;" : ""}${loose.left ? "left:auto;" : ""}z-index:${z || "auto"};--_x:${ends && edge.right ? rule : "none"};--_y:${ends && edge.bottom ? rule : "none"};${ruled};--_lx:${lastCol >= 0 && c0 === nextCol && !edge.bottom ? lead.x : besideTitle.has(c0 - 1) ? lineLead.x : none};--_ly:${lastRow >= 0 && r0 === nextRow && !edge.right ? lead.y : overTall.has(drawnTo(r0 - 1)) ? lineLead.y : none};${led}}`;
      if (lastCol >= 0 && c0 === nextCol) out += `${cell.replace(at, `${at}[data-scrolled-x]`)}{--_lx:${none}}`;
      if (lastRow >= 0 && r0 === nextRow) out += `${cell.replace(at, `${at}[data-scrolled-y]`)}{--_ly:${none}}`;
      out += bare(cell, edge) + shut(cell, edge) + joint(cell, edge);
      if (ends) out += onward(cell, edge);
      if (lastRow >= 0 && r0 === nextRow && edge.right) leadWith(key, "t");
      if (lastCol >= 0 && c0 === nextCol && edge.bottom) leadWith(key, "l");
      // Its own left border lies on the line of the cells before it, which are over it where they stick and it scrolls, and
      // in every row after its first (later in the page, level with it): they leave it in sight. Before one that starts
      // in a frozen column those are frozen in each of its rows; before any other, in the frozen rows alone.
      const own = styleAt(r0, c0);
      if (own["--cb-l"] && c0 > 0) for (let r = r0; r <= Math.min(m.r1, c0 <= lastCol ? extent().rows - 1 : lastRow); r++) if (!off.has(r)) clear(r, c0 - 1, "right", m);
      if (!loose.top && !loose.left) continue;
      // One that scrolls lies under the frozen cells above it too.
      const above = drawnTo(r0 - 1);
      if (own["--cb-t"] && above >= 0) for (let c = c0; c <= Math.min(m.c1, extent().cols - 1); c++) clear(above, c, "bottom", m);
    }
    for (const c of besideTitle) {
      const cells = `${at} td[data-cell$=":${c}"]:not([colspan])`;
      out += `${bare(cells, { right: true })}${joint(cells, { right: true }, {})}${at} td[data-cell$=":${c + 1}"]{--_lx:${lineLead.x};${led}}`;
      for (const m of merges) {
        if (m.c1 === c && m.r1 > lastRow) clear(m.r0, c, "right", wide.find((w) => w.c0 === c + 1));
        // One after it that runs out of the panes scrolls away from under it too.
        if (m.c0 === c + 1 && m.c1 > lastCol && m.r1 > lastRow) for (const r of span(m.r0, Math.min(m.r1, ROWS - 1))) if (!off.has(r)) clear(r, c, "right", m);
      }
      // A line drawn as a shadow lies under a cell's own clear sides too: a border in its place where the two meet.
      if (lastRow >= 0) {
        leadWith(`${nextRow}:${c}`, "t");
        leadWith(`${lastRow}:${c + 1}`, "l");
      }
      for (const r of overTall) {
        leadWith(`${drawnFrom(r + 1)}:${c}`, "t");
        leadWith(`${r}:${c + 1}`, "l");
      }
    }
    for (const r of overTall) {
      const cells = `${at} tr[data-r="${r}"]>td:not([rowspan])`;
      out += `${bare(cells, { bottom: true })}${joint(cells, { bottom: true }, {})}${at} tr[data-r="${drawnFrom(r + 1)}"]>td{--_ly:${lineLead.y};${led}}`;
      for (const m of merges) if (m.r0 === drawnFrom(r + 1) && m.r1 > lastRow) for (const c of span(m.c0, Math.min(m.c1, COLS - 1))) clear(r, c, "bottom", m);
      if (lastCol >= 0) {
        leadWith(`${r}:${nextCol}`, "l");
        leadWith(`${drawnFrom(r + 1)}:${lastCol}`, "t");
      }
    }
    // Every other cell of the panes beside one with a border on the line between them: over it, it leaves that line clear;
    // and one drawn over a border of the cell before it never leads with a gridline of its own there (`mute`).
    const mute = new Map<string, Set<"l" | "t">>();
    if (merges.some((m) => m.r0 <= lastRow || m.c0 <= lastCol)) {
      const alone = (m: Sel) => m.r0 === m.r1 && m.c0 === m.c1;
      const meet = (r: number, c: number, n: Sel, x: Sel, side: "right" | "bottom") => {
        const [mine, its, lead] = side === "right" ? (["--cb-r", "--cb-l", "l"] as const) : (["--cb-b", "--cb-t", "t"] as const);
        const [own, next] = [styleAt(n.r0, n.c0)[mine], styleAt(x.r0, x.c0)[its]];
        if (!own && !next) return;
        if (own && !next && level(x) > 0 && over(x, n)) mute.set(`${x.r0}:${x.c0}`, (mute.get(`${x.r0}:${x.c0}`) ?? new Set()).add(lead));
        // The panes' edge is clear for all, as the lines above are.
        if (own || (side === "right" ? c === lastCol || (besideTitle.has(c) && alone(n)) : r === lastRow || (overTall.has(r) && alone(n)))) return;
        if (level(n) > 0 && over(n, x)) clear(r, c, side, x);
      };
      for (let r = firstRow; r < ROWS; r = drawnFrom(r + 1)) {
        const [below, most] = [drawnFrom(r + 1), r <= lastRow ? COLS - 1 : lastCol];
        for (let c = 0; c <= most; c++) {
          const n = whole(r, c);
          if (c === n.c1 && c + 1 < COLS) meet(r, c, n, whole(r, c + 1), "right");
          if (r === n.r1 && below < ROWS) meet(r, c, n, whole(below, c), "bottom");
        }
      }
    }
    for (const [key, { n, right, bottom, goes }] of left) {
      const cell = `${at} tr[data-r="${n.r0}"]>td[data-cell="${key}"]`;
      out += bare(cell, { ...(right && { right }), ...(bottom && { bottom }) }) + shut(cell, { right: right && goes.right, bottom: bottom && goes.bottom });
      // Its lines clear for the panes' edge, or with its whole column or row, count too.
      const alone = n.r0 === n.r1 && n.c0 === n.c1;
      const [edgeX, edgeY] = [n.c1 === lastCol || (alone && besideTitle.has(n.c0)), n.r1 === lastRow || (alone && overTall.has(n.r0))];
      out += joint(cell, { right: right || edgeX, bottom: bottom || edgeY }, { right: n.c1 === lastCol || (right && goes.right), bottom: n.r1 === lastRow || (bottom && goes.bottom) });
      if (right && ((lastRow >= 0 && n.r0 === nextRow) || overTall.has(drawnTo(n.r0 - 1)))) leadWith(key, "t");
      if (bottom && ((lastCol >= 0 && n.c0 === nextCol) || besideTitle.has(n.c0 - 1))) leadWith(key, "l");
      // A merge's side is clear along all of it: the cells past the rest of it draw the line there (at the panes' edge they
      // do already), under its fill with Gridlines off. Never one that would draw over a border another cell has there.
      const own = styleAt(n.r0, n.c0);
      const ink = (!gridlines() && own["background-color"]) || seam;
      const free = (x: Sel, o: Sel, side: "--cb-r" | "--cb-b") => !styleAt(o.r0, o.c0)[side] || !over(x, o);
      if (right && n.r1 > n.r0 && n.c1 !== lastCol && !own["--cb-r"])
        for (const r of span(n.r0, n.r1)) {
          const x = whole(r, n.c1 + 1);
          if (!off.has(r) && !styleAt(x.r0, x.c0)["--cb-l"] && span(x.r0, x.r1).every((q) => off.has(q) || free(x, whole(q, n.c1), "--cb-r"))) leadWith(`${x.r0}:${x.c0}`, "l", ink);
        }
      if (bottom && n.c1 > n.c0 && n.r1 !== lastRow && !own["--cb-b"])
        for (const c of span(n.c0, n.c1)) {
          const x = whole(drawnFrom(n.r1 + 1), c);
          if (!styleAt(x.r0, x.c0)["--cb-t"] && span(x.c0, x.c1).every((q) => free(x, whole(n.r1, q), "--cb-b"))) leadWith(`${x.r0}:${x.c0}`, "t", ink);
        }
    }
    // A cell in both panes, with no border past it to leave its line clear for, draws that line itself: a frozen row's border
    // showed through it as the row scrolled under, a black mark below a plain column A (Review 4); so did a column's.
    if (lastRow >= 0 && lastCol >= 0) {
      const shutIn = new Map<string, { n: Sel; right?: boolean; bottom?: boolean }>();
      const seen = (n: Sel, side: "right" | "bottom", past: Sel[]) => {
        if (level(n) === Z.both && !past.some((x) => styleAt(x.r0, x.c0)[side === "right" ? "--cb-l" : "--cb-t"])) shutIn.set(`${n.r0}:${n.c0}`, { ...(shutIn.get(`${n.r0}:${n.c0}`) ?? { n }), [side]: true });
      };
      for (const c of span(0, lastCol)) ((n) => n.r1 === lastRow && seen(n, "bottom", span(n.c0, n.c1).map((k) => whole(nextRow, k))))(whole(lastRow, c));
      for (const r of span(firstRow, lastRow)) if (!off.has(r)) ((n) => n.c1 === lastCol && seen(n, "right", span(n.r0, n.r1).filter((k) => !off.has(k)).map((k) => whole(k, nextCol))))(whole(r, lastCol));
      for (const [key, { n, right, bottom }] of shutIn) {
        const cell = `${at} tr[data-r="${n.r0}"]>td[data-cell="${key}"]`;
        const was = left.get(key);
        out += `${right ? `${cell}:not([style*="--cb-r"]){border-right-color:${seam}}` : ""}${bottom ? `${cell}:not([style*="--cb-b"]){border-bottom-color:${seam}}` : ""}`;
        out += joint(cell, { right: !right && (n.c1 === lastCol || !!was?.right), bottom: !bottom && (n.r1 === lastRow || !!was?.bottom) }, { right: n.c1 === lastCol || !!was?.goes.right, bottom: n.r1 === lastRow || !!was?.goes.bottom });
      }
    }
    // A cell in both panes past a title, or a tall merge: what scrolls under the cell has its border on the line before it,
    // which is the title's, not the cell's. The cell draws that line over it.
    if (lastRow >= 0 && lastCol >= 0)
      for (const r of span(firstRow, lastRow))
        for (const c of span(0, lastCol)) {
          const x = whole(r, c);
          if (off.has(r) || x.r0 !== r || x.c0 !== c || level(x) !== Z.both) continue;
          const own = styleAt(r, c);
          const [up, back] = [r > firstRow ? span(x.c0, x.c1).map((k) => whole(drawnTo(r - 1), k)) : [], c > 0 ? span(x.r0, x.r1).filter((k) => !off.has(k)).map((k) => whole(k, c - 1)) : []];
          const past = (cells: Sel[], side: "--cb-b" | "--cb-r") => cells.some((n) => level(n) !== Z.both) && !cells.some((n) => styleAt(n.r0, n.c0)[side]);
          const ink = (n: Sel) => (!gridlines() && styleAt(n.r0, n.c0)["background-color"]) || seam;
          if (!own["--cb-t"] && past(up, "--cb-b")) leadWith(`${r}:${c}`, "t", ink(up[0]!));
          if (!own["--cb-l"] && past(back, "--cb-r")) leadWith(`${r}:${c}`, "l", ink(back[0]!));
        }
    for (const [key, { t, l }] of leading) {
      const not = mute.get(key);
      if ((t && !not?.has("t")) || (l && !not?.has("l"))) out += leads(key, { ...(!not?.has("t") && { t }), ...(!not?.has("l") && { l }) });
    }
    for (const [key, sides] of mute) out += `${at} tr[data-r="${key.split(":")[0]}"]>td[data-cell="${key}"]{${[...sides].map((k) => `--_l${k === "l" ? "x" : "y"}:${none}`).join(";")}}`;
    // The medium edges that stay inside their cell (`inward`), in the panes: past them no cell's ground hides one.
    for (let r = firstRow; r < ROWS; r = drawnFrom(r + 1))
      for (let c = 0; c <= (r <= lastRow ? COLS - 1 : lastCol); c++) {
        const own = styleAt(r, c);
        if (!MEDIUM.test(own["--cb-r"] ?? "") && !MEDIUM.test(own["--cb-b"] ?? "")) continue;
        const n = whole(r, c);
        if (n.r0 !== r || n.c0 !== c) continue;
        const stays = (["right", "bottom"] as const).filter((k) => MEDIUM.test(own[k === "right" ? "--cb-r" : "--cb-b"] ?? "") && inward(n, k));
        if (stays.length) out += `${at} tr[data-r="${r}"]>td[data-cell="${r}:${c}"]::before{${stays.map((k) => `${k}:${-px(line)}px`).join(";")}}`;
      }
    // One down the last frozen column scrolls up under the frozen cells above it, over the line the cells after those lead
    // with: they draw that line themselves, or its own border would show there.
    for (const m of tall)
      if (m.c1 === lastCol)
        for (let r = 0; r < m.r0; r++) {
          const [n, x] = [whole(r, lastCol), whole(r, nextCol)];
          if (!off.has(r) && n.c1 === lastCol && !styleAt(x.r0, x.c0)["--cb-l"]) out += `${at} tr[data-r="${n.r0}"]>td[data-cell="${n.r0}:${n.c0}"]:not([style*="--cb-r"]){border-right-color:${seam}}`;
        }
    out += `${at}.is-nogrid tr[data-r]>td[data-cell]:is([style*="background-color"],[aria-selected="true"]){border-color:transparent;border-image:none;background-clip:var(--_cut,border-box)}`;
    if (gridlines()) return out;
    // Gridlines off, that fill would run over a border the next cell alone has on a line left clear for it: past the panes'
    // edge, or a merge's own (above). There the fill ends at the cell's lines, and the side not left clear takes its colour,
    // as an image of that side alone, off the corner the border passes through (`joint`). So does the tint of a cell picked;
    // any other cell keeps its lines as they are.
    const first = (r: number, c: number) => ((m) => ({ r: m.r0, c: m.c0 }))(whole(r, c));
    if (lastRow >= 0)
      for (let c = 0; c < extent().cols; c++) {
        const n = first(nextRow, c);
        if (n.r === nextRow && styleAt(n.r, n.c)["--cb-t"]) clear(lastRow, c, "bottom");
      }
    if (lastCol >= 0)
      for (let r = 0; r < extent().rows; r++) {
        const n = first(r, nextCol);
        if (!off.has(r) && n.c === nextCol && styleAt(n.r, n.c)["--cb-l"]) clear(r, lastCol, "right");
      }
    for (const { n: { r0: r, c0: c }, right, bottom, goes } of left.values()) {
      const own = styleAt(r, c);
      const open = { right: right && !own["--cb-r"], bottom: bottom && !own["--cb-b"] };
      if (!open.right && !open.bottom) continue;
      const fill = own["background-color"];
      const one = fill && open.right !== open.bottom;
      out += `${at}.is-nogrid tr[data-r="${r}"]>td[data-cell="${r}:${c}"][data-cell]${fill ? "" : '[aria-selected="true"]'}{border-image:${one ? `linear-gradient(${fill},${fill}) ${open.right ? "0 0 1 0" : "0 1 0 0"}` : "none"};background-clip:padding-box}`;
      // Scrolled, the fill runs over them again.
      if ((!open.right || goes.right) && (!open.bottom || goes.bottom)) out += `${at}.is-nogrid${open.right ? "[data-scrolled-x]" : ""}${open.bottom ? "[data-scrolled-y]" : ""} tr[data-r="${r}"]>td[data-cell="${r}:${c}"][data-cell]${fill ? "" : '[aria-selected="true"]'}{background-clip:border-box}`;
    }
    return out;
  });

  // ----------------------------------------------------- Iter 3B: a formula's references and functions

  /**
   * The formula field being typed in (the formula bar's, or a cell's) and its caret: a press on the grid while it holds a
   * formula at a place a reference may go puts that cell (or, dragged, that range) in instead of committing, its
   * references are outlined on the grid, and a function's name typed is hinted.
   */
  let fxEl: HTMLInputElement | null = null;
  const [fxWhere, setFxWhere] = createSignal<"bar" | "cell" | null>(null, { ownedWrite: true });
  const [caret, setCaret] = createSignal(0, { ownedWrite: true });
  const [hintAt, setHintAt] = createSignal(0, { ownedWrite: true });
  /** The text Escape closed the hint on: it stays closed until the text changes. */
  const [hintOff, setHintOff] = createSignal<string | null>(null, { ownedWrite: true });
  let refDrag: { from: { r: number; c: number }; start: number; end: number } | null = null;
  const trackFx = (el: HTMLInputElement, where: "bar" | "cell") => {
    fxEl = el;
    setFxWhere(where);
    setCaret(el.selectionStart ?? el.value.length);
  };
  const leaveFx = (el: HTMLInputElement) => {
    if (fxEl !== el) return;
    fxEl = null;
    setFxWhere(null);
    refDrag = null;
  };
  /**
   * A cell's editor closed (committed or cancelled): its formula state goes with it, blur or not (Review 1 M5: WebKit
   * fires none for a focused field taken out of the page, so the next formula cell would stay outlined).
   */
  function endCellFx() {
    refDrag = null;
    if (untrack(fxWhere) !== "cell") return;
    fxEl = null;
    setFxWhere(null);
  }
  // A reference drag ends wherever the button comes up, in the grid or not (Review 1 M5).
  const endRefDrag = () => (refDrag = null);
  window.addEventListener("pointerup", endRefDrag);
  onCleanup(() => window.removeEventListener("pointerup", endRefDrag));
  // A cell drag ends wherever its button comes up, or as the window loses the pointer: one released outside the grid
  // never stays under way to pick stray cells on the next drag (the fill handle's above all).
  const endCellDrag = () => {
    dragFrom = null;
    refDrag = null;
  };
  const CELL_DRAG_ENDS = ["mouseup", "pointerup", "pointercancel", "blur"] as const;
  for (const t of CELL_DRAG_ENDS) window.addEventListener(t, endCellDrag);
  onCleanup(() => {
    for (const t of CELL_DRAG_ENDS) window.removeEventListener(t, endCellDrag);
  });
  const readCaret = (el: HTMLInputElement) => setCaret(el.selectionStart ?? el.value.length);
  const caretTo = (el: HTMLInputElement, at: number) =>
    queueMicrotask(() => {
      el.focus();
      el.setSelectionRange(at, at);
      setCaret(at);
    });
  const fxFormula = () => fxWhere() !== null && draft().startsWith("=");
  const hintSpot = createMemo(() => (fxFormula() && hintOff() !== draft() ? functionAt(draft(), caret()) : null));
  const hints = createMemo(() => {
    const h = hintSpot();
    return h ? functionHints(h.prefix) : [];
  });
  /** The formula's references on this sheet, outlined in their colours (each cell's edges a range's border takes). */
  const refCss = createMemo(() => {
    const marks = fxFormula() ? formulaRefs(draft()).slice(0, 24) : [];
    if (!marks.length) return "";
    const at = `.dlv-grid[data-sizes="${sizeId}"]`;
    const edges = new Map<string, string[]>();
    for (const m of marks) {
      const o = ordered(m.sel);
      const col = `var(--ss-ref-${m.color})`;
      for (let r = o.r0; r <= Math.min(o.r1, o.r0 + 200); r++)
        for (let c = o.c0; c <= Math.min(o.c1, o.c0 + 60); c++) {
          const list: string[] = [];
          if (r === o.r0) list.push(`inset 0 2px 0 ${col}`);
          if (r === o.r1) list.push(`inset 0 -2px 0 ${col}`);
          if (c === o.c0) list.push(`inset 2px 0 0 ${col}`);
          if (c === o.c1) list.push(`inset -2px 0 0 ${col}`);
          if (list.length) edges.set(`${r}:${c}`, list);
        }
    }
    // With the line a cell past the panes leads with (`freezeCss`), whichever of the two rules weighs more; and without the
    // piece that carries the panes' rule on (`--_on`), which would cut the outline's corner.
    return [...edges].map(([k, l]) => `${at} td[data-cell="${k}"]{--_on:none;--_ref:${l.join(",")};box-shadow:var(--_ref),var(--_lx,0 0 transparent),var(--_ly,0 0 transparent)}`).join("");
  });

  /** A press on cell (r, c) while a formula is typed: its reference put in at the caret; false when it is no such press. */
  function pickRef(r: number, c: number, e: MouseEvent): boolean {
    const el = fxEl;
    if (!el || document.activeElement !== el || !typable()) return false;
    const spot = refSpot(el.value, el.selectionStart ?? el.value.length);
    if (!spot) return false;
    e.preventDefault();
    e.stopPropagation();
    const put = putRef(el.value, spot, a1Of(r, c));
    typeDraft(put.text);
    caretTo(el, put.caret);
    refDrag = { from: { r, c }, start: spot.start, end: put.caret };
    return true;
  }
  /** Dragged on to (r, c): the reference just put in becomes the range. */
  function dragRef(r: number, c: number) {
    const el = fxEl;
    const d = refDrag;
    if (!el || !d) return;
    const put = putRef(el.value, { start: d.start, end: d.end }, a1Of(d.from.r, d.from.c, r, c));
    typeDraft(put.text);
    caretTo(el, put.caret);
    d.end = put.caret;
  }
  /** A function taken from the hint: its name and `(`, the caret inside. */
  function takeHint(name: string) {
    const el = fxEl;
    const at = hintSpot();
    if (!el || !at) return;
    const put = putFunction(el.value, at, name);
    typeDraft(put.text);
    setHintAt(0);
    caretTo(el, put.caret);
  }
  /** The hint's keys in a formula field: ↓ ↑ move, Tab or Enter take, Escape closes it; true when one was used. */
  function hintKey(e: KeyboardEvent): boolean {
    const list = hints();
    if (!list.length) return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = (Math.min(hintAt(), list.length - 1) + (e.key === "ArrowDown" ? 1 : -1) + list.length) % list.length;
      // Brought into view by the effect that follows the option Tab or Enter takes (Wave 5C m2a, Review 2 Minor).
      setHintAt(next);
      return true;
    }
    if (e.key === "Tab" || e.key === "Enter") {
      e.preventDefault();
      takeHint(list[Math.min(hintAt(), list.length - 1)]!.name);
      return true;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      setHintOff(draft());
      return true;
    }
    return false;
  }
  /**
   * The hint as a combobox's list (Review 1 M7): its field says it is open, which list it controls and which option is
   * the one Tab or Enter takes.
   */
  const hintId = `${sizeId}-fx-hint`;
  const hintOpen = (where: "bar" | "cell") => fxWhere() === where && hints().length > 0;
  const hintOption = () => `${hintId}-${Math.min(hintAt(), hints().length - 1)}`;
  let hintEl: HTMLElement | undefined;
  /**
   * The option Tab or Enter takes kept whole in what is seen of a list that scrolls (Wave 5C m2a): the list alone
   * scrolls, never the zoomed grid around it (Review 1 P2-2). Unmoved while that option is in view.
   */
  function showActive() {
    const el = hintEl;
    const n = untrack(hints).length;
    if (!el?.isConnected || !n) return;
    const o = el.querySelector<HTMLElement>(`#${CSS.escape(`${hintId}-${Math.min(untrack(hintAt), n - 1)}`)}`);
    if (o) el.scrollTop = scrollToShow(el, { top: o.offsetTop, height: o.offsetHeight });
  }
  /**
   * The hint kept inside what is seen of its area (Review 1 M7): a cell's within the grid's scroller, the formula bar's
   * within the window cut to the file's canvas (Wave 5C m2b: a narrow Side Panel or Compare pane); over its field near
   * the area's foot, moved in from a side, as tall as the room it has. A cell's hint sits in the zoomed grid, so what it
   * is moved by and its room are set in its own px (Wave 5C m1: never scaled by the zoom twice).
   */
  function placeHint() {
    const el = hintEl;
    const field = el?.offsetParent;
    if (!el?.isConnected || !field) return;
    // Measured with no room set, the list stops scrolling and the browser puts it back at its top: where it was is put
    // back once its room is set again, so a scroll or a resize never loses the option keyed to (Review 1 P2-2).
    const top = el.scrollTop;
    el.removeAttribute("data-up");
    el.style.removeProperty("--ss-hint-dx");
    el.style.removeProperty("--ss-hint-room");
    const cell = untrack(fxWhere) === "cell";
    const win = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    // A cell's hint within what the grid's scroller shows: its client box, its scrollbars left out, so the hint's 8px edge
    // (and its rounded corners) never slide under a scrollbar. The formula bar's within the surface's canvas.
    const clip = cell ? clientBox(grid?.parentElement) : (el.closest(".dlv-canvas") ?? el.closest(".dlv"))?.getBoundingClientRect();
    const area = clipArea(win, clip);
    const k = cell ? boxScale(grid) : 1;
    const box = scaledBox(el.getBoundingClientRect(), k);
    const z = cell ? Number((el as HTMLElement & { currentCSSZoom?: number }).currentCSSZoom) || untrack(zoom) / 100 : 1;
    const at = zoomHintPlace(hintPlace(box, scaledBox(field.getBoundingClientRect(), k), area), z);
    if (at.up) el.setAttribute("data-up", "");
    if (at.dx) el.style.setProperty("--ss-hint-dx", `${at.dx}px`);
    el.style.setProperty("--ss-hint-room", `${at.room}px`);
    if (top) el.scrollTop = top;
    // What was put back is kept only while it still shows the option taken: typing that narrows the list sets that
    // option back to its first, which a scroll kept from before could leave above the fold (Wave 5C Review 2 Minor).
    showActive();
  }
  createEffect(
    () => `${fxWhere()}|${hints().map((h) => h.name).join(",")}`,
    (key) => {
      if (!key.endsWith("|")) requestAnimationFrame(placeHint);
    },
  );
  /**
   * The option taken followed into view as it changes: an arrow key, or typing (which sets it back to the first) even
   * when the list's names stay the same and so it is not placed again (Wave 5C Review 2 Minor); once the list has drawn.
   */
  createEffect(
    () => (hints().length > 0 ? `${Math.min(hintAt(), hints().length - 1)}|${draft()}` : null),
    (key) => {
      if (key !== null) queueMicrotask(showActive);
    },
  );
  /**
   * While the hint is open it follows what moves its field (Wave 5C m2c): the grid scrolled under a cell's, the window
   * resized, the visual viewport moved or resized (an iPad's or a phone's keyboard); one frame each, every listener
   * gone as the hint closes.
   */
  createEffect(
    () => (hints().length > 0 ? fxWhere() : null),
    (where) => {
      if (!where) return;
      let raf = 0;
      const again = () => {
        cancelAnimationFrame(raf);
        raf = requestAnimationFrame(placeHint);
      };
      const scroller = where === "cell" ? grid?.parentElement : null;
      const vv = window.visualViewport;
      scroller?.addEventListener("scroll", again, { passive: true });
      window.addEventListener("resize", again);
      vv?.addEventListener("resize", again);
      vv?.addEventListener("scroll", again);
      return () => {
        cancelAnimationFrame(raf);
        scroller?.removeEventListener("scroll", again);
        window.removeEventListener("resize", again);
        vv?.removeEventListener("resize", again);
        vv?.removeEventListener("scroll", again);
      };
    },
  );
  /** The hint, under the field it belongs to (over it near the foot of what is seen). */
  const hintList = () => (
    <div ref={(el: HTMLDivElement) => (hintEl = el)} id={hintId} class="dlv-ss-hint" role="listbox" aria-label={tr("deliverables.sheet.functions")}>
      <For each={hints()}>
        {(h, i) => (
          <div
            id={`${hintId}-${i()}`}
            role="option"
            class="dlv-ss-hint-i"
            aria-selected={i() === Math.min(hintAt(), hints().length - 1) ? "true" : "false"}
            onMouseDown={(e: MouseEvent) => {
              e.preventDefault();
              e.stopPropagation();
              takeHint(h.name);
            }}
          >
            <span class="dlv-ss-hint-n">{h.name}</span>
            <span class="dlv-ss-hint-a">({h.args})</span>
          </div>
        )}
      </For>
    </div>
  );

  function setSize(kind: "col" | "row", i: number, px: number | null, name = untrack(sheet).name) {
    const next = new Map(untrack(sizes));
    const cur = next.get(name);
    const cols = new Map(cur?.cols ?? []);
    const rows = new Map(cur?.rows ?? []);
    if (px === null) (kind === "col" ? cols : rows).delete(i);
    else (kind === "col" ? cols : rows).set(i, clampSize(px, kind));
    next.set(name, { cols, rows });
    setSizes(next);
  }

  /**
   * A size dragged (or fitted) is written to the file (`xlsx_set_col_width` / `xlsx_set_row_height`), one undo step;
   * once staged the file's own size is drawn (the drag's is let go), so Undo puts the old one back. A sheet that may
   * not be edited keeps it as the view's own.
   */
  function commitSize(kind: "col" | "row", i: number) {
    const name = untrack(sheet).name;
    const px = untrack(sizes).get(name)?.[kind === "col" ? "cols" : "rows"].get(i);
    if (px === undefined) return;
    const ops = kind === "col" ? colWidthOps(name, i, px) : rowHeightOps(name, i, px);
    const label = kind === "col" ? tr("deliverables.sheet.columnWidth", { name: colName(i) }) : tr("deliverables.sheet.rowHeight", { n: String(i + 1) });
    void stage(label, ops).then((ok) => {
      if (ok) setSize(kind, i, null, name);
    });
  }

  /**
   * A press on a resize edge or the fill handle, heard natively on the element itself (Review 1 P2-5): its
   * `stopPropagation` then comes before the right-click menu's own long-press listener on the grid's scroller, so a
   * finger held still on an edge drags it and never opens the menu.
   */
  const nativePress = (el: HTMLElement, fn: (e: PointerEvent) => void) => el.addEventListener("pointerdown", fn);

  /** Drags a column's right edge or a row's bottom edge; the size follows the pointer (at the zoom in force). */
  function startResize(kind: "col" | "row", i: number, e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const handle = e.currentTarget as HTMLElement;
    const head = handle.parentElement;
    if (!head) return;
    const z = untrack(zoom) / 100;
    const box = boxOf(head, grid);
    const from = kind === "col" ? e.clientX : e.clientY;
    const base = (kind === "col" ? box.width : box.height) / z;
    try {
      handle.setPointerCapture?.(e.pointerId);
    } catch {
      // A pointer the browser does not track: the handle's own events still arrive.
    }
    handle.classList.add("is-dragging");
    const move = (ev: PointerEvent) => {
      travel = (kind === "col" ? ev.clientX : ev.clientY) - from;
      if (Math.abs(travel) < RESIZE_SLOP_PX) return;
      now = base + travel / z;
      setSize(kind, i, now);
    };
    // A tap's jitter is no drag (Review 1 P2-5): the size follows the pointer only past the slop, and is written only
    // when its rounded size differs from where it began; else the view's size goes back as it was.
    let travel = 0;
    let now = base;
    const had = untrack(sizes).get(untrack(sheet).name)?.[kind === "col" ? "cols" : "rows"].get(i);
    const stop = () => {
      if (!handle.classList.contains("is-dragging")) return;
      handle.classList.remove("is-dragging");
      if (resizeCommits(base, now, travel)) commitSize(kind, i);
      else setSize(kind, i, had ?? null);
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", stop);
      handle.removeEventListener("pointercancel", stop);
      handle.removeEventListener("lostpointercapture", stop);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", stop);
    handle.addEventListener("pointercancel", stop);
    handle.addEventListener("lostpointercapture", stop);
  }

  /** A double-click on a column's edge: as wide as its widest text drawn. */
  function autoFit(c: number) {
    const z = untrack(zoom) / 100;
    const k = boxScale(grid);
    const widths: number[] = [];
    grid?.querySelectorAll<HTMLElement>(`td[data-cell$=":${c}"] .dlv-cell-v`).forEach((el) => {
      const r = document.createRange();
      r.selectNodeContents(el);
      widths.push((r.getBoundingClientRect().width * k) / z);
    });
    setSize("col", c, autoFitWidth(widths));
    commitSize("col", c);
  }

  // ------------------------------------------------------------------------- whole rows and columns, right-click

  /** A column's (or a row's) head pressed: all of it selected; Shift extends from the selection's start. */
  function pickLine(kind: "col" | "row", i: number, extend: boolean) {
    const s = sel();
    // Shift extends from the active cell's line (a stretch's anchor, never a far corner a merge pushed first).
    const a = s ? shiftAnchor(s) : null;
    const last = { r: extent().rows - 1, c: extent().cols - 1 };
    if (kind === "col") void pick({ r0: 0, c0: extend && a ? a.c : i, r1: last.r, c1: i }, null);
    else void pick({ r0: extend && a ? a.r : i, c0: 0, r1: i, c1: last.c }, null);
  }
  const lineSelected = (kind: "col" | "row", i: number) => {
    const s = range();
    if (!s) return false;
    return kind === "col" ? s.r0 === 0 && s.r1 >= extent().rows - 1 && i >= s.c0 && i <= s.c1 : s.c0 === 0 && s.c1 >= extent().cols - 1 && i >= s.r0 && i <= s.r1;
  };
  /** A head in the selection (drawn as Sheets draws it). */
  const headOn = (kind: "col" | "row", i: number) => {
    const s = range();
    return !!s && (kind === "col" ? i >= s.c0 && i <= s.c1 : i >= s.r0 && i <= s.r1);
  };

  /**
   * The selection's shape, which picks the right-click menu and the row and column actions (Review 1 P1-1): a cell
   * pressed inside a whole column selected gets the column's menu, never Delete row.
   */
  const shape = () => selShape(range(), extent());

  /** What a right-click (or a long press, or Shift+F10) is on: the press's target when recent, else the focus. */
  let lastPress: { el: EventTarget | null; at: number } = { el: null, at: 0 };
  /** On the finger's area (`.dlv-fill-area`) it is on the cell under the point; on the square that is drawn, on what is picked. */
  const notePress = (e: MouseEvent) => {
    const around = !!fillArea && e.target === fillArea && !onFillSquare(e.clientX, e.clientY);
    lastPress = { el: around ? cellUnder(e.clientX, e.clientY) : e.target, at: Date.now() };
  };
  function aimContext() {
    const t = Date.now() - lastPress.at < 1500 ? lastPress.el : document.activeElement;
    const el = t instanceof Element ? t : null;
    const head = el?.closest("th[data-col],th[data-row]") as HTMLElement | null;
    if (head?.dataset.col !== undefined) {
      const c = Number(head.dataset.col);
      if (!lineSelected("col", c)) pickLine("col", c, false);
      return;
    }
    if (head?.dataset.row !== undefined) {
      const r = Number(head.dataset.row);
      if (!lineSelected("row", r)) pickLine("row", r, false);
      return;
    }
    const at = (el?.closest("[data-cell]") as HTMLElement | null)?.dataset.cell?.split(":").map(Number);
    if (!at || at.length !== 2) return;
    const [r, c] = at as [number, number];
    const s = range();
    if (!s || r < s.r0 || r > s.r1 || c < s.c0 || c > s.c1) {
      press(r, c);
      void pick({ r0: r, c0: c, r1: r, c1: c });
    }
  }

  // ------------------------------------------------------------------------------------------------- File

  /** File › Download: the workbook as it stands here, staged edits included. */
  const download = () => {
    const v = props.api.view();
    void saveFileData({ data: new Blob([v.bytes as Uint8Array<ArrayBuffer>], { type: props.deliverable.media_type }), name: props.deliverable.name, mime: props.deliverable.media_type });
  };

  const focusFind = () =>
    queueMicrotask(() => {
      findInput?.scrollIntoView({ block: "nearest", inline: "nearest" });
      findInput?.focus();
      findInput?.select();
    });

  // ------------------------------------------------------------------------------------------- the dispatcher

  /** Whether a command may run now: editing ones need an editable sheet (and a selection when they act on cells). */
  function enabledOf(id: SheetCommand): boolean {
    switch (id) {
      case "download":
      case "toggle-grid":
      case "toggle-formula":
      case "find":
      case "find-replace":
        return true;
      // As the surface bar's pair: off while an edit is being applied (Review 1 P2-6).
      case "undo":
        return tooled() && hist().staged > 0 && !props.api.busy();
      case "redo":
        return tooled() && hist().redo > 0 && !props.api.busy();
      case "copy":
        return !!sel();
      case "cut":
      case "paste":
      case "clear-values":
        return typable() && !!sel();
      case "sheet-add":
        return editable();
      case "sheet-rename":
        return editable();
      case "sheet-delete":
        return editable() && sheets().length > 1;
      case "merge":
        return !off() && (mergedHere() || (!!range() && (range()!.r0 !== range()!.r1 || range()!.c0 !== range()!.c1)));
      case "freeze-none":
      case "freeze-row":
      case "freeze-col":
        return editable();
      case "freeze-cell":
        return editable() && ((a) => !!a && (a.r > 0 || a.c > 0))(activeAt());
      case "filter-clear":
        return viewFilter().length > 0;
    }
    if (id.startsWith("zoom-")) return true;
    if (id === "dec-less" || id === "dec-more") return !off() && numericActive();
    return !off();
  }

  function checkedOf(id: SheetCommand): boolean {
    const css = selCss();
    switch (id) {
      case "toggle-grid":
        return gridlines();
      case "toggle-formula":
        return formulaBar();
      case "bold":
        return isBold(css);
      case "italic":
        return css?.fontStyle === "italic";
      case "underline":
        return String(css?.textDecoration ?? "").includes("underline");
      case "strike":
        return strikeOf(css);
      case "h-left":
      case "h-center":
      case "h-right":
        return align() === id.slice(2);
      case "v-top":
      case "v-center":
      case "v-bottom":
        return valign() === id.slice(2);
      case "wrap-wrap":
        return wrapped();
      case "wrap-overflow":
        return !wrapped();
      case "merge":
        return mergedHere();
    }
    return id.startsWith("zoom-") ? zoom() === Number(id.slice(5)) : false;
  }

  /** Runs a command from the menu bar, the toolbar, the right-click menu or a key; the grid keeps the focus after. */
  function run(id: SheetCommand | string) {
    const cmd = id as SheetCommand;
    if (!enabledOf(cmd) && !["bold", "italic", "underline", "strike", "undo", "redo", "clear-format", "find", "find-replace"].includes(cmd)) return;
    const css = selCss();
    const s = sel();
    switch (cmd) {
      case "download":
        return download();
      case "sheet-add":
        return addSheet();
      case "sheet-rename":
        if (editable()) setRenaming({ name: sheet().name, text: sheet().name });
        return;
      case "sheet-delete":
        return deleteSheet();
      case "merge":
        return toggleMerge();
      case "freeze-none":
      case "freeze-row":
      case "freeze-col":
      case "freeze-cell":
        return freeze(cmd);
      case "undo":
        return history(false);
      case "redo":
        return history(true);
      case "cut":
      case "copy":
        return copyToSystem(cmd === "cut");
      case "paste":
        return pasteFromSystem();
      case "clear-values":
        return clearValues();
      case "clear-format":
        return void (!off() && format({ ...CLEAR_FORMAT }, "Clear formatting"));
      case "find":
        // Find and replace open: its own Find field takes the keys (the toolbar's gives way to it).
        return frOpen() ? openFindReplace(false) : focusFind();
      case "find-replace":
        return openFindReplace();
      case "toggle-grid":
        return setGridlines(!gridlines());
      case "toggle-formula":
        return setFormulaBar(!formulaBar());
      case "bold":
        return void (!off() && format({ bold: !isBold(css) }, "Bold"));
      case "italic":
        return void (!off() && format({ italic: css?.fontStyle !== "italic" }, "Italic"));
      case "underline":
        return void (!off() && format({ underline: !String(css?.textDecoration ?? "").includes("underline") }, "Underline"));
      case "strike":
        return void (!off() && format({ strike: !strikeOf(css) }, "Strikethrough"));
      case "h-left":
      case "h-center":
      case "h-right":
        return format({ horizontal: cmd.slice(2) as "left" | "center" | "right" }, "Align");
      case "v-top":
      case "v-center":
      case "v-bottom":
        return format({ vertical: cmd.slice(2) as "top" | "center" | "bottom" }, "Vertical align");
      case "wrap-wrap":
      case "wrap-overflow":
        return format({ wrap_text: cmd === "wrap-wrap" }, "Wrapping");
      case "sort-asc":
      case "sort-desc":
        return void sortBy(cmd === "sort-asc" ? "asc" : "desc").catch(fail);
      case "filter-clear":
        setViewFilter([]);
        setScan({ rows: [], to: 0 });
        return;
      case "row-above":
      case "row-below":
      case "row-delete":
      case "col-left":
      case "col-right":
      case "col-delete":
        return structure(cmd);
    }
    if (cmd.startsWith("zoom-")) {
      setZoom(Number(cmd.slice(5)));
      // At once, after the flush that draws the zoom: the browser moves the scroller to fit it (to the end of a sheet drawn
      // shorter; WebKit, to keep what showed in place), which a reveal left to the next frame takes for someone's scroll.
      const a = activeAt();
      if (a) scrollJumpTo(a.r, a.c);
      return;
    }
    if (cmd === "dec-less" || cmd === "dec-more") return stepDecimalsBy(cmd === "dec-more" ? 1 : -1);
    if (cmd.startsWith("fn-")) return quickFunction(cmd.slice(3) as QuickFunction);
    if (cmd.startsWith("border-")) return setBorders(cmd.slice(7) as BorderPreset);
    if (cmd.startsWith("fmt-")) {
      const code = formatChoice(cmd.slice(4));
      if (code) format({ number_format: code }, "Number format");
    }
  }

  /** After a menu's command, the keys go back to the grid (a menu returns the focus to its trigger). */
  const runFromMenu = (id: string) => {
    run(id);
    const a = activeAt();
    if (!a || id === "find" || id === "find-replace" || id === "sheet-rename") return;
    // A zoom has brought its cell into view itself: a scroll made since is someone's, and the focus leaves it. After any
    // other, along an axis the cell is larger than the room on, the grid stays where it is while any of the cell shows.
    if (id.startsWith("zoom-")) requestAnimationFrame(() => cellEl(a.r, a.c)?.focus({ preventScroll: true }));
    else requestAnimationFrame(() => refocusCell(a.r, a.c));
  };

  // ------------------------------------------------------------------------------------------ the status bar

  /** The figures show once two cells hold something. */
  const shownStats = () => {
    const st = stats();
    return st && st.count >= STATS_FROM ? st : null;
  };
  /**
   * Min and Max of the selection's numbers, from the engine's raw values (Review 1 P2-1): every number in the range is
   * read (up to `MINMAX_MOST` cells), and the two figures show only when all `numericCount` of them came back, so a
   * rounded or dated format never skews them and a range read in part never pretends to be whole.
   */
  async function loadMinMax(s: Sel, st: { numericCount: number; partial?: boolean }, token: number): Promise<void> {
    setMm(null);
    const cl = proj.client();
    const r = ordered(s);
    if (!cl || st.partial || st.numericCount <= 0 || st.numericCount > MINMAX_MOST) return;
    const index = untrack(active);
    const at: [number, number][] = [];
    for (let row = r.r0; row <= Math.min(r.r1, untrack(readTo) - 1); row++) {
      if (skipRow(row)) continue;
      for (let c = r.c0; c <= r.c1; c++) if (cellAt(row, c) ?? scanCells().get(row)?.get(c)) at.push([row, c]);
      if (at.length > MINMAX_MOST * 4) return;
    }
    const got = await Promise.all(at.map(([row, c]) => cl.call("xlsx.cell", index, row, c).catch(() => undefined)));
    if (token !== latest.stats) return;
    const values = got.filter((d) => d && (d.type === "number" || d.type === "date") && d.value.trim() !== "").map((d) => Number(d!.value));
    setMm(values.length === st.numericCount && values.every(Number.isFinite) ? minMax(values) : null);
  }

  // ------------------------------------------------------------------------------------------ the menus, drawn

  /** The value an exclusive group of lines holds now (Zoom, alignment, wrapping): drawn as radio lines (Review 1 M5). */
  const radioValue = (group: string): string => {
    switch (group) {
      case "zoom":
        return `zoom-${zoom()}`;
      case "h":
        return align() ? `h-${align()}` : "";
      case "v":
        return `v-${valign()}`;
      case "freeze":
        return freezeChoiceOf(frozen());
      default:
        return wrapped() ? "wrap-wrap" : "wrap-overflow";
    }
  };

  /**
   * A menu's lines in sections: a check column, the words, and the shortcut (or a format's sample) at the end. Toggles
   * are checkbox lines; an exclusive group (one Zoom, one alignment, one wrapping) is a radio group.
   */
  const menuBody = (items: readonly MenuEntry[]) => (
    <For each={menuSections(items)}>
      {(sec) => (
        <MenuGroup class="dlv-mi-group">
          <Show when={sec.label}>
            <MenuGroupLabel class="dlv-mi-label">{sec.label}</MenuGroupLabel>
          </Show>
          <For each={radioRuns(sec.items)}>
            {(run) =>
              run.radio ? (
                <MenuRadioGroup value={radioValue(run.radio)} onValueChange={(v: string) => runFromMenu(v)}>
                  <For each={run.items}>
                    {(it) => (
                      <MenuRadioItem class="mi dlv-mi" value={it.id} disabled={!enabledOf(it.id)} closeOnSelect>
                        <span class="dlv-mi-ck" aria-hidden="true">
                          <MenuItemIndicator class="dlv-mi-ind">
                            <Ic i="i-dot" />
                          </MenuItemIndicator>
                        </span>
                        {menuWords(it)}
                      </MenuRadioItem>
                    )}
                  </For>
                </MenuRadioGroup>
              ) : (
                <For each={run.items}>
                  {(it) =>
                    it.check ? (
                      <MenuCheckboxItem class="mi dlv-mi" value={it.id} checked={checkedOf(it.id)} disabled={!enabledOf(it.id)} closeOnSelect>
                        <span class="dlv-mi-ck" aria-hidden="true">
                          <MenuItemIndicator class="dlv-mi-ind">
                            <Ic i="i-check" />
                          </MenuItemIndicator>
                        </span>
                        {menuWords(it)}
                      </MenuCheckboxItem>
                    ) : (
                      <MenuItem class="mi dlv-mi" value={it.id} disabled={!enabledOf(it.id)}>
                        <span class="dlv-mi-ck" aria-hidden="true" />
                        {menuWords(it)}
                      </MenuItem>
                    )
                  }
                </For>
              )
            }
          </For>
        </MenuGroup>
      )}
    </For>
  );

  /** A line's words and, at its end, its shortcut or (a number format) a sample. */
  const menuWords = (it: Extract<MenuEntry, { id: SheetCommand }>) => {
    const tail = it.keys ? keyLabel(it.keys, MAC) : it.id.startsWith("fmt-") ? (FORMAT_CHOICES.find((f) => `fmt-${f.id}` === it.id)?.sample ?? "") : "";
    return (
      <>
        <span class="dlv-mi-t">{it.label}</span>
        <Show when={tail}>
          <MenuShortcut class="dlv-mi-keys">{tail}</MenuShortcut>
        </Show>
      </>
    );
  };

  /** A phone: the strip is the formatting bar at the foot, over the keys; the menu bar is not drawn. */
  const phone = () => props.placement === "mobile";
  /** The strip, kept by its ref; the effect owns the watching of its ends (ref-scope). */
  const [stripEl, setStripEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  createEffect(
    () => stripEl(),
    (el) => (el ? watchScrollEnds(el) : undefined),
  );
  /** The row of sheet tabs at the foot, its ends watched as the strip's are. */
  const [tabsEl, setTabsEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  createEffect(
    () => tabsEl(),
    (el) => (el ? watchScrollEnds(el) : undefined),
  );
  /**
   * The name on the tab drawn as the sheet in view. Another sheet, one added or opened on, a match found on another, the
   * sheet renamed or deleted: each is another name. An edit or a save reads the workbook again under the same one, so a
   * row a person scrolled away stays where they left it.
   */
  const tabInView = createMemo(() => sheets().find((s) => s.index === active())?.name ?? null);
  createEffect(
    () => [tabsEl(), tabInView()] as const,
    ([row]) => {
      // The row alone, never `scrollIntoView`: that may scroll the page round it too.
      const tab = row?.querySelector('[role="tab"][aria-selected="true"]');
      const by = row && tab ? tabShift(row, tab) : 0;
      if (row && by) row.scrollLeft += by;
    },
  );
  /**
   * The View-only strip (a proposal, an older revision, a file this person may only read): View's own lines (gridlines,
   * the formula bar, zoom) and Copy, then Find; the sheet tabs, the status bar's figures and the formula bar stay.
   */
  const readOnlyTools = () => (
    <>
      <Menu onAction={(v: string) => runFromMenu(v)} onCheckedChange={(_on: boolean, d: { value: string }) => runFromMenu(d.value)}>
        <MenuTrigger class="dlv-tool dlv-sheet-viewmenu" aria-label={tr("deliverables.viewWord")} title={tr("deliverables.viewWord")}>
          <span>{tr("deliverables.viewWord")}</span>
          <Ic i="i-down" />
        </MenuTrigger>
        <MenuContent class="pop upop dlv-menu dlv-mb-pop" side={phone() ? "top" : "bottom"} align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.viewWord")}>
          {menuBody(SHEET_MENUS.find((m) => m.id === "view")?.items ?? [])}
        </MenuContent>
      </Menu>
      <ToolSep />
      <IconTool icon="i-copy" label={tr("deliverables.copy")} keys="Meta+C Control+C" disabled={!sel()} onClick={() => run("copy")} />
    </>
  );

  return (
    <div class="dlv-sheet dlv-office-sheet" data-kind="xlsx" data-editing={tooled() ? "on" : undefined} data-find-mobile={frOpen() && mobileFind() ? "true" : undefined}>
      <Show when={phase() === "error"}>
        <p class="dlv-state" role="alert">
          {error() || tr("deliverables.office.couldNotOpen")}
        </p>
      </Show>
      <Show when={phase() === "opening"}>
        <p class="dlv-state" role="status">
          {tr("deliverables.bar.opening")}
        </p>
      </Show>

      <Show when={phase() === "ready"}>
        {/* Read-only too (a proposal, an older revision, no right to edit): the View-only strip and the formula bar stay,
            so a revision's formulas are read where they are, never hidden with the tools. */}
        {/* Compare reads two revisions side by side: each side is the sheet alone, its chrome the main view's. */}
        <Show when={!props.compact && props.placement !== "compare"}>
          {/* The menu bar: File · Edit · View · Insert · Format · Data, as every spreadsheet has it. One tab stop, arrow
              keys between its menus (`Menubar`); on a narrow screen it folds into the toolbar's Menus button. */}
          <div class="dlv-sheet-chrome" data-readonly-chrome={chromeEdit() ? undefined : "true"}>
            <Show when={chromeEdit() && !phone()}>
            <Menubar class="dlv-sheet-menubar" aria-label={tr("deliverables.sheet.menus")}>
              <For each={SHEET_MENUS}>
                {(m) => (
                  <Menu onAction={(v: string) => runFromMenu(v)} onCheckedChange={(_on: boolean, d: { value: string }) => runFromMenu(d.value)}>
                    <MenuTrigger class="dlv-mb-t">{m.label}</MenuTrigger>
                    <MenuContent class="pop upop dlv-menu dlv-mb-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={m.label}>
                      {menuBody(m.items)}
                    </MenuContent>
                  </Menu>
                )}
              </For>
            </Menubar>
            </Show>
          <StripHome foot={phone()}>
          <div class="dlv-office-tools dlv-sheet-tools" role="toolbar" aria-label={tr("deliverables.sheet.tools")} data-scroll-x data-strip="" ref={(el) => setStripEl(el)}>
            <Show when={chromeEdit()} fallback={readOnlyTools()}>
            {/* On a narrow screen the menu bar is one Menus button: its menus drill in place, one column at a time with
                `‹ Menus` back, never a submenu hung past the screen's edge (Step 3 V1). */}
            <FoldedMenus
              menus={SHEET_MENUS}
              label={tr("deliverables.ed.menus")}
              triggerClass="dlv-tool is-icon dlv-mb-compact"
              glyph={<Ic i="i-menu" />}
              contentClass="pop upop dlv-menu dlv-mb-pop dlv-mb-drill"
              rowClass="mi dlv-mi dlv-mi-sub"
              row={(m) => (
                <>
                  <span class="dlv-mi-ck" aria-hidden="true" />
                  <span class="dlv-mi-t">{m.label}</span>
                  <Ic i="i-chev" class="ic s dlv-mi-chev" />
                </>
              )}
              backClass="mi dlv-mi dlv-mi-back"
              back={(m) => (
                <>
                  <span class="dlv-mi-ck" aria-hidden="true">
                    <Ic i="i-back" class="ic" />
                  </span>
                  <span class="dlv-mi-t">{m.label}</span>
                </>
              )}
              body={(m) => menuBody(m.items)}
              onAction={runFromMenu}
              onCheckedChange={(_on: boolean, d: { value: string }) => runFromMenu(d.value)}
            />
            <ToolSep class="dlv-mb-compact-sep" />
            {/* Undo, Redo and Save (OfficeView's): this strip's lead, never a row of their own over it. */}
            {props.strip?.lead()}
            <ToolGroup label={tr("deliverables.ed.number")} class="dlv-wide-only">
              {/* `$` and `%` are what every spreadsheet's toolbar shows for these two: the figures are the icon. */}
              <button type="button" class="dlv-tool is-icon dlv-tool-glyph" aria-label={tr("deliverables.sheet.asCurrency")} title={tr("deliverables.sheet.asCurrency")} disabled={off()} onClick={() => format({ number_format: CURRENCY_FORMAT }, "Currency")}>
                <span aria-hidden="true">$</span>
              </button>
              <button type="button" class="dlv-tool is-icon dlv-tool-glyph" aria-label={tr("deliverables.sheet.asPercent")} title={tr("deliverables.sheet.asPercent")} disabled={off()} onClick={() => format({ number_format: PERCENT_FORMAT }, "Percent")}>
                <span aria-hidden="true">%</span>
              </button>
              <button type="button" class="dlv-tool is-icon" aria-label={tr("deliverables.ed.decreaseDecimalPlaces")} title={tr("deliverables.ed.decreaseDecimalPlaces")} disabled={off() || !numericActive()} onClick={() => stepDecimalsBy(-1)}>
                <Ic i="i-dec-less" />
              </button>
              <button type="button" class="dlv-tool is-icon" aria-label={tr("deliverables.ed.increaseDecimalPlaces")} title={tr("deliverables.ed.increaseDecimalPlaces")} disabled={off() || !numericActive()} onClick={() => stepDecimalsBy(1)}>
                <Ic i="i-dec-more" />
              </button>
            </ToolGroup>
            {/* Number format stays at every width (Side Panel and phone too): the one word tool of the row. */}
            <Menu
              onAction={(code: string) => {
                if (!off()) format({ number_format: code }, "Number format");
              }}
            >
              {/* "123" is how a sheet says number format everywhere: the one tool of the row that keeps its figures. */}
              <MenuTrigger class="dlv-tool dlv-sheet-numfmt" aria-label={tr("deliverables.sheet.numberFormat")} title={tr("deliverables.sheet.numberFormat")} disabled={off()}>
                <span>123</span>
                <Ic i="i-down" />
              </MenuTrigger>
              <MenuContent class="pop upop dlv-menu dlv-mb-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.sheet.numberFormat")}>
                <MenuGroup class="dlv-mi-group">
                  <For each={FORMAT_CHOICES}>
                    {(f) => (
                      <MenuItem class="mi dlv-mi" value={f.code}>
                        <span class="dlv-mi-t">{f.label}</span>
                        <Show when={f.sample}>
                          <span class="dlv-mi-keys">{f.sample}</span>
                        </Show>
                      </MenuItem>
                    )}
                  </For>
                </MenuGroup>
                <MenuGroup class="dlv-mi-group">
                  <For each={NUMBER_FORMATS.filter((f) => !FORMAT_CHOICES.some((x) => x.code === f.code))}>
                    {(f) => (
                      <MenuItem class="mi dlv-mi" value={f.code}>
                        <span class="dlv-mi-t">{f.label}</span>
                      </MenuItem>
                    )}
                  </For>
                </MenuGroup>
              </MenuContent>
            </Menu>
            <ToolSep />
            {/* Iter 2C: the font in force, read back from the file (the cell's own, else the workbook's default), and set
                on the selection. Its name and size stay at every width: the two word tools after the number format. */}
            <ToolGroup label={tr("deliverables.ed.font")} class="dlv-sheet-fontgroup">
              <Menu>
                <MenuTrigger class="dlv-tool dlv-sheet-font" aria-label={selFont().family ? tr("deliverables.ed.fontIs", { name: selFont().family! }) : tr("deliverables.ed.font")} title={tr("deliverables.ed.font")} disabled={off()}>
                  <span class="dlv-sheet-font-w">{selFont().family ?? tr("deliverables.ed.font")}</span>
                  <Ic i="i-down" />
                </MenuTrigger>
                <MenuContent class="pop upop dlv-menu dlv-mb-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.ed.font")}>
                  <MenuRadioGroup value={selFont().family ?? ""} onValueChange={(v: string) => !off() && setFontFamily(v)}>
                    <For each={OFFICE_FONT_CHOICES}>
                      {(f) => (
                        <MenuRadioItem class="mi dlv-mi" value={f} closeOnSelect>
                          <span class="dlv-mi-ck" aria-hidden="true">
                            <MenuItemIndicator class="dlv-mi-ind">
                              <Ic i="i-check" />
                            </MenuItemIndicator>
                          </span>
                          <span class="dlv-mi-t" style={{ "font-family": `"${f}", var(--u-sans)` }}>
                            {f}
                          </span>
                        </MenuRadioItem>
                      )}
                    </For>
                  </MenuRadioGroup>
                </MenuContent>
              </Menu>
              <Menu>
                <MenuTrigger class="dlv-tool dlv-sheet-size" aria-label={selFont().sizePt ? tr("deliverables.sheet.fontSizeIs", { size: String(selFont().sizePt) }) : tr("deliverables.ed.fontSize")} title={tr("deliverables.ed.fontSize")} disabled={off()}>
                  <span class="dlv-sheet-size-w">{selFont().sizePt ?? "–"}</span>
                  <Ic i="i-down" />
                </MenuTrigger>
                <MenuContent class="pop upop dlv-menu dlv-mb-pop dlv-sheet-size-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.ed.fontSize")}>
                  <MenuRadioGroup value={selFont().sizePt === null ? "" : String(selFont().sizePt)} onValueChange={(v: string) => !off() && setFontSize(Number(v))}>
                    <For each={SHEET_FONT_SIZES}>
                      {(pt) => (
                        <MenuRadioItem class="mi dlv-mi" value={String(pt)} closeOnSelect>
                          <span class="dlv-mi-ck" aria-hidden="true">
                            <MenuItemIndicator class="dlv-mi-ind">
                              <Ic i="i-check" />
                            </MenuItemIndicator>
                          </span>
                          <span class="dlv-mi-t dlv-mi-num">{pt}</span>
                        </MenuRadioItem>
                      )}
                    </For>
                  </MenuRadioGroup>
                </MenuContent>
              </Menu>
              <button type="button" class="dlv-tool is-icon dlv-wide-only" aria-label={tr("deliverables.ed.decreaseFontSize")} title={tr("deliverables.ed.decreaseFontSize")} disabled={off()} onClick={() => setFontSize(stepSheetFont(selFont().sizePt, -1))}>
                <Ic i="i-font-less" />
              </button>
              <button type="button" class="dlv-tool is-icon dlv-wide-only" aria-label={tr("deliverables.ed.increaseFontSize")} title={tr("deliverables.ed.increaseFontSize")} disabled={off()} onClick={() => setFontSize(stepSheetFont(selFont().sizePt, 1))}>
                <Ic i="i-font-more" />
              </button>
            </ToolGroup>
            <ToolSep />
            <ToolGroup label={tr("deliverables.ed.text")}>
              <Toggle class="dlv-tool is-icon" aria-label={tr("deliverables.ed.bold")} title={tr("deliverables.ed.bold")} disabled={off()} pressed={isBold(selCss())} onPressedChange={(on: boolean) => format({ bold: on }, "Bold")}>
                <Ic i="i-bold" />
              </Toggle>
              <Toggle class="dlv-tool is-icon" aria-label={tr("deliverables.ed.italic")} title={tr("deliverables.ed.italic")} disabled={off()} pressed={selCss()?.fontStyle === "italic"} onPressedChange={(on: boolean) => format({ italic: on }, "Italic")}>
                <Ic i="i-italic" />
              </Toggle>
              <Toggle class="dlv-tool is-icon" aria-label={tr("deliverables.ed.underline")} title={tr("deliverables.ed.underline")} disabled={off()} pressed={String(selCss()?.textDecoration ?? "").includes("underline")} onPressedChange={(on: boolean) => format({ underline: on }, "Underline")}>
                <Ic i="i-underline" />
              </Toggle>
              <Toggle class="dlv-tool is-icon" aria-label={tr("deliverables.ed.strikethrough")} title={tr("deliverables.ed.strikethrough")} disabled={off()} pressed={strikeOf(selCss())} onPressedChange={(on: boolean) => format({ strike: on }, "Strikethrough")}>
                <Ic i="i-strike" />
              </Toggle>
            </ToolGroup>
            <ToolSep />
            {/* A colour tool is its glyph over a bar of the colour in force; a press on it opens the system's picker. */}
            <ToolGroup label={tr("deliverables.sheet.colour")}>
              <label class={["dlv-tool is-icon dlv-color", { "is-off": off() }]} title={tr("deliverables.sheet.textColour")}>
                <Ic i="i-ink" />
                <span class="dlv-color-bar" aria-hidden="true" style={{ background: colorInput(selCss()?.color, "#121311") }} />
                <input
                  type="color"
                  aria-label={tr("deliverables.sheet.textColour")}
                  disabled={off()}
                  value={colorInput(selCss()?.color, "#121311")}
                  onChange={(e) => {
                    const hex = hexColor(e.currentTarget.value);
                    if (hex) format({ font_color: hex }, "Text colour");
                  }}
                />
              </label>
              <label class={["dlv-tool is-icon dlv-color", { "is-off": off() }]} title={tr("deliverables.sheet.fillColour")}>
                <Ic i="i-fill" />
                <span class="dlv-color-bar" aria-hidden="true" style={{ background: fillOf(selCss()) ?? "#ffffff" }} />
                <input
                  type="color"
                  aria-label={tr("deliverables.sheet.fillColour")}
                  disabled={off()}
                  value={fillOf(selCss()) ?? "#ffffff"}
                  onChange={(e) => {
                    const hex = hexColor(e.currentTarget.value);
                    if (hex) format({ fill_color: hex }, "Fill colour");
                  }}
                />
              </label>
            </ToolGroup>
            <ToolSep />
            {/* Iter 2C: the cells' borders (a preset at a line weight) and Merge, pressed while the selection meets a
                merged range (a press then unmerges it). */}
            <ToolGroup label={tr("deliverables.ed.cells")}>
              <Menu
                onAction={(v: string) => {
                  if (v.startsWith("border-")) setBorders(v.slice(7) as BorderPreset);
                }}
              >
                <MenuTrigger class="dlv-tool is-icon dlv-tool-drop dlv-sheet-borders" aria-label={tr("deliverables.sheet.borders")} title={tr("deliverables.sheet.borders")} disabled={off()} data-on={Object.values(bordersOf(selCss())).some(Boolean) ? "" : undefined}>
                  <Ic i="i-border-all" />
                  <Ic i="i-down" class="ic dlv-drop-i" />
                </MenuTrigger>
                <MenuContent class="pop upop dlv-menu dlv-mb-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.sheet.borders")}>
                  <MenuGroup class="dlv-mi-group">
                    <For each={BORDER_PRESETS}>
                      {(b) => (
                        <MenuItem class="mi dlv-mi" value={`border-${b.id}`}>
                          <span class={["dlv-mi-ck dlv-mi-glyph", { "is-none": b.id === "none" }]} aria-hidden="true">
                            <Ic i={b.icon} />
                          </span>
                          <span class="dlv-mi-t">{b.label}</span>
                        </MenuItem>
                      )}
                    </For>
                  </MenuGroup>
                  <MenuGroup class="dlv-mi-group">
                    <MenuGroupLabel class="dlv-mi-label">{tr("deliverables.ed.line")}</MenuGroupLabel>
                    <MenuRadioGroup value={`w-${borderWeight()}`} onValueChange={(v: string) => setBorderWeight(v === "w-medium" ? "medium" : "thin")}>
                      <For each={[{ id: "w-thin", label: tr("deliverables.sheet.thin") }, { id: "w-medium", label: tr("deliverables.sheet.medium") }] as const}>
                        {(w) => (
                          <MenuRadioItem class="mi dlv-mi" value={w.id} closeOnSelect={false}>
                            <span class="dlv-mi-ck" aria-hidden="true">
                              <MenuItemIndicator class="dlv-mi-ind">
                                <Ic i="i-dot" />
                              </MenuItemIndicator>
                            </span>
                            <span class="dlv-mi-t">{w.label}</span>
                            <span class={["dlv-border-sample", { "is-medium": w.id === "w-medium" }]} aria-hidden="true" />
                          </MenuRadioItem>
                        )}
                      </For>
                    </MenuRadioGroup>
                  </MenuGroup>
                </MenuContent>
              </Menu>
              <Toggle class="dlv-tool is-icon dlv-sheet-merge" aria-label={mergedHere() ? tr("deliverables.sheet.unmerge") : tr("deliverables.ed.mergeCells")} title={mergedHere() ? tr("deliverables.sheet.unmerge") : tr("deliverables.ed.mergeCells")} disabled={!enabledOf("merge")} pressed={mergedHere()} onPressedChange={() => toggleMerge()}>
                <Ic i="i-merge" />
              </Toggle>
            </ToolGroup>
            <ToolSep />
            <ToolGroup label={tr("deliverables.ed.alignment")}>
              <For each={[{ id: "left", label: tr("deliverables.sheet.alignLeft"), icon: "i-al-l" }, { id: "center", label: tr("deliverables.ed.center"), icon: "i-al-c" }, { id: "right", label: tr("deliverables.sheet.alignRight"), icon: "i-al-r" }] as const}>
                {(a) => (
                  <Toggle class="dlv-tool is-icon" aria-label={a.label} title={a.label} disabled={off()} pressed={align() === a.id} onPressedChange={(on: boolean) => format({ horizontal: on ? a.id : "general" }, a.label)}>
                    <Ic i={a.icon} />
                  </Toggle>
                )}
              </For>
              <Menu onAction={(v: string) => runFromMenu(v)}>
                <MenuTrigger class="dlv-tool is-icon dlv-tool-drop dlv-wide-only" aria-label={tr("deliverables.sheet.verticalAlign")} title={tr("deliverables.sheet.verticalAlign")} disabled={off()}>
                  <Ic i={VALIGNS.find((v) => v.id === `v-${valign()}`)?.icon ?? "i-v-bottom"} />
                  <Ic i="i-down" class="ic dlv-drop-i" />
                </MenuTrigger>
                <MenuContent class="pop upop dlv-menu dlv-mb-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.sheet.verticalAlign")}>
                  <For each={VALIGNS}>
                    {(v) => (
                      <MenuItem class="mi dlv-mi" value={v.id} aria-current={valign() === v.id.slice(2) ? "true" : undefined}>
                        <span class="dlv-mi-ck dlv-mi-glyph" aria-hidden="true">
                          <Ic i={v.icon} />
                        </span>
                        <span class="dlv-mi-t">{v.label}</span>
                      </MenuItem>
                    )}
                  </For>
                </MenuContent>
              </Menu>
              <Toggle class="dlv-tool is-icon dlv-wide-only" aria-label={tr("deliverables.sheet.wrapText")} title={tr("deliverables.sheet.wrapText")} disabled={off()} pressed={wrapped()} onPressedChange={(on: boolean) => format({ wrap_text: on }, "Wrapping")}>
                <Ic i="i-wrap" />
              </Toggle>
            </ToolGroup>
            <ToolSep />
            <ToolGroup label={tr("deliverables.ed.data")} class="dlv-wide-only">
              <button type="button" class="dlv-tool is-icon" aria-label={tr("deliverables.sheet.sortAToZ")} title={tr("deliverables.ed.sortAsc")} disabled={off()} onClick={() => run("sort-asc")}>
                <Ic i="i-sort-asc" />
              </button>
              <button type="button" class="dlv-tool is-icon" aria-label={tr("deliverables.sheet.sortZToA")} title={tr("deliverables.ed.sortDesc")} disabled={off()} onClick={() => run("sort-desc")}>
                <Ic i="i-sort-desc" />
              </button>
              <Menu onAction={(fn: string) => quickFunction(fn as QuickFunction)}>
                <MenuTrigger class="dlv-tool is-icon dlv-tool-drop" aria-label={tr("deliverables.sheet.functions")} title={tr("deliverables.sheet.functions")} disabled={off()}>
                  <Ic i="i-sigma" />
                  <Ic i="i-down" class="ic dlv-drop-i" />
                </MenuTrigger>
                <MenuContent class="pop upop dlv-menu dlv-mb-pop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.sheet.functions")}>
                  <For each={QUICK_FUNCTIONS}>
                    {(fn) => (
                      <MenuItem class="mi dlv-mi dlv-mi-fn" value={fn}>
                        <span class="dlv-mi-t">{fn}</span>
                      </MenuItem>
                    )}
                  </For>
                </MenuContent>
              </Menu>
            </ToolGroup>
            <Menu
              onAction={(v: string) => {
                if (!off()) structure(v as StructureAction);
              }}
            >
              <MenuTrigger class="dlv-tool is-icon dlv-wide-only" aria-label={tr("deliverables.grid.rowsAndColumns")} title={tr("deliverables.grid.rowsAndColumns")}>
                <Ic i="i-grid-add" />
              </MenuTrigger>
              <MenuContent class="pop upop dlv-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.grid.rowsAndColumns")}>
                <For each={STRUCTURE_ACTIONS.filter((a) => structureAllowed(a.id, shape()))}>
                  {(a) => (
                    <MenuItem class="mi" value={a.id}>
                      {structureLabel(a.id, range())}
                    </MenuItem>
                  )}
                </For>
              </MenuContent>
            </Menu>
            </Show>
            <div class="dlv-sheet-find" role="search" hidden={frOpen() || undefined}>
              <Ic i="i-search" class="ic dlv-sheet-find-i" />
              <input
                ref={(el) => (findInput = el)}
                class="dlv-input"
                type="search"
                autocorrect="off"
                spellcheck="false"
                aria-label={tr("deliverables.ed.findInSheet")}
                placeholder={tr("deliverables.bar.find")}
                enterkeyhint="search"
                value={query()}
                onInput={(e) => {
                  setQuery(e.currentTarget.value);
                  setFound(null);
                }}
                onKeyDown={(e) => {
                  if (e.isComposing || e.keyCode === 229) return;
                  // From find to Find and replace (Cmd/Ctrl+Shift+H, Ctrl+H) here too, never the browser's (Review 2 R1).
                  if (findKeys(e)) return;
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void runFind(e.shiftKey ? -1 : 1).catch(fail);
                  }
                }}
              />
              <FieldClear />
              <Show when={found()}>
                {(f) => (
                  <span class="dlv-tool-word dlv-readout" role="status" aria-live="polite">
                    {findWordsAcross(f().at, f().matches.length, f().matches[f().at]?.sheetName ?? null, sheets().length)}
                  </span>
                )}
              </Show>
            </div>
            {/* A proposal, an older revision or a file this person may only read: said once, as a quiet token. */}
            <Show when={!chromeEdit() && !props.strip?.viewOnlyWhy?.()}>
              <span class="dlv-view-only">{tr("deliverables.grid.viewOnly")}</span>
            </Show>
            {props.strip?.trail()}
          </div>
          </StripHome>
          </div>
          <Show when={formulaBar()}>
          <div class="dlv-formula">
            <span class="dlv-formula-at">{activeAt() ? a1Of(activeAt()!.r, activeAt()!.c) : ""}</span>
            <span class="dlv-formula-fx" aria-hidden="true">
              fx
            </span>
            <input
              class="dlv-input"
              aria-label={tr("deliverables.grid.cellContents")}
              value={draft()}
              disabled={!sel()}
              readonly={!typable()}
              role="combobox"
              aria-autocomplete="list"
              aria-expanded={hintOpen("bar") ? "true" : "false"}
              aria-controls={hintOpen("bar") ? hintId : undefined}
              aria-activedescendant={hintOpen("bar") ? hintOption() : undefined}
              onFocus={(e) => trackFx(e.currentTarget, "bar")}
              onCompositionStart={() => draftStage.composing(true)}
              onCompositionEnd={() => draftStage.composing(false)}
              onBlur={(e) => leaveFx(e.currentTarget)}
              onInput={(e) => {
                typeDraft(e.currentTarget.value);
                readCaret(e.currentTarget);
                setHintAt(0);
              }}
              onKeyUp={(e) => readCaret(e.currentTarget)}
              onClick={(e) => readCaret(e.currentTarget)}
              onKeyDown={(e) => {
                // An input method confirming a word (Safari says keyCode 229) is never a commit: let it through untouched.
                if (e.isComposing || e.keyCode === 229) return;
                if (findKeys(e)) return;
                if (hintKey(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  void commitBar();
                  const a = activeAt();
                  if (a) focusGridCell(a.r, a.c);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  cancelBar();
                }
              }}
            />
            <Show when={fxWhere() === "bar" && hints().length > 0}>{hintList()}</Show>
          </div>
          </Show>
        </Show>

        {/* Find and replace (Iter 3B): over the grid's top right where there is room; a row of its own above the grid on a
            narrow surface (its container, never the device: a phone held sideways keeps it floating). */}
        <Show when={frOpen() && mobileFind() && host?.findBarMount?.()}>
          {(mount) => (
            <MobileFind
              barMount={mount()}
              footMount={host?.findFootMount?.() ?? null}
              findClass="dlv-ss-find"
              inputClass="dlv-ss-find-q"
              countClass="dlv-ss-find-n"
              label={tr("deliverables.ed.findAndReplace")}
              inputRef={(el) => (frInput = el)}
              query={query()}
              onQuery={(q) => {
                setQuery(q);
                refind();
              }}
              onFindKey={(e) => {
                if (e.isComposing || e.keyCode === 229 || e.key !== "Enter") return;
                e.preventDefault();
                void runFind(e.shiftKey ? -1 : 1).catch(fail);
              }}
              onKey={onPhoneFindKey}
              count={frCount()}
              canStep={!!query().trim()}
              unfoldReplace={replaceAsked()}
              onPrev={() => void runFind(-1).catch(fail)}
              onNext={() => void runFind(1).catch(fail)}
              onClose={closeFindReplace}
              checks={[
                { id: "case", label: tr("deliverables.ed.matchCase"), checked: frOpts().matchCase, set: (on) => (setFrOpts({ ...frOpts(), matchCase: on }), refind()) },
                { id: "whole", label: tr("deliverables.sheet.entireCell"), checked: frOpts().whole, set: (on) => (setFrOpts({ ...frOpts(), whole: on }), refind()) },
                { id: "formulas", label: tr("deliverables.sheet.formulas"), checked: frOpts().formulas, set: (on) => (setFrOpts({ ...frOpts(), formulas: on }), refind()) },
              ]}
              radio={{
                label: tr("deliverables.sheet.searchIn"),
                value: frScope(),
                items: [
                  { id: "sheet", label: tr("deliverables.sheet.thisSheet") },
                  { id: "all", label: tr("deliverables.sheet.allSheets") },
                ],
                set: (v) => {
                  if (v !== "sheet" && v !== "all") return;
                  setFrScope(v);
                  refind();
                },
              }}
              optionsSet={frOpts().matchCase || frOpts().whole || frOpts().formulas || frScope() !== "all"}
              replace={
                offersReplace()
                  ? {
                      value: byText(),
                      onInput: (v) => setByText(v),
                      onEnter: (e) => {
                        e.preventDefault();
                        // Enter held down is one Replace, never one per repeat.
                        if (!e.repeat) void replaceOne();
                      },
                      onOne: () => void replaceOne(),
                      onAll: () => void replaceAll(),
                      oneOff: !editable() || !query().trim(),
                      allOff: !editable() || !query().trim(),
                      readOnly: !typable(),
                      inputClass: "dlv-ss-find-by",
                    }
                  : undefined
              }
            />
          )}
        </Show>
        <Show when={frOpen() && ownsFindReplace() && !mobileFind()}>
          <div class="dlv-ss-find-anchor">
            <div class="dlv-ss-find" role="dialog" aria-label={tr("deliverables.ed.findAndReplace")} onKeyDown={(e: KeyboardEvent) => {
              // An Escape that cancels an input method's word keeps the panel open (Review 2 R3).
              if (e.isComposing || e.keyCode === 229) return;
              if (findKeys(e)) return;
              if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                closeFindReplace();
              }
            }}>
              <div class="dlv-ss-find-row">
                <input
                  ref={(el) => (frInput = el)}
                  class="dlv-input dlv-ss-find-q"
                  type="text"
                  autocomplete="off"
                  autocorrect="off"
                  spellcheck="false"
                  aria-label={tr("deliverables.bar.find")}
                  placeholder={tr("deliverables.bar.find")}
                  enterkeyhint="search"
                  value={query()}
                  onInput={(e) => {
                    setQuery(e.currentTarget.value);
                    refind();
                  }}
                  onKeyDown={(e) => {
                    if (e.isComposing || e.keyCode === 229) return;
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void runFind(e.shiftKey ? -1 : 1).catch(fail);
                    }
                  }}
                />
                <span class="dlv-ss-find-n" role="status" aria-live="polite">
                  {frCount()}
                </span>
                <button type="button" class="dlv-tool is-icon" aria-label={tr("deliverables.bar.previousMatch")} title={tr("deliverables.bar.previousMatch")} disabled={!query().trim()} onClick={() => void runFind(-1).catch(fail)}>
                  <Ic i="i-upc" />
                </button>
                <button type="button" class="dlv-tool is-icon" aria-label={tr("deliverables.bar.nextMatch")} title={tr("deliverables.bar.nextMatch")} disabled={!query().trim()} onClick={() => void runFind(1).catch(fail)}>
                  <Ic i="i-down" />
                </button>
                <button type="button" class="dlv-tool is-icon" aria-label={tr("deliverables.sheet.closeFind")} title={tr("deliverables.close")} onClick={closeFindReplace}>
                  <Ic i="i-x" />
                </button>
              </div>
              <div class="dlv-ss-find-row">
                <input
                  class="dlv-input dlv-ss-find-by"
                  type="text"
                  autocomplete="off"
                  autocorrect="off"
                  spellcheck="false"
                  aria-label={tr("deliverables.find.replaceWith")}
                  placeholder={tr("deliverables.find.replaceWith")}
                  value={byText()}
                  readonly={!typable()}
                  onInput={(e) => setByText(e.currentTarget.value)}
                  onKeyDown={(e) => {
                    if (e.isComposing || e.keyCode === 229) return;
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void replaceOne();
                    }
                  }}
                />
                <button type="button" class="dlv-btn dlv-ss-find-act" disabled={!editable() || !query().trim()} onClick={() => void replaceOne()}>
                  {tr("deliverables.find.replace")}
                </button>
                <button type="button" class="dlv-btn dlv-ss-find-act" disabled={!editable() || !query().trim()} onClick={() => void replaceAll()}>
                  {tr("deliverables.find.replaceAll")}
                </button>
              </div>
              <div class="dlv-ss-find-row dlv-ss-find-opts" role="group" aria-label={tr("deliverables.find.findOptions")}>
                <Toggle class="dlv-tool dlv-ss-opt" aria-label={tr("deliverables.ed.matchCase")} title={tr("deliverables.ed.matchCase")} pressed={frOpts().matchCase} onPressedChange={(on: boolean) => (setFrOpts({ ...frOpts(), matchCase: on }), refind())}>
                  <span aria-hidden="true">Aa</span>
                </Toggle>
                <Toggle class="dlv-tool dlv-ss-opt" aria-label={tr("deliverables.sheet.entireCell")} pressed={frOpts().whole} onPressedChange={(on: boolean) => (setFrOpts({ ...frOpts(), whole: on }), refind())}>
                  {tr("deliverables.sheet.entireCell")}
                </Toggle>
                <Toggle class="dlv-tool dlv-ss-opt" aria-label={tr("deliverables.sheet.formulas")} pressed={frOpts().formulas} onPressedChange={(on: boolean) => (setFrOpts({ ...frOpts(), formulas: on }), refind())}>
                  {tr("deliverables.sheet.formulas")}
                </Toggle>
                {/* A radio group's keys (Review 1 M7): one Tab stop, the arrows (Home, End) move the choice and the focus. */}
                <span class="dlv-ss-find-scope" role="radiogroup" aria-label={tr("deliverables.sheet.searchIn")} onKeyDown={(e: KeyboardEvent) => {
                  const ids = ["sheet", "all"] as const;
                  const at = ids.indexOf(frScope());
                  const to = e.key === "Home" ? 0 : e.key === "End" ? 1 : /^Arrow(Left|Up)$/.test(e.key) ? at - 1 : /^Arrow(Right|Down)$/.test(e.key) ? at + 1 : null;
                  if (to === null) return;
                  e.preventDefault();
                  const next = (to + ids.length) % ids.length;
                  if (next !== at) {
                    setFrScope(ids[next]!);
                    refind();
                  }
                  (e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("[role=radio]")[next]?.focus();
                }}>
                  <For each={[{ id: "sheet", label: tr("deliverables.sheet.thisSheet") }, { id: "all", label: tr("deliverables.sheet.allSheets") }] as const}>
                    {(o) => (
                      <button type="button" role="radio" class="dlv-tool dlv-ss-opt" tabindex={frScope() === o.id ? 0 : -1} aria-checked={frScope() === o.id ? "true" : "false"} onClick={() => (setFrScope(o.id), refind())}>
                        {o.label}
                      </button>
                    )}
                  </For>
                </span>
              </div>
            </div>
          </div>
        </Show>

        {/* The grid's scroller is the right-click menu's area: a right-click, a long press or Shift+F10 on a cell, a row's
            head or a column's head opens the menu for what was pressed (`aimContext`). */}
        <Menu
          onAction={(v: string) => runFromMenu(v)}
          onOpenChange={(o: boolean) => {
            if (o) aimContext();
          }}
        >
          <MenuContextTrigger
            class="dlv-paper dlv-grid-wrap"
            data-paper={props.dimPaper ? "dim" : "white"}
            disabled={!tooled()}
            onPointerDown={notePress}
            onContextMenu={notePress}
          >
          <Show when={sizeCss()}>
            <style>{sizeCss()}</style>
          </Show>
          <Show when={freezeCss()}>
            <style>{freezeCss()}</style>
          </Show>
          <Show when={refCss()}>
            <style>{refCss()}</style>
          </Show>
          <table
            ref={(el) => {
              grid = el;
              setGridEl(el);
            }}
            class={["dlv-grid", { "is-nogrid": !gridlines() }]}
            data-sizes={sizeId}
            data-has-filter={hasFilterHead() ? "" : undefined}
            style={zoom() === 100 ? undefined : `zoom:${zoom() / 100}`}
            role="grid"
            aria-label={sheet().name}
            aria-readonly={editable() ? undefined : "true"}
            onKeyDown={onGridKey}
            onFocusOut={(e) => {
              // Gone to another field: the editor Enter asked for and not open yet never opens over it.
              if (e.relatedTarget instanceof Node && !e.currentTarget.contains(e.relatedTarget)) opening = null;
              // Nor the list asked for, unless that is what has the focus.
              if (e.relatedTarget instanceof Element && !e.currentTarget.contains(e.relatedTarget) && !inList(e.relatedTarget)) dropAwaited();
            }}
            onMouseUp={() => {
              dragFrom = null;
              refDrag = null;
            }}
            onCopy={(e: ClipboardEvent) => onClipCopy(e, false)}
            onCut={(e: ClipboardEvent) => onClipCopy(e, true)}
            onPaste={onClipPaste}
          >
            <thead>
              <tr>
                <th
                  class="dlv-corner"
                  aria-label={tr("deliverables.ed.selectAll")}
                  onMouseDown={(e) => {
                    if (e.button === 0) void pick({ r0: 0, c0: 0, r1: extent().rows - 1, c1: extent().cols - 1 }, null);
                  }}
                />
                <For each={Array.from({ length: extent().cols }, (_, i) => i)}>
                  {(c) => (
                    <th
                      scope="col"
                      data-col={c}
                      class={{ "has-filter": filterable(c), "is-on": headOn("col", c), "is-line": lineSelected("col", c) }}
                      onMouseDown={(e) => {
                        if (e.button !== 0 || (e.target as Element).closest(".dlv-filter-btn,.dlv-col-rs")) return;
                        pickLine("col", c, e.shiftKey);
                      }}
                    >
                      {colName(c)}
                      <Show when={!props.compact}>
                        <span class="dlv-col-rs" aria-hidden="true" title={tr("deliverables.sheet.dragFit")} ref={(el: HTMLElement) => nativePress(el, (e) => startResize("col", c, e))} onDblClick={() => autoFit(c)} />
                      </Show>
                      <Show when={filterable(c)}>
                        <PopoverTrigger controller={filterPop} payload={c} class={["dlv-filter-btn", { "is-active": filteredCol(c) }]} data-tip={tr("deliverables.grid.filter")} aria-label={tr("deliverables.sheet.filterColumn", { name: colName(c) })} aria-pressed={filteredCol(c) ? "true" : "false"}>
                          <Ic i="i-filter" />
                        </PopoverTrigger>
                      </Show>
                    </th>
                  )}
                </For>
              </tr>
            </thead>
            <tbody>
              <For each={drawnRows()}>
                {(r) => {
                  // The grid's state as this row's cells read it (`RowMarks`), and this row's cells as the engine drew
                  // them: each kept while it is the same, so a change elsewhere never re-runs this row's cells.
                  const marks = createMemo(
                    (): RowMarks => {
                      const s = range();
                      const f = focusCell();
                      const at = inline();
                      const l = rule();
                      const k = fillCorner();
                      const v = invalid();
                      const p = fillPreview();
                      const g = ringAt();
                      const t = p && s ? ordered(p) : null;
                      const inS = !!s && r >= s.r0 && r <= s.r1;
                      const inT = !!t && r >= t.r0 && r <= t.r1;
                      return {
                        s0: inS ? s!.c0 : 1,
                        s1: inS ? s!.c1 : 0,
                        f: f.r0 === r ? f.c0 : -1,
                        e: at && at.r === r ? at.c : -1,
                        l: l && l.r === r && typable() ? l.c : -1,
                        k: k && k.r === r ? k.c : -1,
                        b: v && v.r === r ? v.c : -1,
                        p0: inT ? t!.c0 : 1,
                        p1: inT ? t!.c1 : 0,
                        t: inS && g?.r0 === r ? 1 : 0,
                        d: inS && g ? toFoot(r, g.r1) : 0,
                        i: inS && g ? g.inside | (f.r0 === r ? g.at << 8 : 0) : 0,
                      };
                    },
                    { equals: sameMarks },
                  );
                  const rowCells = createMemo(() => cellsOf(r), { equals: sameRowCells });
                  return (
                    <tr data-r={r}>
                      <th
                        scope="row"
                        data-row={r}
                        class={{ "is-on": headOn("row", r), "is-line": lineSelected("row", r) }}
                        onMouseDown={(e) => {
                          if (e.button !== 0 || (e.target as Element).closest(".dlv-row-rs")) return;
                          pickLine("row", r, e.shiftKey);
                        }}
                      >
                        {r + 1}
                        <Show when={!props.compact}>
                          <span class="dlv-row-rs" aria-hidden="true" title={tr("deliverables.sheet.dragSize")} ref={(el: HTMLElement) => nativePress(el, (e) => startResize("row", r, e))} />
                        </Show>
                      </th>
                      <For each={Array.from({ length: extent().cols }, (_, i) => i)}>
                        {(c) => {
                          // Read through the row's marks and cells, never the grid's own state (`RowMarks`).
                          const cell = () => rowCells()?.get(c);
                          const inSel = () => {
                            const m = marks();
                            return c >= m.s0 && c <= m.s1;
                          };
                          const here = () => markers().get(`${r}:${c}`) ?? [];
                          const editingHere = () => marks().e === c;
                          const listHere = () => marks().l === c && !editingHere();
                          const cornerHere = () => marks().k === c;
                          const previewHere = () => {
                            const m = marks();
                            return c >= m.p0 && c <= m.p1 && !(c >= m.s0 && c <= m.s1);
                          };
                          const badHere = () => marks().b === c;
                          const span = () => mergeGrid().spans.get(`${r}:${c}`);
                          // The sides of the selection's ring this cell carries (`t r b l`; `it` and so on: inside its
                          // line, `mt` a px further), `at` for the active cell, `one` where it is all of the selection; none
                          // for the rest.
                          const ring = () => {
                            const m = marks();
                            if (!inSel()) return undefined;
                            const on = [m.t === 1, c + (span()?.cols ?? 1) > m.s1, m.d > 0 && (span()?.rows ?? 1) >= m.d, c === m.s0];
                            const one = on.every(Boolean);
                            if (m.f !== c && !on.some(Boolean)) return undefined;
                            const inset = (n: number, k: number) => (n ? [`i${"trbl"[k]}`, ...(n > 1 ? [`m${"trbl"[k]}`] : [])] : []);
                            return [...on.flatMap((x, k) => (x ? ["trbl"[k], ...inset((m.i >> (2 * k)) & 3, k)] : m.f === c ? inset((m.i >> (8 + 2 * k)) & 3, k) : [])), ...(m.f === c ? ["at"] : []), ...(one ? ["one"] : [])].join(" ");
                          };
                          return (
                            <Show when={!mergeGrid().covered.has(`${r}:${c}`)}>
                              <td
                                role="gridcell"
                                data-cell={`${r}:${c}`}
                                rowspan={span() && span()!.rows > 1 ? span()!.rows : undefined}
                                colspan={span() && span()!.cols > 1 ? span()!.cols : undefined}
                                data-merged={span() ? "" : undefined}
                                tabindex={marks().f === c ? 0 : -1}
                                aria-selected={inSel() ? "true" : "false"}
                                aria-invalid={badHere() ? "true" : undefined}
                                aria-haspopup={listHere() ? "menu" : undefined}
                                class={{ "is-num": standsRight(cell(), cell() ? styles()[cell()![2]] : undefined), "has-note": here().length > 0, "is-noted": here().some((n) => n.id === props.selectedNoteId), "is-editing": editingHere(), "has-list": marks().l === c, "has-list-rule": here().length > 0 && notedLists().has(`${r}:${c}`) && !sheetSizes()?.cols.has(c), "is-left": here().length > 0 && standsLeft(cell(), cell() ? styles()[cell()![2]] : undefined), "has-fill": cornerHere(), "is-fill-preview": previewHere(), "dlv-ss-fill-preview": previewHere(), "is-invalid": badHere() }}
                                data-clip={clipEdges(r, c)}
                                style={styleText(cellStyle(cell() ? styles()[cell()![2]] : undefined))}
                                onMouseDown={(e) => {
                                  // The fill handle's drag owns the pointer: no cell press under way picks a cell of its own.
                                  if (fillDrag) return;
                                  // A formula being typed takes the cell as a reference (Iter 3B) instead of committing.
                                  if (e.button === 0 && !editingHere() && pickRef(r, c, e)) return;
                                  if (editingHere()) {
                                    // A press on the cell round the editor keeps the caret in it, never commits it.
                                    if (!(e.target as Element).closest(".dlv-cell-input,.dlv-ss-hint")) e.preventDefault();
                                    return;
                                  }
                                  if (e.button !== 0) return;
                                  // A finger's tap too: its mouse events follow it.
                                  press(r, c);
                                  // No browser text selection across the cells (a Shift+click drew one), and none left from
                                  // before (Chromium would paste into it); the cell takes the focus itself, unscrolled, so
                                  // the grid's keys still work.
                                  e.preventDefault();
                                  window.getSelection?.()?.removeAllRanges?.();
                                  const s = sel();
                                  let focus = e.currentTarget as HTMLElement;
                                  if (e.shiftKey && s) {
                                    // Shift+click stretches the selection from its anchor, which stays where it is.
                                    const anchor = shiftAnchor(s);
                                    dragFrom = anchor;
                                    stretchTo(extendSel(anchor, r, c, liveMerges()), anchor, true);
                                    focus = (grid?.querySelector(`[data-cell="${anchor.r}:${anchor.c}"]`) as HTMLElement | null) ?? focus;
                                  } else {
                                    dragFrom = { r, c };
                                    void pick(grown({ r0: r, c0: c, r1: r, c1: c }));
                                  }
                                  focus.focus({ preventScroll: true });
                                }}
                                onMouseEnter={(e) => {
                                  if (fillDrag) return;
                                  if (refDrag && e.buttons & 1) return dragRef(r, c);
                                  // A drag stretches from where it began, as Shift does: over a merge the range takes it in
                                  // whole and the cell pressed stays the active one (so Shift+Arrow goes on from it).
                                  if (!dragFrom || !(e.buttons & 1)) return;
                                  stretchTo(extendSel(dragFrom, r, c, liveMerges()), dragFrom, true);
                                }}
                                onDblClick={() => startInline(r, c)}
                              >
                                <Show when={ring()}>
                                  <span class="dlv-sel" data-ring={ring()} aria-hidden="true" />
                                </Show>
                                {/* The words stay in the cell while it is edited, unseen (sheet.css): they hold its column's
                                    width and its row's height, and say where the editor's line stands over them. */}
                                <Show when={editingHere()}>
                                  <input
                                    class="dlv-cell-input"
                                    size={1}
                                    data-blank={cell()?.[1] ? undefined : ""}
                                    dir={cell() && cell()![3] !== 1 ? "auto" : undefined}
                                    aria-label={tr("deliverables.grid.editCell", { cell: a1Of(r, c) })}
                                    value={draft()}
                                    ref={(el) => queueMicrotask(() => focusEditor(el, r, c))}
                                    role="combobox"
                                    aria-autocomplete="list"
                                    aria-expanded={hintOpen("cell") ? "true" : "false"}
                                    aria-controls={hintOpen("cell") ? hintId : undefined}
                                    aria-activedescendant={hintOpen("cell") ? hintOption() : undefined}
                                    onFocus={(e) => trackFx(e.currentTarget, "cell")}
                                    onCompositionStart={() => draftStage.composing(true)}
                                    onCompositionEnd={() => draftStage.composing(false)}
                                    onInput={(e) => {
                                      typeDraft(e.currentTarget.value);
                                      readCaret(e.currentTarget);
                                      setHintAt(0);
                                    }}
                                    onKeyUp={(e) => readCaret(e.currentTarget)}
                                    onClick={(e) => readCaret(e.currentTarget)}
                                    onMouseDown={(e) => e.stopPropagation()}
                                    onBlur={() => void commitInline()}
                                    onKeyDown={(e) => {
                                      // Find and replace's keys are answered here, never the browser's (Review 1 P2-3).
                                      if (findKeys(e)) return;
                                      // Cmd/Ctrl+S reaches the surface's Save, which commits this editor first.
                                      if (e.metaKey || e.ctrlKey) return;
                                      e.stopPropagation();
                                      // An input method confirming a word (Safari says keyCode 229) is never a commit or a move.
                                      if (e.isComposing || e.keyCode === 229) return;
                                      if (hintKey(e)) return;
                                      if (e.key === "Enter") {
                                        e.preventDefault();
                                        void commitInline();
                                        step(e.shiftKey ? -1 : 1, 0);
                                      } else if (e.key === "Tab") {
                                        e.preventDefault();
                                        void commitInline();
                                        step(0, e.shiftKey ? -1 : 1);
                                      } else if (e.key === "Escape") {
                                        e.preventDefault();
                                        cancelInline();
                                      }
                                    }}
                                  />
                                </Show>
                                <span class={alignOf(cell() ? styles()[cell()![2]] : undefined) ? "dlv-cell-v is-aligned" : "dlv-cell-v"} dir={cell() && cell()![3] !== 1 ? "auto" : undefined}>
                                  {cell()?.[1] ?? ""}
                                </span>
                                <Show when={editingHere() && fxWhere() === "cell" && hints().length > 0}>{hintList()}</Show>
                                <Show when={here().length > 0 && !editingHere()}>{markerButton(here())}</Show>
                                <Show when={listHere()}>
                                  <Menu controller={listMenu} open={ruleOpen()} onOpenChange={onListOpen} onAction={(v: string) => chooseFromList(Number(v))}>
                                    <MenuTrigger class="dlv-list-btn" tabindex={-1} data-tip={tr("deliverables.sheet.chooseValue")} aria-label={tr("deliverables.sheet.chooseFor", { cell: a1Of(r, c) })} aria-keyshortcuts="Alt+ArrowDown" onMouseDown={(e: MouseEvent) => e.stopPropagation()}>
                                      <Ic i="i-down" />
                                    </MenuTrigger>
                                    {/* A press on a value is the list's alone: the cell it is drawn in, pressed too, closed it before the click. */}
                                    <MenuContent class="pop upop dlv-menu dlv-list-menu" side="bottom" align="end" sideOffset={LIST_GAP} collisionPadding={LIST_EDGE} anchor={listAnchor()} style={listRoom()} finalFocus={() => cellEl(r, c)} onFocusIn={focusInList} onMouseDown={(e: MouseEvent) => e.stopPropagation()} aria-label={tr("deliverables.sheet.valuesFor", { cell: a1Of(r, c) })}>
                                      {/* By place: a list read again keeps its items, and the focus on one. */}
                                      <For each={rule()?.values ?? []} keyed={false}>
                                        {(v, i) => (
                                          <MenuItem class={v() === (cell()?.[1] ?? "") ? "mi is-current" : "mi"} value={String(i)} aria-current={v() === (cell()?.[1] ?? "") ? "true" : undefined}>
                                            {v() === "" ? tr("deliverables.sheet.blankOne") : v()}
                                          </MenuItem>
                                        )}
                                      </For>
                                    </MenuContent>
                                  </Menu>
                                </Show>
                                <Show when={cornerHere()}>
                                  <span class="dlv-fill-handle" aria-hidden="true" title={tr("deliverables.sheet.dragFill")} ref={(el: HTMLElement) => nativePress(el, startFill)} onMouseDown={(e: MouseEvent) => {
                                    e.preventDefault();
                                    e.stopPropagation();
                                  }} onDblClick={(e: MouseEvent) => {
                                    e.stopPropagation();
                                    void fillToEnd();
                                  }} />
                                </Show>
                              </td>
                            </Show>
                          );
                        }}
                      </For>
                    </tr>
                  );
                }}
              </For>
            </tbody>
          </table>
          {/* A finger's hold on the fill handle (`placeFillArea`). A drag on it is its own, never the swipe back's.
              It stays through an edit's save, hidden while no cell can be edited: taken out and put back beside the grid, it
              had the browser style and lay out every cell again, twice an edit. */}
          <Show when={tooled()}>
            <div class="dlv-fill-area" hidden aria-hidden="true" data-no-swipe-back ref={(el: HTMLElement) => {
              fillArea = el;
              nativePress(el, startFill);
              placeFillSoon();
            }} onMouseDown={(e: MouseEvent) => {
              e.preventDefault();
              e.stopPropagation();
            }} onDblClick={(e: MouseEvent) => {
              e.stopPropagation();
              areaTwice(e);
            }} />
          </Show>
          </MenuContextTrigger>
          <MenuContent class="pop upop dlv-menu dlv-mb-pop dlv-ctx-pop" collisionPadding={8} aria-label={shape() === "col" ? tr("deliverables.sheet.columns") : shape() === "row" ? tr("deliverables.sheet.rows") : tr("deliverables.ed.cells")}>
            {menuBody(contextMenu(shape(), range()))}
          </MenuContent>
        </Menu>
        {/* Another column's button pressed with the list open hands it that column alone: no `onOpenChange` comes. */}
        <Popover controller={filterPop} onOpenChange={(o: boolean) => (o ? void openFilter(Number(filterPop.getPayload())) : closeFilter())} onPayloadChange={(c: unknown) => void (filterPop.isOpen() && openFilter(Number(c)))}>
          {/* On a phone the list is a sheet from the foot (the app's `pksh`), never a box hung from its column's edge. */}
          <PopoverContent class={props.placement === "mobile" ? "pop upop dlv-menu dlv-filter-pop pksh" : "pop upop dlv-menu dlv-filter-pop"} side="bottom" align="start" sideOffset={4} collisionPadding={8} anchor={filterAnchor()}>
            <Show when={filterDraft()}>
              {(d) => (
                <>
                  {/* What is filtered: the column's own head, its letter beside it; "Filter" is the glyph, and said to a screen reader. */}
                  <PopoverTitle class="dlv-filter-title">
                    <Ic i="i-filter" />
                    <span class="dlv-vh">{tr("deliverables.grid.filter")} </span>
                    <span class="dlv-filter-title-n" dir="auto">
                      {d().head || tr("deliverables.sheet.columnNamed", { name: colName(d().col) })}
                    </span>
                    <Show when={d().head}>
                      <span class="dlv-filter-title-c">{colName(d().col)}</span>
                    </Show>
                  </PopoverTitle>
                  <Show when={d().values.length > FILTER_SEARCH_FROM}>
                    <span class="dlv-filter-q">
                      <input class="dlv-input dlv-filter-search" type="search" autocorrect="off" spellcheck="false" aria-label={tr("deliverables.sheet.searchValues")} placeholder={tr("deliverables.sheet.search")} value={d().query} onInput={(e) => editFilter((x) => ({ ...x, query: e.currentTarget.value }))} />
                      <FieldClear />
                    </span>
                  </Show>
                  <div class="dlv-filter-bulk">
                    <button type="button" class="dlv-link" onClick={() => editFilter((x) => ({ ...x, keep: new Set(x.values) }))}>
                      {tr("deliverables.ed.selectAll")}
                    </button>
                    <button type="button" class="dlv-link" onClick={() => editFilter((x) => ({ ...x, keep: new Set() }))}>
                      {tr("deliverables.sheet.clear")}
                    </button>
                    <Show when={d().capped}>
                      <span class="dlv-filter-capped">{tr("deliverables.sheet.firstValues", { n: d().values.length.toLocaleString("en-US") })}</span>
                    </Show>
                  </div>
                  <div class="dlv-filter-list" role="group" aria-label={tr("deliverables.sheet.valuesIn", { name: colName(d().col) })}>
                    <For each={filterMatches(d().values, d().query)}>
                      {(v) => (
                        <label class="dlv-filter-item">
                          <input
                            type="checkbox"
                            checked={d().keep.has(v)}
                            onChange={(e) => {
                              const on = e.currentTarget.checked;
                              editFilter((x) => {
                                const keep = new Set(x.keep);
                                if (on) keep.add(v);
                                else keep.delete(v);
                                return { ...x, keep };
                              });
                            }}
                          />
                          <span>{filterLabel(v)}</span>
                        </label>
                      )}
                    </For>
                  </div>
                  <div class="dlv-filter-actions">
                    <PopoverClose class="dlv-btn" onClick={resetFilter}>
                      {tr("deliverables.ed.reset")}
                    </PopoverClose>
                    <PopoverClose class="dlv-btn is-primary" disabled={d().keep.size === 0} onClick={() => void applyFilter()}>
                      {tr("deliverables.sheet.apply")}
                    </PopoverClose>
                  </div>
                </>
              )}
            </Show>
          </PopoverContent>
        </Popover>

        <Show when={!props.compact}>
          <div class="dlv-sheet-foot">
            <div class="dlv-tabs" role="tablist" aria-label={tr("deliverables.sheet.sheets")} ref={(el) => setTabsEl(el)}>
              <For each={sheets()}>
                {(s) => (
                  <Show
                    when={renaming()?.name === s.name}
                    fallback={
                      <button
                        type="button"
                        role="tab"
                        class="dlv-tab"
                        aria-selected={s.index === active() ? "true" : "false"}
                        title={tooled() ? tr("deliverables.sheet.renameHint") : undefined}
                        onClick={() => void loadSheet(s.index).catch(fail)}
                        onDblClick={() => {
                          if (editable()) setRenaming({ name: s.name, text: s.name });
                        }}
                      >
                        {s.name}
                      </button>
                    }
                  >
                    <span class="dlv-tab dlv-tab-edit">
                      <span class="dlv-tab-sizer" aria-hidden="true">
                        {renaming()?.text ?? s.name}
                      </span>
                      <input
                        class="dlv-tab-input"
                        aria-label={tr("deliverables.sheet.name")}
                        value={renaming()?.text ?? s.name}
                        maxlength={31}
                        ref={(el) =>
                          queueMicrotask(() => {
                            el.focus();
                            el.select();
                          })
                        }
                        onInput={(e) => {
                          const r = renaming();
                          if (r) setRenaming({ ...r, text: e.currentTarget.value });
                        }}
                        onBlur={() => commitRename()}
                        onKeyDown={(e) => {
                          if (e.isComposing || e.keyCode === 229) return;
                          if (e.key === "Enter") {
                            e.preventDefault();
                            commitRename();
                          } else if (e.key === "Escape") {
                            e.preventDefault();
                            setRenaming(null);
                          }
                        }}
                      />
                    </span>
                  </Show>
                )}
              </For>
              <Show when={chromeEdit()}>
                <button type="button" class="dlv-tab dlv-tab-add" aria-label={tr("deliverables.ed.addSheet")} title={tr("deliverables.ed.addSheet")} disabled={!editable()} onClick={addSheet}>
                  <Ic i="i-plus" />
                </button>
                {/* The sheet in view's own actions: Rename, and Delete (never the last sheet shown). */}
                <Menu onAction={(v: string) => runFromMenu(v)}>
                  <MenuTrigger class="dlv-tab dlv-tab-add dlv-tab-more" aria-label={tr("deliverables.sheet.sheetNamed", { name: sheet().name })} title={tr("deliverables.sheet.one")} disabled={!editable()}>
                    <Ic i="i-more" />
                  </MenuTrigger>
                  <MenuContent class="pop upop dlv-menu dlv-mb-pop" side="top" align="start" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.sheet.sheetNamed", { name: sheet().name })}>
                    <MenuItem class="mi dlv-mi" value="sheet-rename" disabled={!enabledOf("sheet-rename")}>
                      <span class="dlv-mi-ck dlv-mi-glyph" aria-hidden="true">
                        <Ic i="i-edit" class="ic" />
                      </span>
                      <span class="dlv-mi-t">{tr("deliverables.sheet.rename")}</span>
                    </MenuItem>
                    <MenuItem class="mi dlv-mi" value="sheet-delete" disabled={!enabledOf("sheet-delete")}>
                      <span class="dlv-mi-ck dlv-mi-glyph" aria-hidden="true">
                        <Ic i="i-trash" class="ic" />
                      </span>
                      <span class="dlv-mi-t">{tr("deliverables.ed.delete")}</span>
                    </MenuItem>
                  </MenuContent>
                </Menu>
              </Show>
            </div>
            <Show when={filterCounts()}>
              {(fc) => (
                <span class="dlv-sheet-filtered">
                  <span class="dlv-tool-word dlv-sheet-stats" role="status">
                    {filterWords(fc().shown, fc().total)}
                  </span>
                  <button type="button" class="dlv-btn dlv-filter-clear" onClick={() => {
                      setViewFilter([]);
                      setScan({ rows: [], to: 0 });
                    }}
                  >
                    {tr("deliverables.sheet.clearFilter")}
                  </button>
                </span>
              )}
            </Show>
            <Show when={shownStats()}>
              {(st) => {
                const all = () => statsFull(st(), mm());
                const lead = () => primaryStat(all(), statPick());
                const leadPart = () => all().find((p) => p.id === lead()) ?? all()[0]!;
                const mmParts = () => all().filter((p) => p.id === "min" || p.id === "max");
                return (
                  <span class="dlv-sheet-statbar">
                    <span class="dlv-tool-word dlv-sheet-stats" role="status" aria-live="polite">
                      {/* Said in one line to a screen reader; drawn as a name and a value each, in columns, never a mid-dot. */}
                      <span class="dlv-vh">{statsWords(st())}</span>
                      <For each={statsParts(st())}>
                        {(part) => (
                          <span class="dlv-sheet-stat" aria-hidden="true" data-lead={part.name.toLowerCase() === lead() ? "" : undefined} onClick={() => part.value && setStatPick(part.name.toLowerCase() as StatKind)}>
                            <span class="dlv-sheet-stat-k">{part.name}</span>
                            <Show when={part.value}>
                              <span class="dlv-sheet-stat-v">{part.value}</span>
                            </Show>
                          </span>
                        )}
                      </For>
                      <span class="dlv-vh">{mmParts().map((p) => ` · ${p.name} ${p.value}`).join("")}</span>
                      <For each={mmParts()}>
                        {(part) => (
                          <span class="dlv-sheet-stat" aria-hidden="true" data-lead={part.id === lead() ? "" : undefined} onClick={() => setStatPick(part.id)}>
                            <span class="dlv-sheet-stat-k">{part.name}</span>
                            <span class="dlv-sheet-stat-v">{part.value}</span>
                          </span>
                        )}
                      </For>
                    </span>
                    {/* The lead figure and its menu, as Sheets' foot has it: on a narrow foot it is the one figure drawn. */}
                    <Menu onAction={(v: string) => setStatPick(v as StatKind)}>
                      <MenuTrigger class="dlv-sheet-stat-pick" aria-label={tr("deliverables.sheet.figureIs", { name: leadPart().name, value: leadPart().value })} title={tr("deliverables.sheet.chooseFigure")}>
                        <span class="dlv-sheet-stat-k">{leadPart().name}</span>
                        <span class="dlv-sheet-stat-v">{leadPart().value}</span>
                        <Ic i="i-down" />
                      </MenuTrigger>
                      <MenuContent class="pop upop dlv-menu dlv-mb-pop dlv-stat-pop" side="top" align="end" sideOffset={4} collisionPadding={8} aria-label={tr("deliverables.sheet.figuresOf")}>
                        <For each={all()}>
                          {(p) => (
                            <MenuItem class="mi dlv-mi" value={p.id} aria-current={p.id === lead() ? "true" : undefined}>
                              <span class="dlv-mi-ck" aria-hidden="true">
                                <Show when={p.id === lead()}>
                                  <Ic i="i-check" />
                                </Show>
                              </span>
                              <span class="dlv-mi-t">{p.name}</span>
                              <span class="dlv-mi-keys dlv-mi-num">{p.value}</span>
                            </MenuItem>
                          )}
                        </For>
                      </MenuContent>
                    </Menu>
                  </span>
                );
              }}
            </Show>
            <Show when={extent().colsCut}>
              <span class="dlv-tool-word" role="note">
                {tr("deliverables.sheet.firstColumns", { n: String(GRID_COLS_MOST) })}
              </span>
            </Show>
            <Show when={extent().rows >= rowsMost()}>
              <button
                type="button"
                class="dlv-btn"
                onClick={() => {
                  setRowsMost(rowsMost() + ROW_STEP);
                  void loadSheet(active()).catch(fail);
                }}
              >
                {tr("deliverables.sheet.moreRows")}
              </button>
            </Show>
          </div>
        </Show>
      </Show>
    </div>
  );
}
