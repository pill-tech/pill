// Data (`kind: "data"`): CSV and TSV (RFC 4180), JSON and JSON Lines read on this device (bounded, `tabular.ts`) into
// a grid virtualized both ways: only the rows and the columns in view (plus a few) are ever in the page, so 10k+ rows
// and 2,000 columns scroll without jank and the page's cell count stays bounded. Rows are kept as the file has them
// (never padded) and the table stops at `CELLS_MOST` cells. A table past `DATA_WHOLE_MOST` draws its first rows at once
// (`DATA_WINDOW` bytes of it, cut after a whole row) with its whole size and Download; a JSON document of any size is read
// whole, its progress said as it comes in. Sort by a column, quick filter (applied a moment after
// typing stops), copy a cell or a row, rows and columns counted. A cell or a range of a CSV/TSV is a
// `cells` selector in A1 notation; a JSON record (and a column of it) is a `record` selector by its primary key.
// Parquet, SQLite and other binary data are recognised by their bytes and shown as a notice, with Download,
// rather than parsed here.
//
// A cell bar over the grid shows the chosen cell's whole value (its address and column first), in every file, so a
// long or clipped value can always be read and copied. A CSV/TSV read whole in UTF-8 edits where the surface can save
// it (`gridEdit.ts`): a cell typed into in place (double-click, Return, F2, typing, or a tap on the chosen cell under a
// finger) or in the cell bar, the two one draft; a header renamed (double-click it, or Rename column); rows added and
// taken out and a column added by the icon tools; Undo and Redo; and every edit saved as a held revision
// (`editSave.ts`). An edit always lands on the file's own row, whatever the sort and filter show. A file read only in
// part (its first rows, a cell cut short) is never written back.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapter, DeliverableAdapterProps, DeliverableSelector, OutlineItem } from "./types";
import { capabilitiesFor, handles } from "./routing";
import { compareTarget } from "../compareMark";
import { deliverableExt } from "../office/officeFormats";
import { CARD_MOST, DATA_WHOLE_MOST, DATA_WINDOW } from "./safety";
import { TEXT_WINDOW, rangeReadOf } from "./longText";
import { a1Bounds, cellsSelector, columnName, emitIfValid, recordSelector } from "./selectors";
import { cellAt, numericColumns, readData, rowText, sniffFormat, viewOrder, visibleColumns, visibleWindow, wholeLines, widenToFit } from "./tabular";
import type { ReadData } from "./tabular";
import { DROPPED, FieldClear, FileTile, Glyph, Notice, NoticeDownload, Streaming, Tool, ToolGroup, ToolSep, fetchBounded, isControl, sizeWords, useBytesAgain } from "./shared";
import type { Bytes, ReadBytes } from "./shared";
import { useDeliverableHost } from "../hostContext";
import { ChromeTools } from "../ChromeTools";
import { GridEdit } from "./gridEdit";
import { keepLineEnds, lfOnly, textLayoutOf } from "./textEdit";
import { isOwnSaved, takeNext, useEditSave } from "./editSave";
import { EditNotices, SaveTools } from "./editChrome";

const ROW_H = 28;
const NUM_W = 64;
/** How long typing in the filter rests before the rows are filtered again. */
const FILTER_WAIT_MS = 200;

type Cell = { row: number; col: number };
type Sort = { col: number; dir: "asc" | "desc" } | null;
/** What is being typed: a cell's value, or (`head`) a column's name. */
type Draft = { row: number; col: number; head: boolean };
/**
 * Where the person was as a save made a new revision, and the edit itself (its undo): the next mount opens there, and
 * Undo still reaches past the save.
 */
type GridResume = { focus: Cell | null; top: number; left: number; sort: Sort; query: string; focused: boolean; editor: GridEdit | null };

/**
 * How a data file is read: whole up to `whole` bytes; past it by what it is, told by its first bytes: a table's (CSV,
 * TSV, JSON Lines) first `window` bytes cut after a whole row (`of`: the file's own size), binary data no further than
 * those first bytes, and a JSON document whole however large it is, or not at all where a card shows it (`big`).
 */
function readerOf(ext: string, mime: string, card: boolean): ReadBytes {
  const whole = card ? CARD_MOST : DATA_WHOLE_MOST;
  const window = card ? TEXT_WINDOW : DATA_WINDOW;
  return async (url, signal, onProgress) => {
    const all = await fetchBounded(url, whole, signal, onProgress);
    if (all.s !== "big") return all;
    const head = await rangeReadOf(url, signal)(0, 4096);
    const format = sniffFormat(head.bytes, ext, mime);
    if (format === "json") return card ? all : fetchBounded(url, Infinity, signal, onProgress);
    if (format !== "csv" && format !== "tsv" && format !== "jsonl") return { s: "ok", bytes: head.bytes, of: head.size };
    const start = await rangeReadOf(url, signal, onProgress)(0, window);
    return { s: "ok", bytes: start.bytes.subarray(0, wholeLines(start.bytes)), of: start.size };
  };
}

/** The readout's rows: `1 row`, `12 rows`, or while filtered `3 of 12 rows` (counted by the table's, `1 of 1 row`). */
export function rowsWord(shown: number, total: number, first = false): string {
  const word = total === 1 ? "row" : "rows";
  const all = `${total.toLocaleString()} ${word}`;
  if (shown === total) return first ? `First ${all}` : all;
  return `${shown.toLocaleString()} of ${first ? "first " : ""}${all}`;
}

/** The readout's columns: `1 column`, `4 columns`. */
export function columnsWord(n: number): string {
  return `${n.toLocaleString()} ${n === 1 ? "column" : "columns"}`;
}

/** Under a finger (a coarse pointer): a tap on the chosen cell opens it to type. */
const coarse = () => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

/** Each column's width its header and its first rows' longest text want (at least 72 px), and that held at 320 px. */
function widthsOf(d: ReadData): { wants: number[]; widths: number[] } {
  const wants = d.table.columns.map((c, i) => {
    let most = c.length;
    for (let r = 0; r < Math.min(200, d.table.rows.length); r++) most = Math.max(most, cellAt(d.table.rows[r], i).length);
    return Math.max(72, most * 7.5 + 24);
  });
  return { wants, widths: wants.map((w) => Math.min(320, w)) };
}

async function copy(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // No clipboard here (an insecure origin, or refused): nothing to do but not fail.
  }
}

function DataGrid(props: DeliverableAdapterProps): JSX.Element {
  // Its save word is the edit's own (`useEditSave`), never the viewer's: a viewer's "saved" said mid-save lets the
  // surface open another revision over the edits.
  const host = useDeliverableHost();
  /** The surface could save this file here (a sink, not read-only, not a card or Compare). */
  const placeEdits = () => !props.readOnly && !!host?.saveSink && props.placement !== "inline" && props.placement !== "compare";
  const ext = () => deliverableExt(props.deliverable);
  // What a save here handed this revision's mount: the bytes it saved (opened as they are, never read again), where
  // the person was, and the edit with its undo. Only a mount that may edit takes it.
  const next = takeNext<GridResume>(untrack(() => props.deliverable.id), untrack(() => props.revision), untrack(placeEdits));
  const seed = next?.bytes ?? null;
  const resume = next?.resume ?? null;
  // The address as words, which every effect on it is keyed on: a record or revision read again (every `REREAD_MS`) with
  // the same address runs none of them (`#38144`, `engineering/solid-2-ui-hazards` §1).
  const fileUrl = createMemo(() => props.fileUrl);
  // The address read: the revision a save here made (taken in place by the surface) is never read again, the grid
  // holds its bytes and more; any other address is.
  const [readUrl, setReadUrl] = createSignal(untrack(() => props.fileUrl), { ownedWrite: true });
  const ownRevision = () => isOwnSaved(untrack(() => props.deliverable.id), untrack(() => props.revision));
  createEffect(
    fileUrl,
    (u) => {
      if (!ownRevision()) setReadUrl(u);
    },
    { defer: true },
  );
  const { bytes: fetched, progress, cancel, dropped, retry: reread } = useBytesAgain(
    () => (seed ? "" : readUrl()),
    (u, signal, onProgress) => untrack(() => readerOf(ext(), props.deliverable.media_type, props.placement === "inline"))(u, signal, onProgress),
  );
  const bytes = (): Bytes => (seed ? { s: "ok", bytes: seed } : fetched());
  const data = createMemo<{ s: "wait" } | { s: "ok"; d: ReadData; of: number | null } | { s: "binary"; format: string } | { s: "tile"; size: number | null; load: boolean } | { s: "no"; why: string }>(() => {
    const b = bytes();
    if (b.s === "wait") return { s: "wait" };
    if (b.s === "big" || b.s === "stopped") return { s: "tile", size: b.size, load: b.s === "stopped" };
    if (b.s === "no") return { s: "no", why: b.why };
    // Kept to be written back only where a file may be edited (never a card's glimpse or Compare's other side).
    const keepSource = untrack(() => props.placement !== "inline" && props.placement !== "compare");
    const of = b.of !== undefined && b.of > b.bytes.byteLength ? b.of : null;
    let d: ReadData | null;
    try {
      d = readData(b.bytes, ext(), props.deliverable.name, props.deliverable.media_type, { keepSource, start: of !== null });
    } catch {
      // Longer than one text this browser holds: said, never a view that fell over.
      return { s: "no", why: "Not enough memory on this device" };
    }
    return d ? { s: "ok", d, of } : { s: "binary", format: sniffFormat(b.bytes.subarray(0, 4096), ext(), props.deliverable.media_type) };
  });

  /**
   * The file as edited here: made once, from the first whole read of a CSV/TSV in UTF-8 (a fresh address for the same
   * revision reads the same bytes, and the edits stay). Held plainly, its changes signalled by `ver`.
   */
  let ed: GridEdit | null = resume?.editor ?? null;
  const [ver, setVer] = createSignal(0, { ownedWrite: true });
  const bump = () => setVer((v) => v + 1);
  const table = createMemo((): (ReadData & { editable: boolean }) | null => {
    const d = data();
    if (d.s !== "ok") return null;
    ver();
    const r = d.d;
    if (!ed && r.source && !r.table.truncated && !r.table.clipped) ed = new GridEdit(r.source, r.table.head ?? [], r.table.rows, r.table.columns.length);
    if (!ed) return { ...r, editable: false };
    return { ...r, table: { ...r.table, columns: ed.columns(), rows: ed.rows }, editable: true };
  });
  /** The whole file's size, where only its first rows are here; null for one read whole. */
  const partOf = () => {
    const d = data();
    return d.s === "ok" ? d.of : null;
  };
  const isRecords = () => {
    const f = table()?.format;
    return f === "json" || f === "jsonl";
  };
  /**
   * Why a CSV/TSV the surface could save stays view-only (the badge's second token; none for one whose first rows alone
   * are here, as the facts beside it say); null when it edits (or isn't one).
   */
  const viewOnly = (): string | null => {
    const t = table();
    if (!t || t.editable || isRecords() || !placeEdits()) return null;
    if (partOf() !== null) return "";
    if (t.table.truncated) return "File truncated";
    if (t.table.clipped) return "Cell too long";
    return "Not UTF-8";
  };

  /** What is typed in the filter now, and the filter applied (a moment after typing stops). */
  const [draft, setDraft] = createSignal("", { ownedWrite: true });
  const [query, setQuery] = createSignal("", { ownedWrite: true });
  const [sort, setSort] = createSignal<Sort>(null, { ownedWrite: true });
  const [scrollTop, setScrollTop] = createSignal(0, { ownedWrite: true });
  const [scrollLeft, setScrollLeft] = createSignal(0, { ownedWrite: true });
  const [viewH, setViewH] = createSignal(480, { ownedWrite: true });
  const [viewW, setViewW] = createSignal(960, { ownedWrite: true });
  const [anchor, setAnchor] = createSignal<Cell | null>(null, { ownedWrite: true });
  const [focus, setFocus] = createSignal<Cell | null>(null, { ownedWrite: true });
  let scroller: HTMLDivElement | undefined;
  let filterTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(filterTimer));
  const typed = (v: string) => {
    setDraft(v);
    clearTimeout(filterTimer);
    filterTimer = setTimeout(() => setQuery(v), FILTER_WAIT_MS);
  };

  // Keyed on `fileUrl`: the same address read again never wipes the filter, sort or place.
  createEffect(
    fileUrl,
    () => {
      clearTimeout(filterTimer);
      // A fresh address for the file being edited (the same revision), or the revision its own save made: the person
      // stays where they are.
      if (ed?.dirty || ownRevision()) return;
      setDraft("");
      setQuery("");
      setSort(null);
      setAnchor(null);
      setFocus(null);
    },
    { defer: true },
  );

  const order = createMemo(() => {
    const t = table();
    return t ? viewOrder(t.table.rows, query(), sort()) : [];
  });
  /** Whether rows show in the file's own order (no sort, no filter): ranges may then span rows. */
  const inFileOrder = () => !sort() && !query().trim();
  const win = createMemo(() => visibleWindow(scrollTop(), viewH(), ROW_H, order().length));
  /** The view positions in the window: plain numbers, so a row element is kept as it scrolls rather than made anew. */
  const shown = createMemo(() => {
    const w = win();
    const out: number[] = [];
    for (let i = w.start; i < w.end; i++) out.push(i);
    return out;
  });
  const natural = createMemo(() => {
    const t = table();
    return t ? widthsOf(t) : { wants: [], widths: [] };
  });
  /** The columns of numbers: drawn against their end edge, so their digits line up. */
  const numeric = createMemo(() => {
    const t = table();
    return t ? numericColumns(t.table) : [];
  });
  /** The widths drawn: the wide text columns, last first, take what room the viewport has to spare. */
  const widths = createMemo(() => {
    const n = natural();
    return widenToFit(n.widths, n.wants, viewW() - NUM_W);
  });
  /** Each column's left edge from the first column's, then the last one's right edge (`n + 1` numbers). */
  const edges = createMemo(() => {
    const out = [0];
    for (const w of widths()) out.push(out[out.length - 1]! + w);
    return out;
  });
  const totalW = () => NUM_W + (edges()[edges().length - 1] ?? 0);
  /** The columns in view (plus a couple each side), as plain numbers, so a cell element stays as the grid scrolls. */
  const shownCols = createMemo(() => {
    const c = visibleColumns(scrollLeft(), Math.max(0, viewW() - NUM_W), edges(), 2);
    const out: number[] = [];
    for (let i = c.start; i < c.end; i++) out.push(i);
    return out;
  });
  const colStyle = (c: number) => ({ left: `${NUM_W + (edges()[c] ?? 0)}px`, width: `${widths()[c] ?? 0}px` });

  const ro =
    typeof ResizeObserver === "function"
      ? new ResizeObserver(() => {
          if (!scroller) return;
          setViewH(scroller.clientHeight);
          setViewW(scroller.clientWidth);
        })
      : null;
  onCleanup(() => ro?.disconnect());

  // Outline: the columns; a CSV/TSV column points at itself (`B:B`).
  createEffect(table, (t) => {
    if (!t || !props.onOutlineChange) return;
    const items: OutlineItem[] = t.table.columns.map((c, i) => {
      const sel: DeliverableSelector | undefined = isRecords() ? undefined : { kind: "cells", sheet_name: t.name, range: `${columnName(i)}:${columnName(i)}` };
      return { id: `col${i}`, title: c, depth: 1, ...(sel ? { selector: sel } : {}) };
    });
    props.onOutlineChange(items);
  });

  const keyOf = (t: ReadData, row: number): string => {
    const k = t.key ? t.table.columns.indexOf(t.key) : -1;
    const v = k >= 0 ? cellAt(t.table.rows[row], k) : "";
    // No key column (or an empty key): the record's place in the file, as `#<0-based index>`.
    return v.trim() ? v : `#${row}`;
  };

  const selectorFor = (a: Cell, b: Cell): DeliverableSelector | null => {
    const t = table();
    if (!t) return null;
    if (isRecords()) return recordSelector(t.name, keyOf(t, b.row), t.table.columns[b.col] ?? null);
    // One cell is quoted only when it holds more than spaces (DL-1C refuses an empty `value_quote`).
    const value = a.row === b.row && a.col === b.col ? cellAt(t.table.rows[a.row], a.col) : "";
    return cellsSelector(t.name, a, b, { header: t.table.header, valueQuote: value.trim() ? value : null });
  };

  // ------------------------------------------------------------------------------------------------ editing

  /** Editing is on here (the file whole, the surface able to save it, no conflict standing). */
  const canEditHere = () => !!table()?.editable && placeEdits();
  /** What is typed now, held plainly (read right after it changes) and signalled for drawing. */
  let draftAt: Draft | null = null;
  let draftText = "";
  const [editing, setEditing] = createSignal<Draft | null>(null, { ownedWrite: true });
  const [cellDraft, setCellDraft] = createSignal("", { ownedWrite: true });
  /** A cell's own field and a column name's: one line tall, but a textarea, so a value's line ends are kept. */
  let cellInput: HTMLTextAreaElement | undefined;
  let headInput: HTMLTextAreaElement | undefined;
  let bar: HTMLTextAreaElement | undefined;
  /** What a draft's cell (or column name) holds now. */
  const heldAt = (d: Draft): string => (!ed ? "" : d.head ? ed.headAt(d.col) : cellAt(ed.rows[d.row], d.col));
  const draftDiffers = () => !!draftAt && draftText !== lfOnly(heldAt(draftAt));
  const [canUndo, setCanUndo] = createSignal(!!ed?.canUndo, { ownedWrite: true });
  const [canRedo, setCanRedo] = createSignal(!!ed?.canRedo, { ownedWrite: true });

  const edit = useEditSave({
    props,
    host,
    editable: canEditHere,
    dirty: () => !!ed && (ed.dirty || draftDiffers()),
    pending: () => (ed ? ed.pending + (draftDiffers() ? 1 : 0) : 0),
    snapshot: () => {
      const e = ed!;
      const mark = e.mark;
      return { bytes: e.bytes(), saved: () => e.markSaved(mark) };
    },
    commitDraft: () => void commitDraft(),
    busy: () => draftAt !== null,
    resume: (): GridResume => ({
      focus: untrack(focus),
      top: scroller?.scrollTop ?? 0,
      left: scroller?.scrollLeft ?? 0,
      sort: untrack(sort),
      query: untrack(query),
      focused: !!scroller && typeof document !== "undefined" && scroller.contains(document.activeElement),
      editor: ed,
    }),
    revert: () => {
      cancelDraft();
      ed?.revert();
      changedGrid(false);
    },
  });
  const canEdit = () => canEditHere() && !edit.conflict();
  /** Edits not saved yet (drawn: follows each edit). */
  const edDirty = () => {
    ver();
    return !!ed?.dirty;
  };

  /** The grid changed: drawn again, Undo and Redo told, the bar's word and the save (`tell`) told. */
  function changedGrid(tell = true) {
    bump();
    setCanUndo(!!ed?.canUndo);
    setCanRedo(!!ed?.canRedo);
    if (tell) edit.changed();
  }

  /** Opens a draft on a cell (or a column's name): `typed` replaces what it holds; `where` takes the keyboard. */
  function openDraft(d: Draft, typed?: string, where: "cell" | "bar" | "none" = "cell") {
    if (!canEdit() || !ed) return;
    if (draftAt && (draftAt.row !== d.row || draftAt.col !== d.col || draftAt.head !== d.head)) commitDraft();
    draftAt = d;
    draftText = typed ?? lfOnly(heldAt(d));
    setEditing(d);
    setCellDraft(draftText);
    if (typed !== undefined) edit.changed();
    if (where === "none") return;
    // Drawn now, so the field takes the keyboard within the press (a phone opens its keyboard only then).
    flush();
    const el = where === "bar" ? bar : d.head ? headInput : cellInput;
    if (!el) return;
    el.focus({ preventScroll: true });
    const n = el.value.length;
    el.setSelectionRange(n, n);
  }
  /** The draft written into the file (one undo step when it changed anything); true when it did. */
  function commitDraft(): boolean {
    const d = draftAt;
    if (!d || !ed) return false;
    draftAt = null;
    setEditing(null);
    // A field gives its line ends as LF: the value keeps each of its own where it was not edited (one that mixes CRLF
    // and LF, opened and left, is not an edit), and a line end typed is written as its first one.
    const was = heldAt(d);
    const text = keepLineEnds(was, draftText, textLayoutOf(was).eol);
    const changed = d.head ? ed.renameColumn(d.col, text) : ed.setCell(d.row, d.col, text);
    if (changed) changedGrid();
    else edit.changed();
    return changed;
  }
  function cancelDraft() {
    if (!draftAt) return;
    draftAt = null;
    setEditing(null);
    edit.changed();
  }
  const typeDraft = (v: string) => {
    draftText = v;
    setCellDraft(v);
    edit.changed();
  };
  const isDraft = (row: number, col: number) => {
    const d = editing();
    return !!d && !d.head && d.row === row && d.col === col;
  };
  const isHeadDraft = (col: number) => {
    const d = editing();
    return !!d && d.head && d.col === col;
  };

  /** The keyboard back on the grid (after a draft is written or let go). */
  const toGrid = () => scroller?.focus({ preventScroll: true });

  /** The view position `dv` rows from the focused cell's, clamped; with `dc` columns over. */
  const moveBy = (dv: number, dc: number) => {
    const f = untrack(focus);
    const t = untrack(table);
    if (!f || !t) return;
    const o = untrack(order);
    const v = o.indexOf(f.row);
    const nv = Math.max(0, Math.min(o.length - 1, (v === -1 ? 0 : v) + dv));
    const nc = Math.max(0, Math.min(t.table.columns.length - 1, f.col + dc));
    const row = o[nv];
    if (row === undefined) return;
    pick(row, nc, false);
    reveal(nv, nc);
  };

  /**
   * Keys in a draft's field (the cell's own, or the bar), as a spreadsheet has them: Return writes it and moves down,
   * Shift+Return up, Tab across (Shift+Tab back); Alt/Option+Return is a line end in the value (a column's name keeps to
   * one line); Escape lets it go.
   */
  const draftKeys = (e: KeyboardEvent, from: "cell" | "bar") => {
    if (e.isComposing || e.keyCode === 229) return;
    const d = draftAt;
    if (!d) return;
    if (e.key === "Escape") {
      e.preventDefault();
      cancelDraft();
      toGrid();
    } else if (e.key === "Enter" && !(!d.head && e.altKey)) {
      e.preventDefault();
      commitDraft();
      toGrid();
      if (!d.head) moveBy(e.shiftKey ? -1 : 1, 0);
    } else if (e.key === "Enter" && e.altKey && !e.shiftKey) {
      // Alt+Return types the line end itself (a textarea's own Return would write the draft).
      e.preventDefault();
      const el = e.currentTarget as HTMLTextAreaElement;
      el.setRangeText("\n", el.selectionStart, el.selectionEnd, "end");
      typeDraft(el.value);
    } else if (e.key === "Tab") {
      e.preventDefault();
      commitDraft();
      toGrid();
      if (!d.head) moveBy(0, e.shiftKey ? -1 : 1);
    }
  };
  /** A draft's field let go: written, unless the keyboard went to its twin (the cell's field and the bar are one draft). */
  const draftBlur = (e: FocusEvent) => {
    const to = e.relatedTarget as Node | null;
    if (to && (to === cellInput || to === bar || to === headInput)) return;
    commitDraft();
  };

  const history = (redo: boolean) => {
    if (!ed || !untrack(canEdit)) return;
    commitDraft();
    const spot = redo ? ed.redo() : ed.undo();
    if (spot === undefined) return;
    changedGrid();
    if (spot && spot.row >= 0) {
      const f = untrack(focus);
      const col = Math.max(0, Math.min(ed.columnCount - 1, f?.col ?? 0));
      setAnchor({ row: spot.row, col });
      setFocus({ row: spot.row, col });
    } else if (spot && ed.rows.length === 0) {
      setAnchor(null);
      setFocus(null);
    }
  };
  const addRow = () => {
    if (!ed || !untrack(canEdit)) return;
    commitDraft();
    // An empty row matches no filter: the filter is let go, so the row added is drawn and chosen.
    if (untrack(query).trim()) {
      clearTimeout(filterTimer);
      setDraft("");
      setQuery("");
    }
    const f = untrack(focus);
    const at = ed.insertRow(f ? f.row + 1 : ed.rows.length);
    changedGrid();
    flush();
    const col = f?.col ?? 0;
    pick(at, col, false);
    const v = untrack(order).indexOf(at);
    if (v >= 0) reveal(v, col);
    toGrid();
  };
  const deleteRow = () => {
    const f = untrack(focus);
    if (!ed || !f || !untrack(canEdit)) return;
    commitDraft();
    if (!ed.deleteRow(f.row)) return;
    changedGrid();
    if (ed.rows.length === 0) {
      setAnchor(null);
      setFocus(null);
    } else {
      const row = Math.min(f.row, ed.rows.length - 1);
      setAnchor({ row, col: f.col });
      setFocus({ row, col: f.col });
    }
    toGrid();
  };
  const addColumn = () => {
    if (!ed || !untrack(canEdit)) return;
    commitDraft();
    const col = ed.addColumn();
    changedGrid();
    flush();
    if (scroller) scroller.scrollLeft = scroller.scrollWidth;
    setScrollLeft(scroller?.scrollLeft ?? 0);
    flush();
    openDraft({ row: -1, col, head: true });
  };
  const renameColumn = () => {
    const f = untrack(focus);
    if (!f) return;
    openDraft({ row: -1, col: f.col, head: true });
  };

  // Where a save left the person (the mount it opened): the same cell, sort, filter and scroll.
  if (resume) {
    setSort(resume.sort);
    setQuery(resume.query);
    setDraft(resume.query);
    setAnchor(resume.focus);
    setFocus(resume.focus);
  }
  let resumed = !resume;
  const placeOnResume = (el: HTMLDivElement) => {
    if (resumed || !resume) return;
    resumed = true;
    queueMicrotask(() => {
      el.scrollTop = resume.top;
      el.scrollLeft = resume.left;
      setScrollTop(el.scrollTop);
      setScrollLeft(el.scrollLeft);
      if (resume.focused) el.focus({ preventScroll: true });
    });
  };

  // ------------------------------------------------------------------------------------------------ picking

  const pick = (row: number, col: number, shift: boolean) => {
    if (draftAt && !(draftAt.row === row && draftAt.col === col && !draftAt.head)) commitDraft();
    const a = anchor();
    const sameRowOnly = !inFileOrder();
    const next: Cell = { row, col };
    if (shift && a && (!sameRowOnly || a.row === row)) {
      setFocus(next);
      return emitIfValid(selectorFor(a, next), props.onSelectAnchor);
    }
    setAnchor(next);
    setFocus(next);
    emitIfValid(selectorFor(next, next), props.onSelectAnchor);
  };

  const inSel = (row: number, col: number): boolean => {
    const a = anchor();
    const f = focus() ?? a;
    if (!a || !f) return false;
    return row >= Math.min(a.row, f.row) && row <= Math.max(a.row, f.row) && col >= Math.min(a.col, f.col) && col <= Math.max(a.col, f.col);
  };

  /** Notes over the grid: each cell range (CSV/TSV) or record row (JSON), with its number. */
  const marks = createMemo(() => {
    const t = table();
    if (!t) return [];
    const off = t.table.header ? 1 : 0;
    const out: { id: string; n: number; r0: number; r1: number; c0: number; c1: number; resolved: boolean }[] = [];
    props.notes.forEach((note, i) => {
      const n = note.number ?? i + 1;
      const s = note.selector;
      if (s.kind === "cells" && !isRecords()) {
        const b = a1Bounds(s.range);
        if (b) out.push({ id: note.id, n, r0: b.r0 - off, r1: b.r1 - off, c0: b.c0, c1: b.c1, resolved: note.status === "resolved" });
      } else if (s.kind === "record" && isRecords()) {
        const row = t.table.rows.findIndex((_, r) => keyOf(t, r) === s.primary_key);
        if (row >= 0) {
          const c = s.column ? t.table.columns.indexOf(s.column) : -1;
          out.push({ id: note.id, n, r0: row, r1: row, c0: c >= 0 ? c : 0, c1: c >= 0 ? c : t.table.columns.length - 1, resolved: note.status === "resolved" });
        }
      }
    });
    return out;
  });
  /** Compare's stepper on the main side (R8): the change's cells (CSV/TSV) or record row (JSON), marked in the grid. */
  // Equal by value: a re-read handing the same change never scrolls back to it (P2-3).
  const changeMark = createMemo(() => {
    const t = table();
    const s = compareTarget(props);
    if (!t || !s) return null;
    if (s.kind === "cells" && !isRecords()) {
      const off = t.table.header ? 1 : 0;
      const b = a1Bounds(s.range);
      return b ? { r0: b.r0 - off, r1: b.r1 - off, c0: b.c0, c1: b.c1 } : null;
    }
    if (s.kind === "record" && isRecords()) {
      const row = t.table.rows.findIndex((_, r) => keyOf(t, r) === s.primary_key);
      if (row < 0) return null;
      const c = s.column ? t.table.columns.indexOf(s.column) : -1;
      return { r0: row, r1: row, c0: c >= 0 ? c : 0, c1: c >= 0 ? c : t.table.columns.length - 1 };
    }
    return null;
  }, { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  const changedAt = (row: number, col: number) => {
    const m = changeMark();
    return !!m && row >= m.r0 && row <= m.r1 && col >= m.c0 && col <= m.c1;
  };
  createEffect(changeMark, (m) => {
    if (!m || !scroller) return;
    const v = order().indexOf(Math.max(0, m.r0));
    if (v >= 0) scroller.scrollTop = Math.max(0, v * ROW_H - ROW_H * 2);
  });
  /** The note over a cell, and whether its number is shown there (its first cell): looked up once per cell. */
  const noteAt = (row: number, col: number) => {
    const m = marks().find((x) => row >= x.r0 && row <= x.r1 && col >= x.c0 && col <= x.c1);
    return m ? { m, badge: m.r0 === row && m.c0 === col } : null;
  };

  // A note chosen elsewhere: its first row scrolled into view.
  createEffect(
    () => props.selectedNoteId,
    (id) => {
      const m = id ? marks().find((x) => x.id === id) : undefined;
      if (!m || !scroller) return;
      const v = order().indexOf(Math.max(0, m.r0));
      if (v >= 0) scroller.scrollTop = Math.max(0, v * ROW_H - ROW_H * 2);
    },
  );

  /** The chosen cell's address as two tokens, the bar's `D3  Orders` (a record's key for JSON); null with none chosen. */
  const address = (): { at: string; name: string } | null => {
    const t = table();
    const d = editing();
    const f = d?.head ? null : (d ? { row: d.row, col: d.col } : focus());
    if (!t) return null;
    if (d?.head) return { at: columnName(d.col), name: "Header" };
    if (!f) return null;
    const name = t.table.columns[f.col] ?? "";
    if (isRecords()) return { at: keyOf(t, f.row), name };
    return { at: `${columnName(f.col)}${f.row + (t.table.header ? 2 : 1)}`, name };
  };
  /** The address in words, for a label: `D3 Orders`. */
  const addressText = (): string => {
    const a = address();
    return a ? [a.at, a.name].filter(Boolean).join(" ") : "";
  };
  /** What the bar holds: the draft while one is open, else the chosen cell's whole value. */
  const barValue = () => {
    const t = table();
    if (editing()) return cellDraft();
    const f = focus();
    return t && f ? cellAt(t.table.rows[f.row], f.col) : "";
  };

  const copyCell = () => {
    const t = table();
    const f = focus();
    if (t && f) void copy(cellAt(t.table.rows[f.row], f.col));
  };
  const copyRow = () => {
    const t = table();
    const f = focus();
    if (t && f) void copy(rowText(t.table.rows[f.row] ?? [], t.table.columns.length));
  };
  /** The view row `nv` and column `nc` scrolled into view (past the sticky header and row numbers). */
  const reveal = (nv: number, nc: number) => {
    if (!scroller) return;
    const top = nv * ROW_H;
    if (top < scroller.scrollTop) scroller.scrollTop = top;
    else if (top + ROW_H * 2 > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top + ROW_H * 2 - scroller.clientHeight;
    const left = untrack(edges)[nc] ?? 0;
    const right = left + (untrack(widths)[nc] ?? 0);
    if (left < scroller.scrollLeft) scroller.scrollLeft = left;
    else if (right + NUM_W > scroller.scrollLeft + scroller.clientWidth) scroller.scrollLeft = right + NUM_W - scroller.clientWidth;
  };
  const onKey = (e: KeyboardEvent) => {
    // A draft's field: its keys are its own. On a button (a column's sort, a note's number) Return and Space press it,
    // and only the arrows move the cell.
    const el = e.target as HTMLElement | null;
    if (el && el !== e.currentTarget && isControl(el) && el.tagName !== "BUTTON") return;
    const onButton = el?.tagName === "BUTTON";
    const mod = e.metaKey || e.ctrlKey;
    if (mod && e.key === "c") {
      copyCell();
      e.preventDefault();
      return;
    }
    const f = focus();
    const t = table();
    if (untrack(canEdit) && !onButton) {
      const k = e.key.toLowerCase();
      if ((mod && !e.altKey && k === "z") || (e.ctrlKey && !e.metaKey && !e.altKey && k === "y")) {
        e.preventDefault();
        history(k === "y" || e.shiftKey);
        return;
      }
      if (f && !e.isComposing && e.keyCode !== 229) {
        if (e.key === "Enter" || e.key === "F2") {
          e.preventDefault();
          openDraft({ row: f.row, col: f.col, head: false });
          return;
        }
        if ((e.key === "Backspace" || e.key === "Delete") && !mod && !e.altKey) {
          e.preventDefault();
          if (ed?.setCell(f.row, f.col, "")) changedGrid();
          return;
        }
        // Typing on a chosen cell replaces what it holds, as a spreadsheet does.
        if (e.key.length === 1 && !mod && !e.altKey) {
          e.preventDefault();
          openDraft({ row: f.row, col: f.col, head: false }, e.key);
          return;
        }
      }
    }
    if (!f || !t) return;
    const v = order().indexOf(f.row);
    let nv = v;
    let nc = f.col;
    if (e.key === "ArrowDown") nv = Math.min(order().length - 1, v + 1);
    else if (e.key === "ArrowUp") nv = Math.max(0, v - 1);
    else if (e.key === "ArrowRight") nc = Math.min(t.table.columns.length - 1, f.col + 1);
    else if (e.key === "ArrowLeft") nc = Math.max(0, f.col - 1);
    else return;
    e.preventDefault();
    const row = order()[nv];
    if (row === undefined) return;
    pick(row, nc, e.shiftKey);
    reveal(nv, nc);
  };

  const sortBy = (col: number) => setSort((s) => (s?.col !== col ? { col, dir: "asc" } : s.dir === "asc" ? { col, dir: "desc" } : null));
  /** The sort before a header's first click: a double-click (a rename) puts it back. */
  let sortBeforeClick: Sort = null;

  return (
    <div class="dla dla-data" data-placement={props.placement} data-editing={canEdit() ? "" : undefined}>
      <Show
        when={table()}
        fallback={
          <Show when={data().s !== "wait"} fallback={<Streaming name={props.deliverable.name} progress={progress()} onCancel={cancel} opening="Reading the data" inline={props.placement === "inline"} />}>
            <Show
              when={data().s !== "tile"}
              fallback={
                <FileTile
                  kind={ext().toUpperCase() || "Data"}
                  size={(data() as { size?: number | null }).size ?? props.revision?.byte_size ?? null}
                  inline={props.placement === "inline"}
                  action={(data() as { load?: boolean }).load ? { label: "Load data", run: reread } : undefined}
                />
              }
            >
            <Show
              when={data().s === "binary"}
              fallback={
                <Notice
                  title={dropped() ? DROPPED.title : "This data can’t be read"}
                  detail={dropped() ? DROPPED.detail : (data() as { why?: string }).why}
                  {...(dropped() && props.placement !== "inline" ? { action: { label: "Try again", run: reread } } : {})}
                >
                  <Show when={!dropped() && props.placement !== "inline"}>
                    <NoticeDownload />
                  </Show>
                </Notice>
              }
            >
              <Notice
                title={(data() as { format: string }).format === "sqlite" ? "SQLite database" : (data() as { format: string }).format === "parquet" ? "Parquet file" : "Binary data"}
                detail={["Binary data isn’t read here", props.revision?.byte_size ? sizeWords(props.revision.byte_size) : ""].filter(Boolean).join(" · ")}
              >
                <Show when={props.placement !== "inline"}>
                  <NoticeDownload />
                </Show>
              </Notice>
            </Show>
            </Show>
          </Show>
        }
      >
        {(t) => (
          <>
            <Show when={(canEditHere() || edDirty()) && !edit.conflict()}>
              <ChromeTools label="Edit">
                <SaveTools canUndo={canUndo()} canRedo={canRedo()} onUndo={() => history(false)} onRedo={() => history(true)} />
              </ChromeTools>
            </Show>
            <div class="dla-tools" role="toolbar" aria-label="Data tools">
              <label class="dla-filter dla-field">
                <span class="dla-vh">Filter rows</span>
                <Glyph i="i-filter" />
                <input type="search" autocorrect="off" spellcheck="false" placeholder="Filter" value={draft()} onInput={(e) => typed((e.currentTarget as HTMLInputElement).value)} />
                <FieldClear />
              </label>
              {/* What the table holds, each fact a token of its own: rows (of how many, filtered), columns, and whether only its first rows were read. */}
              <span class="dla-readout dla-facts" aria-live="polite">
                <span>{rowsWord(order().length, t().table.rows.length, t().table.truncated)}</span>
                <span>{columnsWord(t().table.columns.length)}</span>
                <Show when={partOf()}>
                  {(n) => (
                    <span>
                      <bdi dir="ltr">{sizeWords(n())}</bdi>
                    </span>
                  )}
                </Show>
              </span>
              <Show when={viewOnly() !== null}>
                <span class="dla-badge">
                  <b>View only</b>
                  <Show when={viewOnly()}>
                    {(why) => (
                      <>
                        {" "}
                        <span>{why()}</span>
                      </>
                    )}
                  </Show>
                </span>
              </Show>
              <span class="dla-tools-end">
                <ToolGroup label="Copy">
                  <Tool icon="i-copy" label="Copy cell" disabled={!focus()} onClick={copyCell} />
                  <Tool icon="i-row-copy" label="Copy row" disabled={!focus()} onClick={copyRow} />
                </ToolGroup>
                {/* Only its first rows are here: the rest is a press away, where the surface's bar has no Download of its own. */}
                <Show when={partOf() !== null && host?.download && !host.downloadInBar?.()}>
                  <ToolSep />
                  <Tool icon="i-dl" label="Download full file" onClick={() => void host?.download?.()} />
                </Show>
                <Show when={canEdit()}>
                  <ToolSep />
                  <ToolGroup label="Rows and columns">
                    <Tool icon="i-row-add" label="Add row" onClick={addRow} />
                    <Tool icon="i-row-del" label="Delete row" disabled={!focus()} onClick={deleteRow} />
                    <Tool icon="i-col-add" label="Add column" onClick={addColumn} />
                    <Tool icon="i-col-name" label="Rename column" disabled={!focus()} onClick={renameColumn} />
                  </ToolGroup>
                </Show>
              </span>
            </div>
            <EditNotices edit={edit} />
            <Show when={t().errors > 0}>
              <p class="dla-hint">{t().errors === 1 ? "1 line isn’t JSON and shows as an error row" : `${t().errors} lines aren’t JSON and show as error rows`}</p>
            </Show>
            <div class="dla-cellbar">
              <span class="dla-cellbar-at" data-empty={address() ? undefined : ""}>
                <Show when={address()} fallback="—">
                  {(a) => (
                    <>
                      <b>{a().at}</b>
                      <Show when={a().name}>
                        {" "}
                        <span>{a().name}</span>
                      </Show>
                    </>
                  )}
                </Show>
              </span>
              <textarea
                ref={(el) => (bar = el)}
                class="dla-cellbar-in"
                rows={1}
                aria-label="Cell contents"
                placeholder={focus() ? "" : "Select a cell"}
                autocorrect="off"
                spellcheck="false"
                autocapitalize="off"
                autocomplete="off"
                // A cell's draft open as a save is refused goes on being typed (as in the cell's own field), never cut.
                readonly={(!canEdit() && !editing()) || !focus() || !!editing()?.head}
                value={barValue()}
                onFocus={() => {
                  const f = untrack(focus);
                  if (f && untrack(canEdit) && !draftAt) openDraft({ row: f.row, col: f.col, head: false }, undefined, "none");
                }}
                onInput={(e) => typeDraft((e.currentTarget as HTMLTextAreaElement).value)}
                onKeyDown={(e) => draftKeys(e, "bar")}
                onBlur={draftBlur}
              />
            </div>
            <div
              class="dla-grid"
              ref={(el) => {
                scroller = el;
                ro?.observe(el);
                placeOnResume(el);
              }}
              tabindex="0"
              role="grid"
              aria-label={props.deliverable.name}
              aria-rowcount={order().length + 1}
              aria-colcount={t().table.columns.length + 1}
              aria-readonly={canEdit() ? "false" : "true"}
              data-scrolled-x={scrollLeft() > 0 ? "" : undefined}
              onScroll={(e) => {
                const el = e.currentTarget as HTMLElement;
                setScrollTop(el.scrollTop);
                setScrollLeft(el.scrollLeft);
              }}
              onKeyDown={onKey}
            >
              <div class="dla-grid-head" role="row" style={{ width: `${totalW()}px` }}>
                <span class="dla-grid-num" role="columnheader">
                  #
                </span>
                <For each={shownCols()}>
                  {(c) => (
                    <Show
                      when={isHeadDraft(c)}
                      fallback={
                        <button
                          type="button"
                          role="columnheader"
                          class="dla-grid-h"
                          style={colStyle(c)}
                          aria-colindex={c + 2}
                          aria-sort={sort()?.col === c ? (sort()!.dir === "asc" ? "ascending" : "descending") : "none"}
                          data-num={numeric()[c] ? "" : undefined}
                          title={canEdit() ? `Sort by ${t().table.columns[c] ?? ""}. Double-click to rename.` : `Sort by ${t().table.columns[c] ?? ""}`}
                          onClick={(e) => {
                            if (e.detail > 1) return;
                            sortBeforeClick = untrack(sort);
                            sortBy(c);
                          }}
                          onDblClick={() => {
                            if (!untrack(canEdit)) return;
                            setSort(sortBeforeClick);
                            openDraft({ row: -1, col: c, head: true });
                          }}
                        >
                          <span class="dla-grid-hn">{t().table.columns[c] ?? ""}</span>
                          <Show when={sort()?.col === c}>
                            <Glyph i={sort()!.dir === "asc" ? "i-up" : "i-arrow-d"} class="ic dla-grid-sort" />
                          </Show>
                        </button>
                      }
                    >
                      <span class="dla-grid-h dla-grid-h-edit" role="columnheader" style={colStyle(c)} aria-colindex={c + 2} data-num={numeric()[c] ? "" : undefined}>
                        <textarea
                          ref={(el) => (headInput = el)}
                          class="dla-grid-in"
                          rows={1}
                          wrap="off"
                          aria-label={`Name of column ${columnName(c)}`}
                          autocorrect="off"
                          spellcheck="false"
                          autocomplete="off"
                          value={cellDraft()}
                          onInput={(e) => typeDraft((e.currentTarget as HTMLTextAreaElement).value)}
                          onKeyDown={(e) => draftKeys(e, "cell")}
                          onBlur={draftBlur}
                        />
                      </span>
                    </Show>
                  )}
                </For>
              </div>
              <div class="dla-grid-body" style={{ height: `${win().height}px`, width: `${totalW()}px` }}>
                <div class="dla-grid-win" style={{ transform: `translateY(${win().offset}px)` }}>
                  <For each={shown()}>
                    {(v) => {
                      // The file's row at this view position (it changes with sort and filter, the element stays).
                      const r = () => order()[v] ?? 0;
                      return (
                        <div class="dla-grid-row" role="row" aria-rowindex={v + 2} style={{ height: `${ROW_H}px`, width: `${totalW()}px` }}>
                          <span class="dla-grid-num" role="rowheader">
                            {r() + 1}
                          </span>
                          <For each={shownCols()}>
                            {(c) => {
                              const cell = () => cellAt(t().table.rows[r()], c);
                              const note = createMemo(() => noteAt(r(), c));
                              return (
                                <span
                                  role="gridcell"
                                  class="dla-grid-c"
                                  style={colStyle(c)}
                                  aria-colindex={c + 2}
                                  data-num={numeric()[c] ? "" : undefined}
                                  data-sel={inSel(r(), c) ? "" : undefined}
                                  data-editing={isDraft(r(), c) ? "" : undefined}
                                  data-note={note() ? (note()!.m.resolved ? "resolved" : "open") : undefined}
                                  data-chosen={note() && note()!.m.id === props.selectedNoteId ? "" : undefined}
                                  data-dlv-mark={changedAt(r(), c) ? "" : undefined}
                                  title={cell().length > 40 ? cell().slice(0, 400) : undefined}
                                  onClick={(e) => {
                                    // A tap on the chosen cell under a finger opens it to type, within the tap.
                                    const f = untrack(focus);
                                    const a = untrack(anchor);
                                    const chosen = !!f && !!a && f.row === r() && f.col === c && a.row === f.row && a.col === f.col;
                                    if (chosen && !e.shiftKey && untrack(canEdit) && coarse() && !draftAt) return openDraft({ row: r(), col: c, head: false });
                                    pick(r(), c, e.shiftKey);
                                  }}
                                  onDblClick={() => untrack(canEdit) && openDraft({ row: r(), col: c, head: false })}
                                >
                                  <Show when={isDraft(r(), c)} fallback={cell()}>
                                    <textarea
                                      ref={(el) => (cellInput = el)}
                                      class="dla-grid-in"
                                      rows={1}
                                      wrap="off"
                                      aria-label={`Edit ${addressText()}`}
                                      autocorrect="off"
                                      spellcheck="false"
                                      autocomplete="off"
                                      value={cellDraft()}
                                      onInput={(e) => typeDraft((e.currentTarget as HTMLTextAreaElement).value)}
                                      onKeyDown={(e) => draftKeys(e, "cell")}
                                      onBlur={draftBlur}
                                      onClick={(e) => e.stopPropagation()}
                                      onDblClick={(e) => e.stopPropagation()}
                                    />
                                  </Show>
                                  <Show when={note()?.badge && note()!.m}>
                                    {(m) => (
                                      <button
                                        type="button"
                                        class="dla-cell-note"
                                        aria-label={`Note ${m().n}`}
                                        onClick={(e) => {
                                          e.stopPropagation();
                                          props.onNoteSelect(m().id);
                                        }}
                                      >
                                        {m().n}
                                      </button>
                                    )}
                                  </Show>
                                </span>
                              );
                            }}
                          </For>
                        </div>
                      );
                    }}
                  </For>
                </div>
              </div>
            </div>
          </>
        )}
      </Show>
    </div>
  );
}

export const dataGridAdapter: DeliverableAdapter = {
  id: "builtin.data",
  kind: "data",
  canHandle: handles("data"),
  capabilities: (mime, ext) => capabilitiesFor("data", mime, ext),
  Component: DataGrid,
};
