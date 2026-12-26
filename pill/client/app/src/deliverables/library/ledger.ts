// A table's specimen: the columns that say most, whole. A tile has room for three or four, so they are chosen: the one
// that names a row, then its numbers, then the words that fit, in the file's own order. The numbers stand against their
// end edge as the file writes them, and one column of them (the one a reader would look down first) carries a bar a row,
// so the shape of the data is seen before a figure is read. Pure.

import { cellAt, CELLS_MOST, COLUMNS_MOST as COLUMNS_READ, numericColumns, ROWS_MOST, type Table } from "../adapters/tabular";
import { clip } from "./bounds";
import type { LedgerColumn, Specimen } from "./specimen";

type Ledger = Extract<Specimen, { k: "ledger" }>;

/** The rows a tile has room for over its plate, and two more, fading, where the table goes on. */
export const ROWS_WHOLE = 5;
export const ROWS_SHOWN = ROWS_WHOLE + 2;
const COLUMNS_MOST = 5;
/**
 * The room a row has in a tile of the width the grid gives one (about 248px), in pixels, and what a column takes of it:
 * its characters at the ledger's 11px, the gap before it, and the least a bar is drawn in.
 */
const ROOM = 214;
const GAP = 14;
const BAR = 38;
const [CHARS_LEAST, CHARS_MOST] = [2, 14];
/** The most of a cell read: a tile shows the first few words of one that holds a page. */
const CELL_MOST = 160;

/** A number as a sheet or a CSV writes one: signs, separators, a currency or a percent. NaN for anything else. */
export function numberIn(v: string): number {
  const t = v.trim();
  if (!t || !/\d/.test(t)) return NaN;
  const neg = /^\(.*\)$/.test(t) || /^[-\u2212]/.test(t.replace(/^[^\d(\-\u2212]+/, ""));
  const m = /^[(\-\u2212+]?\s*(?:[$€£¥₹]|[A-Z]{2,3}\s)?\s*[-\u2212]?(\d{1,3}(?:[, \u00a0\u202f]\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?|\.\d+)(?:e[-+]?\d+)?\s*(?:%|[$€£¥₹]|[kKmMbB]|[A-Z]{3})?\)?$/.exec(t);
  if (!m) return NaN;
  const n = Number(m[1]!.replace(/[, \u00a0\u202f]/g, ""));
  return neg ? -n : n;
}

/** A column of numbers that only name things (an id, a year, a postcode): no bar measures them. */
const NAMES_THINGS = /(^|[\s_-])(id|no|nr|num|number|year|zip|postcode|code|phone|tel|index|key|sku|row|line)$|^#$|Id$/i;
/** One that only tells rows apart: shown where there is nothing better to show. */
const ONLY_ID = /^(#|id|key|index|row|no|nr|sku|uuid|guid)$|(_id|Id|\sid)$/i;
const TOTAL = /^(grand\s+)?(sub)?totals?\b|^sum\b/i;

/** Whether a table's file has rows past the ones it was read to: not when only its columns were cut. */
export const goesOn = (t: Pick<Table, "columns" | "rows" | "truncated" | "cells">): boolean => t.truncated && (t.rows.length >= ROWS_MOST || t.cells + COLUMNS_READ >= CELLS_MOST);

/** The specimen of a table: `rowCount` its rows in the file (`more`: at the least), `sheets` a workbook's sheets. */
export function readLedger(table: Pick<Table, "columns" | "rows">, rowCount = table.rows.length, sheets = 1, more = false): Ledger {
  const rows = table.rows.slice(0, 200);
  const width = table.columns.length;
  const strict = numericColumns({ columns: table.columns, rows });
  const cols = Array.from({ length: Math.min(width, 60) }, (_, c) => {
    const cells = rows.map((r) => clip(cellAt(r, c), CELL_MOST).replace(/\s+/g, " ").trim());
    const said = cells.filter(Boolean);
    const nums = said.map(numberIn);
    const numeric = !!strict[c] || (said.length > 0 && nums.every((n) => !Number.isNaN(n)));
    const name = clip((table.columns[c] ?? "").trim(), CELL_MOST);
    const shown = cells.slice(0, ROWS_SHOWN);
    const chars = Math.min(CHARS_MOST, Math.max(CHARS_LEAST, name.length, ...shown.map((v) => v.length)));
    return { c, name, cells, numeric, width: chars * 6.3, empty: !said.length, kinds: new Set(said).size };
  }).filter((x) => !x.empty || x.name);
  // What a row is: its first column of words that are not all the same, else its first column.
  const label = cols.find((x) => !x.numeric && x.kinds > 1 && !NAMES_THINGS.test(x.name)) ?? cols.find((x) => !x.numeric && !x.empty) ?? cols[0];
  if (!label) return { k: "ledger", columns: [], rows: rowCount, more, sheets, total: false };
  const others = cols.filter((x) => x !== label && !x.empty);
  const rest = others.some((x) => !ONLY_ID.test(x.name)) ? others.filter((x) => !ONLY_ID.test(x.name)) : others;
  const measures = (x: (typeof cols)[number]) => x.numeric && !NAMES_THINGS.test(x.name);
  // A column whose every row says the same says nothing of a row; one of ids says little.
  const worth = (x: (typeof cols)[number]) => (measures(x) ? 3 : 0) + (x.kinds > 1 ? 2 : 0) - (NAMES_THINGS.test(x.name) ? 2 : 0);
  // The bar's column: the first that measures something and moves, all of it one way from nought.
  const lead = rest.find((x) => {
    if (!measures(x) || x.kinds < 2) return false;
    const n = x.cells.slice(0, ROWS_SHOWN).map(numberIn).filter((v) => !Number.isNaN(v));
    return n.length > 1 && n.every((v) => v >= 0) && Math.max(...n) > 0;
  });
  const picked = [label, ...(lead ? [lead] : [])];
  let room = ROOM - label.width - (lead ? lead.width + BAR + 8 + GAP : 0);
  for (const x of rest.filter((x) => x !== lead).sort((a, b) => worth(b) - worth(a) || a.c - b.c)) {
    if (picked.length >= COLUMNS_MOST) break;
    if (x.width + GAP > room) continue;
    picked.push(x);
    room -= x.width + GAP;
  }
  picked.sort((a, b) => (a === label ? -1 : b === label ? 1 : a.c - b.c));
  const totalAt = label.cells.slice(0, ROWS_SHOWN).findIndex((v) => TOTAL.test(v));
  const columns = picked.map((x): LedgerColumn => {
    const cells = x.cells.slice(0, ROWS_SHOWN);
    if (x !== lead) return { name: x.name, cells, numeric: x.numeric };
    // A total stands past every row it adds up: it takes no bar, and never flattens theirs.
    const n = cells.map((v, i) => (i === totalAt ? NaN : numberIn(v)));
    const top = Math.max(...n.filter((v) => !Number.isNaN(v)));
    return { name: x.name, cells, numeric: true, bars: n.map((v) => (Number.isNaN(v) ? 0 : v / top)) };
  });
  return { k: "ledger", columns, rows: rowCount, more, sheets, total: totalAt >= 0 && totalAt === Math.min(ROWS_SHOWN, rows.length) - 1 };
}

/** The most cells of a sheet's first rows looked at. */
const HEAD_ROWS = 60;

/**
 * A sheet's cells as a table: its head is the first row that is filled across and has a filled row under it, so a title
 * and a blank line over a table (as people and agents both lay one out) are passed over. No head: its columns by letter.
 */
export function sheetTable(grid: readonly (readonly string[])[]): { columns: string[]; rows: string[][] } {
  const rows = grid.slice(0, HEAD_ROWS).map((r) => r.map((v) => v.trim()));
  const filled = rows.map((r) => r.filter(Boolean).length);
  const widest = Math.max(0, ...filled);
  const need = Math.max(1, Math.min(2, widest));
  const at = filled.findIndex((n, i) => n >= Math.max(need, Math.ceil(widest * 0.6)) && (filled[i + 1] ?? 0) >= need);
  const from = at < 0 ? 0 : at;
  const head = rows[from] ?? [];
  const width = Math.max(0, ...rows.slice(from).map((r) => r.length));
  const start = Math.max(0, head.findIndex(Boolean));
  const named = head.some(Boolean) && head.filter(Boolean).every((v) => Number.isNaN(numberIn(v)));
  const cols = Array.from({ length: width - start }, (_, i) => i + start);
  const letter = (c: number): string => (c >= 26 ? letter(Math.floor(c / 26) - 1) : "") + String.fromCharCode(65 + (c % 26));
  return {
    columns: cols.map((c) => (named ? (head[c] ?? "") : letter(c))),
    rows: rows.slice(named ? from + 1 : from).filter((r) => r.some(Boolean)).map((r) => cols.map((c) => r[c] ?? "")),
  };
}
