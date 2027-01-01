// The spreadsheet editor's logic apart from its view: what a selection is, what the row and column actions stage, the
// number formats offered, the find words, and which keys start typing into a cell.

import { colName } from "./engineClient";
import { colOps, rowOps } from "./officeOps";
import type { CellBorderStyle, CellStyle, OfficePatch } from "./officeTypes";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

export type Sel = { r0: number; c0: number; r1: number; c1: number };

/** A selection with its corners in order (top-left first). */
export function ordered(s: Sel): Sel {
  return { r0: Math.min(s.r0, s.r1), c0: Math.min(s.c0, s.c1), r1: Math.max(s.r0, s.r1), c1: Math.max(s.c0, s.c1) };
}

/** The number formats offered: what each shows, and its format code. */
export const NUMBER_FORMATS: readonly { code: string; label: string }[] = [
  { code: "General", get label() { return t("deliverables.ed.general"); } },
  { code: "0", get label() { return t("deliverables.ed.wholeNumber"); } },
  { code: "0.00", get label() { return t("deliverables.ed.twoDecimals"); } },
  { code: "#,##0", get label() { return t("deliverables.ed.thousands"); } },
  { code: "0%", get label() { return t("deliverables.ed.percent"); } },
  { code: "yyyy-mm-dd", get label() { return t("deliverables.ed.date"); } },
];

export type StructureAction = "row-above" | "row-below" | "row-delete" | "col-left" | "col-right" | "col-delete";

export const STRUCTURE_ACTIONS: readonly { id: StructureAction; label: string }[] = [
  { id: "row-above", get label() { return t("deliverables.ed.insertRowAbove"); } },
  { id: "row-below", get label() { return t("deliverables.ed.insertRowBelow"); } },
  { id: "row-delete", get label() { return t("deliverables.ed.deleteRows"); } },
  { id: "col-left", get label() { return t("deliverables.ed.insertColumnLeft"); } },
  { id: "col-right", get label() { return t("deliverables.ed.insertColumnRight"); } },
  { id: "col-delete", get label() { return t("deliverables.ed.deleteColumns"); } },
];

/** What a row or column action stages on a selection (0-based), and its undo step's words. */
export function structureOps(action: StructureAction, sheet: string, sel: Sel): { label: string; ops: OfficePatch[] } {
  const s = ordered(sel);
  const rows = s.r1 - s.r0 + 1;
  const cols = s.c1 - s.c0 + 1;
  switch (action) {
    case "row-above":
      return { label: "Insert row", ops: rowOps("insert", sheet, s.r0 + 1, 1) };
    case "row-below":
      return { label: "Insert row", ops: rowOps("insert", sheet, s.r1 + 2, 1) };
    case "row-delete":
      return { label: rows > 1 ? "Delete rows" : "Delete row", ops: rowOps("delete", sheet, s.r0 + 1, rows) };
    case "col-left":
      return { label: "Insert column", ops: colOps("insert", sheet, colName(s.c0), 1) };
    case "col-right":
      return { label: "Insert column", ops: colOps("insert", sheet, colName(s.c1 + 1), 1) };
    case "col-delete":
      return { label: cols > 1 ? "Delete columns" : "Delete column", ops: colOps("delete", sheet, colName(s.c0), cols) };
  }
}

/** The find line: "2 of 7", "No matches", or nothing before a search. */
export function findWords(at: number, total: number | null): string {
  if (total === null) return "";
  if (total === 0) return t("deliverables.find.noMatches");
  return t("deliverables.find.at", { at: String(at + 1), of: String(total) });
}

/** One match of Find across a workbook: its sheet (index and name) and cell. */
export interface SheetMatch {
  sheet: number;
  sheetName: string;
  r: number;
  c: number;
  /** What the cell shows, as the engine matched it (its formatted text: a date's, not its serial's); absent when not said. */
  text?: string;
}

/** The shown sheets in workbook order, beginning with the one in view (`from`) and round to those before it. */
export function workbookOrder<S extends { index: number }>(sheets: readonly S[], from: number): S[] {
  const at = sheets.findIndex((s) => s.index === from);
  return at <= 0 ? [...sheets] : [...sheets.slice(at), ...sheets.slice(0, at)];
}

/** The find line across a workbook: "2 of 7 · Sheet2" where there is more than one sheet, else as `findWords`. */
export function findWordsAcross(at: number, total: number | null, sheetName: string | null, sheetCount: number): string {
  const words = findWords(at, total);
  return total && sheetCount > 1 && sheetName ? `${words} · ${sheetName}` : words;
}

/** A key that starts typing into the cell in focus: one printable character, no Ctrl, Cmd or Alt. */
export function startsTyping(e: { key: string; ctrlKey?: boolean; metaKey?: boolean; altKey?: boolean }): boolean {
  return e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey;
}

/** The horizontal alignment an engine format shows, or null for the default. */
export function alignOf(css: Record<string, string | number> | undefined): "left" | "center" | "right" | null {
  const a = String(css?.textAlign ?? "").trim().toLowerCase();
  return a === "left" || a === "center" || a === "right" ? a : null;
}

/** A colour from an engine format as an `<input type=color>` value (`#rrggbb`), else `fallback`. */
export function colorInput(css: string | number | undefined, fallback: string): string {
  const s = String(css ?? "").trim();
  const hex = /^#([0-9a-f]{6})$/i.exec(s);
  if (hex) return `#${hex[1]!.toLowerCase()}`;
  const short = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(s);
  if (short) return `#${short[1]}${short[1]}${short[2]}${short[2]}${short[3]}${short[3]}`.toLowerCase();
  const rgb = /^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})/i.exec(s);
  if (rgb) return `#${[rgb[1], rgb[2], rgb[3]].map((n) => Math.min(255, Number(n)).toString(16).padStart(2, "0")).join("")}`;
  return fallback;
}

/** Where an inline cell edit commits, and what. */
export interface CellCommit {
  r: number;
  c: number;
  text: string;
}

/**
 * The cell being typed into and the text it held, in plain fields. Solid 2 hands back a signal's new value only after
 * the flush, so an Enter that commits and then moves (`pick`, which commits any open editor) would read the editor as
 * still open from a signal and stage the same entry twice (Review 1 `#18966` P2-4). Read from here, an open editor
 * closes exactly once; the view draws from signals mirrored after each change.
 */
export class CellDraft {
  /** The cell the text is of, by its sheet's name; null when no cell's text has been asked for. */
  at: { sheet: string; r: number; c: number } | null = null;
  /**
   * `held` was read from the engine (or written by a commit). False from a cell's pick until its read lands: `held` is
   * then a placeholder, never what the cell holds, and nothing may be compared with it or put back from it.
   */
  heldKnown = true;
  /** The cell whose inline editor is open. */
  open: { r: number; c: number } | null = null;
  /** What the selected cell holds (its formula with `=`, else its value): committing the same text stages nothing. */
  held = "";
  /** The formula bar's and the inline editor's text. */
  text = "";
  /**
   * What the cell held when its editor opened (#43660 Step 4b P2-C): the pause's own save may have written the words
   * typed since (`held` follows it), and Escape still puts back what the cell held before editing began.
   */
  opened = "";
  /**
   * The formula bar's own edit (`#48240` P2-1): the cell it types into, what that cell held before the first key, and
   * whether the pause's own save has written the bar's words into it since (`held` follows it). Escape in the bar then
   * puts back what the cell held before, never the pause's half-typed words. Null while no bar edit is going on.
   */
  bar: { r: number; c: number; opened: string; staged: boolean } | null = null;

  /** Words typed and not yet written. Before the cell is read, only a key says so: there is nothing to compare with. */
  get dirty(): boolean {
    return this.heldKnown ? this.text !== this.held : this.open !== null || this.bar !== null;
  }

  isAt(sheet: string, r: number, c: number): boolean {
    const a = this.at;
    return !!a && a.sheet === sheet && a.r === r && a.c === c;
  }

  /**
   * Another cell is the active one: the last one's text goes at once, and this one's is not known until it is read. The
   * same cell again keeps what is known of it, and an open editor is never taken from under its words. True when it moved.
   */
  move(sheet: string, r: number, c: number): boolean {
    if (this.open || this.isAt(sheet, r, c)) return false;
    this.leave();
    this.at = { sheet, r, c };
    this.heldKnown = false;
    return true;
  }

  /** No cell is active (another sheet): nothing of the last one stays. */
  leave(): void {
    this.at = null;
    this.open = null;
    this.bar = null;
    this.held = this.text = this.opened = "";
    this.heldKnown = true;
  }

  start(r: number, c: number, first?: string): void {
    this.bar = null;
    this.open = { r, c };
    this.opened = this.held;
    if (first !== undefined) this.text = first;
  }

  /** A key in the formula bar for cell (r, c): its edit begins here, with what the cell holds now (before any save). */
  barTyped(r: number, c: number): void {
    const b = this.bar;
    if (!b || b.r !== r || b.c !== c) this.bar = { r, c, opened: this.held, staged: false };
  }

  /** The pause saved the bar's words into cell (r, c): a later Escape writes back what it held before. */
  barStaged(r: number, c: number): void {
    const b = this.bar;
    if (b && b.r === r && b.c === c) b.staged = true;
  }

  /** The bar's edit is over (committed, another cell or sheet picked, an inline editor opened). */
  barDone(): void {
    this.bar = null;
  }

  /**
   * Escape in the formula bar: its text goes back to what the cell held before its edit began. When the pause had saved
   * newer words into the cell meanwhile, `restore` is that earlier text, for the editor to write back.
   */
  barCancel(): { r: number; c: number; restore: string } | null {
    const b = this.bar;
    this.bar = null;
    if (!b?.staged) {
      this.text = this.held;
      return null;
    }
    this.text = b.opened;
    return this.held !== b.opened ? { r: b.r, c: b.c, restore: b.opened } : null;
  }

  /** The commit the open editor makes, once; null when none is open (a second Enter, a blur after it closed). */
  close(): CellCommit | null {
    const at = this.open;
    if (!at) return null;
    this.open = null;
    return { r: at.r, c: at.c, text: this.text };
  }

  /**
   * Closes the editor and puts back what the cell held when editing began. When the pause's own save had written newer
   * words meanwhile, `restore` is that earlier text, for the editor to write back.
   */
  cancel(): { r: number; c: number; restore?: string } | null {
    const at = this.open;
    this.open = null;
    this.text = this.opened;
    if (at && this.held !== this.opened) return { ...at, restore: this.opened };
    return at;
  }

  /**
   * The cell's text as read from the engine (for a newly picked cell, or after an edit). Read for another cell (or none
   * named), the formula bar's edit is over; the same cell read again keeps it (after the pause's own save, with what
   * the cell held before that save). Words typed before the read landed stay: only what the cell held, and what Escape
   * puts back, are filled in under them.
   */
  loaded(text: string, at?: { r: number; c: number }): void {
    const o = this.open;
    if (o) {
      if (this.heldKnown || o.r !== at?.r || o.c !== at.c) return;
      this.held = this.opened = text;
      this.heldKnown = true;
      return;
    }
    const b = this.bar;
    if (!at || b?.r !== at.r || b.c !== at.c) this.bar = null;
    // Kept, and the pause has saved nothing yet: what the cell holds as read now is what Escape puts back. A key in the
    // bar while this read was on its way (just after a pick) took the cell's text from before it (`#52765` m3).
    else if (b && !b.staged) b.opened = text;
    const typed = this.bar !== null && this.dirty;
    if (!typed || !this.bar?.staged) this.held = text;
    if (!typed) this.text = text;
    this.heldKnown = true;
  }

  /**
   * The cell read again under words typed in the formula bar and not written: they stay, and a later Escape puts back
   * what the cell holds now. Words a refusal left there are the bar's again. Once the pause has saved the bar's words,
   * Escape goes back to what the cell held before that save, so nothing changes.
   */
  reread(text: string, r: number, c: number): void {
    if (this.bar?.staged) return;
    this.barTyped(r, c);
    this.bar!.opened = this.held = text;
  }

  /**
   * Whether writing `text` changes the cell; when it does, it is now what the cell holds. Before the cell is read, any
   * text may change it: matching the placeholder says nothing.
   */
  take(text: string): boolean {
    if (this.heldKnown && text === this.held) return false;
    this.held = text;
    this.heldKnown = true;
    return true;
  }

  /**
   * A write made before the cell was read was refused: what the cell holds is not known after all. Words still shown for
   * it stay, as the bar's, to be tried again.
   */
  untake(r: number, c: number): void {
    if (!this.open && this.text !== this.held) this.barTyped(r, c);
    this.heldKnown = false;
  }
}

// ------------------------------------------------------------------------------------------------- the status bar

const STAT_WHOLE = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2, useGrouping: true });
const STAT_SMALL = new Intl.NumberFormat("en-US", { maximumFractionDigits: 4, useGrouping: true });

/**
 * A figure as the status bar shows it, short enough for a phone's foot: two decimals from 100 on, four under it, no
 * float tails (`0.1 + 0.2` is 0.3), and very large or very small numbers as `1.23E+21`.
 */
export function statNumber(n: number): string {
  if (!Number.isFinite(n)) return "";
  const a = Math.abs(n);
  if (a >= 1e12 || (a > 0 && a < 1e-4)) return n.toExponential(2).replace("e", "E");
  return (a >= 100 ? STAT_WHOLE : STAT_SMALL).format(n);
}

/** The figures of several runs of rows as one (null when none came back); `cut`: some runs were not asked. */
export function sumStats(parts: readonly ({ count: number; sum: number; numericCount: number; partial?: boolean } | null)[], cut = false): { count: number; sum: number; numericCount: number; partial: boolean } | null {
  const got = parts.filter((p): p is NonNullable<typeof p> => !!p);
  if (got.length === 0) return null;
  type Sum = { count: number; sum: number; numericCount: number; partial: boolean };
  return got.reduce<Sum>((a, p) => ({ count: a.count + p.count, sum: a.sum + p.sum, numericCount: a.numericCount + p.numericCount, partial: a.partial || p.partial === true }), { count: 0, sum: 0, numericCount: 0, partial: cut || got.length < parts.length });
}

/**
 * The foot's figures as the strip draws them: each a name and its value in a column of its own (`Sum` `12`, `Avg`
 * `4`, `Count` `3`), `Partial` last with no value when only the range's first rows were read. `statsWords` says the
 * same in one line, for a screen reader and a tip.
 */
export function statsParts(s: { count: number; sum: number; numericCount: number; partial?: boolean }): { name: string; value: string }[] {
  const parts = s.numericCount <= 0 ? [] : [{ name: t("deliverables.ed.sum"), value: statNumber(s.sum) }, { name: t("deliverables.ed.avg"), value: statNumber(s.sum / s.numericCount) }];
  parts.push({ name: t("deliverables.ed.count"), value: String(s.count) });
  if (s.partial) parts.push({ name: t("deliverables.ed.partial"), value: "" });
  return parts;
}

/** The foot's figures for a range: `Sum 12 · Avg 4 · Count 3` (`· Partial` when only its first rows were read). */
export function statsWords(s: { count: number; sum: number; numericCount: number; partial?: boolean }): string {
  const words = s.numericCount <= 0 ? t("deliverables.ed.countOnly", { n: String(s.count) }) : t("deliverables.ed.figures", { sum: statNumber(s.sum), avg: statNumber(s.sum / s.numericCount), n: String(s.count) });
  return s.partial ? t("deliverables.ed.figuresPartial", { figures: words }) : words;
}

// ------------------------------------------------------------------------------------------------- the view filter

/** A column of the sheet's filter limited to some values (`""` stands for blank cells). */
export type ColumnFilter = { col: number; keep: ReadonlySet<string> };

/** The rows a view filter hides: rows under the filter's header row whose cell in a filtered column shows another value. */
export function hiddenRows(range: { r0: number; r1: number }, filters: readonly ColumnFilter[], shown: (r: number, c: number) => string): Set<number> {
  const out = new Set<number>();
  if (filters.length === 0) return out;
  for (let r = range.r0 + 1; r <= range.r1; r++) {
    if (filters.some((f) => !f.keep.has(shown(r, f.col)))) out.add(r);
  }
  return out;
}

/** The runs of rows from `r0` to `r1` that `skip` lets through, as `[first, last]` pairs. */
export function visibleRuns(r0: number, r1: number, skip: (r: number) => boolean): [number, number][] {
  const out: [number, number][] = [];
  let start = -1;
  for (let r = r0; r <= r1 + 1; r++) {
    const ok = r <= r1 && !skip(r);
    if (ok && start < 0) start = r;
    if (!ok && start >= 0) {
      out.push([start, r - 1]);
      start = -1;
    }
  }
  return out;
}

/** The foot's filter status: `Filtered · 4 / 12 rows`. */
export function filterWords(shownRows: number, totalRows: number): string {
  return t("deliverables.ed.filteredRows", { shown: String(shownRows), all: String(totalRows) });
}

/** The filter list's label for a value (blank cells are `(Blanks)`). */
export function filterLabel(value: string): string {
  return value === "" ? t("deliverables.ed.blanks") : value;
}

/** Filter lists longer than this get a search box. */
export const FILTER_SEARCH_FROM = 12;

/** The values a filter list shows for a search (case and accents aside). */
export function filterMatches(values: readonly string[], query: string): string[] {
  const fold = (s: string) => s.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();
  const q = fold(query.trim());
  return q ? values.filter((v) => fold(filterLabel(v)).includes(q)) : [...values];
}

// ------------------------------------------------------------------------------------------------- filling

/** Most cells one fill writes (each is an operation; a save takes `SESSION_MOST_OPS`). */
export const MAX_FILL_CELLS = 1000;

const FILL_NUMBER = /^[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?$/;

const colNumber = (letters: string) => [...letters.toUpperCase()].reduce((n, ch) => n * 26 + (ch.charCodeAt(0) - 64), 0);
const letters = (col: number) => colName(col - 1);

/**
 * A formula moved by `dr` rows and `dc` columns, as a fill copies it: relative references move, `$` ones stay, text in
 * quotes, sheet names and function names are left alone. A reference moved off the sheet becomes `#REF!`.
 */
export function shiftFormula(formula: string, dr: number, dc: number): string {
  if (dr === 0 && dc === 0) return formula;
  let out = "";
  let i = 0;
  const ref = /^(\$?)([A-Za-z]{1,3})(\$?)(\d{1,7})/;
  while (i < formula.length) {
    const ch = formula[i]!;
    if (ch === "[") {
      // A structured reference (`Sales[@Q1]`, `Sales[[#Headers],[Q1]]`): copied whole, never moved.
      let depth = 0;
      let j = i;
      for (; j < formula.length; j++) {
        if (formula[j] === "[") depth++;
        else if (formula[j] === "]" && --depth === 0) break;
      }
      out += formula.slice(i, j + 1);
      i = j + 1;
      continue;
    }
    if (ch === '"' || ch === "'") {
      // A string, or a quoted sheet name: copied whole (a doubled quote is one quote inside).
      let j = i + 1;
      while (j < formula.length) {
        if (formula[j] === ch) {
          if (formula[j + 1] === ch) j += 2;
          else break;
        } else j++;
      }
      out += formula.slice(i, j + 1);
      i = j + 1;
      continue;
    }
    const before = i > 0 ? formula[i - 1]! : "";
    const m = /[A-Za-z0-9_.]/.test(before) ? null : ref.exec(formula.slice(i));
    if (m) {
      const end = i + m[0].length;
      const next = formula[end] ?? "";
      // A function (`LOG10(`), a name, a longer word or a sheet (`FY2024!`): not a reference.
      if (!/[A-Za-z0-9_.(!\[]/.test(next)) {
        const [, absC, col, absR, row] = m as unknown as [string, string, string, string, string];
        const c = absC ? colNumber(col) : colNumber(col) + dc;
        const r = absR ? Number(row) : Number(row) + dr;
        out += c < 1 || r < 1 || c > 16_384 || r > 1_048_576 ? "#REF!" : `${absC}${letters(c)}${absR}${r}`;
        i = end;
        continue;
      }
    }
    // A word (a function, a name, a sheet before `!`) is copied whole so a reference is never found inside it.
    const word = /^[A-Za-z_][A-Za-z0-9_.]*/.exec(formula.slice(i));
    if (word && !/[A-Za-z0-9_.]/.test(before)) {
      out += word[0];
      i += word[0].length;
      continue;
    }
    out += ch;
    i++;
  }
  return out;
}

/**
 * A formula moved with a Cut → Paste (Review 1 P1-3): as Sheets and Excel move it, only references that point *into the
 * moved block* (`block`, 0-based) follow it by `dr` rows and `dc` columns, `$` ones included; every other reference stays
 * as typed. A range moves only when both its ends are in the block. References to another sheet never move.
 */
export function moveFormula(formula: string, block: Sel, dr: number, dc: number, sourceSheet?: string): string {
  if (dr === 0 && dc === 0 && !sourceSheet) return formula;
  // Moved onto another sheet (Review 2 P1-R1): a reference left behind names the sheet it was on, so it still reads
  // there (`=SUM(A1:A10)` → `=SUM(Sheet1!A1:A10)`); references into the moved block moved with it, and stay unqualified.
  const stay = sourceSheet ? `${sheetRef(sourceSheet)}!` : "";
  const b = ordered(block);
  const ref = /^(\$?)([A-Za-z]{1,3})(\$?)(\d{1,7})/;
  type Ref = { absC: string; col: number; absR: string; row: number; len: number };
  const readRef = (at: number): Ref | null => {
    const before = at > 0 ? formula[at - 1]! : "";
    if (/[A-Za-z0-9_.!]/.test(before)) return null;
    const m = ref.exec(formula.slice(at));
    if (!m) return null;
    const next = formula[at + m[0].length] ?? "";
    if (/[A-Za-z0-9_.(!\[]/.test(next)) return null;
    return { absC: m[1]!, col: colNumber(m[2]!) - 1, absR: m[3]!, row: Number(m[4]) - 1, len: m[0].length };
  };
  const inside = (x: Ref) => x.row >= b.r0 && x.row <= b.r1 && x.col >= b.c0 && x.col <= b.c1;
  const at = (x: Ref, move: boolean) => {
    const c = x.col + (move ? dc : 0);
    const r = x.row + (move ? dr : 0);
    return c < 0 || r < 0 || c >= 16_384 || r >= 1_048_576 ? "#REF!" : `${x.absC}${letters(c + 1)}${x.absR}${r + 1}`;
  };
  const write = (x: Ref, move: boolean) => (move ? at(x, true) : `${stay}${at(x, false)}`);
  let out = "";
  let i = 0;
  while (i < formula.length) {
    const ch = formula[i]!;
    if (ch === "[" || ch === '"' || ch === "'") {
      // Structured references, strings and quoted sheet names: copied whole, as `shiftFormula` copies them.
      let j = i;
      if (ch === "[") {
        let depth = 0;
        for (; j < formula.length; j++) {
          if (formula[j] === "[") depth++;
          else if (formula[j] === "]" && --depth === 0) break;
        }
      } else {
        j = i + 1;
        while (j < formula.length) {
          if (formula[j] === ch) {
            if (formula[j + 1] === ch) j += 2;
            else break;
          } else j++;
        }
      }
      out += formula.slice(i, j + 1);
      i = j + 1;
      continue;
    }
    // A whole column or row (`A:C`, `$B:$B`, `1:1`, `$2:$5`) moved onto another sheet stays on the one it read
    // (Review 3 P1-R1 residual): it is never inside the moved block, so it only ever gains the source sheet's name.
    if (stay) {
      const prev = i > 0 ? formula[i - 1]! : "";
      const line = /[A-Za-z0-9_.!$:]/.test(prev) ? null : LINE_RANGE.exec(formula.slice(i));
      if (line && !/[A-Za-z0-9_.(!:$\[]/.test(formula[i + line[0].length] ?? "")) {
        out += `${stay}${line[0]}`;
        i += line[0].length;
        continue;
      }
    }
    const a = readRef(i);
    if (a) {
      const colon = i + a.len;
      const b2 = formula[colon] === ":" ? readRef(colon + 1) : null;
      if (b2) {
        // A range moves whole or stays whole: one end in the block and one out stays where it was (on its sheet).
        const both = inside(a) && inside(b2);
        out += both ? `${at(a, true)}:${at(b2, true)}` : `${stay}${at(a, false)}:${at(b2, false)}`;
        i = colon + 1 + b2.len;
      } else {
        out += write(a, inside(a));
        i = colon;
      }
      continue;
    }
    const before = i > 0 ? formula[i - 1]! : "";
    const word = /^[A-Za-z_][A-Za-z0-9_.]*/.exec(formula.slice(i));
    if (word && !/[A-Za-z0-9_.]/.test(before)) {
      // A word (a function, a name, a sheet before `!`) is copied whole; a reference after a sheet's `!` is the other
      // sheet's, and is copied whole too.
      out += word[0];
      i += word[0].length;
      if (formula[i] === "!") {
        const m = QUALIFIED.exec(formula.slice(i));
        if (m) {
          out += m[0];
          i += m[0].length;
        }
      }
      continue;
    }
    if (ch === "!") {
      // After a quoted sheet name: its reference is the other sheet's.
      const m = QUALIFIED.exec(formula.slice(i));
      if (m) {
        out += m[0];
        i += m[0].length;
        continue;
      }
    }
    out += ch;
    i++;
  }
  return out;
}

/** A whole-column (`A:C`, `$B:$B`) or whole-row (`1:1`, `$2:$5`) range. */
const LINE_RANGE = /^(?:\$?[A-Za-z]{1,3}:\$?[A-Za-z]{1,3}|\$?\d{1,7}:\$?\d{1,7})/;
/** A reference already on a sheet (after its `!`): a cell, a range, a whole column or a whole row, copied whole. */
const QUALIFIED = /^!(?:\$?[A-Za-z]{1,3}\$?\d{1,7}(?::\$?[A-Za-z]{1,3}\$?\d{1,7})?|\$?[A-Za-z]{1,3}:\$?[A-Za-z]{1,3}|\$?\d{1,7}:\$?\d{1,7})/;

/** A sheet's name as a formula writes it before `!`: bare when it reads as a name, else quoted (`'Q4''s Plan'`). */
export function sheetRef(name: string): string {
  // A name a formula could read as a cell (`Q4`), an R1C1 reference (`R1C1`, `R`, `C`, `RC2`) or a boolean is quoted.
  const bare = /^[A-Za-z_][A-Za-z0-9_.]*$/.test(name) && !/^[A-Za-z]{1,3}\d{1,7}$/.test(name) && !/^(?:R\d*C?\d*|C\d*|TRUE|FALSE)$/i.test(name);
  return bare ? name : `'${name.replaceAll("'", "''")}'`;
}

/** What one cell of a fill's source holds: its formula with `=`, else its value as typed. */
export type FillSource = (r: number, c: number) => string;

/**
 * The cells a fill writes, from the source range to the target (which holds it, extended along one axis), as inputs:
 * a run of numbers extends as a series (`1, 2` gives `3, 4`), a formula moves its relative references, anything else
 * is copied over and over. Hidden rows (a view filter) are skipped, never overwritten.
 */
export function fillPlan(source: Sel, target: Sel, input: FillSource, hidden: ReadonlySet<number> = new Set(), opts: { increment?: boolean } = {}): { r: number; c: number; input: string }[] {
  const s = ordered(source);
  const t = ordered(target);
  const down = t.r1 > s.r1 || t.r0 < s.r0;
  const out: { r: number; c: number; input: string }[] = [];
  const lines = down ? s.c1 - s.c0 + 1 : s.r1 - s.r0 + 1;
  const len = down ? s.r1 - s.r0 + 1 : s.c1 - s.c0 + 1;
  for (let line = 0; line < lines; line++) {
    const at = (k: number) => (down ? { r: s.r0 + k, c: s.c0 + line } : { r: s.r0 + line, c: s.c0 + k });
    const values = Array.from({ length: len }, (_, k) => {
      const p = at(k);
      return input(p.r, p.c);
    });
    const numbers = values.every((v) => FILL_NUMBER.test(v.trim())) ? values.map((v) => Number(v.trim())) : null;
    // One number with Alt (Option) held counts up by one, as Sheets does; two or more go on in their own step.
    const step = numbers && numbers.length >= 2 ? (numbers[numbers.length - 1]! - numbers[0]!) / (numbers.length - 1) : numbers && opts.increment ? 1 : null;
    // Iter 3B: weekdays and months (Mon, Tue · January, February · as typed, in their case) go on as a series.
    const named = numbers ? null : namedSeries(values);
    const forward = down ? t.r1 > s.r1 : t.c1 > s.c1;
    const first = forward ? (down ? s.r1 + 1 : s.c1 + 1) : down ? t.r0 : t.c0;
    const last = forward ? (down ? t.r1 : t.c1) : down ? s.r0 - 1 : s.c0 - 1;
    for (let p = first; p <= last; p++) {
      const r = down ? p : s.r0 + line;
      const c = down ? s.c0 + line : p;
      if (hidden.has(r)) continue;
      // The position in the source this cell repeats, and how far it is from it.
      const offset = p - (down ? s.r0 : s.c0);
      const k = ((offset % len) + len) % len;
      const from = at(k);
      let text = values[k]!;
      if (numbers && step !== null) {
        const n = numbers[numbers.length - 1]! + step * (p - (down ? s.r1 : s.c1));
        text = String(Number(n.toPrecision(15)));
      } else if (named) {
        text = named.at(p - (down ? s.r1 : s.c1));
      } else if (text.startsWith("=") && text.length > 1) {
        text = `=${shiftFormula(text.slice(1), r - from.r, c - from.c)}`;
      }
      out.push({ r, c, input: text });
    }
  }
  return out;
}

/** The target of dragging the fill handle from `source` to cell (r, c): the source stretched along the longer pull. */
export function fillTarget(source: Sel, r: number, c: number): Sel | null {
  const s = ordered(source);
  const dr = r > s.r1 ? r - s.r1 : r < s.r0 ? r - s.r0 : 0;
  const dc = c > s.c1 ? c - s.c1 : c < s.c0 ? c - s.c0 : 0;
  if (dr === 0 && dc === 0) return null;
  if (Math.abs(dr) >= Math.abs(dc)) return dr > 0 ? { ...s, r1: r } : { ...s, r0: r };
  return dc > 0 ? { ...s, c1: c } : { ...s, c0: c };
}

/** Where a fill's source range is drawn on screen (CSS px, as `getBoundingClientRect` gives it). */
export type FillBox = { left: number; top: number; right: number; bottom: number };

/**
 * The target of dragging the fill handle from `source` (drawn at `box`) to the point (x, y), over cell (r, c): the axis
 * is the one the pointer has gone further past the source on, in pixels. Never in cells: rows are far shorter than
 * columns and the handle hangs below the corner, so a pull sideways that drifts a row down is still a pull sideways
 * (counting cells, it filled down). Null while the pointer is over the source, or the cell does not lie that way.
 */
export function fillTargetAt(source: Sel, r: number, c: number, box: FillBox, x: number, y: number): Sel | null {
  const s = ordered(source);
  const dx = x > box.right ? x - box.right : x < box.left ? box.left - x : 0;
  const dy = y > box.bottom ? y - box.bottom : y < box.top ? box.top - y : 0;
  if (dx > dy) return c > s.c1 ? { ...s, c1: c } : c < s.c0 ? { ...s, c0: c } : null;
  if (dy > 0) return r > s.r1 ? { ...s, r1: r } : r < s.r0 ? { ...s, r0: r } : null;
  return null;
}

const sameSel = (a: Sel, b: Sel) => a.r0 === b.r0 && a.c0 === b.c0 && a.r1 === b.r1 && a.c1 === b.c1;

/**
 * Shift+click (and Shift+Arrow): the selection from the anchor cell, kept, to (r, c), as Sheets and Excel stretch it.
 * The anchor stays its first corner, so the far corner may go any way round it; a merge the range meets is taken in
 * whole, the corners keeping their sides of the anchor.
 */
export function extendSel(anchor: { r: number; c: number }, r: number, c: number, merges: readonly Sel[]): Sel {
  const raw = { r0: anchor.r, c0: anchor.c, r1: r, c1: c };
  const g = growToMerges(raw, merges);
  if (sameSel(g, ordered(raw))) return raw;
  // On each axis the anchor's own edge comes first (so it stays the active cell), else the far corner's way decides.
  const down = g.r0 === anchor.r ? true : g.r1 === anchor.r ? false : r >= anchor.r;
  const right = g.c0 === anchor.c ? true : g.c1 === anchor.c ? false : c >= anchor.c;
  return { r0: down ? g.r0 : g.r1, c0: right ? g.c0 : g.c1, r1: down ? g.r1 : g.r0, c1: right ? g.c1 : g.c0 };
}

/** A Shift stretch: the cell it was made from, and the selection it made. */
export type Stretch = { anchor: { r: number; c: number }; made: Sel };

/**
 * The active cell of selection `s`: the anchor of the last Shift stretch while `s` is still what it made, else `s`'s
 * first corner. A merge taken in may reach past the anchor both ways (a header merged over B1:D1, Shift+Up from C2),
 * so the range's first corner is then another cell: the formula bar, Enter, F2, typing and the focus stay on the anchor.
 */
export function stretchActive(s: Sel, from: Stretch | null): { r: number; c: number } {
  return from && sameSel(from.made, s) ? from.anchor : { r: s.r0, c: s.c0 };
}

/**
 * Shift+Arrow: the selection's far corner moved a step (`dr`, `dc`) with the anchor kept, rows a view filter hides
 * stepped over, held inside the grid. A step that a merge swallows (the range grown back to where it was) goes on to
 * the next, so the corner never sticks; at the grid's edge the selection stays as it is.
 */
export function extendStep(anchor: { r: number; c: number }, s: Sel, dr: number, dc: number, merges: readonly Sel[], extent: { rows: number; cols: number }, hidden: (r: number) => boolean = () => false): Sel {
  let r = s.r1;
  let c = s.c1;
  for (let i = 0; i < extent.rows + extent.cols; i++) {
    let nr = Math.max(0, Math.min(extent.rows - 1, r + dr));
    while (dr !== 0 && hidden(nr) && nr + dr >= 0 && nr + dr <= extent.rows - 1) nr += dr;
    if (hidden(nr)) nr = r;
    const nc = Math.max(0, Math.min(extent.cols - 1, c + dc));
    if (nr === r && nc === c) return s;
    r = nr;
    c = nc;
    const next = extendSel(anchor, r, c, merges);
    if (!sameSel(next, s)) return next;
  }
  return s;
}

/**
 * Cmd/Ctrl+D (down) and Cmd/Ctrl+R (right): a selection's first row (column) filled over the rest; one row (column)
 * selected takes the one above (to the left). Null when there is nothing to fill from.
 */
export function keyFill(sel: Sel, way: "down" | "right"): { source: Sel; target: Sel } | null {
  const s = ordered(sel);
  if (way === "down") {
    if (s.r1 > s.r0) return { source: { ...s, r1: s.r0 }, target: s };
    return s.r0 > 0 ? { source: { ...s, r0: s.r0 - 1, r1: s.r0 - 1 }, target: { ...s, r0: s.r0 - 1 } } : null;
  }
  if (s.c1 > s.c0) return { source: { ...s, c1: s.c0 }, target: s };
  return s.c0 > 0 ? { source: { ...s, c0: s.c0 - 1, c1: s.c0 - 1 }, target: { ...s, c0: s.c0 - 1 } } : null;
}

// ------------------------------------------------------------------------ Sheets parity (Track 1B): the familiar chrome
//
// What the Google Sheets / Excel shaped chrome does, apart from its view: the number formats it offers, decimals stepped
// up and down, the quick functions (`∑`), the status bar's five figures, the clipboard as tab-separated text, sorting by
// a column, column and row sizes, the keyboard shortcuts and the menus as data (the menu bar, its phone trigger and the
// right-click menu are drawn from the same lists, so the three never drift apart).

/** Currency, as the toolbar's `$` sets it. */
export const CURRENCY_FORMAT = '"$"#,##0.00';
/** Percent, as the toolbar's `%` sets it. */
export const PERCENT_FORMAT = "0.00%";

/** The number formats the Format menu and the toolbar's `123` list offer, in Google Sheets' order, each with a sample. */
export const FORMAT_CHOICES: readonly { id: string; code: string; label: string; sample: string }[] = [
  { id: "auto", code: "General", get label() { return t("deliverables.ed.automatic"); }, sample: "" },
  { id: "text", code: "@", get label() { return t("deliverables.doc.plainText"); }, sample: "" },
  { id: "number", code: "#,##0.00", get label() { return t("deliverables.ed.number"); }, sample: "1,000.12" },
  { id: "percent", code: PERCENT_FORMAT, get label() { return t("deliverables.ed.percent"); }, sample: "10.12%" },
  { id: "currency", code: CURRENCY_FORMAT, get label() { return t("deliverables.ed.currency"); }, sample: "$1,000.12" },
  { id: "accounting", code: '_("$"* #,##0.00_);_("$"* \\(#,##0.00\\);_("$"* "-"??_);_(@_)', get label() { return t("deliverables.ed.accounting"); }, sample: "$ (1,000.12)" },
  { id: "date", code: "yyyy-mm-dd", get label() { return t("deliverables.ed.date"); }, sample: "2026-09-26" },
];

/** A number as a cell shows it (`$1,234.50`, `(1,200)`, `12.5%`, `1.2E+03`), or null when it is not one. */
export function shownNumber(text: string): number | null {
  let t = text.trim();
  if (!t) return null;
  let sign = 1;
  if (/^\(.*\)$/.test(t)) {
    sign = -1;
    t = t.slice(1, -1).trim();
  }
  if (t.startsWith("-")) {
    sign *= -1;
    t = t.slice(1).trim();
  }
  // A currency mark before or after the figure (`$`, `€`, `£`, `¥`, `₹`, letters such as `USD` are not numbers here).
  t = t.replace(/^[$€£¥₹]\s*/, "").replace(/\s*[$€£¥₹]$/, "");
  if (t.startsWith("-")) {
    sign *= -1;
    t = t.slice(1).trim();
  }
  let scale = 1;
  if (t.endsWith("%")) {
    scale = 0.01;
    t = t.slice(0, -1).trim();
  }
  if (!/^(?:\d{1,3}(?:,\d{3})+|\d+)?(?:\.\d+)?(?:[eE][-+]?\d+)?$/.test(t) || !/\d/.test(t)) return null;
  const n = Number(t.replaceAll(",", ""));
  return Number.isFinite(n) ? sign * n * scale : null;
}

/** Splits a format code into its `;` sections, never inside quotes, `[...]` or after a `\`. */
function formatSections(code: string): string[] {
  const out: string[] = [];
  let cur = "";
  let quoted = false;
  let bracket = false;
  for (let i = 0; i < code.length; i++) {
    const ch = code[i]!;
    if (ch === "\\" && !quoted && i + 1 < code.length) {
      cur += ch + code[++i];
      continue;
    }
    if (ch === '"' && !bracket) quoted = !quoted;
    else if (ch === "[" && !quoted) bracket = true;
    else if (ch === "]" && !quoted) bracket = false;
    if (ch === ";" && !quoted && !bracket) {
      out.push(cur);
      cur = "";
      continue;
    }
    cur += ch;
  }
  out.push(cur);
  return out;
}

/** One section with a decimal place more (`delta` 1) or fewer (-1); null when it has no number in it. */
function stepSection(section: string, delta: 1 | -1): string | null {
  // The figure is the first run of `0`, `#` and `,` (with its decimals) outside quotes, brackets and escapes.
  let i = 0;
  let quoted = false;
  while (i < section.length) {
    const ch = section[i]!;
    if (ch === "\\") {
      i += 2;
      continue;
    }
    if (ch === '"') quoted = !quoted;
    if (!quoted && ch === "[") {
      const end = section.indexOf("]", i);
      i = end < 0 ? section.length : end + 1;
      continue;
    }
    if (!quoted && (ch === "0" || ch === "#")) break;
    i++;
  }
  if (i >= section.length) return null;
  const m = /^[#0,?]*(?:\.([0#?]*))?/.exec(section.slice(i))!;
  const whole = m[0];
  const decimals = m[1];
  let next: string;
  if (delta > 0) next = decimals === undefined ? `${whole}.0` : `${whole}0`;
  else if (decimals === undefined || decimals.length === 0) return null;
  else next = decimals.length === 1 ? whole.slice(0, whole.indexOf(".")) : whole.slice(0, -1);
  return section.slice(0, i) + next + section.slice(i + whole.length);
}

/** The format a cell's shown number implies when its own code is not known (the engine sends no codes). */
export function formatFromShown(shown: string): string | null {
  const t = shown.trim();
  // Only what the rebuilt code draws again exactly (Review 1 P2-3): an optional minus, an optional `$`, the figure with
  // or without thousands, its decimals, an optional `%`; or a figure in E notation. Anything else (`€`, `£`, bracketed
  // negatives, words, spaces) would be lost by the step, so there is nothing to step until the engine sends the code.
  const plain = /^-?(\$)?(\d{1,3}(?:,\d{3})+|\d+)(?:\.(\d+))?(%)?$/.exec(t);
  if (plain) {
    const [, dollar, whole, dec, pct] = plain as unknown as [string, string | undefined, string, string | undefined, string | undefined];
    // `007` is a code or an ID shown with its zeros, never a number format's figure (Review 2 minor).
    if (whole.length > 1 && whole.startsWith("0")) return null;
    const grouped = whole.includes(",");
    // `"$"#,##0` draws `$1,234`: a `$` figure of four digits or more with no thousands mark is some other format.
    if ((dollar && pct) || (dollar && !grouped && whole.length > 3)) return null;
    const body = (grouped || dollar ? "#,##0" : "0") + (dec ? `.${"0".repeat(dec.length)}` : "");
    return pct ? `${body}%` : dollar ? `"$"${body}` : body;
  }
  const sci = /^-?\d(?:\.(\d+))?E[-+]\d+$/i.exec(t);
  if (sci) return sci[1] ? `0.${"0".repeat(sci[1].length)}E+00` : "0E+00";
  return null;
}

/**
 * The toolbar's `.0←` and `.0→`: the selection's format with a decimal place fewer or more, every section of it. The
 * cell's own code when known, else the one its shown number implies (`1,234.5` → `#,##0.0`). Null: nothing to step
 * (no number, or no decimals left to take).
 */
export function stepDecimals(code: string | null | undefined, shown: string, delta: 1 | -1): string | null {
  const base = code && code !== "General" ? code : formatFromShown(shown);
  if (!base) return null;
  let changed = false;
  const out = formatSections(base).map((s) => {
    const next = stepSection(s, delta);
    if (next === null) return s;
    changed = true;
    return next;
  });
  return changed ? out.join(";") : null;
}

/** The functions under the toolbar's `∑`. */
export const QUICK_FUNCTIONS = ["SUM", "AVERAGE", "COUNT", "MIN", "MAX"] as const;
export type QuickFunction = (typeof QUICK_FUNCTIONS)[number];

/**
 * What `∑ SUM` (and the others) writes. A range of several rows: the function of each column, in the row under it; one
 * row: in the cell to its right. One cell: the function of the run of numbers right above it (else to its left), in
 * that cell; with no run, the cell opens with `=SUM(` typed for the range to be given.
 */
export function quickFunctionPlan(fn: QuickFunction, sel: Sel, isNumber: (r: number, c: number) => boolean): { writes: { r: number; c: number; input: string }[]; edit: { r: number; c: number; text: string } | null } {
  const s = ordered(sel);
  const ref = (r0: number, c0: number, r1: number, c1: number) => `${colName(c0)}${r0 + 1}:${colName(c1)}${r1 + 1}`;
  if (s.r1 > s.r0) return { writes: Array.from({ length: s.c1 - s.c0 + 1 }, (_, i) => ({ r: s.r1 + 1, c: s.c0 + i, input: `=${fn}(${ref(s.r0, s.c0 + i, s.r1, s.c0 + i)})` })), edit: null };
  if (s.c1 > s.c0) return { writes: [{ r: s.r0, c: s.c1 + 1, input: `=${fn}(${ref(s.r0, s.c0, s.r0, s.c1)})` }], edit: null };
  let top = s.r0;
  while (top > 0 && isNumber(top - 1, s.c0)) top--;
  if (top < s.r0) return { writes: [{ r: s.r0, c: s.c0, input: `=${fn}(${ref(top, s.c0, s.r0 - 1, s.c0)})` }], edit: null };
  let left = s.c0;
  while (left > 0 && isNumber(s.r0, left - 1)) left--;
  if (left < s.c0) return { writes: [{ r: s.r0, c: s.c0, input: `=${fn}(${ref(s.r0, left, s.r0, s.c0 - 1)})` }], edit: null };
  return { writes: [], edit: { r: s.r0, c: s.c0, text: `=${fn}(` } };
}

// ------------------------------------------------------------------------------------------- the status bar's figures

export type StatKind = "sum" | "avg" | "count" | "min" | "max";
export const STAT_KINDS: readonly { id: StatKind; name: string }[] = [
  { id: "sum", get name() { return t("deliverables.ed.sum"); } },
  { id: "avg", get name() { return t("deliverables.ed.avg"); } },
  { id: "count", get name() { return t("deliverables.ed.count"); } },
  { id: "min", get name() { return t("deliverables.ed.min"); } },
  { id: "max", get name() { return t("deliverables.ed.max"); } },
];

/** The smallest and largest of the numbers a range shows, or null with none. */
export function minMax(values: Iterable<number>): { min: number; max: number } | null {
  let min = Infinity;
  let max = -Infinity;
  for (const v of values) {
    if (!Number.isFinite(v)) continue;
    if (v < min) min = v;
    if (v > max) max = v;
  }
  return min === Infinity ? null : { min, max };
}

/**
 * The status bar's five figures, each a name and its value: Sum, Avg, Min and Max need a number in the range (Min and
 * Max come from the rows read here, so `mm` is null past them), Count is always there.
 */
export function statsFull(s: { count: number; sum: number; numericCount: number }, mm: { min: number; max: number } | null): { id: StatKind; name: string; value: string }[] {
  const nums = s.numericCount > 0;
  const value: Record<StatKind, string | null> = {
    sum: nums ? statNumber(s.sum) : null,
    avg: nums ? statNumber(s.sum / s.numericCount) : null,
    count: String(s.count),
    min: nums && mm ? statNumber(mm.min) : null,
    max: nums && mm ? statNumber(mm.max) : null,
  };
  return STAT_KINDS.filter((k) => value[k.id] !== null).map((k) => ({ id: k.id, name: k.name, value: value[k.id]! }));
}

/** The status bar shows its figures once at least two cells hold something (a single value needs no sum). */
export const STATS_FROM = 2;

/** The figure the status bar leads with: the one picked when it can be shown, else Sum, else Count. */
export function primaryStat(parts: readonly { id: StatKind }[], picked: StatKind): StatKind {
  if (parts.some((p) => p.id === picked)) return picked;
  return parts.some((p) => p.id === "sum") ? "sum" : "count";
}

// ------------------------------------------------------------------------------------------------- the clipboard

/** Cells as tab-separated text, as a spreadsheet copies them: a cell with a tab, a line break or a quote is quoted. */
export function toTsv(rows: readonly (readonly string[])[]): string {
  return rows.map((row) => row.map((v) => (/[\t\n\r"]/.test(v) ? `"${v.replaceAll('"', '""')}"` : v)).join("\t")).join("\n");
}

/** Tab-separated text as rows of cells: quoted cells may hold tabs, line breaks and doubled quotes; a last line break ends it. */
export function parseTsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let i = 0;
  const t = text.replace(/\r\n?/g, "\n");
  let atStart = true;
  while (i < t.length) {
    const ch = t[i]!;
    if (atStart && ch === '"') {
      let j = i + 1;
      let v = "";
      while (j < t.length) {
        if (t[j] === '"') {
          if (t[j + 1] === '"') {
            v += '"';
            j += 2;
            continue;
          }
          break;
        }
        v += t[j++];
      }
      // A quote that never closes, or text after the closing one: the cell was not quoted after all.
      if (j < t.length && (j + 1 === t.length || t[j + 1] === "\t" || t[j + 1] === "\n")) {
        cell = v;
        i = j + 1;
        atStart = false;
        continue;
      }
    }
    atStart = false;
    if (ch === "\t") {
      row.push(cell);
      cell = "";
      atStart = true;
    } else if (ch === "\n") {
      row.push(cell);
      rows.push(row);
      row = [];
      cell = "";
      atStart = true;
    } else cell += ch;
    i++;
  }
  if (cell !== "" || row.length > 0) {
    row.push(cell);
    rows.push(row);
  }
  return rows;
}

/**
 * The cells a paste writes, from the top-left of the selection: one value over a larger selection fills all of it; a
 * block copied here (`from`, its top-left) moves its formulas' relative references by how far it moved.
 */
export function pastePlan(target: Sel, grid: readonly (readonly string[])[], from?: { r: number; c: number; rows?: readonly number[] }): { r: number; c: number; input: string }[] {
  const t = ordered(target);
  const out: { r: number; c: number; input: string }[] = [];
  if (grid.length === 0) return out;
  const one = grid.length === 1 && grid[0]!.length === 1;
  const rows = one ? t.r1 - t.r0 + 1 : grid.length;
  const width = one ? t.c1 - t.c0 + 1 : Math.max(...grid.map((g) => g.length));
  for (let i = 0; i < rows; i++)
    for (let j = 0; j < width; j++) {
      const src = one ? grid[0]![0]! : (grid[i]![j] ?? "");
      const r = t.r0 + i;
      const c = t.c0 + j;
      let input = src;
      if (from && input.startsWith("=") && input.length > 1) {
        // A copy under a view filter took only the rows it showed: grid row i came from `rows[i]` (Review 1 P2-2).
        const sr = from.rows?.[one ? 0 : i] ?? from.r + (one ? 0 : i);
        const sc = from.c + (one ? 0 : j);
        input = `=${shiftFormula(input.slice(1), r - sr, c - sc)}`;
      }
      out.push({ r, c, input });
    }
  return out;
}

// ------------------------------------------------------------------------------------------------- sorting

/** A sort key: a number, a text, or blank (`null`). */
export type SortKey = number | string | null;

/** Sheets' order: numbers before text, text by its letters (case and accents aside, digits as numbers), blanks last either way. */
export function compareSortKeys(a: SortKey, b: SortKey, dir: "asc" | "desc"): number {
  const blank = (k: SortKey) => k === null || k === "";
  if (blank(a) || blank(b)) return blank(a) === blank(b) ? 0 : blank(a) ? 1 : -1;
  const d = dir === "asc" ? 1 : -1;
  if (typeof a === "number" && typeof b === "number") return d * (a - b);
  if (typeof a === "number") return -d;
  if (typeof b === "number") return d;
  return d * (a as string).localeCompare(b as string, undefined, { sensitivity: "base", numeric: true });
}

/**
 * The block around a cell that holds data (Excel's current region): grown a row or a column at a time while a filled
 * cell touches its edge, corners included. Null when the cell and its neighbours are all empty.
 */
export function currentRegion(r: number, c: number, filled: (r: number, c: number) => boolean, most: { rows: number; cols: number }): Sel | null {
  let s = { r0: r, c0: c, r1: r, c1: c };
  const any = (r0: number, c0: number, r1: number, c1: number) => {
    for (let y = Math.max(0, r0); y <= Math.min(most.rows - 1, r1); y++) for (let x = Math.max(0, c0); x <= Math.min(most.cols - 1, c1); x++) if (filled(y, x)) return true;
    return false;
  };
  for (let grew = true; grew; ) {
    grew = false;
    if (s.r0 > 0 && any(s.r0 - 1, s.c0 - 1, s.r0 - 1, s.c1 + 1)) (s = { ...s, r0: s.r0 - 1 }), (grew = true);
    if (s.r1 < most.rows - 1 && any(s.r1 + 1, s.c0 - 1, s.r1 + 1, s.c1 + 1)) (s = { ...s, r1: s.r1 + 1 }), (grew = true);
    if (s.c0 > 0 && any(s.r0 - 1, s.c0 - 1, s.r1 + 1, s.c0 - 1)) (s = { ...s, c0: s.c0 - 1 }), (grew = true);
    if (s.c1 < most.cols - 1 && any(s.r0 - 1, s.c1 + 1, s.r1 + 1, s.c1 + 1)) (s = { ...s, c1: s.c1 + 1 }), (grew = true);
  }
  return any(s.r0, s.c0, s.r1, s.c1) ? s : null;
}

/**
 * Whether a block's first row is its header (kept in place by a sort): every filled cell of it is text, and either it is
 * bold or a column under a text head holds a number.
 */
export function hasHeaderRow(region: Sel, kind: (r: number, c: number) => "number" | "text" | "empty", bold: (r: number, c: number) => boolean): boolean {
  const s = ordered(region);
  if (s.r1 <= s.r0) return false;
  let texts = 0;
  for (let c = s.c0; c <= s.c1; c++) {
    const k = kind(s.r0, c);
    if (k === "number") return false;
    if (k === "text") texts++;
  }
  if (texts === 0) return false;
  for (let c = s.c0; c <= s.c1; c++) if (bold(s.r0, c)) return true;
  for (let c = s.c0; c <= s.c1; c++) {
    if (kind(s.r0, c) !== "text") continue;
    for (let r = s.r0 + 1; r <= s.r1; r++) if (kind(r, c) === "number") return true;
  }
  return false;
}

/**
 * The cells a sort rewrites: the rows of `inputs` (each a row's cells from `c0`, as typed) reordered by `keys` (each
 * row's key, from the sort column), stably. A formula moves with its row (its relative rows follow it); only cells whose
 * input changes are written.
 */
export function sortPlan(r0: number, c0: number, inputs: readonly (readonly string[])[], keys: readonly SortKey[], dir: "asc" | "desc"): { r: number; c: number; input: string }[] {
  const order = inputs.map((_, i) => i).sort((a, b) => compareSortKeys(keys[a] ?? null, keys[b] ?? null, dir) || a - b);
  const out: { r: number; c: number; input: string }[] = [];
  order.forEach((from, to) => {
    if (from === to) return;
    const row = inputs[from]!;
    const was = inputs[to]!;
    const width = Math.max(row.length, was.length);
    for (let j = 0; j < width; j++) {
      let input = row[j] ?? "";
      if (input.startsWith("=") && input.length > 1) input = `=${shiftFormula(input.slice(1), to - from, 0)}`;
      if (input !== (was[j] ?? "")) out.push({ r: r0 + to, c: c0 + j, input });
    }
  });
  return out;
}

// ------------------------------------------------------------------------------------------ column and row sizes

/** Column widths and row heights a drag may set (CSS pixels at 100%). */
export const COL_SIZE = { min: 24, max: 960, autoMin: 48, autoMax: 480 } as const;
export const ROW_SIZE = { min: 18, max: 400 } as const;

export function clampSize(px: number, kind: "col" | "row"): number {
  const k = kind === "col" ? COL_SIZE : ROW_SIZE;
  return Math.round(Math.min(k.max, Math.max(k.min, px)));
}

/** A double-click on a column's edge: wide enough for its widest content (measured), with the cell's padding. */
export function autoFitWidth(contentWidths: readonly number[], pad = 14): number {
  const widest = contentWidths.reduce((a, b) => Math.max(a, b), 0);
  return Math.round(Math.min(COL_SIZE.autoMax, Math.max(COL_SIZE.autoMin, widest + pad)));
}

/** A cell's size as style text, from its column's width and its row's height (either may be unset). */
export function sizeStyle(width: number | undefined, height: number | undefined): string {
  let out = "";
  if (width !== undefined) out += `width:${width}px;min-width:${width}px;max-width:${width}px;`;
  if (height !== undefined) out += `height:${height}px;`;
  return out;
}

/** The zoom presets of View › Zoom (percent). */
export const ZOOM_LEVELS = [75, 90, 100, 125, 150] as const;

// ------------------------------------------------------------------------------------------- keyboard shortcuts

/** What a key press on the grid asks for, apart from moving, typing, filling and the clipboard (handled by its events). */
export type SheetKeyAction = "bold" | "italic" | "underline" | "strike" | "undo" | "redo" | "find" | "clear-format" | "find-replace";

/**
 * Cmd/Ctrl+B, I, U; Cmd/Ctrl+Shift+X (strikethrough, Sheets' Mac key; Alt+Shift+5 too); Cmd/Ctrl+Z, Cmd/Ctrl+Shift+Z and
 * Cmd/Ctrl+Y; Cmd/Ctrl+F; Cmd/Ctrl+\ (clear formatting). Null for anything else.
 */
export function sheetKeyAction(e: { key: string; code?: string; metaKey?: boolean; ctrlKey?: boolean; shiftKey?: boolean; altKey?: boolean }, mac = false): SheetKeyAction | null {
  const mod = !!(e.metaKey || e.ctrlKey);
  // Sheets' Alt+Shift+5 off a Mac only: there ⌥⇧5 types a character (`[` on a French layout) (Review 1 M3).
  if (!mod && !mac && e.altKey && e.shiftKey && (e.key === "%" || e.code === "Digit5")) return "strike";
  if (!mod || e.altKey) return null;
  const k = letterKey(e);
  if (e.shiftKey) {
    if (k === "x") return "strike";
    if (k === "z") return "redo";
    // Find and replace (Iter 3B): Cmd/Ctrl+Shift+H, as Sheets has it (Cmd+H alone hides the app on a Mac).
    if (k === "h") return "find-replace";
    return null;
  }
  switch (k) {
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
    case "f":
      return "find";
    case "h":
      return mac ? null : "find-replace";
    case "\\":
      return "clear-format";
  }
  return null;
}

/**
 * The Latin letter (or `\\`) a key press means for a shortcut: its own key, else its physical key on a layout whose
 * letters are not Latin (Cyrillic, Greek), as the app's other shortcuts read it (Review 1 M3).
 */
export function letterKey(e: { key: string; code?: string }): string {
  const k = e.key.toLowerCase();
  if (/^[a-z\\]$/.test(k)) return k;
  const m = /^Key([A-Z])$/.exec(e.code ?? "");
  if (m) return m[1]!.toLowerCase();
  return e.code === "Backslash" ? "\\" : k;
}

/** Cmd/Ctrl+C, X or V (no Shift, no Alt), whatever the layout: the clipboard key it is, else null. */
export function clipboardKey(e: { key: string; code?: string; metaKey?: boolean; ctrlKey?: boolean; shiftKey?: boolean; altKey?: boolean }): "c" | "x" | "v" | null {
  if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return null;
  const k = letterKey(e);
  return k === "c" || k === "x" || k === "v" ? k : null;
}

/** A shortcut as a menu shows it: `Mod+Shift+Z` is `⌘⇧Z` on a Mac, `Ctrl+Shift+Z` elsewhere. */
export function keyLabel(keys: string, mac: boolean): string {
  const parts = keys.split("+");
  if (!mac) return parts.map((p) => (p === "Mod" ? "Ctrl" : p)).join("+");
  const glyph: Record<string, string> = { Mod: "⌘", Shift: "⇧", Alt: "⌥", Ctrl: "⌃", Delete: "⌫" };
  return parts.map((p) => glyph[p] ?? p).join("");
}

// ------------------------------------------------------------------------------------------------- the menus

/** The Borders tool's presets, in Sheets' order. */
export type BorderPreset = "all" | "outer" | "top" | "bottom" | "none";
export const BORDER_PRESETS: readonly { id: BorderPreset; label: string; icon: string }[] = [
  { id: "all", get label() { return t("deliverables.ed.allBorders"); }, icon: "i-border-all" },
  { id: "outer", get label() { return t("deliverables.ed.outerBorders"); }, icon: "i-border-outer" },
  { id: "top", get label() { return t("deliverables.ed.topBorder"); }, icon: "i-border-top" },
  { id: "bottom", get label() { return t("deliverables.ed.bottomBorder"); }, icon: "i-border-bottom" },
  { id: "none", get label() { return t("deliverables.ed.noBorders"); }, icon: "i-border-none" },
];
export type BorderWeight = "thin" | "medium";

/** Everything the menu bar, the toolbar and the right-click menu can ask for. */
export type SheetCommand =
  | "download"
  | "sheet-add"
  | "sheet-rename"
  | "sheet-delete"
  | "undo"
  | "redo"
  | "cut"
  | "copy"
  | "paste"
  | "clear-values"
  | "clear-format"
  | "find"
  | "toggle-grid"
  | "toggle-formula"
  | `zoom-${(typeof ZOOM_LEVELS)[number]}`
  | StructureAction
  | `fmt-${string}`
  | "bold"
  | "italic"
  | "underline"
  | "strike"
  | "h-left"
  | "h-center"
  | "h-right"
  | "v-top"
  | "v-center"
  | "v-bottom"
  | "wrap-overflow"
  | "wrap-wrap"
  | "sort-asc"
  | "sort-desc"
  | "filter-clear"
  | "dec-less"
  | "dec-more"
  | "find-replace"
  | "merge"
  | `border-${BorderPreset}`
  | FreezeChoice
  | `fn-${QuickFunction}`;

/** A menu's line: an action (`keys` its shortcut, `check` a state it shows), a line between groups, or a group's name. */
export type MenuEntry = { id: SheetCommand; label: string; keys?: string; check?: true; radio?: "zoom" | "h" | "v" | "wrap" | "freeze" } | { sep: true } | { group: string };

const SEP = { sep: true } as const;

/** The menu bar, in Google Sheets' order: File, Edit, View, Insert, Format, Data. */
export const SHEET_MENUS: readonly { id: "file" | "edit" | "view" | "insert" | "format" | "data"; label: string; items: readonly MenuEntry[] }[] = [
  {
    id: "file",
    get label() { return t("deliverables.file"); },
    // Every edit saves itself: File has no Save or Discard (a conflict's own notice keeps Discard edits).
    items: [
      { id: "download", get label() { return t("deliverables.download"); } },
      SEP,
      { id: "sheet-add", get label() { return t("deliverables.ed.addSheet"); } },
      { id: "sheet-rename", get label() { return t("deliverables.ed.renameSheet"); } },
      { id: "sheet-delete", get label() { return t("deliverables.ed.deleteSheet"); } },
    ],
  },
  {
    id: "edit",
    get label() { return t("deliverables.edit"); },
    items: [
      { id: "undo", get label() { return t("deliverables.undo"); }, keys: "Mod+Z" },
      { id: "redo", get label() { return t("deliverables.redo"); }, keys: "Mod+Shift+Z" },
      SEP,
      { id: "cut", get label() { return t("deliverables.ed.cut"); }, keys: "Mod+X" },
      { id: "copy", get label() { return t("deliverables.copy"); }, keys: "Mod+C" },
      { id: "paste", get label() { return t("deliverables.ed.paste"); }, keys: "Mod+V" },
      SEP,
      { id: "clear-values", get label() { return t("deliverables.ed.clearValues"); }, keys: "Delete" },
      { id: "clear-format", get label() { return t("deliverables.ed.clearFormatting"); }, keys: "Mod+\\" },
      SEP,
      { id: "find", get label() { return t("deliverables.ed.findInSheet"); }, keys: "Mod+F" },
      { id: "find-replace", get label() { return t("deliverables.ed.findAndReplace"); }, keys: "Mod+Shift+H" },
    ],
  },
  {
    id: "view",
    get label() { return t("deliverables.viewWord"); },
    items: [
      { id: "toggle-grid", get label() { return t("deliverables.ed.gridlines"); }, check: true },
      { id: "toggle-formula", get label() { return t("deliverables.ed.formulaBar"); }, check: true },
      SEP,
      { get group() { return t("deliverables.zoom.zoom"); } },
      ...ZOOM_LEVELS.map((z) => ({ id: `zoom-${z}` as const, label: `${z}%`, radio: "zoom" as const })),
      SEP,
      { get group() { return t("deliverables.ed.freeze"); } },
      { id: "freeze-none", get label() { return t("deliverables.ed.noRowsOrColumns"); }, radio: "freeze" },
      { id: "freeze-row", get label() { return t("deliverables.ed.n1Row"); }, radio: "freeze" },
      { id: "freeze-col", get label() { return t("deliverables.ed.n1Column"); }, radio: "freeze" },
      { id: "freeze-cell", get label() { return t("deliverables.ed.upToActiveCell"); }, radio: "freeze" },
    ],
  },
  {
    id: "insert",
    get label() { return t("deliverables.ed.insert"); },
    items: [
      { id: "row-above", get label() { return t("deliverables.ed.rowAbove"); } },
      { id: "row-below", get label() { return t("deliverables.ed.rowBelow"); } },
      SEP,
      { id: "col-left", get label() { return t("deliverables.ed.columnLeft"); } },
      { id: "col-right", get label() { return t("deliverables.ed.columnRight"); } },
      SEP,
      { get group() { return t("deliverables.ed.function"); } },
      ...QUICK_FUNCTIONS.map((fn) => ({ id: `fn-${fn}` as const, label: fn })),
      SEP,
      { id: "sheet-add", get label() { return t("deliverables.ed.newSheet"); } },
    ],
  },
  {
    id: "format",
    get label() { return t("deliverables.ed.format"); },
    items: [
      { get group() { return t("deliverables.ed.number"); } },
      ...FORMAT_CHOICES.map((f) => ({ id: `fmt-${f.id}` as const, get label() { return f.label; } })),
      { id: "dec-less", get label() { return t("deliverables.ed.decreaseDecimalPlaces"); } },
      { id: "dec-more", get label() { return t("deliverables.ed.increaseDecimalPlaces"); } },
      SEP,
      { get group() { return t("deliverables.ed.text"); } },
      { id: "bold", get label() { return t("deliverables.ed.bold"); }, keys: "Mod+B", check: true },
      { id: "italic", get label() { return t("deliverables.ed.italic"); }, keys: "Mod+I", check: true },
      { id: "underline", get label() { return t("deliverables.ed.underline"); }, keys: "Mod+U", check: true },
      { id: "strike", get label() { return t("deliverables.ed.strikethrough"); }, keys: "Mod+Shift+X", check: true },
      SEP,
      { get group() { return t("deliverables.ed.alignment"); } },
      { id: "h-left", get label() { return t("deliverables.ed.left"); }, radio: "h" },
      { id: "h-center", get label() { return t("deliverables.ed.center"); }, radio: "h" },
      { id: "h-right", get label() { return t("deliverables.ed.right"); }, radio: "h" },
      { id: "v-top", get label() { return t("deliverables.ed.top"); }, radio: "v" },
      { id: "v-center", get label() { return t("deliverables.ed.middle"); }, radio: "v" },
      { id: "v-bottom", get label() { return t("deliverables.ed.bottom"); }, radio: "v" },
      SEP,
      { get group() { return t("deliverables.ed.wrapping"); } },
      { id: "wrap-overflow", get label() { return t("deliverables.ed.overflow"); }, radio: "wrap" },
      { id: "wrap-wrap", get label() { return t("deliverables.ed.wrap"); }, radio: "wrap" },
      SEP,
      { get group() { return t("deliverables.ed.cells"); } },
      { id: "merge", get label() { return t("deliverables.ed.mergeCells"); }, check: true },
      ...BORDER_PRESETS.map((b) => ({ id: `border-${b.id}` as const, get label() { return b.label; } })),
      SEP,
      { id: "clear-format", get label() { return t("deliverables.ed.clearFormatting"); }, keys: "Mod+\\" },
    ],
  },
  {
    id: "data",
    get label() { return t("deliverables.library.data"); },
    items: [
      { id: "sort-asc", get label() { return t("deliverables.ed.sortSheetAsc"); } },
      { id: "sort-desc", get label() { return t("deliverables.ed.sortSheetDesc"); } },
      SEP,
      { id: "filter-clear", get label() { return t("deliverables.ed.clearFilters"); } },
    ],
  },
];

/** What a selection is, for the row and column actions it may take: a range, whole rows, whole columns, or everything. */
export type SelShape = "cell" | "row" | "col" | "all";

/** A selection's shape against the grid drawn (Review 1 P1-1): the menus follow it, never the cell pressed. */
export function selShape(s: Sel | null, extent: { rows: number; cols: number }): SelShape {
  if (!s) return "cell";
  const o = ordered(s);
  const rows = o.r0 === 0 && o.r1 >= extent.rows - 1;
  const cols = o.c0 === 0 && o.c1 >= extent.cols - 1;
  return rows && cols ? "all" : rows ? "col" : cols ? "row" : "cell";
}

/** A row or column action's words for a selection, its extent said: `Delete rows 2 – 10`, `Delete column B`. */
export function structureLabel(action: StructureAction, s: Sel | null): string {
  const base = STRUCTURE_ACTIONS.find((a) => a.id === action)!.label;
  if (!s || (action !== "row-delete" && action !== "col-delete")) return base;
  const o = ordered(s);
  if (action === "row-delete") return o.r1 > o.r0 ? t("deliverables.ed.deleteRowsOf", { from: String(o.r0 + 1), to: String(o.r1 + 1) }) : t("deliverables.ed.deleteRowOf", { n: String(o.r0 + 1) });
  return o.c1 > o.c0 ? t("deliverables.ed.deleteColumnsOf", { from: colName(o.c0), to: colName(o.c1) }) : t("deliverables.ed.deleteColumnOf", { name: colName(o.c0) });
}

/**
 * The row and column actions a selection's shape allows (Review 1 P1-1): whole columns never delete rows (every row
 * drawn would go), whole rows never delete columns, and everything selected deletes neither.
 */
export function structureAllowed(action: StructureAction, shape: SelShape): boolean {
  if (action === "row-delete") return shape === "cell" || shape === "row";
  if (action === "col-delete") return shape === "cell" || shape === "col";
  return true;
}

/**
 * The right-click menu for the selection's shape: the clipboard and clearing always; a range both axes; whole rows their
 * own; whole columns theirs and sorting; everything selected neither. Deletes say their extent.
 */
export function contextMenu(on: SelShape, s: Sel | null = null): MenuEntry[] {
  const line = (id: StructureAction, label: string): MenuEntry => ({ id, label: id.endsWith("-delete") ? structureLabel(id, s) : label });
  const rows: MenuEntry[] = [line("row-above", t("deliverables.ed.insertRowAbove")), line("row-below", t("deliverables.ed.insertRowBelow")), line("row-delete", "")];
  const cols: MenuEntry[] = [line("col-left", t("deliverables.ed.insertColumnLeft")), line("col-right", t("deliverables.ed.insertColumnRight")), line("col-delete", "")];
  const head: MenuEntry[] = [
    { id: "cut", label: t("deliverables.ed.cut"), keys: "Mod+X" },
    { id: "copy", label: t("deliverables.copy"), keys: "Mod+C" },
    { id: "paste", label: t("deliverables.ed.paste"), keys: "Mod+V" },
    SEP,
    { id: "clear-values", label: t("deliverables.ed.clearValues"), keys: "Delete" },
    { id: "clear-format", label: t("deliverables.ed.clearFormatting"), keys: "Mod+\\" },
  ];
  const sort: MenuEntry[] = [SEP, { id: "sort-asc", label: t("deliverables.ed.sortAsc") }, { id: "sort-desc", label: t("deliverables.ed.sortDesc") }];
  if (on === "all") return head;
  if (on === "row") return [...head, SEP, ...rows];
  if (on === "col") return [...head, SEP, ...cols, ...sort];
  return [...head, SEP, ...rows, SEP, ...cols, ...sort];
}

/** The format a Format › Number line sets. */
export function formatChoice(id: string): string | null {
  return FORMAT_CHOICES.find((f) => f.id === id)?.code ?? null;
}

/** A menu's lines in sections: the runs between its separators, each named by its group line when it has one. */
export function menuSections(items: readonly MenuEntry[]): { label: string | null; items: Extract<MenuEntry, { id: SheetCommand }>[] }[] {
  const out: { label: string | null; items: Extract<MenuEntry, { id: SheetCommand }>[] }[] = [{ label: null, items: [] }];
  for (const it of items) {
    const cur = out[out.length - 1]!;
    if ("sep" in it) out.push({ label: null, items: [] });
    else if ("group" in it) {
      if (cur.items.length || cur.label) out.push({ label: it.group, items: [] });
      else cur.label = it.group;
    } else cur.items.push(it);
  }
  return out.filter((s) => s.items.length > 0);
}

/** A section's lines in runs: each run of one radio group together (drawn as one `MenuRadioGroup`), other lines alone. */
export function radioRuns<T extends { radio?: string }>(items: readonly T[]): { radio: string | null; items: T[] }[] {
  const out: { radio: string | null; items: T[] }[] = [];
  for (const it of items) {
    const last = out[out.length - 1];
    if (it.radio && last?.radio === it.radio) last.items.push(it);
    else out.push({ radio: it.radio ?? null, items: [it] });
  }
  return out;
}

// ------------------------------------------------------------------------------------- re-entering what a cell holds

/** What `cellInputOps` would read as something other than text: a formula, a number or TRUE/FALSE. */
const COERCES = /^(?:=.|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?$|true$|false$)/i;

/**
 * A text cell's value written back by Sort, Move or an internal paste (Review 1 P2-7): `007`, `TRUE`, `1e5`, `-5` or
 * `=x` held as text keep being text (a leading `'`, as typed), never turning into a number, a TRUE or a formula.
 */
export function reentryInput(input: string, isText: boolean): string {
  // A text that starts with `'` keeps it: `cellInputOps` takes one leading `'` as "text", so it gets a second (Review 2).
  if (!isText || (!input.startsWith("'") && !COERCES.test(input.trim()))) return input;
  return `'${input}`;
}

/** The vertical alignment an engine format shows (Excel's default is the bottom). */
export function valignOf(css: Record<string, string | number> | undefined): "top" | "center" | "bottom" {
  const v = String(css?.verticalAlign ?? "").toLowerCase();
  return v === "top" ? "top" : v === "middle" || v === "center" ? "center" : "bottom";
}

/** Whether an engine format wraps its text. */
export function wrapOf(css: Record<string, string | number> | undefined): boolean {
  const w = String(css?.whiteSpace ?? "").toLowerCase();
  return w === "normal" || w === "pre-wrap" || w === "pre-line" || w === "break-spaces";
}

/** Whether an engine format strikes its text through. */
export function strikeOf(css: Record<string, string | number> | undefined): boolean {
  return String(css?.textDecoration ?? "").includes("line-through");
}

/** Format › Clear formatting: every property the toolbar sets, back to a new cell's (no fill, black text, General). */
export const CLEAR_FORMAT = {
  bold: false,
  italic: false,
  underline: false,
  strike: false,
  font_color: "000000",
  fill_color: "none",
  horizontal: "general",
  vertical: "bottom",
  wrap_text: false,
  number_format: "General",
} as const;

/** An engine call, as Find across a workbook makes them (`OfficeEngineClient.call`). */
export type EngineCall = (method: string, ...args: unknown[]) => Promise<unknown>;

/** What Find across a workbook needs of the engine: its calls, and its `xlsx:progress` events (`on` answers `off`). */
export interface WorkbookEngine {
  call: EngineCall;
  on: (event: "xlsx:progress", fn: (data: unknown) => void) => () => void;
}

/** How long Find waits for one sheet's parse to finish, and for the whole workbook, before it searches what is in. */
export const SHEET_PARSE_WAIT_MS = 8_000;
export const WORKBOOK_PARSE_WAIT_MS = 20_000;

/**
 * Whether a sheet's parse is done, waited for to `waitMs`. `xlsx.load` only starts it (a block read says `complete` as
 * soon as the rows it asks for are in, not the sheet), and the engine always ends a sheet's load with an
 * `xlsx:progress { sheet, done: true }`: at once for a sheet already parsed (before `xlsx.load` answers), when the
 * parse under way ends, or when it fails. So the event is listened for first, then the load asked; the listener is let
 * go however it ends. False when it did not end in time, or the load was refused: what Find found there is not all.
 */
export function sheetParsed(engine: WorkbookEngine, sheet: number, opts: { waitMs?: number } = {}): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    let over = false;
    let off: () => void = () => {};
    let timer: ReturnType<typeof setTimeout> | undefined;
    const finish = (done: boolean) => {
      if (over) return;
      over = true;
      off();
      if (timer !== undefined) clearTimeout(timer);
      resolve(done);
    };
    off = engine.on("xlsx:progress", (data) => {
      const p = data as { sheet?: unknown; done?: unknown } | null;
      if (p && p.sheet === sheet && p.done === true) finish(true);
    });
    if (over) return off();
    timer = setTimeout(() => finish(false), Math.max(0, opts.waitMs ?? SHEET_PARSE_WAIT_MS));
    engine.call("xlsx.load", sheet).catch(() => finish(false));
  });
}

/**
 * Every match of `query` across the shown sheets, in workbook order from the one in view (`workbookOrder`), each sheet
 * searched once its parse is done (`sheetParsed`), the whole held to `totalMs`. `complete`: false when a sheet was
 * still parsing when its wait ran out, so the caller never keeps these as all there are. `stale`: asked between
 * sheets; true stops the search.
 */
export async function findAcrossWorkbook(
  engine: WorkbookEngine,
  sheets: readonly { index: number; name: string }[],
  from: number,
  query: string,
  opts: { waitMs?: number; totalMs?: number; now?: () => number; stale?: () => boolean; find?: Partial<FindOpts>; only?: number } = {},
): Promise<{ matches: SheetMatch[]; complete: boolean }> {
  const now = opts.now ?? (() => Date.now());
  const until = now() + (opts.totalMs ?? WORKBOOK_PARSE_WAIT_MS);
  const matches: SheetMatch[] = [];
  let complete = true;
  // Find and replace's This sheet (Iter 3B): `only` the sheet named, else every shown sheet.
  for (const s of workbookOrder(sheets, from).filter((x) => opts.only === undefined || x.index === opts.only)) {
    if (opts.stale?.()) return { matches, complete: false };
    const room = Math.min(opts.waitMs ?? SHEET_PARSE_WAIT_MS, until - now());
    if (room <= 0 || !(await sheetParsed(engine, s.index, { waitMs: room }))) complete = false;
    if (opts.stale?.()) return { matches, complete: false };
    // Find's options (Iter 3B) as the engine names them: case, the whole cell, formulas' text.
    const fo = opts.find && (opts.find.matchCase || opts.find.whole || opts.find.formulas) ? { matchCase: !!opts.find.matchCase, whole: !!opts.find.whole, formulas: !!opts.find.formulas } : undefined;
    const got = ((await (fo ? engine.call("xlsx.find", s.index, query, fo) : engine.call("xlsx.find", s.index, query)).catch(() => [])) ?? []) as { r: number; c: number; text?: unknown }[];
    for (const m of got) matches.push({ sheet: s.index, sheetName: s.name, r: m.r, c: m.c, ...(typeof m.text === "string" ? { text: m.text } : {}) });
  }
  return { matches, complete };
}

/**
 * Where Find stands after the matches are found again (a search that was not complete is never kept): on the match it
 * stood on, stepped one way; else the first (or, going back, the last).
 */
export function findPlace(was: { matches: readonly SheetMatch[]; at: number } | null, matches: readonly SheetMatch[], dir: 1 | -1): number {
  if (!matches.length) return 0;
  const here = was?.matches[was.at];
  const i = here ? matches.findIndex((m) => m.sheet === here.sheet && m.r === here.r && m.c === here.c) : -1;
  if (i < 0) return dir === 1 ? 0 : matches.length - 1;
  return (((i + dir) % matches.length) + matches.length) % matches.length;
}

/**
 * Where Find lands after a single Replace (Review 1 P2-4): on the match that followed the replaced one, when it is still
 * a match; else on the first match after the replaced cell in workbook order (`sheetOrder`, the replaced cell's sheet
 * first), round to the first only past the last. Never back on the match just replaced or one already stepped past.
 */
export function matchAfter(matches: readonly SheetMatch[], done: SheetMatch, next: SheetMatch | undefined, sheetOrder: readonly number[]): number {
  if (!matches.length) return 0;
  const same = (a: SheetMatch, b: SheetMatch) => a.sheet === b.sheet && a.r === b.r && a.c === b.c;
  if (next && !same(next, done)) {
    const i = matches.findIndex((m) => same(m, next));
    if (i >= 0) return i;
  }
  const rank = (m: SheetMatch) => {
    const k = sheetOrder.indexOf(m.sheet);
    return k < 0 ? sheetOrder.length : k;
  };
  // Workbook order compared key by key (sheet, row, column), never as one difference: a later row beats a later column
  // of the same row only when it comes first in reading order (Review 2 R2).
  const cmp = (a: SheetMatch, b: SheetMatch) => rank(a) - rank(b) || a.r - b.r || a.c - b.c;
  let best = -1;
  for (let i = 0; i < matches.length; i++) if (cmp(matches[i]!, done) > 0 && (best < 0 || cmp(matches[i]!, matches[best]!) < 0)) best = i;
  return best < 0 ? 0 : best;
}

// ------------------------------------------------------------------- Iter 2C: the file's own look, sizes, panes

// What the workbook itself holds, read back after every edit and written by the engine's Track 1E operations: each
// cell's font, fill and borders (the engine's projection of the file's style sheet: `background`, `alignItems`,
// `borderTop`…), its columns' widths and rows' heights, merged cells and frozen panes (`SheetSummary`, from
// `crates/office` itself). A drag, a merge or a freeze is one undo step, written to the file like any format.

/** The engine's projection names a vertical alignment as flex does (`alignItems`); older formats as CSS does. */
const ALIGN_ITEMS: Readonly<Record<string, "top" | "center" | "bottom">> = { "flex-start": "top", start: "top", center: "center", "flex-end": "bottom", end: "bottom" };

/** The vertical alignment a cell's format shows: the projection's `alignItems`, else `verticalAlign`. */
export function valignOfFile(css: Record<string, string | number> | undefined): "top" | "center" | "bottom" {
  const a = ALIGN_ITEMS[String(css?.alignItems ?? "").toLowerCase()];
  return a ?? valignOf(css);
}

/** A cell's fill as a colour (`#rrggbb`), from the projection's `background` (a solid fill) or `backgroundColor`. */
export function fillOf(css: Record<string, string | number> | undefined): string | null {
  for (const v of [css?.background, css?.backgroundColor]) {
    const s = String(v ?? "").trim();
    if (/^#[0-9a-f]{6}$/i.test(s) || /^#[0-9a-f]{3}$/i.test(s) || /^rgba?\(/i.test(s)) return colorInput(s, "");
  }
  return null;
}

/** The first family of a CSS `font-family` list, unquoted (`"Arial", "Liberation Sans", sans-serif` → `Arial`). */
export function fontNameOf(css: string | number | undefined | null): string | null {
  const first = String(css ?? "").split(",")[0]?.trim().replace(/^(["'])(.*)\1$/, "$2").trim();
  return first ? first : null;
}

/** A CSS font size in points (`14pt`, or `px` as drawn), to a tenth; null for none. */
export function fontPtOf(css: string | number | undefined | null): number | null {
  const m = /^(\d+(?:\.\d+)?)(pt|px)?$/i.exec(String(css ?? "").trim());
  if (!m) return null;
  const n = Number(m[1]) * (m[2]?.toLowerCase() === "px" ? 0.75 : 1);
  return n > 0 ? Math.round(n * 10) / 10 : null;
}

/** A cell's font as the toolbar shows it: its own family and size, else the workbook's default font (`baseFont`). */
export function cellFont(css: Record<string, string | number> | undefined, base: Record<string, string | number> | undefined): { family: string | null; sizePt: number | null } {
  return { family: fontNameOf(css?.fontFamily) ?? fontNameOf(base?.fontFamily), sizePt: fontPtOf(css?.fontSize) ?? fontPtOf(base?.fontSize) };
}

/** The sizes the font size list offers (Excel's), and the engine's bounds for any typed. */
export const SHEET_FONT_SIZES: readonly number[] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];
export const SHEET_FONT_PT = { min: 1, max: 409 } as const;

/** A typed font size the engine takes (1 to 409 points, to a half point), else null. */
export function sheetFontPt(input: string | number): number | null {
  const n = typeof input === "number" ? input : Number(String(input).trim().replace(/pt$/i, ""));
  if (!Number.isFinite(n) || n < SHEET_FONT_PT.min || n > SHEET_FONT_PT.max) return null;
  return Math.round(n * 2) / 2;
}

/** The next size of the list up or down from `pt` (A+ and A−), held inside the engine's bounds. */
export function stepSheetFont(pt: number | null, dir: 1 | -1): number {
  const at = pt ?? 11;
  const next = dir > 0 ? SHEET_FONT_SIZES.find((s) => s > at) : [...SHEET_FONT_SIZES].reverse().find((s) => s < at);
  return next ?? (dir > 0 ? Math.min(SHEET_FONT_PT.max, at + 1) : Math.max(SHEET_FONT_PT.min, at - 1));
}

/** Which edges of a cell its format draws (`borderTop: "1px solid #000"`…). */
export function bordersOf(css: Record<string, string | number> | undefined): { top: boolean; right: boolean; bottom: boolean; left: boolean } {
  const on = (v: string | number | undefined) => !!v && !/^(none|0|0px)\b/i.test(String(v).trim());
  return { top: on(css?.borderTop), right: on(css?.borderRight), bottom: on(css?.borderBottom), left: on(css?.borderLeft) };
}


/**
 * A preset as `xlsx_set_cell_style` borders (`border`: the edges named are set, `true` drawn, an op with none names
 * all four): All draws every cell's four edges; Outer only the range's own sides (its top row's top, its last row's
 * bottom, its first column's left, its last column's right); Top and Bottom the range's top or bottom side; None
 * clears every edge of every cell. One op per side, so a one-row range's top and bottom are both drawn.
 */
export function borderOps(sheet: string, s: Sel, preset: BorderPreset, weight: BorderWeight = "thin"): OfficePatch[] {
  const o = ordered(s);
  const at = (r0: number, c0: number, r1: number, c1: number) => (r0 === r1 && c0 === c1 ? `${colName(c0)}${r0 + 1}` : `${colName(c0)}${r0 + 1}:${colName(c1)}${r1 + 1}`);
  const op = (range: string, border: { top?: boolean; bottom?: boolean; left?: boolean; right?: boolean; style: "thin" | "medium" | "none" }): OfficePatch => ({ op: "xlsx_set_cell_style", sheet: { name: sheet }, range, style: { border } });
  const all = at(o.r0, o.c0, o.r1, o.c1);
  switch (preset) {
    case "all":
      return [op(all, { style: weight })];
    case "none":
      return [op(all, { style: "none" })];
    case "top":
      return [op(at(o.r0, o.c0, o.r0, o.c1), { top: true, style: weight })];
    case "bottom":
      return [op(at(o.r1, o.c0, o.r1, o.c1), { bottom: true, style: weight })];
    case "outer":
      return [
        op(at(o.r0, o.c0, o.r0, o.c1), { top: true, style: weight }),
        op(at(o.r1, o.c0, o.r1, o.c1), { bottom: true, style: weight }),
        op(at(o.r0, o.c0, o.r1, o.c0), { left: true, style: weight }),
        op(at(o.r0, o.c1, o.r1, o.c1), { right: true, style: weight }),
      ];
  }
}

// Column widths are a file's characters of its default font's widest digit (7 px for Calibri 11), as Excel converts
// them: `px = trunc((256·w + trunc(128/7)) / 256 · 7)`, its inverse `w = trunc(px / 7 · 256) / 256`, so a width
// dragged to a whole pixel reads back as the same pixel. Row heights are points (4/3 px a point at 96 dpi).
const DIGIT_PX = 7;

/** A column's width in the file (characters, at most 255) for a width drawn (CSS px at 100%). */
export function colWidthChars(px: number): number {
  return Math.min(255, Math.max(1 / 256, Math.trunc((Math.max(1, px) / DIGIT_PX) * 256) / 256));
}

/** A column's width drawn (CSS px at 100%) for its width in the file (characters). */
export function colWidthPx(chars: number): number {
  return Math.trunc(((256 * chars + Math.trunc(128 / DIGIT_PX)) / 256) * DIGIT_PX);
}

/** A row's height in the file (points, to a hundredth, at most 409) for a height drawn (CSS px at 100%). */
export function rowHeightPt(px: number): number {
  return Math.min(409, Math.max(0.75, Math.round(px * 75) / 100));
}

/** A row's height drawn (CSS px at 100%) for its height in the file (points). */
export function rowHeightPx(pt: number): number {
  return Math.round((pt * 4) / 3);
}

/** `xlsx_set_col_width` for column `c` (0-based) drawn `px` wide. */
export function colWidthOps(sheet: string, c: number, px: number): OfficePatch[] {
  return Number.isFinite(px) && px > 0 ? [{ op: "xlsx_set_col_width", sheet: { name: sheet }, col: colName(c), width: colWidthChars(px) }] : [];
}

/** `xlsx_set_row_height` for row `r` (0-based) drawn `px` high. */
export function rowHeightOps(sheet: string, r: number, px: number): OfficePatch[] {
  return Number.isFinite(px) && px > 0 ? [{ op: "xlsx_set_row_height", sheet: { name: sheet }, row: r + 1, height: rowHeightPt(px) }] : [];
}

/** What a sheet's summary says of its sizes, merges and panes (the fields the editor reads). */
export interface SheetFacts {
  col_widths?: readonly { min: number; max: number; width: number; hidden?: boolean }[];
  row_heights?: readonly { row: number; height: number }[];
  merged_ranges?: readonly string[];
  freeze_panes?: { rows: number; cols: number } | null;
}

/**
 * The sizes the file gives its columns and rows, drawn (CSS px at 100%, 0-based): a span of columns (`min`–`max`,
 * 1-based) widens each one up to `mostCols`; a hidden column keeps the grid's own width (the grid hides nothing).
 */
export function fileSizes(facts: SheetFacts | null | undefined, mostCols: number): { cols: Map<number, number>; rows: Map<number, number> } {
  const cols = new Map<number, number>();
  const rows = new Map<number, number>();
  for (const w of facts?.col_widths ?? []) {
    if (w.hidden || !(w.width > 0)) continue;
    for (let c = Math.max(1, w.min); c <= Math.min(w.max, mostCols); c++) cols.set(c - 1, colWidthPx(w.width));
  }
  for (const h of facts?.row_heights ?? []) if (h.row >= 1 && h.height > 0) rows.set(h.row - 1, rowHeightPx(h.height));
  return { cols, rows };
}

/** An A1 range (`B2:D4`, `$B$2`, `C7`) as a selection, 0-based; null when it isn't one. */
export function a1Sel(a1: string): Sel | null {
  const one = (t: string) => {
    const m = /^\$?([A-Z]{1,3})\$?(\d{1,7})$/i.exec(t.trim());
    if (!m) return null;
    let c = 0;
    for (const ch of m[1]!.toUpperCase()) c = c * 26 + (ch.charCodeAt(0) - 64);
    const r = Number(m[2]);
    return r >= 1 ? { r: r - 1, c: c - 1 } : null;
  };
  const [a, b = a] = a1.split(":");
  const p = one(a ?? "");
  const q = one(b ?? "");
  return p && q ? ordered({ r0: p.r, c0: p.c, r1: q.r, c1: q.c }) : null;
}

/** The sheet's merged ranges as selections (those the file holds unreadably are left out). */
export function mergesOf(facts: SheetFacts | null | undefined): Sel[] {
  return (facts?.merged_ranges ?? []).map(a1Sel).filter((m): m is Sel => !!m && (m.r1 > m.r0 || m.c1 > m.c0));
}

const meets = (a: Sel, b: Sel) => a.r0 <= b.r1 && b.r0 <= a.r1 && a.c0 <= b.c1 && b.c0 <= a.c1;

/** The merged ranges a selection meets. */
export function mergesMet(s: Sel | null, merges: readonly Sel[]): Sel[] {
  if (!s) return [];
  const o = ordered(s);
  return merges.filter((m) => meets(o, m));
}

/** A selection grown to take in every merged range it meets (as a press on a merged cell selects all of it). */
export function growToMerges(s: Sel, merges: readonly Sel[]): Sel {
  let o = ordered(s);
  for (let moved = true; moved; ) {
    moved = false;
    for (const m of merges) {
      if (!meets(o, m)) continue;
      const g = { r0: Math.min(o.r0, m.r0), c0: Math.min(o.c0, m.c0), r1: Math.max(o.r1, m.r1), c1: Math.max(o.c1, m.c1) };
      if (g.r0 !== o.r0 || g.c0 !== o.c0 || g.r1 !== o.r1 || g.c1 !== o.c1) {
        o = g;
        moved = true;
      }
    }
  }
  return o;
}

/**
 * The Merge tool: Unmerge when the selection meets a merged range (the engine unmerges every one it meets), else Merge
 * a range of two cells or more; null when it is one cell outside any merge.
 */
export function mergeOps(sheet: string, s: Sel | null, merges: readonly Sel[]): { label: string; ops: OfficePatch[]; unmerge: boolean } | null {
  if (!s) return null;
  const o = ordered(s);
  const range = o.r0 === o.r1 && o.c0 === o.c1 ? `${colName(o.c0)}${o.r0 + 1}` : `${colName(o.c0)}${o.r0 + 1}:${colName(o.c1)}${o.r1 + 1}`;
  if (mergesMet(o, merges).length > 0) return { label: "Unmerge cells", ops: [{ op: "xlsx_unmerge_cells", sheet: { name: sheet }, range }], unmerge: true };
  if (o.r0 === o.r1 && o.c0 === o.c1) return null;
  return { label: "Merge cells", ops: [{ op: "xlsx_merge_cells", sheet: { name: sheet }, range }], unmerge: false };
}

/**
 * How merged ranges lay the grid out over the rows drawn (Review 1 P2-1): each range's top-left cell spans the rows of it
 * that are drawn (`rowSpan`, the view filter's hidden rows left out) and its columns (`colSpan`, cut to the grid drawn),
 * and the drawn cells it covers are not drawn. A range whose top-left row the filter hides is drawn as its own cells,
 * never merged under a row that would carry another column's cells.
 */
export function mergeLayout(merges: readonly Sel[], extent: { rows: number; cols: number }, shown: (r: number) => boolean = () => true): { spans: Map<string, { rows: number; cols: number }>; covered: Set<string> } {
  const spans = new Map<string, { rows: number; cols: number }>();
  const covered = new Set<string>();
  for (const m of drawnMerges(merges, shown)) {
    if (m.r0 >= extent.rows || m.c0 >= extent.cols) continue;
    const r1 = Math.min(m.r1, extent.rows - 1);
    const c1 = Math.min(m.c1, extent.cols - 1);
    let rows = 0;
    for (let r = m.r0; r <= r1; r++) {
      if (!shown(r)) continue;
      rows++;
      for (let c = m.c0; c <= c1; c++) if (r !== m.r0 || c !== m.c0) covered.add(`${r}:${c}`);
    }
    spans.set(`${m.r0}:${m.c0}`, { rows, cols: c1 - m.c0 + 1 });
  }
  return { spans, covered };
}

/** The merged ranges drawn as merges: those whose top-left row is drawn (a view filter may hide it). */
export function drawnMerges(merges: readonly Sel[], shown: (r: number) => boolean = () => true): Sel[] {
  return merges.filter((m) => shown(m.r0));
}

/** The merged range a cell is in, if any. */
export function mergeAt(merges: readonly Sel[], r: number, c: number): Sel | null {
  return merges.find((m) => r >= m.r0 && r <= m.r1 && c >= m.c0 && c <= m.c1) ?? null;
}

/**
 * Where a key moves the active cell (Review 1 P2-2), as Excel and Sheets move it: from a merged range's far side
 * (Down from its last row, Right from its last column), onto a merged range as a whole (its top-left cell, all of it
 * selected), hidden rows stepped over; never onto a cell a merge covers, which is not drawn.
 */
export function stepTarget(from: { r: number; c: number }, dr: number, dc: number, merges: readonly Sel[], extent: { rows: number; cols: number }, hidden: (r: number) => boolean = () => false): Sel {
  const here = mergeAt(merges, from.r, from.c) ?? { r0: from.r, c0: from.c, r1: from.r, c1: from.c };
  const clampR = (r: number) => Math.max(0, Math.min(extent.rows - 1, r));
  const clampC = (c: number) => Math.max(0, Math.min(extent.cols - 1, c));
  let r = clampR(dr > 0 ? here.r1 + dr : dr < 0 ? here.r0 + dr : from.r);
  while (dr !== 0 && hidden(r) && r + Math.sign(dr) >= 0 && r + Math.sign(dr) <= extent.rows - 1) r += Math.sign(dr);
  if (hidden(r)) r = from.r;
  const c = clampC(dc > 0 ? here.c1 + dc : dc < 0 ? here.c0 + dc : from.c);
  const m = mergeAt(merges, r, c);
  return m ? { ...m } : { r0: r, c0: c, r1: r, c1: c };
}

/**
 * Which merged ranges frozen panes treat apart (Review 1 P2-3): a range that starts in the frozen rows (or columns) and
 * runs past them scrolls with the rest on that axis (it never sticks as one tall or wide block), and one that lies
 * wholly inside them and ends on their last row (or column) carries the rule where the panes meet.
 */
export function freezeMerges(merges: readonly Sel[], f: { rows: number; cols: number }): { looseTop: Sel[]; looseLeft: Sel[]; ruleBottom: Sel[]; ruleRight: Sel[] } {
  const looseTop = merges.filter((m) => f.rows > 0 && m.r0 < f.rows && m.r1 >= f.rows);
  const looseLeft = merges.filter((m) => f.cols > 0 && m.c0 < f.cols && m.c1 >= f.cols);
  const ruleBottom = merges.filter((m) => f.rows > 0 && m.r1 === f.rows - 1);
  const ruleRight = merges.filter((m) => f.cols > 0 && m.c1 === f.cols - 1);
  return { looseTop, looseLeft, ruleBottom, ruleRight };
}

/** A pointer's travel (CSS px) under which a press on a column or row edge is a tap, never a drag (Review 1 P2-5). */
export const RESIZE_SLOP_PX = 3;

/** Whether a drag on an edge writes a size: it travelled past the slop and its rounded size differs from where it began. */
export function resizeCommits(basePx: number, nowPx: number, travelPx: number): boolean {
  return Math.abs(travelPx) >= RESIZE_SLOP_PX && Math.round(nowPx) !== Math.round(basePx);
}

/** View › Freeze: none, the top row, the first column, or every row above and column left of the active cell. */
export type FreezeChoice = "freeze-none" | "freeze-row" | "freeze-col" | "freeze-cell";

/** The frozen rows and columns a choice asks for (`freeze-cell` from the active cell, Excel's Freeze Panes). */
export function freezeFor(choice: FreezeChoice, active: { r: number; c: number } | null): { rows: number; cols: number } | null {
  switch (choice) {
    case "freeze-none":
      return { rows: 0, cols: 0 };
    case "freeze-row":
      return { rows: 1, cols: 0 };
    case "freeze-col":
      return { rows: 0, cols: 1 };
    case "freeze-cell":
      return active && (active.r > 0 || active.c > 0) ? { rows: active.r, cols: active.c } : null;
  }
}

/** `xlsx_set_freeze_panes` for a choice; nothing when it would change nothing. */
export function freezeOps(sheet: string, choice: FreezeChoice, active: { r: number; c: number } | null, now: { rows: number; cols: number }): OfficePatch[] {
  const f = freezeFor(choice, active);
  if (!f || (f.rows === now.rows && f.cols === now.cols)) return [];
  return [{ op: "xlsx_set_freeze_panes", sheet: { name: sheet }, rows: f.rows, cols: f.cols }];
}

/** The sheet's frozen rows and columns (none when it has no pane). */
export function freezeOf(facts: SheetFacts | null | undefined): { rows: number; cols: number } {
  const f = facts?.freeze_panes;
  return { rows: Math.max(0, f?.rows ?? 0), cols: Math.max(0, f?.cols ?? 0) };
}

/** The Freeze choice the panes are now (the radio line checked). */
export function freezeChoiceOf(f: { rows: number; cols: number }): FreezeChoice {
  if (f.rows === 0 && f.cols === 0) return "freeze-none";
  if (f.rows === 1 && f.cols === 0) return "freeze-row";
  if (f.rows === 0 && f.cols === 1) return "freeze-col";
  return "freeze-cell";
}

/**
 * Where each frozen row and column sticks (CSS px from the grid's top-left, the heads' own size first), from the sizes
 * drawn: row `i` under the column heads and every frozen row above it, column `j` right of the row heads and every
 * frozen column left of it.
 */
export function freezeOffsets(f: { rows: number; cols: number }, head: { w: number; h: number }, rowH: (r: number) => number, colW: (c: number) => number): { tops: number[]; lefts: number[] } {
  const tops: number[] = [];
  const lefts: number[] = [];
  for (let r = 0, y = head.h; r < f.rows; y += rowH(r), r++) tops.push(Math.round(y * 1e4) / 1e4);
  for (let c = 0, x = head.w; c < f.cols; x += colW(c), c++) lefts.push(Math.round(x * 1e4) / 1e4);
  return { tops, lefts };
}

/** `xlsx_delete_sheet`, for a workbook that keeps another sheet shown; nothing for its last one. */
export function deleteSheetOps(name: string, shownSheets: number): OfficePatch[] {
  return shownSheets > 1 ? [{ op: "xlsx_delete_sheet", sheet: { name } }] : [];
}

// ----------------------------------------------------------------------------------------- Iter 3B (Track 3C)

// Sheets parity, Iter 3B: series of names in a fill, a fill's formats, Find and replace, a formula's references picked
// from the grid and its functions hinted; Iter 2C's residuals R1-R3.

const WEEKDAYS = [
  ["Mon", "Monday"],
  ["Tue", "Tuesday"],
  ["Wed", "Wednesday"],
  ["Thu", "Thursday"],
  ["Fri", "Friday"],
  ["Sat", "Saturday"],
  ["Sun", "Sunday"],
] as const;
const MONTHS = [
  ["Jan", "January"],
  ["Feb", "February"],
  ["Mar", "March"],
  ["Apr", "April"],
  ["May", "May"],
  ["Jun", "June"],
  ["Jul", "July"],
  ["Aug", "August"],
  ["Sep", "September"],
  ["Oct", "October"],
  ["Nov", "November"],
  ["Dec", "December"],
] as const;

/** A name as the last value is cased: `MON`, `mon` or `Mon`. */
function caseAs(word: string, like: string): string {
  if (like === like.toUpperCase() && like !== like.toLowerCase()) return word.toUpperCase();
  if (like === like.toLowerCase()) return word.toLowerCase();
  return word;
}

/**
 * Weekdays or months as a fill goes on with them (Iter 3B): every value one of the list's names, short or long, mixed
 * or not, in the last value's case and the form its names last say; one name steps by one, two or more by their own
 * step. `at(k)` is the name `k` past the last value. Null for anything else.
 */
export function namedSeries(values: readonly string[]): { at: (k: number) => string } | null {
  if (!values.length) return null;
  for (const list of [WEEKDAYS, MONTHS]) {
    // Each name's form: `long`, `short`, or null for one that is both (May).
    const forms = values.map((v) => {
      const t = v.trim().toLowerCase();
      const i = list.findIndex((n) => n[0].toLowerCase() === t || n[1].toLowerCase() === t);
      if (i < 0) return null;
      const short = list[i]![0].toLowerCase() === t;
      const long = list[i]![1].toLowerCase() === t;
      return { i, form: short && long ? null : long };
    });
    if (forms.some((f) => !f)) continue;
    const idx = forms.map((f) => f!.i);
    const n = list.length;
    const step = idx.length >= 2 ? (((idx[1]! - idx[0]!) % n) + n) % n || n : 1;
    for (let k = 2; k < idx.length; k++) if ((((idx[k]! - idx[k - 1]!) % n) + n) % n !== step % n) return null;
    // The form the series goes on in is its last name's that says one (`May, June` → July; `Jan, February` → March),
    // short when none does; the case is the last name's too.
    const like = values[values.length - 1]!.trim();
    const long = [...forms].reverse().find((f) => f!.form !== null)?.form ?? false;
    const last = idx[idx.length - 1]!;
    return { at: (k) => caseAs(list[(((last + step * k) % n) + n) % n]![long ? 1 : 0], like) };
  }
  return null;
}

/**
 * A cell's look as `xlsx_set_cell_style` writes it, from the projection's format (and its number format): what a fill
 * copies onto the cells it writes. A plain cell (no format of its own) is the default look, so a fill over formatted
 * cells clears them as Sheets and Excel do; a cell in the workbook's default font writes that font (`base`, Review 1
 * M2a: the op patches, so a font left out would keep the target's own). Its borders are `bordersFromCss`'s first line;
 * the rest go in ops of their own.
 */
export function styleFromCss(css: Record<string, string | number> | undefined, numberFormat: string | undefined, base?: Record<string, string | number>): CellStyle {
  const c = css ?? {};
  const deco = String(c.textDecoration ?? "");
  const h = alignOf(c);
  const out: CellStyle = {
    bold: Number(c.fontWeight ?? 400) >= 600 || String(c.fontWeight) === "bold",
    italic: c.fontStyle === "italic",
    underline: deco.includes("underline"),
    strike: deco.includes("line-through"),
    font_color: (colorInput(c.color, "#000000").slice(1) || "000000").toUpperCase(),
    fill_color: fillOf(c)?.slice(1).toUpperCase() ?? "none",
    horizontal: h ?? "general",
    vertical: valignOfFile(c),
    wrap_text: wrapOf(c),
    number_format: numberFormat || "General",
  };
  const font = cellFont(c, base);
  if (font.family) out.font_family = font.family;
  if (font.sizePt) out.font_size = font.sizePt;
  out.border = bordersFromCss(c)[0]!;
  return out;
}

const EDGES = ["top", "right", "bottom", "left"] as const;
const EDGE_CSS = { top: "borderTop", right: "borderRight", bottom: "borderBottom", left: "borderLeft" } as const;

/** One edge's line as the projection draws it (`1px dashed #C00000`), as the engine names it: dotted reads as dashed. */
export function edgeLine(css: string | number | undefined): { style: "thin" | "medium" | "dashed"; color?: string } {
  const v = String(css ?? "");
  const color = /#([0-9a-f]{6})/i.exec(v)?.[1]?.toUpperCase();
  const style = /\b(dashed|dotted)\b/i.test(v) ? "dashed" : (parseFloat(v) || 0) >= 2 ? "medium" : "thin";
  return color ? { style, color } : { style };
}

/**
 * A cell's borders as `xlsx_set_cell_style` writes them, one per line its edges are drawn in (Review 1 M2b): a dashed
 * edge stays dashed, and edges of another colour or weight keep their own. The first also clears the edges not drawn;
 * a cell with none clears all four.
 */
export function bordersFromCss(css: Record<string, string | number> | undefined): CellBorderStyle[] {
  const c = css ?? {};
  const drawn = bordersOf(c);
  const lines = new Map<string, CellBorderStyle>();
  for (const side of EDGES) {
    if (!drawn[side]) continue;
    const line = edgeLine(c[EDGE_CSS[side]]);
    const key = `${line.style} ${line.color ?? ""}`;
    const b = lines.get(key) ?? { ...line };
    b[side] = true;
    lines.set(key, b);
  }
  const out = [...lines.values()];
  if (!out.length) return [{ style: "none" }];
  for (const side of EDGES) if (!drawn[side]) out[0]![side] = false;
  return out;
}

/**
 * The merged ranges a fill's new cells meet (Iter 3B): a fill never writes into or across a merge (it would split it, or
 * write a cell the merge covers), so one that meets any is refused whole.
 */
export function fillMeetsMerges(source: Sel, target: Sel, merges: readonly Sel[]): Sel[] {
  const s = ordered(source);
  const t = ordered(target);
  return merges.filter((m) => {
    if (!(m.r0 <= t.r1 && t.r0 <= m.r1 && m.c0 <= t.c1 && t.c0 <= m.c1)) return false;
    const inSource = m.r0 >= s.r0 && m.r1 <= s.r1 && m.c0 >= s.c0 && m.c1 <= s.c1;
    return !inSource;
  });
}

/** Find's options (Iter 3B): case, the whole cell, and formulas' text rather than what cells show. */
export interface FindOpts {
  matchCase: boolean;
  whole: boolean;
  formulas: boolean;
}

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * What a cell's input becomes when `query` is replaced by `by` (Iter 3B), null when it holds no match or is kept as it
 * is: with Formulas off a formula cell is never rewritten (what it shows is its result, not its text), and the whole
 * cell must match when Entire cell is on. The new input is what is typed: a number stays a number, `=` a formula; a
 * text held as text (`'007`, `'TRUE`, `'=A1`, as `reentryInput` writes it) stays text (Review 1 P2-1).
 */
export function replaceInput(input: string, query: string, by: string, opts: FindOpts): string | null {
  if (!query) return null;
  const formula = input.startsWith("=") && input.length > 1;
  if (formula && !opts.formulas) return null;
  const quoted = !formula && input.startsWith("'");
  const text = quoted ? input.slice(1) : input;
  const put = (out: string) => (quoted ? reentryInput(out, true) : out);
  if (opts.whole) {
    const same = opts.matchCase ? text === query : text.toLowerCase() === query.toLowerCase();
    return same && by !== text ? put(by) : null;
  }
  const re = new RegExp(escapeRe(query), opts.matchCase ? "g" : "gi");
  if (!re.test(text)) return null;
  const out = text.replace(new RegExp(escapeRe(query), opts.matchCase ? "g" : "gi"), () => by);
  return out === text ? null : put(out);
}

/**
 * Whether a found cell is kept by Replace because what it shows is not what it holds (Review 1 P2-2): the engine's Find
 * matches a constant by its formatted text (a date `2025-03-01`, a `50%`; Formulas on or off, `office-engine` 0.23.1),
 * while Replace would rewrite its raw value (the serial `45717`), so it is skipped rather than silently changed. A text
 * cell, or a number shown as typed, is not kept; a formula is Replace's own call (its text with Formulas on, else kept).
 */
export function shownDiffers(input: string, shown: string | undefined): boolean {
  if (shown === undefined) return false;
  if (input.startsWith("=") && input.length > 1) return false;
  const raw = input.startsWith("'") ? input.slice(1) : input;
  return raw !== shown;
}

const NUMBER_HELD = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i;

/**
 * Why Replace keeps a found cell, for its words (Review 2 nit): `unread`, a cell on another sheet that could not be
 * read; `changed`, a cell that is no longer what was found (edited since the search): a text, or a number the sheet in
 * view now draws otherwise than Find matched it (`now`, Wave 5C m4); `formatted`, a number shown otherwise than it is
 * held (a date, a percent, a currency, a unit, a year, thousands scaled, a negative drawn red with no sign). Changed is
 * said only on that evidence, never from the shape of the text shown (Review 1 P2-1): with no drawn text to compare
 * (a cell not drawn, another sheet's), a number is formatted. Null when what it shows is what it holds.
 */
export function keptFor(input: string | null, shown: string | undefined, now?: string): "unread" | "formatted" | "changed" | null {
  if (input === null) return "unread";
  if (!shownDiffers(input, shown)) return null;
  if (!NUMBER_HELD.test(input)) return "changed";
  return now !== undefined && now.trim() !== shown!.trim() ? "changed" : "formatted";
}

/**
 * Where a function's hint goes (Review 1 M7), from its box as drawn under its field (`pop`), the field's and the area
 * it is seen in (the grid's scroller for a cell's, the window cut to the file's canvas for the formula bar's, as
 * `clipArea` cuts it): under the field, or over it when it would pass the area's foot and there is more room above;
 * moved in by `dx` to keep `edge` px inside the area's sides, never past its start; `room` the height it may take
 * there. CSS px, as `getBoundingClientRect` gives them.
 */
export function hintPlace(
  pop: { left: number; width: number; height: number },
  field: { top: number; bottom: number },
  area: { left: number; right: number; top: number; bottom: number },
  gap = 4,
  edge = 8,
): { up: boolean; dx: number; room: number } {
  const below = area.bottom - field.bottom - gap - edge;
  const above = field.top - area.top - gap - edge;
  const up = pop.height > below && above > below;
  const dx = Math.max(Math.min(0, area.right - edge - (pop.left + pop.width)), area.left + edge - pop.left);
  return { up, dx: Math.round(dx), room: Math.max(0, Math.floor(up ? above : below)) };
}

/**
 * The scroll a list needs to show one of its options whole (Wave 5C m2a, Review 1 P2-2): unchanged when it is in view,
 * else the least move that brings it in, never past the list's ends. The list alone scrolls, never the grid it is in.
 */
export function scrollToShow(list: { scrollTop: number; clientHeight: number; scrollHeight: number }, opt: { top: number; height: number }, pad = 4): number {
  const most = Math.max(0, list.scrollHeight - list.clientHeight);
  let to = list.scrollTop;
  if (opt.top - pad < to) to = opt.top - pad;
  else if (opt.top + opt.height + pad > to + list.clientHeight) to = opt.top + opt.height + pad - list.clientHeight;
  return Math.min(most, Math.max(0, Math.round(to)));
}

/** A box on screen: CSS px, as `getBoundingClientRect` gives them. */
export interface HintArea {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/**
 * The part of `area` that `clip` leaves seen (Wave 5C m2b: the window cut to the file's canvas, so a Side Panel's or a
 * Compare side's narrow pane keeps its hint inside it); `area` itself when there is no clip, or none of it is seen.
 */
export function clipArea(area: HintArea, clip?: HintArea | null): HintArea {
  if (!clip) return area;
  const cut = { left: Math.max(area.left, clip.left), top: Math.max(area.top, clip.top), right: Math.min(area.right, clip.right), bottom: Math.min(area.bottom, clip.bottom) };
  return cut.right > cut.left && cut.bottom > cut.top ? cut : area;
}

/**
 * A hint's place measured on screen, in the hint's own CSS px under a CSS zoom `z` (Wave 5C m1): a cell's hint sits in
 * the zoomed grid, where `--ss-hint-dx` and `--ss-hint-room` are scaled by the zoom again, so they are set divided by
 * it. A zoom that is not a positive number is taken as none.
 */
export function zoomHintPlace(at: { up: boolean; dx: number; room: number }, z: number): { up: boolean; dx: number; room: number } {
  const k = Number.isFinite(z) && z > 0 ? z : 1;
  if (k === 1) return at;
  return { up: at.up, dx: Math.round(at.dx / k), room: Math.max(0, Math.floor(at.room / k)) };
}

/** Where a grid press puts a reference in a formula being typed (Iter 3B): at the caret, or over the reference before it. */
export interface RefSpot {
  start: number;
  end: number;
}

const REF_AFTER = /[=(,+\-*/^&<>:;\s]$/;
/** Whether a formula's text up to here ends inside a text in quotes (an odd count of `"`; `""` inside one is two). */
const inQuotes = (head: string) => (head.match(/"/g)?.length ?? 0) % 2 === 1;
const REF_TOKEN = /(?:'(?:[^']|'')+'!|[A-Za-z_][\w.]*!)?\$?[A-Za-z]{1,3}\$?\d{1,7}(?::\$?[A-Za-z]{1,3}\$?\d{1,7})?$/;

/**
 * Whether a press on the grid while a formula is typed picks a reference (Iter 3B), and where it goes: a formula
 * (`=` first) whose caret stands after an operator, `(`, `,`, `:` or `=` takes it at the caret; one whose caret ends a
 * reference that stands after one of those has that reference replaced (a second press or a drag moves it). Null
 * otherwise: the press commits the formula and moves, as ever.
 */
export function refSpot(text: string, caret: number): RefSpot | null {
  if (!text.startsWith("=") || caret < 1 || caret > text.length) return null;
  const head = text.slice(0, caret);
  // Inside a text in quotes (`="Total `) a press is no reference (Review 1 M6): an odd count of quotes before the caret.
  if (inQuotes(head)) return null;
  if (REF_AFTER.test(head)) return { start: caret, end: caret };
  const tok = REF_TOKEN.exec(head);
  if (tok && REF_AFTER.test(head.slice(0, caret - tok[0].length))) return { start: caret - tok[0].length, end: caret };
  return null;
}

/** A reference put in at a spot: the new text and the caret after it. */
export function putRef(text: string, spot: RefSpot, ref: string): { text: string; caret: number } {
  return { text: text.slice(0, spot.start) + ref + text.slice(spot.end), caret: spot.start + ref.length };
}

/** The colours a formula's references are drawn in on the grid, in order (they repeat). */
export const REF_COLORS = 6;

/**
 * The references a formula names on its own sheet (Iter 3B), each with its colour's index, in order: what the grid
 * outlines while the formula is typed. Text in quotes, other sheets and names are left out.
 */
export function formulaRefs(text: string): { sel: Sel; color: number }[] {
  if (!text.startsWith("=")) return [];
  const out: { sel: Sel; color: number }[] = [];
  const body = text.slice(1).replace(/"(?:[^"]|"")*"/g, (m) => " ".repeat(m.length));
  const re = /('(?:[^']|'')+'!|[A-Za-z_][\w.]*!)?(\$?[A-Za-z]{1,3}\$?\d{1,7})(?::(\$?[A-Za-z]{1,3}\$?\d{1,7}))?(?![\w(!])/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(body))) {
    const before = m.index > 0 ? body[m.index - 1]! : "";
    if (m[1] || /[\w.$]/.test(before)) continue;
    const sel = a1Sel(m[3] ? `${m[2]}:${m[3]}` : m[2]!.replace(/\$/g, ""));
    if (!sel) continue;
    out.push({ sel, color: out.length % REF_COLORS });
  }
  return out;
}

/** The functions a formula's hint offers (Iter 3B): IronCalc's everyday ones, each with its arguments as Sheets shows them. */
export const FORMULA_FUNCTIONS: readonly { name: string; args: string }[] = [
  { name: "SUM", args: "value1, [value2, …]" },
  { name: "AVERAGE", args: "value1, [value2, …]" },
  { name: "COUNT", args: "value1, [value2, …]" },
  { name: "COUNTA", args: "value1, [value2, …]" },
  { name: "MIN", args: "value1, [value2, …]" },
  { name: "MAX", args: "value1, [value2, …]" },
  { name: "IF", args: "condition, if_true, [if_false]" },
  { name: "IFS", args: "condition1, value1, …" },
  { name: "SUMIF", args: "range, criterion, [sum_range]" },
  { name: "COUNTIF", args: "range, criterion" },
  { name: "VLOOKUP", args: "key, range, index, [sorted]" },
  { name: "INDEX", args: "reference, row, [column]" },
  { name: "MATCH", args: "key, range, [type]" },
  { name: "ROUND", args: "value, [places]" },
  { name: "ABS", args: "value" },
  { name: "CONCAT", args: "value1, value2" },
  { name: "LEFT", args: "text, [count]" },
  { name: "RIGHT", args: "text, [count]" },
  { name: "LEN", args: "text" },
  { name: "TRIM", args: "text" },
  { name: "TODAY", args: "" },
  { name: "NOW", args: "" },
];

/** The function name being typed at the caret of a formula (after `=`, `(`, `,` or an operator), and where it starts. */
export function functionAt(text: string, caret: number): { prefix: string; start: number } | null {
  if (!text.startsWith("=")) return null;
  const head = text.slice(0, caret);
  const m = /([A-Za-z][A-Za-z0-9.]*)$/.exec(head);
  if (!m) return null;
  const start = caret - m[1]!.length;
  if (!REF_AFTER.test(head.slice(0, start))) return null;
  // Text in quotes is not a formula's words: an odd count of quotes before it means the caret is inside one.
  if (inQuotes(head.slice(0, start))) return null;
  return { prefix: m[1]!, start };
}

/** The functions a prefix may be (most 6), those it begins first; none for a prefix that is already a cell reference. */
export function functionHints(prefix: string): { name: string; args: string }[] {
  if (!prefix || /^[A-Za-z]{1,3}\d+$/.test(prefix)) return [];
  const p = prefix.toUpperCase();
  return FORMULA_FUNCTIONS.filter((f) => f.name.startsWith(p) && f.name !== p).slice(0, 6);
}

/** A function taken from the hint: its name and `(` over the prefix typed, the caret inside the brackets. */
export function putFunction(text: string, at: { prefix: string; start: number }, name: string): { text: string; caret: number } {
  const end = at.start + at.prefix.length;
  const rest = text.slice(end);
  const open = rest.startsWith("(") ? "" : "(";
  return { text: `${text.slice(0, at.start)}${name}${open}${rest}`, caret: at.start + name.length + 1 };
}

/**
 * Iter 2C R3: how each merge against frozen panes is drawn, once a merge (never a rule twice when merges share a
 * boundary): loose on an axis it runs past (`top`/`left`), else the rule on the edges it shares with the panes' last row
 * or column (`shadow`, `none` for none).
 */
export function freezeMergeRules(merges: readonly Sel[], f: { rows: number; cols: number }): Map<string, { top: boolean; left: boolean; shadow: string }> {
  const fm = freezeMerges(merges, f);
  const out = new Map<string, { top: boolean; left: boolean; shadow: string }>();
  for (const m of merges) {
    const key = `${m.r0}:${m.c0}`;
    if (out.has(key)) continue;
    const top = fm.looseTop.includes(m);
    const left = fm.looseLeft.includes(m);
    if (top || left) {
      out.set(key, { top, left, shadow: "none" });
      continue;
    }
    if (m.r0 >= f.rows && m.c0 >= f.cols) continue;
    const bottom = fm.ruleBottom.includes(m);
    const right = fm.ruleRight.includes(m);
    out.set(key, { top: false, left: false, shadow: bottom && right ? "inset -2px -2px 0 var(--sheet-freeze)" : bottom ? "inset 0 -2px 0 var(--sheet-freeze)" : right ? "inset -2px 0 0 var(--sheet-freeze)" : "none" });
  }
  return out;
}

/** Iter 2C R1: a selection of one cell a merge covers is the merge, anchored on its top-left (a programmatic pick too). */
export function anchorToMerge(s: Sel, merges: readonly Sel[]): Sel {
  if (s.r0 !== s.r1 || s.c0 !== s.c1) return s;
  const m = mergeAt(merges, s.r0, s.c0);
  return m && (m.r0 !== m.r1 || m.c0 !== m.c1) ? { ...m } : s;
}
