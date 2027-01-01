// Formula results for the built-in spreadsheet editor. IronCalc (`@ironcalc/wasm-xlsx`) is used to calculate only: it
// reads the workbook's bytes in a worker of its own (`ironcalc.worker.ts`) and says what each formula evaluates to. It
// never writes a file (`toXlsx()` is never called): the results go back into the file as the formula cells' cached
// values (`<v>`) through `crates/office`'s surgical `xlsx_set_formula_caches`, which changes nothing else, byte for byte.
//
// Two halves, both framework-free so they are tested with no page:
// - `CalcCore`, run in the worker: the resident model, the formula cells it found, the results the file already
//   caches, and which results to write (changed ones only, never one IronCalc cannot compute over a valid cache).
// - `IronCalcBridge`, on the main thread: the session's post-apply pass (`editSession.ts`) and the read-only projection
//   of a workbook that asks to be recalculated on open. Lazy: a workbook without formulas never starts the worker.

import type { PostApply, PostApplyContext, SessionView } from "./editSession";
import type { CellValue, DocumentInspection, OfficePatch, OperationOutcome } from "./officeTypes";

/** Most results one `xlsx_set_formula_caches` writes (`crates/office` `MAX_CACHE_ENTRIES`). */
export const MAX_CACHE_ENTRIES = 20_000;
/** How long one recalculation may take before the worker is ended and the edit kept without fresh results. */
export const RECALC_TIMEOUT_MS = 5_000;
/** Recalculations in a row that may fail (timeouts, crashes) before the bridge stops trying for this file. */
export const RECALC_MOST_FAILURES = 2;

/** The error values Excel writes (`crates/office` `FORMULA_ERRORS`): IronCalc's others (`#N/IMPL!`, `#CIRC!`, `#ERROR!`) are never written. */
export const FORMULA_ERRORS: ReadonlySet<string> = new Set(["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#GETTING_DATA", "#SPILL!", "#CALC!", "#FIELD!", "#BLOCKED!", "#CONNECT!", "#BUSY!", "#UNKNOWN!", "#PYTHON!"]);

/**
 * What IronCalc answers for what it cannot calculate (Excel-only functions, `_xlfn.*`, dynamic arrays it does not
 * spill): never written over a cached result that is not an error, so a file Excel calculated keeps Excel's values.
 */
export const PROTECTED_ERRORS: ReadonlySet<string> = new Set(["#NAME?", "#SPILL!", "#CALC!"]);

/** One recalculated result: a sheet by name, a cell in A1. */
export interface CacheEntry {
  sheet: string;
  cell: string;
  value: CellValue;
}

/** A cell typed into (`null`: cleared), as IronCalc takes input. */
export interface CellEdit {
  sheet: string;
  cell: string;
  input: string | null;
}

/** Where a sheet's formulas may be: its used range and how many the file has. */
export interface SheetScan {
  name: string;
  range: string | null;
  formulas: number;
}

export interface RecalcRequest {
  /** The bytes' hash (`base_hash`): the model is keyed by it. */
  key: string;
  /** The hash of the bytes the edits were applied on: edits are applied incrementally when the model holds those. */
  prevKey: string | null;
  bytes: Uint8Array;
  /**
   * The bytes the edits were applied on, when the model may not hold them: read first, so the results IronCalc
   * already disagrees with (before anyone edited anything) are known and kept as the file has them.
   */
  prevBytes?: Uint8Array | null;
  /** Where `prevBytes`' formulas are (its own inspection's). */
  prevSheets?: SheetScan[] | null;
  sheets: SheetScan[];
  /** The cells typed into since `prevKey`; null when the workbook changed otherwise (it is read again). */
  edits: CellEdit[] | null;
}

export interface RecalcResult {
  entries: CacheEntry[];
  mode: "incremental" | "reload";
  /** More results changed than one operation writes: the rest are left to the next open's full calculation. */
  truncated: boolean;
  /** Some result IronCalc gives otherwise than the file was kept back (one it cannot calculate, or no plain value). */
  heldBack?: boolean;
}

// ------------------------------------------------------------------------------------------------- A1

/** 1-based row and column of an A1 address (`$` allowed), or null. */
export function parseA1(a1: string): { row: number; col: number } | null {
  const m = /^\$?([A-Za-z]{1,3})\$?([1-9]\d{0,6})$/.exec(a1.trim());
  if (!m) return null;
  let col = 0;
  for (const ch of m[1]!.toUpperCase()) col = col * 26 + (ch.charCodeAt(0) - 64);
  const row = Number(m[2]);
  return col <= 16_384 && row <= 1_048_576 ? { row, col } : null;
}

/** A1 of a 1-based row and column. */
export function toA1(row: number, col: number): string {
  let n = col;
  let s = "";
  while (n > 0) {
    const r = (n - 1) % 26;
    s = String.fromCharCode(65 + r) + s;
    n = Math.floor((n - 1) / 26);
  }
  return `${s}${row}`;
}

/** The corners of `A1:D20` (or of one cell), 1-based. */
export function parseRange(range: string): { r0: number; c0: number; r1: number; c1: number } | null {
  const [a, b = a] = range.split(":");
  const p = parseA1(a ?? "");
  const q = parseA1(b ?? "");
  if (!p || !q) return null;
  return { r0: Math.min(p.row, q.row), c0: Math.min(p.col, q.col), r1: Math.max(p.row, q.row), c1: Math.max(p.col, q.col) };
}

// ------------------------------------------------------------------------------------------------- the worker's half

/** The part of IronCalc's `Model` the calculation uses (calculate and read; no export). */
export interface CalcModel {
  free(): void;
  evaluate(): void;
  getWorksheetsProperties(): { name: string }[];
  getCellType(sheet: number, row: number, column: number): number;
  getCellContent(sheet: number, row: number, column: number): string;
  getFormattedCellValue(sheet: number, row: number, column: number): string;
  getCellArrayStructure(sheet: number, row: number, column: number): unknown;
  getColumnsWithData(sheet: number, row: number): Int32Array | number[];
  setUserInput(sheet: number, row: number, column: number, input: string): void;
  pauseEvaluation(): void;
  resumeEvaluation(): void;
  rangeClearContents(sheet: number, startRow: number, startColumn: number, endRow: number, endColumn: number): void;
  updateRangeStyle(range: { sheet: number; row: number; column: number; width: number; height: number }, stylePath: string, value: string): void;
}

/** IronCalc's cell types (`getCellType`). */
const T_NUMBER = 1;
const T_TEXT = 2;
const T_BOOL = 4;
const T_ERROR = 16;
/**
 * A number shown with fifteen significant digits, read back as the number: IronCalc gives no raw value, and a format
 * of the file (`$1,234.50`, `45%`) must never become the cached value.
 */
const RAW_FORMAT = "0.00000000000000E+00";
/** What a number shows in `RAW_FORMAT` (`3.33333333333333E-01`, IronCalc's `1.00000000000000E-00` included). */
const RAW_SHOWN = /^-?\d\.\d{14}E[-+]\d+$/;
const EMPTY: CellValue = { type: "empty" };

/**
 * Whether a formula, as IronCalc gives it back (`getCellContent`), calls a function IronCalc does not know: it writes
 * the names it knows in capitals (`SUM(`, `XLOOKUP(`) and lower-cases the others (`_xlfn.foobar(`). Text in quotes,
 * quoted sheet names and structured references are not looked into.
 */
export function callsUnknownFunction(formula: string): boolean {
  let plain = "";
  for (let i = 0; i < formula.length; i++) {
    const ch = formula[i]!;
    if (ch === '"' || ch === "'") {
      let j = i + 1;
      while (j < formula.length && !(formula[j] === ch && formula[j + 1] !== ch)) j += formula[j] === ch ? 2 : 1;
      plain += " ";
      i = j;
      continue;
    }
    if (ch === "[") {
      let depth = 0;
      let j = i;
      for (; j < formula.length; j++) {
        if (formula[j] === "[") depth++;
        else if (formula[j] === "]" && --depth === 0) break;
      }
      plain += " ";
      i = j;
      continue;
    }
    plain += ch;
  }
  for (const m of plain.matchAll(/([A-Za-z_][A-Za-z0-9_.]*)\s*\(/g)) if (/[a-z]/.test(m[1]!)) return true;
  return false;
}

/** Whether two results are the same (numbers to within decimal round-trip noise, as `crates/office` compares). */
export function sameValue(a: CellValue, b: CellValue): boolean {
  if (a.type !== b.type) return false;
  if (a.type === "number" && b.type === "number") return a.value === b.value || Math.abs(a.value - b.value) <= 1e-12 * Math.max(Math.abs(a.value), Math.abs(b.value));
  return a.type === "empty" || (a as { value: unknown }).value === (b as { value: unknown }).value;
}

/** A cell's array shape that holds its formula: one cell, or the top-left of an array or a spill. */
function anchors(shape: unknown): boolean {
  if (shape === "SingleCell") return true;
  return typeof shape === "object" && shape !== null && ("DynamicAnchor" in shape || "ArrayAnchor" in shape);
}

/** The resident model and what it knows, in the worker. One per worker; `dispose` frees the model. */
export class CalcCore {
  private model: CalcModel | null = null;
  private key: string | null = null;
  private names: string[] = [];
  /** Formula cells, `sheet:row:col` (1-based). */
  private formulas = new Set<string>();
  /** What the file caches for each formula cell (empty for one just typed). */
  private stored = new Map<string, CellValue>();
  /** Cells shown in `RAW_FORMAT` already. */
  private raw = new Set<string>();
  /** The results last sent, by `Sheet!A1`, written into `stored` once they are in the file (`commit`). */
  private sent = new Map<string, { k: string; value: CellValue }>();
  /**
   * Results IronCalc disagrees with the file on before anything was edited (an Excel-only function, even inside
   * `IFERROR`; an array it does not spill): `Sheet!A1` → the formula they were seen with. Never written while the
   * formula is the same; kept across reloads (an edited or moved formula is no longer guarded).
   */
  private guarded = new Map<string, string>();

  constructor(private readonly load: (bytes: Uint8Array) => CalcModel) {}

  /** The model holds the bytes keyed so. */
  get current(): string | null {
    return this.key;
  }

  recalc(req: RecalcRequest): RecalcResult {
    let mode: RecalcResult["mode"] = "reload";
    const incremental = !!req.edits && req.prevKey !== null;
    if (incremental && req.prevBytes && this.key !== req.prevKey) {
      // The bytes before the edit: what the file caches, and where IronCalc already disagrees with it.
      this.reload(req.prevBytes, req.prevSheets ?? req.sheets);
      this.model!.evaluate();
      this.guard();
      this.key = req.prevKey;
    }
    if (this.model && incremental && this.key === req.prevKey && this.applyEdits(req.edits!)) mode = "incremental";
    else this.reload(req.bytes, req.sheets);
    const m = this.model!;
    m.evaluate();
    this.key = req.key;
    this.sent.clear();
    const entries: CacheEntry[] = [];
    let truncated = false;
    let heldBack = false;
    for (const k of this.formulas) {
      const [s, r, c] = k.split(":").map(Number) as [number, number, number];
      const now = this.read(s, r, c);
      if (!now) {
        heldBack = true;
        continue;
      }
      const had = this.stored.get(k) ?? EMPTY;
      if (sameValue(now, had)) continue;
      if (now.type === "error" && (!FORMULA_ERRORS.has(now.value) || (PROTECTED_ERRORS.has(now.value) && had.type !== "empty" && had.type !== "error"))) {
        heldBack = true;
        continue;
      }
      const where = `${this.names[s]!}!${toA1(r, c)}`;
      const seen = this.guarded.get(where);
      if (seen !== undefined) {
        if (seen === m.getCellContent(s, r, c)) {
          heldBack = true;
          continue;
        }
        this.guarded.delete(where);
      }
      if (entries.length >= MAX_CACHE_ENTRIES) {
        truncated = true;
        break;
      }
      entries.push({ sheet: this.names[s]!, cell: toA1(r, c), value: now });
      this.sent.set(where, { k, value: now });
    }
    return { entries, mode, truncated, heldBack };
  }

  /**
   * The results sent are in the file now (`written`), but for those left out (`dropped`, `Sheet!A1`), or none are;
   * the model is keyed by the bytes it matches.
   */
  commit(written: boolean, key: string | null, dropped: readonly string[] = []): void {
    if (written) {
      const skip = new Set(dropped);
      for (const [where, { k, value }] of this.sent) if (!skip.has(where)) this.stored.set(k, value);
    }
    this.sent.clear();
    if (key !== null && this.key !== null) this.key = key;
  }

  /**
   * After evaluating bytes no one has edited: the results IronCalc disagrees with the file's own on, where the
   * formula calls a function IronCalc does not know (an Excel-only one, even inside `IFERROR`). A stale cache of a
   * formula IronCalc knows whole (`SUM`, `TODAY()`) is not guarded: its fresh result is the right one.
   */
  private guard(): void {
    const m = this.model!;
    for (const k of this.formulas) {
      const had = this.stored.get(k) ?? EMPTY;
      if (had.type === "empty" || had.type === "error") continue;
      const [s, r, c] = k.split(":").map(Number) as [number, number, number];
      const formula = m.getCellContent(s, r, c);
      if (!callsUnknownFunction(formula)) continue;
      const now = this.read(s, r, c);
      if (now && sameValue(now, had)) continue;
      this.guarded.set(`${this.names[s]!}!${toA1(r, c)}`, formula);
    }
  }

  /** Frees the model (the guarded results stay: they are the file's, not the model's). */
  dispose(): void {
    this.model?.free();
    this.model = null;
    this.key = null;
    this.formulas.clear();
    this.stored.clear();
    this.raw.clear();
    this.sent.clear();
  }

  private reload(bytes: Uint8Array, sheets: readonly SheetScan[]): void {
    this.dispose();
    const m = this.load(bytes);
    this.model = m;
    this.names = m.getWorksheetsProperties().map((p) => p.name);
    this.names.forEach((name, s) => {
      const scan = sheets.find((x) => x.name === name);
      const range = scan?.range ? parseRange(scan.range) : null;
      if (!scan || !range || scan.formulas <= 0) return;
      let found = 0;
      for (let r = range.r0; r <= range.r1 && found < scan.formulas; r++) {
        for (const c of m.getColumnsWithData(s, r)) {
          if (c < range.c0 || c > range.c1) continue;
          if (!m.getCellContent(s, r, c).startsWith("=") || !anchors(m.getCellArrayStructure(s, r, c))) continue;
          const k = `${s}:${r}:${c}`;
          this.formulas.add(k);
          // Read before evaluating: IronCalc keeps the file's cached results until then (a formula with none reads
          // as its own `#ERROR!`).
          const had = this.read(s, r, c);
          this.stored.set(k, !had || (had.type === "error" && !FORMULA_ERRORS.has(had.value)) ? EMPTY : had);
          found++;
        }
      }
    });
  }

  /** Types the edits into the model; false when one names a sheet it does not have (then it is read again). */
  private applyEdits(edits: readonly CellEdit[]): boolean {
    const m = this.model!;
    const at = edits.map((e) => ({ e, s: this.names.indexOf(e.sheet), p: parseA1(e.cell) }));
    if (at.some((x) => x.s < 0 || !x.p)) return false;
    // One evaluation for the whole batch (`recalc` evaluates), not one per input.
    m.pauseEvaluation();
    try {
      for (const { e, s, p } of at) {
        const k = `${s}:${p!.row}:${p!.col}`;
        if (e.input === null) m.rangeClearContents(s, p!.row, p!.col, p!.row, p!.col);
        else m.setUserInput(s, p!.row, p!.col, e.input);
        // Typing gives the cell a format of IronCalc's choosing (a date's, a currency's): it is read raw again.
        this.raw.delete(k);
        this.guarded.delete(`${e.sheet}!${toA1(p!.row, p!.col)}`);
        if (e.input !== null && e.input.startsWith("=")) {
          this.formulas.add(k);
          // A new formula is written with no cached result.
          this.stored.set(k, EMPTY);
        } else {
          this.formulas.delete(k);
          this.stored.delete(k);
        }
      }
    } finally {
      m.resumeEvaluation();
    }
    return true;
  }

  /** A result as a typed value (never a formatted one); null for what is not a plain value. */
  private read(s: number, r: number, c: number): CellValue | null {
    const m = this.model!;
    const t = m.getCellType(s, r, c);
    if (t === T_TEXT) return { type: "text", value: m.getFormattedCellValue(s, r, c) };
    if (t === T_BOOL) return { type: "bool", value: m.getFormattedCellValue(s, r, c).toUpperCase() === "TRUE" };
    if (t === T_ERROR) return { type: "error", value: m.getFormattedCellValue(s, r, c) };
    if (t !== T_NUMBER) return null;
    const k = `${s}:${r}:${c}`;
    const rawFormat = () => {
      m.updateRangeStyle({ sheet: s, row: r, column: c, width: 1, height: 1 }, "num_fmt", RAW_FORMAT);
      this.raw.add(k);
    };
    if (!this.raw.has(k)) rawFormat();
    let shown = m.getFormattedCellValue(s, r, c).trim();
    if (shown === "") return EMPTY;
    // Shown otherwise (its format changed since): raw again, never a formatted number parsed.
    if (!RAW_SHOWN.test(shown)) {
      rawFormat();
      shown = m.getFormattedCellValue(s, r, c).trim();
      if (shown === "") return EMPTY;
      if (!RAW_SHOWN.test(shown)) return null;
    }
    const n = Number.parseFloat(shown);
    return Number.isFinite(n) ? { type: "number", value: n } : null;
  }
}

// ------------------------------------------------------------------------------------------------- the main thread's half

/** What IronCalc is typed for each edit operation; null when the batch changes the workbook otherwise. */
export function editsOf(ops: readonly OfficePatch[]): CellEdit[] | null {
  const out: CellEdit[] = [];
  const input = (v: CellValue): string | null => {
    switch (v.type) {
      case "empty":
        return null;
      case "number":
        return String(v.value);
      // A leading `'` keeps any text text, as spreadsheets do.
      case "text":
        return `'${v.value}`;
      case "bool":
        return v.value ? "TRUE" : "FALSE";
      case "error":
        return v.value;
    }
  };
  for (const op of ops) {
    switch (op.op) {
      case "xlsx_set_cell_value":
      case "xlsx_set_cell_formula":
      case "xlsx_clear_cell": {
        if (!("name" in op.sheet)) return null;
        const text = op.op === "xlsx_set_cell_formula" ? `=${op.formula.replace(/^=/, "")}` : op.op === "xlsx_clear_cell" ? null : input(op.value);
        out.push({ sheet: op.sheet.name, cell: op.cell, input: text });
        break;
      }
      // Formats change no result (a result's own format never reaches its cache).
      case "xlsx_set_cell_style":
      case "xlsx_set_number_format":
      case "xlsx_set_formula_caches":
        break;
      default:
        return null;
    }
  }
  return out;
}

/** Whether a batch stages a formula (a workbook without one starts the calculation once it has one). */
export function stagesFormula(ops: readonly OfficePatch[]): boolean {
  return ops.some((o) => o.op === "xlsx_set_cell_formula");
}

/** The sheets to scan for formulas, from an inspection; empty when the workbook has none. */
export function sheetScans(inspection: DocumentInspection): SheetScan[] {
  const wb = inspection.workbook;
  if (inspection.kind !== "xlsx" || !wb) return [];
  return wb.sheets.filter((s) => s.kind === "worksheet").map((s) => ({ name: s.name, range: s.used_range ?? null, formulas: s.formula_count ?? 0 }));
}

/** How many formulas the workbook has (0 for anything not a workbook). */
export function formulaCount(inspection: DocumentInspection): number {
  const wb = inspection.workbook;
  if (inspection.kind !== "xlsx" || !wb) return 0;
  return wb.total_formula_count ?? wb.sheets.reduce((n, s) => n + (s.formula_count ?? 0), 0);
}

/** Whether a view shown read-only should be recalculated first: its file asks to be (`fullCalcOnLoad`) and has formulas. */
export function wantsProjection(view: SessionView): boolean {
  return !view.recalculated && view.inspection.workbook?.full_calc_on_load === true && formulaCount(view.inspection) > 0;
}

/**
 * The cell a refusal of `xlsx_set_formula_caches` names (`'Sales'!B4 is not a formula cell`), as `Sales!B4`, to leave
 * it out and try again; null for any other refusal.
 */
export function refusedCell(message: string): string | null {
  const m = /'((?:[^']|'')+)'!([A-Z]{1,3}[1-9]\d*) (?:is not a formula cell|anchors a data table|holds a rich value|holds an inline string)/.exec(message);
  return m ? `${m[1]!.replace(/''/g, "'")}!${m[2]!}` : null;
}

/**
 * An engine refusal (`wasmClient.ts`'s `OfficeRefusal`, read by shape: this module runs in the calculation worker
 * too, which must not pull in the engine's own client).
 */
function refusalMessage(e: unknown): string | null {
  return e instanceof Error && typeof (e as { code?: unknown }).code === "string" ? e.message : null;
}

/** The calculation worker as the bridge uses it (`ironcalcClient.ts`). */
export interface RecalcClient {
  recalc(req: RecalcRequest): Promise<RecalcResult>;
  /** Starts the worker and IronCalc now, answering nothing: the first recalculation then finds them ready. */
  warm?(): void;
  commit(written: boolean, key: string | null, dropped?: readonly string[]): void;
  dispose(): void;
}

export type BridgeEngine = {
  applyOperationsDetailed(bytes: Uint8Array, batch: { base_hash?: string; ops: OfficePatch[] }): Promise<OperationOutcome>;
  inspectDocument(bytes: Uint8Array): Promise<DocumentInspection>;
};

/** Tries with newly refused cells left out, at most this many times (refused cells are remembered after). */
const MOST_RETRIES = 4;

export class IronCalcBridge {
  private client: RecalcClient | null = null;
  private failures = 0;
  private gone = false;
  /** The bytes (key) the worker's model holds, as far as this side knows; null when unknown. */
  private at: string | null = null;
  /** Cells the engine refused to cache (`Sheet!A1`): never sent again for this file. */
  private refused = new Set<string>();
  /** Bytes whose recalculation failed: not tried again (a read-only redraw of them included). */
  private failed = new Set<string>();

  constructor(
    private readonly engine: BridgeEngine,
    private readonly makeClient: () => RecalcClient,
  ) {}

  /** The worker was started (a workbook with formulas was recalculated) and runs now. */
  get started(): boolean {
    return this.client !== null;
  }

  /** Stopped after `RECALC_MOST_FAILURES` failures in a row, or disposed. */
  get off(): boolean {
    return this.gone || this.failures >= RECALC_MOST_FAILURES;
  }

  /** The session's post-apply pass: fresh formula results written as caches, or null (the view is kept). */
  readonly postApply: PostApply = (view, ctx) => this.recalc(view, ctx);

  /**
   * A read-only view recalculated for display: nothing is staged, the session stays clean. `release`: the worker
   * (and its model) is ended once done, for a view that will not be edited (a card, Compare, an old revision).
   */
  async project(view: SessionView, opts: { release?: boolean } = {}): Promise<SessionView | null> {
    try {
      return await this.recalc(view, { prev: null, ops: [], incremental: false });
    } finally {
      if (opts.release) this.release();
    }
  }

  /**
   * Starts IronCalc ahead of the first edit of an editable workbook with formulas, without waiting for it: the
   * module is fetched and compiled while the person reads, never in the first edit's way.
   */
  warm(view: SessionView): void {
    if (this.off || view.inspection.kind !== "xlsx" || formulaCount(view.inspection) === 0) return;
    (this.client ??= this.makeClient()).warm?.();
  }

  /** Ends the worker and frees its model; the next recalculation starts a fresh one. */
  release(): void {
    this.client?.dispose();
    this.client = null;
    this.at = null;
  }

  /** Frees the model and ends the worker, for good. */
  dispose(): void {
    this.gone = true;
    this.release();
  }

  private async recalc(view: SessionView, ctx: PostApplyContext): Promise<SessionView | null> {
    if (this.off || view.inspection.kind !== "xlsx") return null;
    // Lazy: no worker for a workbook with no formula (until one is staged).
    if (formulaCount(view.inspection) === 0 && !stagesFormula(ctx.ops)) return null;
    const key = view.inspection.base_hash;
    if (this.failed.has(key)) return null;
    const client = (this.client ??= this.makeClient());
    const prev = ctx.incremental ? ctx.prev : null;
    const edits = prev ? editsOf(ctx.ops) : null;
    // The bytes before the edit go along only for edits typed in, when the model may not hold them.
    const before = prev && edits && this.at !== prev.inspection.base_hash ? prev : null;
    let result: RecalcResult;
    try {
      result = await client.recalc({
        key,
        prevKey: prev?.inspection.base_hash ?? null,
        bytes: view.bytes,
        prevBytes: before ? before.bytes : null,
        prevSheets: before ? sheetScans(before.inspection) : null,
        sheets: sheetScans(view.inspection),
        edits,
      });
    } catch {
      this.failures++;
      this.failed.add(key);
      this.at = null;
      return null;
    }
    if (this.gone) return null;
    this.failures = 0;
    const dropped = result.entries.filter((e) => this.refused.has(`${e.sheet}!${e.cell}`)).map((e) => `${e.sheet}!${e.cell}`);
    let entries = result.entries.filter((e) => !this.refused.has(`${e.sheet}!${e.cell}`));
    /** Every result that changed is written with these entries: what the grid may draw of the edit alone. */
    const whole = () => !result.truncated && !result.heldBack && dropped.length === 0;
    if (entries.length === 0) {
      client.commit(true, key, dropped);
      this.at = key;
      return { ...view, recalculated: true, calc: { entries: [], whole: whole() } };
    }
    for (let attempt = 0; ; attempt++) {
      try {
        const ops: OfficePatch[] = [{ op: "xlsx_set_formula_caches", entries: entries.map((e) => ({ sheet: { name: e.sheet }, cell: e.cell, value: e.value })) }];
        const out = await this.engine.applyOperationsDetailed(view.bytes, { base_hash: key, ops });
        const inspection = await this.engine.inspectDocument(out.bytes);
        if (this.gone) return null;
        client.commit(true, inspection.base_hash, dropped);
        this.at = inspection.base_hash;
        return { bytes: out.bytes, inspection, recalculated: true, calc: { entries, whole: whole() } };
      } catch (e) {
        const message = refusalMessage(e);
        const where = message ? refusedCell(message) : null;
        if (where) {
          this.refused.add(where);
          dropped.push(where);
          entries = entries.filter((x) => `${x.sheet}!${x.cell}` !== where);
          if (entries.length > 0 && attempt < MOST_RETRIES) continue;
          if (entries.length === 0) {
            client.commit(true, key, dropped);
            this.at = key;
            return { ...view, recalculated: true, calc: { entries: [], whole: false } };
          }
        }
        // The edit stands without fresh results: the file still recalculates on open.
        client.commit(false, key);
        this.at = key;
        this.failed.add(key);
        return null;
      }
    }
  }
}
