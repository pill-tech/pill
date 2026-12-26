// Tabular data read on this device: a bounded RFC 4180 CSV/TSV reader (quoted delimiters and line ends, doubled
// quotes, CRLF), JSON and JSON Lines as records, binary formats recognised and left alone, sorting and filtering, and
// the window of rows and columns a virtualized grid draws. Rows are kept as the file has them, never padded to the
// widest (a short row is short, a record holds only its own keys: a missing cell reads as `row[i] ?? ""`), and every
// table stops at `CELLS_MOST` kept cells, so a wide header over many short lines, or records with many different
// keys, can never make more cells than that. Pure, no page: the tests load it as is.

import { mimeOf } from "./routing";
import { decodeText, encodingOf, isUtf8 } from "./textEdit";

/** At most this many rows are read; past it the table says it was cut. */
export const ROWS_MOST = 200_000;
/** At most this many columns. */
export const COLUMNS_MOST = 2_000;
/** A cell longer than this is cut (the rest is never drawn). */
export const CELL_MOST = 32_768;
/** At most this many cells are kept in all (each row counts its own length); past it the table says it was cut. */
export const CELLS_MOST = 2_000_000;

/** A row as kept: as long as the file made it (a record's, as far as its last key); a missing cell is `undefined`. */
export type Row = (string | undefined)[];

export interface Table {
  columns: string[];
  /** A delimited file's header cells as the file wrote them (before `uniqueColumns` named the empty and the same). */
  head?: string[];
  /** A cell or a row was cut short (`CELL_MOST`, `COLUMNS_MOST`): the table is not the whole of what the file says. */
  clipped?: boolean;
  rows: Row[];
  /** Whether more rows, columns or cells were there than were kept. */
  truncated: boolean;
  /** Whether the first line was taken as the header. */
  header: boolean;
  /** The cells kept, each row counting its own length: at most `CELLS_MOST` (and the header's). */
  cells: number;
}

/** A cell as drawn: a missing one is empty. */
export const cellAt = (row: Row | undefined, col: number): string => row?.[col] ?? "";

/** The delimiter a text most likely uses, from its first lines: tab, comma, semicolon or pipe. A `.csv` is comma or
 * semicolon (as many European spreadsheets save it), whichever its first line holds more of outside quotes. */
export function sniffDelimiter(text: string, ext = ""): string {
  if (ext === "tsv") return "\t";
  if (ext === "csv") {
    const first = (text.slice(0, 8192).split(/\r?\n/)[0] ?? "").replace(/"[^"]*"/g, "");
    return first.split(";").length > first.split(",").length ? ";" : ",";
  }
  const head = text.slice(0, 8192);
  const counts: [string, number][] = [",", "\t", ";", "|"].map((d) => [d, head.split(d).length - 1]);
  counts.sort((a, b) => b[1] - a[1]);
  return counts[0]![1] > 0 ? counts[0]![0] : ",";
}

/**
 * Rows of delimited text, per RFC 4180: a field in double quotes may hold the delimiter, line ends and `""` for a
 * quote; a lone `\r`, `\n` or `\r\n` ends a record outside quotes. A leading byte-order mark is dropped. Reads at most
 * `rowsMost` records and `cellsMost` cells in all; `truncated` says there were more.
 */
export function parseDelimited(
  text: string,
  delimiter = ",",
  rowsMost = ROWS_MOST,
  cellsMost = CELLS_MOST,
  spans?: number[],
  /** `text` is only the file's start: a last record it leaves unfinished is no record of the file's, and there is more. */
  start = false,
): { rows: string[][]; truncated: boolean; cells: number; cut: boolean } {
  const rows: string[][] = [];
  let cells = 0;
  let row: string[] = [];
  let field = "";
  let quoted = false;
  /** A cell or a row was cut (`CELL_MOST`, `COLUMNS_MOST`): what is kept is not all the file says. */
  let cut = false;
  let i = text.charCodeAt(0) === 0xfeff ? 1 : 0;
  /** Where the record being read starts (for `spans`). */
  let from = i;
  const n = text.length;
  const d = delimiter;
  const push = () => {
    if (field.length > CELL_MOST) {
      cut = true;
      field = field.slice(0, CELL_MOST);
    }
    row.push(field);
    field = "";
  };
  /** A record ends at `to` (its line end not counted); true once no more are to be read. */
  const end = (to: number): boolean => {
    push();
    if (row.length > COLUMNS_MOST) {
      cut = true;
      row.length = COLUMNS_MOST;
    }
    rows.push(row);
    spans?.push(from, to);
    cells += row.length;
    row = [];
    return rows.length >= rowsMost || cells >= cellsMost;
  };
  while (i < n) {
    const c = text[i]!;
    if (quoted) {
      if (c === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i += 2;
          continue;
        }
        quoted = false;
        i++;
        continue;
      }
      field += c;
      i++;
      continue;
    }
    if (c === '"' && field.length === 0) {
      quoted = true;
      i++;
    } else if (c === d) {
      push();
      i++;
    } else if (c === "\r" || c === "\n") {
      const to = i;
      i += c === "\r" && text[i + 1] === "\n" ? 2 : 1;
      const stop = end(to);
      from = i;
      if (stop) return { rows, truncated: i < n, cells, cut };
    } else {
      field += c;
      i++;
    }
  }
  // A last record with no line end after it (and not a lone empty line at the very end).
  // Of a file's start, one still open is left out: its end is past what was read (a quoted cell's line ends are its own).
  if ((field.length > 0 || row.length > 0 || quoted) && !(start && rows.length > 0)) end(n);
  return { rows, truncated: start, cells, cut };
}

/** Header names made unique and never empty (`Column 3`, `name (2)`). */
export function uniqueColumns(names: readonly string[]): string[] {
  const seen = new Map<string, number>();
  return names.map((raw, i) => {
    const base = raw.trim() || `Column ${i + 1}`;
    const k = seen.get(base) ?? 0;
    seen.set(base, k + 1);
    return k === 0 ? base : `${base} (${k + 1})`;
  });
}

/**
 * Delimited text as a table, the first record its header. Rows are kept as they are (never padded: a cell past a
 * row's end reads as empty); the columns are as many as the widest row, named from the header where it names them.
 */
export function readDelimited(text: string, delimiter = ",", rowsMost = ROWS_MOST, cellsMost = CELLS_MOST, spans?: number[], start = false): Table {
  const parsed = parseDelimited(text, delimiter, rowsMost + 1, cellsMost, spans, start);
  const rows = parsed.rows;
  const head = rows.shift() ?? [];
  const body = rows.length > rowsMost ? rows.slice(0, rowsMost) : rows;
  let width = head.length;
  for (const r of body) if (r.length > width) width = r.length;
  width = Math.min(COLUMNS_MOST, width);
  const columns = uniqueColumns(Array.from({ length: width }, (_, i) => head[i] ?? ""));
  return { columns, head, rows: body, truncated: parsed.truncated || rows.length > rowsMost, header: true, cells: parsed.cells - head.length, clipped: parsed.cut };
}

/** A field as a delimited file writes it (RFC 4180): in double quotes, its quotes doubled, when it holds the delimiter,
 * a quote or a line end; as it is otherwise. */
export function quoteField(v: string, delimiter = ","): string {
  return v.includes(delimiter) || v.includes('"') || v.includes("\n") || v.includes("\r") ? `"${v.replace(/"/g, '""')}"` : v;
}

/** A record as a delimited file writes it: each field quoted where it must be (a missing cell is empty). */
export const recordText = (fields: readonly (string | undefined)[], delimiter = ",", width = fields.length): string =>
  Array.from({ length: width }, (_, i) => quoteField(fields[i] ?? "", delimiter)).join(delimiter);

/**
 * Records as delimited text (RFC 4180): fields joined by `delimiter`, each quoted where it must be, records ended by
 * `eol` (the last one too when `trailing`). Each record keeps its own length: never padded to the widest.
 */
export function serializeDelimited(records: readonly (readonly (string | undefined)[])[], delimiter = ",", eol = "\r\n", trailing = true): string {
  const out = records.map((r) => recordText(r, delimiter)).join(eol);
  return trailing && records.length > 0 ? out + eol : out;
}

/** A JSON value as one cell's text. */
export function cellOf(v: unknown): string {
  if (v === null || v === undefined) return "";
  if (typeof v === "string") return v.length > CELL_MOST ? v.slice(0, CELL_MOST) : v;
  if (typeof v === "number" || typeof v === "boolean" || typeof v === "bigint") return String(v);
  const s = JSON.stringify(v) ?? "";
  return s.length > CELL_MOST ? s.slice(0, CELL_MOST) : s;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * Records (objects) as a table, columns in first-seen order after any `seed` columns (kept even with no records), at
 * most `COLUMNS_MOST`. Non-object entries are one `value` column. Each row holds only its record's own keys, set at
 * their columns (a row is as long as its last key's column, and a key it lacks reads as empty), and rows stop once
 * `cellsMost` cells are kept.
 */
export function recordsTable(records: readonly unknown[], rowsMost = ROWS_MOST, cellsMost = CELLS_MOST, seed: readonly string[] = []): Table {
  const index = new Map<string, number>();
  const columns: string[] = [];
  const rows: Row[] = [];
  let cells = 0;
  let truncated = records.length > rowsMost;
  const col = (k: string): number | undefined => {
    let i = index.get(k);
    if (i === undefined && columns.length < COLUMNS_MOST) {
      i = columns.length;
      index.set(k, i);
      columns.push(k);
    }
    if (i === undefined) truncated = true;
    return i;
  };
  for (const k of seed) col(k);
  const take = Math.min(records.length, rowsMost);
  for (let r = 0; r < take; r++) {
    const rec = records[r];
    const row: Row = [];
    if (isRecord(rec)) {
      for (const k of Object.keys(rec)) {
        const i = col(k);
        if (i !== undefined) row[i] = cellOf(rec[k]);
      }
    } else {
      const i = col("value");
      if (i !== undefined) row[i] = cellOf(rec);
    }
    if (cells + row.length > cellsMost) {
      truncated = true;
      break;
    }
    cells += row.length;
    rows.push(row);
  }
  return { columns, rows, truncated, header: true, cells };
}

/**
 * Whether a JSON document is a SARIF log: `runs`, each run's `tool` naming its `driver` (as SARIF 2.1.0 requires), and
 * a `version`, if any, a string. Other `{"runs": [...]}` documents (an agent's or a CI's) are read as any JSON.
 */
export function isSarif(doc: unknown): doc is { runs: Record<string, unknown>[] } {
  return (
    isRecord(doc) &&
    (doc.version === undefined || typeof doc.version === "string") &&
    Array.isArray(doc.runs) &&
    doc.runs.length > 0 &&
    doc.runs.every((r) => isRecord(r) && isRecord(r.tool) && isRecord(r.tool.driver))
  );
}

/** The columns of a SARIF log's results, in order: kept even when a clean scan has none. */
export const SARIF_COLUMNS = ["ruleId", "level", "message", "uri", "startLine"] as const;

const at = (v: unknown, ...path: (string | number)[]): unknown => {
  for (const k of path) {
    if (typeof k === "number" ? !Array.isArray(v) : !isRecord(v)) return undefined;
    v = (v as Record<string | number, unknown>)[k];
  }
  return v;
};

/**
 * A SARIF log's results, every run's in turn, one flat record each: `ruleId` (or its rule's `id`), `level`, `message`
 * (its text, else its Markdown), and the first location's `uri` and `startLine`. A result's rule is in its tool
 * component's `rules` (an extension's, by `rule.toolComponent.index`, else the driver's), found by index, else by id.
 * With no `level`, a result whose `kind` isn't `fail` is `none`; else its rule's default level, else `warning`
 * (SARIF 2.1.0 §3.27.10). At most `rowsMost + 1` are taken, so the table can still say it was cut.
 */
export function sarifResults(doc: { runs: Record<string, unknown>[] }, rowsMost = ROWS_MOST): Record<string, unknown>[] {
  const out: Record<string, unknown>[] = [];
  // Each rules array's rules by id, made once it is first looked up by id.
  const byId = new Map<unknown[], Map<string, unknown>>();
  const ruleById = (rules: unknown[], id: string): unknown => {
    let m = byId.get(rules);
    if (!m) {
      m = new Map();
      for (const r of rules) {
        const rid = at(r, "id");
        if (typeof rid === "string" && !m.has(rid)) m.set(rid, r);
      }
      byId.set(rules, m);
    }
    return m.get(id);
  };
  for (const run of doc.runs) {
    const results = run.results;
    if (!Array.isArray(results)) continue;
    const extensions = at(run, "tool", "extensions");
    for (const res of results) {
      if (out.length > rowsMost) return out;
      if (!isRecord(res)) continue;
      const component = at(res, "rule", "toolComponent", "index");
      const extension =
        typeof component === "number" && Number.isInteger(component) && component >= 0 && Array.isArray(extensions) && component < extensions.length
          ? extensions[component]
          : undefined;
      const rules = extension !== undefined ? at(extension, "rules") : at(run, "tool", "driver", "rules");
      const index = res.ruleIndex ?? at(res, "rule", "index");
      const id = res.ruleId ?? at(res, "rule", "id");
      let rule: unknown;
      if (Array.isArray(rules)) {
        if (typeof index === "number" && Number.isInteger(index) && index >= 0) rule = rules[index];
        if (rule === undefined && typeof id === "string") rule = ruleById(rules, id);
      }
      const kind = res.kind;
      const loc = at(res, "locations", 0, "physicalLocation");
      out.push({
        ruleId: id ?? at(rule, "id"),
        level: res.level ?? (typeof kind === "string" && kind !== "fail" ? "none" : (at(rule, "defaultConfiguration", "level") ?? "warning")),
        message: at(res, "message", "text") ?? at(res, "message", "markdown"),
        uri: at(loc, "artifactLocation", "uri"),
        startLine: at(loc, "region", "startLine"),
      });
    }
  }
  return out;
}

/**
 * Where a JSON document's records are: itself (an array); a SARIF log's results, flattened; its `findings` (as the hub
 * counts a security scan's); else its first array-valued key (`{"data": [...]}`).
 */
function recordsIn(doc: unknown): { table: string; records: unknown[]; columns?: readonly string[] } {
  if (Array.isArray(doc)) return { table: "records", records: doc };
  if (isSarif(doc)) return { table: "results", records: sarifResults(doc), columns: SARIF_COLUMNS };
  if (isRecord(doc)) {
    if (Array.isArray(doc.findings)) return { table: "findings", records: doc.findings };
    for (const [k, v] of Object.entries(doc)) if (Array.isArray(v)) return { table: k, records: v };
    return { table: "record", records: [doc] };
  }
  return { table: "value", records: [doc] };
}

/** JSON Lines (one value per line; blank lines skipped). A line that does not read is kept as `{ _error, _line }`. */
export function parseJsonLines(text: string, rowsMost = ROWS_MOST): { records: unknown[]; truncated: boolean; errors: number } {
  const records: unknown[] = [];
  let errors = 0;
  let start = text.charCodeAt(0) === 0xfeff ? 1 : 0;
  let lineNo = 0;
  while (start <= text.length) {
    let nl = text.indexOf("\n", start);
    if (nl === -1) nl = text.length;
    lineNo++;
    const line = text.slice(start, nl).trim();
    start = nl + 1;
    if (!line) continue;
    if (records.length >= rowsMost) return { records, truncated: true, errors };
    try {
      records.push(JSON.parse(line));
    } catch {
      errors++;
      records.push({ _error: "This line isn’t JSON", _line: lineNo });
    }
  }
  return { records, truncated: false, errors };
}

/** The primary key column of a record table: `id`, `_id`, `uuid`, `key`, `<table>_id`, else none (the row number is). */
export function primaryKeyColumn(columns: readonly string[], table = ""): string | null {
  const lower = columns.map((c) => c.toLowerCase());
  for (const want of ["id", "_id", "uuid", "key", `${table.toLowerCase()}_id`]) {
    const i = lower.indexOf(want);
    if (i !== -1) return columns[i]!;
  }
  return null;
}

export type DataFormat = "csv" | "tsv" | "json" | "jsonl" | "parquet" | "sqlite" | "binary";

/** A data file's format, by its first bytes (magic numbers win over the name), then its extension. */
export function sniffFormat(head: Uint8Array, ext: string, mime = ""): DataFormat {
  const ascii = (s: string, at = 0) => s.split("").every((c, i) => head[at + i] === c.charCodeAt(0));
  if (head.length >= 4 && ascii("PAR1")) return "parquet";
  if (head.length >= 16 && ascii("SQLite format 3") && head[15] === 0) return "sqlite";
  if (ext === "parquet") return "parquet";
  if (ext === "sqlite" || ext === "sqlite3" || ext === "db") return "sqlite";
  if (ext === "arrow" || ext === "feather") return "binary";
  // A data file's own extension says its format; only a name with none (a hub's `Security scan … · findings`, say) is
  // read by its MIME type.
  const named = textFormatOfExt(ext);
  const m = named ? "" : mimeOf(mime);
  if (m === "application/vnd.apache.parquet" || m === "application/x-parquet") return "parquet";
  if (m === "application/vnd.sqlite3" || m === "application/x-sqlite3") return "sqlite";
  // A NUL in the first bytes is binary, whatever the name, unless a byte-order mark says the text is UTF-16 (which
  // holds a NUL in every ASCII character).
  if (encodingOf(head) === "utf-8" && head.subarray(0, 4096).includes(0)) return "binary";
  if (named) return named;
  if (m === "text/tab-separated-values") return "tsv";
  if (m === "application/jsonl" || m === "application/x-ndjson") return "jsonl";
  if (m === "application/json" || m.endsWith("+json")) return "json";
  return "csv";
}

/** The text format a data file's extension names, if it names one. */
function textFormatOfExt(ext: string): "csv" | "tsv" | "json" | "jsonl" | null {
  if (ext === "tsv") return "tsv";
  if (ext === "jsonl" || ext === "ndjson") return "jsonl";
  if (ext === "json" || ext === "sarif") return "json";
  if (ext === "csv") return "csv";
  return null;
}

/** A CSV/TSV as read, kept to write it back: its text, each record's place in it, its delimiter. */
export interface DelimitedSource {
  text: string;
  /** Each record's start and end in `text` (its line end not counted), the header's first: two numbers a record. */
  spans: number[];
  delimiter: string;
  /** The bytes began with a UTF-8 byte-order mark (the decoder took it off `text`). */
  bom: boolean;
}

export interface ReadData {
  format: DataFormat;
  table: Table;
  /** A CSV/TSV in UTF-8, read whole (asked with `keepSource`): what an edit writes back from. */
  source?: DelimitedSource;
  /** The record table's name (`record` selectors) or the sheet name (`cells` selectors). */
  name: string;
  /** The record key column for JSON tables; null for CSV/TSV, or when records have none (the row number is used). */
  key: string | null;
  /** Lines that did not read (JSON Lines). */
  errors: number;
}

/**
 * How many of a large table's first bytes to keep, so they end with a whole line: just past their last line end, in the
 * bytes' own encoding (a UTF-16 line end is two bytes). One line longer than all of them keeps what whole characters it can.
 */
export function wholeLines(bytes: Uint8Array): number {
  const enc = encodingOf(bytes);
  if (enc === "utf-8") {
    const nl = bytes.lastIndexOf(0x0a);
    if (nl >= 0) return nl + 1;
    let i = bytes.length;
    // Back over a character cut short: its continuation bytes, then its lead.
    while (i > 0 && (bytes[i - 1]! & 0xc0) === 0x80) i--;
    return i > 0 && bytes[i - 1]! >= 0xc0 ? i - 1 : bytes.length;
  }
  const even = bytes.length - (bytes.length % 2);
  const low = enc === "utf-16le" ? 0 : 1;
  for (let i = even - 2; i >= 0; i -= 2) if (bytes[i + low] === 0x0a && bytes[i + 1 - low] === 0) return i + 2;
  return even;
}

/**
 * Bytes of a data file read as a table; null for binary formats (Parquet, SQLite, others) this layer leaves alone.
 * `start`: they are only the start of a larger table (`wholeLines`), never written back.
 */
export function readData(bytes: Uint8Array, ext: string, name = "Sheet1", mime = "", opts: { keepSource?: boolean; start?: boolean } = {}): ReadData | null {
  const format = sniffFormat(bytes.subarray(0, 4096), ext, mime);
  if (format === "parquet" || format === "sqlite" || format === "binary") return null;
  const text = decodeText(bytes);
  const base = name.replace(/\.[^.]+$/, "") || "Sheet1";
  if (format === "json") {
    try {
      const { table, records, columns } = recordsIn(JSON.parse(text));
      const t = recordsTable(records, ROWS_MOST, CELLS_MOST, columns);
      return { format, table: t, name: table, key: primaryKeyColumn(t.columns, table), errors: 0 };
    } catch {
      // Not one JSON document: perhaps JSON Lines with the wrong name.
      const lines = parseJsonLines(text);
      const t = recordsTable(lines.records);
      return { format: "jsonl", table: { ...t, truncated: t.truncated || lines.truncated }, name: base, key: primaryKeyColumn(t.columns, base), errors: lines.errors };
    }
  }
  if (format === "jsonl") {
    const lines = parseJsonLines(text);
    const t = recordsTable(lines.records);
    return { format, table: { ...t, truncated: t.truncated || lines.truncated || !!opts.start }, name: base, key: primaryKeyColumn(t.columns, base), errors: lines.errors };
  }
  // A name with no data extension read as CSV by its `text/csv` type is comma or semicolon, never tab or pipe.
  const hint = !textFormatOfExt(ext) && mimeOf(mime) === "text/csv" ? "csv" : ext;
  const delimiter = format === "tsv" ? "\t" : sniffDelimiter(text, hint);
  // Kept to be written back only when the bytes are UTF-8 (a UTF-16 file, or bytes that aren't text, stay as they are).
  const spans = opts.keepSource && !opts.start && isUtf8(bytes) ? [] : undefined;
  const table = readDelimited(text, delimiter, ROWS_MOST, CELLS_MOST, spans, opts.start);
  const bom = bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf;
  return { format: delimiter === "\t" ? "tsv" : "csv", table, name: base, key: null, errors: 0, ...(spans ? { source: { text, spans, delimiter, bom } } : {}) };
}

// --------------------------------------------------------------- grid

const NUMERIC = /^\s*[-+]?(\d+(\.\d*)?|\.\d+)([eE][-+]?\d+)?\s*$/;
const collator = typeof Intl !== "undefined" ? new Intl.Collator(undefined, { numeric: true, sensitivity: "base" }) : null;

/**
 * Which columns hold numbers: every cell of the column with anything in it, among the first `sample` rows, reads as a
 * number, and at least one does. Such a column is drawn against its end edge, so its digits line up; a column of
 * words, or one that mixes the two (ids like `A12`, dates), keeps its start edge.
 */
export function numericColumns(table: Pick<Table, "columns" | "rows">, sample = 200): boolean[] {
  return table.columns.map((_, c) => {
    let seen = 0;
    for (let r = 0; r < Math.min(sample, table.rows.length); r++) {
      const v = cellAt(table.rows[r], c);
      if (v === "") continue;
      if (!NUMERIC.test(v)) return false;
      seen++;
    }
    return seen > 0;
  });
}

/** Compares two cells: numbers as numbers, empty last, the rest as words in natural order. */
export function compareCells(a: string, b: string): number {
  if (a === b) return 0;
  if (a === "") return 1;
  if (b === "") return -1;
  if (NUMERIC.test(a) && NUMERIC.test(b)) return Number(a) - Number(b);
  return collator ? collator.compare(a, b) : a < b ? -1 : 1;
}

/**
 * The order rows are drawn in (indices into `rows`): those holding `query` in any cell (case aside), sorted by `sort`
 * (stably; ties keep the file's order). Never copies or reorders the rows themselves.
 */
export function viewOrder(rows: readonly Row[], query: string, sort: { col: number; dir: "asc" | "desc" } | null): number[] {
  const q = query.trim().toLowerCase();
  const idx: number[] = [];
  for (let i = 0; i < rows.length; i++) if (!q || rows[i]!.some((c) => c !== undefined && c.toLowerCase().includes(q))) idx.push(i);
  if (sort) {
    const sign = sort.dir === "asc" ? 1 : -1;
    idx.sort((x, y) => {
      const a = rows[x]![sort.col] ?? "";
      const b = rows[y]![sort.col] ?? "";
      // Empty cells stay last whichever way the column is sorted.
      if ((a === "") !== (b === "")) return a === "" ? 1 : -1;
      return sign * compareCells(a, b) || x - y;
    });
  }
  return idx;
}

/**
 * The rows a virtualized grid draws: from `scrollTop` over a `viewport` tall, rows `rowHeight` each, `overscan` more on
 * each side. `start` and `end` (exclusive) are always within `[0, total]`, and never more than the viewport's rows plus
 * twice the overscan, however long the table is.
 */
export function visibleWindow(scrollTop: number, viewport: number, rowHeight: number, total: number, overscan = 8): { start: number; end: number; offset: number; height: number } {
  const h = Math.max(1, rowHeight);
  const t = Math.max(0, Math.floor(total));
  const top = Number.isFinite(scrollTop) ? Math.max(0, scrollTop) : 0;
  const view = Number.isFinite(viewport) ? Math.max(0, viewport) : 0;
  const first = Math.min(t, Math.floor(top / h));
  const start = Math.max(0, first - overscan);
  const end = Math.min(t, first + Math.ceil(view / h) + overscan);
  return { start, end: Math.max(start, end), offset: start * h, height: t * h };
}

/**
 * The columns a virtualized grid draws: from `scrollLeft` over a `viewport` wide, given each column's left edge
 * (`edges`, `n + 1` of them: 0, then each column's right edge), `overscan` more on each side. Always within `[0, n]`.
 */
export function visibleColumns(scrollLeft: number, viewport: number, edges: readonly number[], overscan = 2): { start: number; end: number } {
  const n = Math.max(0, edges.length - 1);
  if (n === 0) return { start: 0, end: 0 };
  const left = Number.isFinite(scrollLeft) ? Math.max(0, scrollLeft) : 0;
  const right = left + (Number.isFinite(viewport) ? Math.max(0, viewport) : 0);
  // The first column whose right edge is past `left`, found by halving.
  let lo = 0;
  let hi = n - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (edges[mid + 1]! <= left) lo = mid + 1;
    else hi = mid;
  }
  let last = lo;
  while (last < n - 1 && edges[last + 1]! < right) last++;
  return { start: Math.max(0, lo - overscan), end: Math.min(n, last + 1 + overscan) };
}

/**
 * Column widths with the room a viewport has to spare (`room`, past the columns' own sum) given to the columns held
 * narrower than their text wants (`wants`), last first, each up to what it wants, until the room is spent. With no
 * room, or no column held, the same `widths` come back (so a memo of them doesn't change): a grid wider than its
 * viewport keeps its widths, so scrolling never shifts a column.
 */
export function widenToFit(widths: readonly number[], wants: readonly number[], room: number): readonly number[] {
  let spare = Number.isFinite(room) ? room : 0;
  for (const w of widths) spare -= w;
  if (spare <= 0) return widths;
  let out: number[] | null = null;
  for (let i = widths.length - 1; i >= 0 && spare > 0; i--) {
    const w = widths[i]!;
    const grow = Math.min((wants[i] ?? 0) - w, spare);
    if (grow <= 0) continue;
    out ??= widths.slice();
    out[i] = w + grow;
    spare -= grow;
  }
  return out ?? widths;
}

/** A row as tab-separated text, as a spreadsheet pastes it (tabs and line ends inside cells made spaces). */
export const rowText = (row: Row, width = row.length): string =>
  Array.from({ length: width }, (_, i) => (row[i] ?? "").replace(/[\t\r\n]+/g, " ")).join("\t");
