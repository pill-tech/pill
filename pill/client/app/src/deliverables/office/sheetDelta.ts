// A cell edit drawn without opening the workbook again. Opened afresh, a workbook is copied to the drawing engine whole,
// its package read again and every row drawn sent back (tens of milliseconds a cell). Most edits are a few values or
// formulas on the sheet in view: `deltaOf` says what such an edit changed (the cells typed into and the formula results
// recalculated from them), and `patchSheet` types the same into the workbook the engine holds (`xlsx.set`), reads back
// the rows changed alone and keeps every other row the very object it was, so nothing of them is drawn again.
//
// Never a guess: whatever is not certain gives null, and the workbook is opened again whole as before. What the engine
// would read otherwise than the file holds it (text that reads as a date, a number in a percentage cell) is never sent;
// what it gives back is held against what the file holds, cell by cell. Framework-free, so it is tested with no page.

import type { CacheEntry } from "./ironcalcBridge";
import type { SessionView } from "./editSession";
import type { CellValue, DocumentInspection, OfficePatch } from "./officeTypes";
import type { EngineCell, EngineRow } from "./sheetModel";

/** Cells typed into at most, for an edit drawn so. */
export const DELTA_MOST_CELLS = 200;
/** Formula results recalculated from one at most. */
export const DELTA_MOST_RESULTS = 2_000;
/** Results whose own numbers are asked for at most (`asksFor`); an edit that needs more is not drawn alone. */
export const DELTA_MOST_ASKED = 200;
/** Stretches of rows read back one by one at most; past them the rows are read as one block. */
export const DELTA_MOST_RUNS = 16;

/** A cell typed into, 0-based: a value (`empty`: cleared), or a formula without its `=`. */
export type DeltaCell = { r: number; c: number; value: CellValue } | { r: number; c: number; formula: string };

export interface SheetDelta {
  /** The hash of the bytes the edit was made on: the engine must hold those. */
  from: string;
  sheet: string;
  cells: DeltaCell[];
  /** The formula results recalculated from it, on the same sheet. */
  results: { r: number; c: number; value: CellValue }[];
}

const at = (a1: string): { r: number; c: number } | null => {
  const m = /^([A-Z]{1,3})([1-9]\d{0,6})$/.exec(a1);
  if (!m) return null;
  let c = 0;
  for (const ch of m[1]!) c = c * 26 + (ch.charCodeAt(0) - 64);
  return { r: Number(m[2]) - 1, c: c - 1 };
};

const formulasIn = (i: DocumentInspection): number => i.workbook?.total_formula_count ?? (i.workbook?.sheets ?? []).reduce((n, s) => n + (s.formula_count ?? 0), 0);
/** Formulas that fill cells beside their own: what an edit changes is then not told by its results. */
const fillsCells = (i: DocumentInspection): boolean => (i.capabilities?.features ?? []).some((f) => f.feature === "array_formulas" || f.feature === "data_tables");

/** Functions that take ranges and give one value, whatever the range; and those here only with single cells. */
const OVER_RANGES = new Set(["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA", "COUNTBLANK", "PRODUCT", "MEDIAN"]);
const OF_CELLS = new Set(["IF", "IFERROR", "AND", "OR", "NOT", "ROUND", "ROUNDUP", "ROUNDDOWN", "INT", "ABS", "MOD", "SQRT", "POWER", "LEN", "LEFT", "RIGHT", "MID", "TRIM", "UPPER", "LOWER", "CONCATENATE", "ISBLANK", "ISNUMBER", "ISTEXT"]);
const TOKEN = /\s+|"(?:[^"]|"")*"|(?:\d+\.?\d*|\.\d+)(?:E[+-]?\d+)?(?![\w.])|\$?[A-Z]{1,3}\$?[1-9]\d{0,6}(?![\w.(])|[A-Z][A-Z0-9.]*(?=\()|(?:TRUE|FALSE)(?![\w.(])|<>|<=|>=|[-+*/^&=<>%(),:]/iy;

/**
 * Whether a formula gives its own cell one value however it is read: cells of its own sheet, plain functions, and ranges
 * only whole, as an argument of a function over ranges. Anything else (a name, another sheet, an array, `A1:A3*2`, a
 * function not listed) may spill, or read otherwise typed than kept in the file.
 */
export function plainFormula(formula: string): boolean {
  const toks: string[] = [];
  TOKEN.lastIndex = 0;
  while (TOKEN.lastIndex < formula.length) {
    const m = TOKEN.exec(formula);
    if (!m) return false;
    if (m[0].trim()) toks.push(m[0].toUpperCase());
  }
  const cell = (t: string | undefined) => !!t && /^\$?[A-Z]{1,3}\$?\d+$/.test(t);
  const open: string[] = [];
  /** An operand ended just before: the next token is an operator, a comma or a closing parenthesis. */
  let ended = false;
  for (let i = 0; i < toks.length; i++) {
    const t = toks[i]!;
    if (t === "(") {
      if (ended) return false;
      open.push("");
    } else if (toks[i + 1] === "(" && /^[A-Z]/.test(t)) {
      if (ended || !(OVER_RANGES.has(t) || OF_CELLS.has(t))) return false;
      open.push(t);
      i++;
    } else if (t === ")") {
      if (!ended || open.pop() === undefined) return false;
    } else if (t === ",") {
      if (!ended || !open.at(-1)) return false;
      ended = false;
    } else if (t === "%") {
      if (!ended) return false;
    } else if (/^[-+*/^&=<>]+$/.test(t)) {
      if (!ended && t !== "-" && t !== "+") return false;
      ended = false;
    } else if (t === ":") return false;
    else {
      if (ended) return false;
      if (toks[i + 1] === ":") {
        const before = toks[i - 1];
        const after = toks[i + 3];
        if (!cell(t) || !cell(toks[i + 2]) || !OVER_RANGES.has(open.at(-1) ?? "") || (before !== "(" && before !== ",") || (after !== ")" && after !== ",")) return false;
        i += 2;
      }
      ended = true;
    }
    if (t === ")") ended = true;
  }
  return ended && open.length === 0;
}

/**
 * What an edit changed, or null when it is not told by its cells: only values, formulas and clears, on one sheet, every
 * result recalculated from them known, written and on that sheet too. `next` is the view the edit made of `prev`.
 */
export function deltaOf(prev: SessionView, next: SessionView, ops: readonly OfficePatch[]): SheetDelta | null {
  const [was, now] = [prev.inspection, next.inspection];
  if (was.kind !== "xlsx" || now.kind !== "xlsx" || !was.workbook || !now.workbook) return null;
  if (ops.length === 0 || ops.length > DELTA_MOST_CELLS || fillsCells(was) || fillsCells(now)) return null;
  // The engine calculates a workbook that asks for it (`fullCalcOnLoad`, which the first edit sets) whole as it opens it:
  // one opened before that shows the file's own results, and an edit's redraw would not.
  if (formulasIn(now) + formulasIn(was) > 0 && !!was.workbook.full_calc_on_load !== !!now.workbook.full_calc_on_load) return null;
  if (formulasIn(now) > 0 && !next.calc?.whole) return null;
  let sheet: string | null = null;
  const cells = new Map<string, DeltaCell>();
  for (const op of ops) {
    if (op.op !== "xlsx_set_cell_value" && op.op !== "xlsx_set_cell_formula" && op.op !== "xlsx_clear_cell") return null;
    const p = at(op.cell);
    if (!p || !("name" in op.sheet) || (sheet !== null && sheet !== op.sheet.name)) return null;
    sheet = op.sheet.name;
    if (op.op === "xlsx_set_cell_formula") {
      const formula = op.formula.replace(/^=/, "").trim();
      if (!plainFormula(formula)) return null;
      cells.set(op.cell, { ...p, formula });
    } else {
      const value: CellValue = op.op === "xlsx_clear_cell" ? { type: "empty" } : op.value;
      if (value.type === "error") return null;
      cells.set(op.cell, { ...p, value });
    }
  }
  if ((next.calc?.entries.length ?? 0) > DELTA_MOST_RESULTS) return null;
  const results: SheetDelta["results"] = [];
  for (const e of next.calc?.entries ?? []) {
    const p = at(e.cell);
    // Another sheet's results, or an array that did not fit: drawn from the file.
    if (!p || e.sheet !== sheet || (e.value.type === "error" && /^#(SPILL|CALC)!$/.test(e.value.value))) return null;
    results.push({ ...p, value: e.value });
  }
  return { from: was.base_hash, sheet: sheet!, cells: [...cells.values()], results };
}

/** Text of the characters numbers, amounts, percentages, dates and times are typed in alone, a digit among them. */
const NUMBERISH = /^(?=.*\d)[\d\s.,:%/+\-ET$€£¥₫₩₹₽₱฿]+$/i;

/**
 * What to type into the drawing engine for its cell to hold what the file's does, in a cell of number format `format`;
 * null where it would read anything typed as something else (it reads text as a person's: a date, `50` in a percentage
 * cell as 50%).
 */
export function engineInput(cell: DeltaCell, format: string): string | null {
  const asText = format === "@";
  if ("formula" in cell) return asText ? null : `=${cell.formula}`;
  const v = cell.value;
  switch (v.type) {
    case "empty":
      return "";
    case "number": {
      const text = String(v.value);
      if (asText || !Number.isFinite(v.value) || Object.is(v.value, -0) || /^-?\d{16,}$/.test(text)) return null;
      return Math.abs(v.value) >= 1 && format.includes("%") ? null : text;
    }
    case "bool":
      return asText ? null : v.value ? "TRUE" : "FALSE";
    case "text": {
      // (A leading apostrophe marks what follows as text, and is not always kept.)
      if (v.value.trim() === "" || v.value.startsWith("'") || /[\r\n]/.test(v.value)) return null;
      if (asText) return v.value;
      return /^\s*(?:[=+\-@#]|(?:true|false)\s*$)/i.test(v.value) || NUMBERISH.test(v.value) ? null : v.value;
    }
    case "error":
      return null;
  }
}

/** The engine as `patchSheet` calls it (`OfficeEngineClient`): a call made while an `xlsx.set` runs waits for it. */
export interface PatchEngine {
  call(method: "xlsx.set", sheet: number, cells: { r: number; c: number; input: string; fmt?: string }[]): Promise<{ styles?: unknown[]; layout?: unknown; recalc?: number[] }>;
  call(method: "xlsx.cell", sheet: number, r: number, c: number): Promise<{ value: string } | undefined>;
  call(method: "xlsx.block", sheet: number, r0: number, r1: number): Promise<{ rows: unknown[]; complete: boolean }>;
}

const cellOf = (rows: readonly EngineRow[], r: number, c: number): EngineCell | undefined => rows.find((x) => x.r === r)?.cells.find((x) => x[0] === c);
const formatOf = (cell: EngineCell | undefined, formats: readonly string[]): string => {
  const f = (cell && formats[cell[2]]) ?? "";
  return /^general$/i.test(f.trim()) ? "" : f;
};

/**
 * The results whose own numbers the engine is asked for, as how they show does not tell them: those in a format, and those
 * of cells not drawn yet, which take their row's or column's.
 */
const asksFor = (delta: SheetDelta, rows: readonly EngineRow[], formats: readonly string[], to: number): SheetDelta["results"] =>
  delta.results.filter((x) => {
    if (x.r >= to || x.value.type !== "number") return false;
    const cell = cellOf(rows, x.r, x.c);
    return !cell || formatOf(cell, formats) !== "";
  });

/**
 * The inputs of an edit's cells, for the sheet as drawn (`rows`, up to row `to`, not in it); null when one can't be, or
 * when more results than `DELTA_MOST_ASKED` would have to be asked for.
 */
export function deltaInputs(delta: SheetDelta, rows: readonly EngineRow[], formats: readonly string[], to: number): { r: number; c: number; input: string; fmt?: string }[] | null {
  if (asksFor(delta, rows, formats, to).length > DELTA_MOST_ASKED) return null;
  const out: { r: number; c: number; input: string; fmt?: string }[] = [];
  for (const cell of delta.cells) {
    if (cell.r >= to) return null;
    const input = engineInput(cell, formatOf(cellOf(rows, cell.r, cell.c), formats));
    if (input === null) return null;
    // A formula never takes the format of the cells it reads here: the file's keeps its own.
    out.push({ r: cell.r, c: cell.c, input, ...("formula" in cell ? { fmt: "" } : {}) });
  }
  return out;
}

/** Rows as runs of neighbours, `[first, past the last]`; one run over them all past `most`. */
export function rowRuns(rows: Iterable<number>, most = DELTA_MOST_RUNS): [number, number][] {
  const out: [number, number][] = [];
  for (const r of [...new Set(rows)].sort((a, b) => a - b)) {
    const last = out.at(-1);
    if (last && last[1] === r) last[1] = r + 1;
    else out.push([r, r + 1]);
  }
  return out.length > most ? [[out[0]![0], out.at(-1)![1]]] : out;
}

/** `rows` with those of `runs` as `read` now, every row that says the same kept as the object it was (all of them: `rows`). */
export function mergeRows(rows: readonly EngineRow[], read: readonly EngineRow[], runs: readonly [number, number][]): readonly EngineRow[] {
  const had = new Map(rows.map((x) => [x.r, x]));
  const kept = rows.filter((x) => !runs.some(([a, b]) => x.r >= a && x.r < b));
  let same = kept.length + read.length === rows.length;
  const now = read.map((x) => {
    const was = had.get(x.r);
    if (was && JSON.stringify(was) === JSON.stringify(x)) return was;
    same = false;
    return x;
  });
  return same ? rows : [...kept, ...now].sort((a, b) => a.r - b.r);
}

/** The kind the engine draws a value as: text 0, a number 1, TRUE, FALSE and errors 2. */
const KIND = { text: 0, number: 1, bool: 2, error: 2 } as const;

/** The same number, but for the last digits two calculations differ in. */
const near = (a: number, b: number): boolean => Math.abs(a - b) <= Math.max(1e-9 * Math.max(Math.abs(a), Math.abs(b)), 1e-12);

/** TRUE or FALSE as the engine draws it: an error is of the same kind. */
const saysBool = (text: string, v: boolean): boolean => text.toUpperCase() === (v ? "TRUE" : "FALSE");

/**
 * Whether `text` is how a cell of no format shows `v`: rounded to what fits in 11 characters, the minus sign one of them
 * (`0.333333333`, `-0.33333333`), or to the digits that fit beside an exponent (`1.23457E-05`, `-1.2346E-05`).
 */
function saysNumber(text: string, v: number): boolean {
  if (text === "") return false;
  const shown = Number(text);
  if (near(shown, v)) return true;
  const exponent = /E[+-](\d+)$/.exec(text)?.[1];
  const less = v < 0 ? 1 : 0; // the minus sign takes a digit's place
  if (exponent) return near(shown, Number(v.toExponential((exponent.length > 2 ? 4 : 5) - less)));
  const room = Math.max(0, 10 - less - String(Math.trunc(Math.abs(v))).length);
  return Math.abs(v) >= 1e-4 && Math.abs(shown - v) <= 5.01 * 10 ** -(room + 1);
}

/**
 * Whether the engine's rows hold what the edit wrote and what was recalculated from it, each cell in the look it had.
 * `values`: results by `r:c` as the engine holds them, where asked for.
 */
function holds(delta: SheetDelta, was: readonly EngineRow[], now: readonly EngineRow[], formats: readonly string[], inputs: readonly { input: string }[], to: number, values: ReadonlyMap<string, string>): boolean {
  const typed = new Set<string>();
  const ok = delta.cells.every((cell, i) => {
    typed.add(`${cell.r}:${cell.c}`);
    const [a, b] = [cellOf(was, cell.r, cell.c), cellOf(now, cell.r, cell.c)];
    if (!b) return "value" in cell && cell.value.type === "empty" && !(a && a[2]);
    if (a && a[2] !== b[2]) return false;
    const format = formatOf(b, formats);
    // What was typed must read the same in the format it landed in. It was chosen for the cell as drawn then: one not there
    // yet takes its row's or column's format, and an edit before this one may have made it since.
    if (engineInput(cell, format) !== inputs[i]!.input) return false;
    // A formula the engine can't calculate shows as its words.
    if ("formula" in cell) return !b[1].startsWith("=");
    const v = cell.value;
    if (v.type === "empty") return b[1] === "";
    if (v.type === "bool" && !saysBool(b[1], v.value)) return false;
    // (A format may word text its own way: `_(@_)`.)
    return v.type !== "error" && b[3] === KIND[v.type] && (v.type !== "text" || b[1] === v.value || (format !== "@" && format.includes("@")));
  });
  return (
    ok &&
    delta.results.every((x) => {
      if (x.r >= to) return true;
      const b = cellOf(now, x.r, x.c);
      if (x.value.type === "empty") return !b || b[1] === "";
      if (!b || b[3] !== KIND[x.value.type]) return false;
      if (x.value.type === "text" && !formatOf(b, formats).includes("@") && b[1] !== x.value.value) return false;
      if (x.value.type === "error" && b[1] !== x.value.value) return false;
      if (x.value.type === "bool" && !saysBool(b[1], x.value.value)) return false;
      if (x.value.type === "number") {
        const value = values.get(`${x.r}:${x.c}`);
        if (value !== undefined) return value !== "" && near(Number(value), x.value.value);
        // Not asked for: told by how it shows where it has no format, and by nothing where it has one.
        return formatOf(b, formats) === "" && saysNumber(b[1], x.value.value);
      }
      // A result that changed and is drawn as before: one the engine may not calculate.
      return typed.has(`${x.r}:${x.c}`) || JSON.stringify(cellOf(was, x.r, x.c)) !== JSON.stringify(b);
    })
  );
}

/**
 * Types an edit into the workbook the engine holds and gives the sheet's rows after it (`rows`: as drawn, read as the
 * engine answers, so an edit drawn meanwhile is not lost), or null when the engine refused it or holds something else
 * than the file: it must then be opened again. A number in a format is held by its own value, not by how it shows: a
 * share of a total often rounds to what it said before. The rows are drawn up to `to` (not in it). `recalc`: formulas ran.
 */
export async function patchSheet(engine: PatchEngine, index: number, delta: SheetDelta, inputs: { r: number; c: number; input: string; fmt?: string }[], rows: () => readonly EngineRow[], formats: readonly string[], to: number): Promise<{ rows: readonly EngineRow[]; recalc: boolean } | null> {
  const runs = rowRuns([...delta.cells, ...delta.results].map((x) => x.r).filter((r) => r < to));
  const asked = asksFor(delta, rows(), formats, to).slice(0, DELTA_MOST_ASKED);
  try {
    // Asked together: the reads wait in the engine's client for the edit before them, and are answered before a later one.
    const [set, blocks, held] = await Promise.all([
      engine.call("xlsx.set", index, inputs),
      Promise.all(runs.map(([a, b]) => engine.call("xlsx.block", index, a, b))),
      Promise.all(asked.map((x) => engine.call("xlsx.cell", index, x.r, x.c))),
    ]);
    // A format or a row's height of the engine's own choosing: never the file's.
    if (set.styles?.length || set.layout || blocks.some((b) => !b.complete)) return null;
    const read = blocks.flatMap((b) => b.rows as EngineRow[]);
    const was = rows();
    const values = new Map(asked.map((x, i) => [`${x.r}:${x.c}`, held[i]?.value ?? ""]));
    if (!holds(delta, was, read, formats, inputs, to, values)) return null;
    return { rows: mergeRows(was, read, runs), recalc: !!set.recalc?.length };
  } catch {
    return null;
  }
}

/** The results a recalculation wrote (`SessionView.calc`). */
export interface CalcWritten {
  entries: CacheEntry[];
  /** Every result that changed is among them: none kept back, refused or left out. */
  whole: boolean;
}
