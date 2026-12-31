// What the parsers of single services share (github, messaging, cloud, productivity): the records an answer holds, a
// value found inside one, and a table whose columns are named here, for a service whose records are too deep for the
// universal one (`tableOf`) or name what a person looks for in words of their own.
//
// A folded line's chip is never theirs: the node reads the same call for it (`row_hint.rs`), so the registry keeps the
// universal reading's and these say what the drawer holds.

import { dayClock, dur } from "../../../times";
import { isBoilerplate } from "../../actionLanguage";
import type { ActionPresentation, Fact, Section, TableCol } from "../types";
import { counted, say } from "../words";
import { fitted } from "./fit";
import { TIME, alike, argOf, bag, hostSaid, httpsHref, isCut, isSecret, isUnread, jsonOf, labelOf, lineRecords, listOf, openly, readOf, setting, unitOf, word } from "./universal";
import type { Bag, Kept } from "./universal";

/** What a service's own parser says of a call. What it leaves out is as the universal reading has it. */
export interface View extends Pick<Partial<ActionPresentation>, "subject" | "facts" | "tally" | "person" | "status"> {
  sections: Section[];
  /** It draws what the call was given too (a letter, a comment), so its long arguments are not set out again. */
  given?: boolean;
}

// ----------------------------------------------------------------------------------------------- a value in a record

/** What a record holds at a path (`State.Name`): its own keys alone, never what every object has. */
export function at(r: unknown, path: string): unknown {
  let v = r;
  for (const k of path.split(".")) {
    const b = bag(v);
    if (!b || !Object.hasOwn(b, k)) return undefined;
    v = b[k];
  }
  return v;
}

/** The first of these paths that holds a word or a number, as words. */
export function textAt(r: unknown, ...paths: string[]): string {
  for (const p of paths) {
    const s = word(at(r, p)).trim();
    if (s) return s;
  }
  return "";
}

/** The first of these paths that holds a number. */
export function numAt(r: unknown, ...paths: string[]): number | undefined {
  for (const p of paths) {
    const v = at(r, p);
    if (typeof v === "number" && Number.isFinite(v)) return v;
  }
  return undefined;
}

export const listAt = (r: unknown, path: string): unknown[] => {
  const v = at(r, path);
  return Array.isArray(v) ? v : [];
};
export const bagsAt = (r: unknown, path: string): Bag[] => listAt(r, path).map(bag).filter((b) => b !== null);

/** The people, labels or places a record names: each by its own name, however it is held. */
export const namesAt = (r: unknown, path: string): string => {
  const v = at(r, path);
  return (Array.isArray(v) ? v : [v]).map((x) => word(x) || textAt(x, "name", "login", "title", "displayName", "email")).filter(Boolean).join(", ");
};

/** A moment out of what a service writes one as: ISO 8601, or seconds or milliseconds since 1970. None for a day no clock had (`0001-01-01`). */
export function msOf(v: unknown): number | undefined {
  if (typeof v === "number") return v >= 1e8 && v < 1e11 ? v * 1000 : v >= 1e11 && v < 1e14 ? v : undefined;
  if (typeof v !== "string" || v.length > 40 || !TIME.test(v)) return undefined;
  const ms = Date.parse(v.replace(" ", "T").replace(/([+-]\d\d)(\d\d)$/, "$1:$2"));
  return Number.isFinite(ms) && ms > 0 ? ms : undefined;
}
export function msAt(r: unknown, ...paths: string[]): number | undefined {
  for (const p of paths) {
    const ms = msOf(at(r, p));
    if (ms !== undefined) return ms;
  }
  return undefined;
}
/** That moment, as a table's time column takes one. */
export const isoAt = (r: unknown, ...paths: string[]): string => {
  const ms = msAt(r, ...paths);
  return ms === undefined ? "" : new Date(ms).toISOString();
};
/** That moment in words, for one still to come: `ago` says only what has been. */
export const clockAt = (r: unknown, ...paths: string[]): string => dayClock(msAt(r, ...paths));

/** How long something ran, short; "–" for less than a second, or where it is not known. */
export const ranFor = (ms: number | undefined): string => (ms === undefined ? "" : dur(ms)) || "–";

/** A state as its service writes it (`IN_PROGRESS`, `running`), as words. */
export const stateWord = (s: string): string => {
  const said = s.trim().replace(/[_-]+/g, " ").toLowerCase();
  return said.charAt(0).toUpperCase() + said.slice(1);
};

/** Words of any length as one line of a cell, `…` at its end where it was cut. */
export function oneLine(text: string, most = 200): string {
  const said = text.slice(0, most * 4).replace(/\s+/g, " ").trim();
  return said.length > most || text.length > most * 4 ? `${said.slice(0, most).trimEnd()}…` : said;
}

/** What stands between two marks, whole; "" where either is not there. */
export function between(text: string, from: string, to: string): string {
  const a = text.indexOf(from);
  const b = a < 0 ? -1 : text.indexOf(to, a + from.length);
  return b < 0 ? "" : text.slice(a + from.length, b);
}

/** Words without what stands between `from` and `to`, each time they are there (a comment nobody is shown). */
export function without(text: string, from: string, to: string): string {
  let out = "";
  let i = 0;
  for (;;) {
    const a = text.indexOf(from, i);
    const b = a < 0 ? -1 : text.indexOf(to, a + from.length);
    if (b < 0) return out + text.slice(i);
    out += text.slice(i, a);
    i = b + to.length;
  }
}

// ------------------------------------------------------------------------------------------------ an answer's records

/** Whether plain words are all there: JSON that parses is whole, and rows are only so where nothing cut them. */
export const isWhole = (text: string, { cut = false, part = false }: Kept): boolean => !cut && !part && !isCut(text);
/** Whether an answer is there and says nothing. */
export const saysNothing = (text: string): boolean => /^(?:\{\s*\}|\[\s*\]|null|"")?$/.test(text.trim());
/** An answer's JSON where all of it came back. */
export const wholeJson = (text: string, { part = false }: Kept): unknown => (part ? undefined : jsonOf(text));

/**
 * The records an answer holds, under one of `keys` where its service names their list, else as the universal reading
 * finds them; an empty list is one. Null where they cannot be read, or are not all there.
 */
export function rowsIn(output: string, how: Kept, keys: readonly string[] = []): Bag[] | null {
  const json = wholeJson(output, how);
  if (json === undefined) return isWhole(output, how) ? lineRecords(output) : null;
  const list = Array.isArray(json) ? json : keys.map((k) => at(json, k)).find(Array.isArray);
  if (!list) return listOf(json);
  const rows = list.map(bag);
  return rows.every((r) => r !== null) ? rows : null;
}

/** `rowsIn`, or the one record an answer is: a program that writes a record a line wrote one line. */
export function rowsOrOne(output: string, how: Kept, keys: readonly string[], isOne: (r: Bag) => boolean): Bag[] | null {
  const one = bag(wholeJson(output, how));
  return one && isOne(one) ? [one] : rowsIn(output, how, keys);
}

const TABLE_ROW = /^\s*\|/;
/** The cells of a Markdown table's row: a `|` written as itself (`\|`) parts none. */
function cellsOf(line: string): string[] {
  const cells: string[] = [];
  let cell = "";
  const text = line.trim();
  for (let i = 1; i < text.length; i++) {
    const c = text[i]!;
    if (c === "\\" && text[i + 1] === "|") cell += text[++i];
    else if (c === "|") {
      cells.push(cell.trim());
      cell = "";
    } else cell += c;
  }
  if (cell.trim()) cells.push(cell.trim());
  return cells;
}
/** The first Markdown table of an answer, a record a row. */
export function markdownRows(text: string): Bag[] | null {
  const lines = text.split("\n");
  const from = lines.findIndex((l, i) => TABLE_ROW.test(l) && /^[\s|:-]+$/.test(lines[i + 1] ?? "x") && lines[i + 1]!.includes("-"));
  if (from < 0) return null;
  const names = cellsOf(lines[from]!);
  if (names.length < 2 || names.length > 64 || new Set(names).size !== names.length || names.some((n) => !n)) return null;
  const rows: Bag[] = [];
  for (let i = from + 2; i < lines.length && TABLE_ROW.test(lines[i]!); i++) {
    const cells = cellsOf(lines[i]!);
    if (cells.length > names.length) return null;
    rows.push(Object.fromEntries(names.map((n, c) => [n, cells[c] ?? ""])));
  }
  return rows;
}

// ---------------------------------------------------------------------------------------------------- a named table

type ColKey =
  | "active" | "address" | "amount" | "arrives" | "assignee" | "assignees" | "attachment" | "attachments" | "attendees" | "author" | "available" | "bcc" | "branch"
  | "calendar" | "cause" | "changes" | "chat" | "checks" | "comment" | "cpu" | "created" | "currency" | "customer" | "date" | "description" | "domains"
  | "done" | "downloads" | "due" | "duration" | "email" | "ends" | "environment" | "events" | "failedAt" | "file" | "folder" | "framework" | "from" | "id"
  | "image" | "labels" | "lastSeen" | "list" | "memory" | "merge" | "message" | "milestone" | "name" | "node" | "note" | "number" | "paused" | "pending"
  | "place" | "plan" | "platform" | "ports" | "priority" | "project" | "published" | "reason" | "region" | "renews" | "replyTo" | "review" | "reviewers" | "runtime"
  | "sender" | "size" | "started" | "starts" | "status" | "subject" | "tag" | "tasks" | "title" | "to" | "type" | "unread" | "updated" | "uptime" | "url"
  | "version" | "when" | "zone";
/** What a column or a fact is called, in the app's words. */
export const col = (k: ColKey): string => say(`thread.native.int.col.${k}`);

export interface Column {
  label: string;
  /** A time is ISO 8601 (`isoAt`); a flag, whether it is so. */
  of: (r: Bag) => string | number | boolean | undefined;
  as?: "mono" | "num" | "flag" | "time";
  main?: boolean;
}

/** The most rows a table is made of, as the universal one has it. */
const ROWS_MOST = 1000;
const COLUMNS_MOST = 6;

/**
 * Records under columns chosen for them, in the order given, what names each first. One nothing is said in is left out, and
 * one every row says alike is said once, as a fact. `pageOf`: a row's own page, whose host is said as the press goes there.
 */
export function grid(all: readonly Bag[], columns: readonly Column[], pageOf?: (r: Bag) => unknown): { section: Section; same: Fact[] } | null {
  const rows = all.slice(0, ROWS_MOST);
  if (!rows.length) return null;
  const same: Fact[] = [];
  const kept: Array<TableCol & { cells: string[] }> = [];
  for (const [i, c] of columns.entries()) {
    const flag = c.as === "flag";
    const cells = rows.map((r) => {
      const v = c.of(r);
      return flag ? (v === true ? "yes" : "no") : v === undefined || typeof v === "boolean" ? "" : String(v).trim();
    });
    if (cells.every((v) => !v || v === "no")) continue;
    // What names a row is its own, and when it was is read beside it, however many are alike.
    if (i > 0 && c.as !== "time" && rows.length > 1 && new Set(cells).size === 1) {
      same.push({ k: c.label, v: flag ? say("thread.native.yes") : cells[0]! });
      continue;
    }
    kept.push({ key: `${i}`, label: c.label, num: c.as === "num", mono: c.as === "mono", flag, time: c.as === "time", ...(c.main ? { main: true } : {}), cells });
  }
  // No row is named: these are not the records they were read as.
  if (kept[0]?.key !== "0") return null;
  const hrefs = pageOf ? rows.map((r) => httpsHref(pageOf(r))) : [];
  const linked = hrefs.some(Boolean);
  const hosts = hrefs.map((h) => (h ? hostSaid(new URL(h).host) : ""));
  const oneHost = new Set(hosts.filter(Boolean)).size === 1;
  if (linked && oneHost) same.push({ v: hosts.find(Boolean)! });
  if (linked && !oneHost) kept.splice(1, 0, { key: "url", label: col("url"), mono: true, cells: hosts });
  const when = kept.filter((c) => c.time).at(-1);
  const shown = [...kept.filter((c) => !c.time).slice(0, when ? COLUMNS_MOST - 1 : COLUMNS_MOST), ...(when ? [when] : [])];
  const said = rows.map((_, i) => shown.map((c) => c.cells[i]!));
  return {
    section: { kind: "table", cols: fitted(shown.map(({ cells: _, ...c }) => c), said), rows: said, ...(linked ? { hrefs } : {}) },
    same: same.slice(0, 3),
  };
}

/** Records as a view: their table, over it how many and what they all say, less what the call itself asked for. Null where no table can be made of what is there. */
export function gridView(rows: readonly Bag[], count: string, columns: readonly Column[], asked: readonly Fact[] = [], pageOf?: (r: Bag) => unknown): View | null {
  if (!rows.length) return { sections: [] };
  const made = grid(rows, columns, pageOf);
  return made && { tally: [count, ...made.same.filter((f) => !asked.some((a) => a.v === f.v)).map(alike)], sections: [made.section] };
}

/** `n` of what the words of a call name (`server list`, `list_simulators`, `monitors`), in the service's own noun. */
export const countOfWords = (words: readonly string[], n: number): string => {
  const own = unitOf(words);
  return counted(own === "row" && words.length === 1 ? unitOf(["list", words[0]!]) : own, n);
};

/** A fact for each of these that says anything. */
export const factRows = (rows: ReadonlyArray<readonly [label: string, value: string | number | undefined, mono?: "mono"]>): Fact[] =>
  rows.flatMap(([k, v, mono]) => (v === undefined || v === "" ? [] : [{ k, v: String(v), ...(mono ? { mono: true } : {}) }]));
/** An address as a fact that opens it, saying the host it goes to. */
export const linkFact = (label: string, v: unknown): Fact[] => {
  const href = httpsHref(v);
  return href ? [{ k: label, v: readOf(href), mono: true, href }] : [];
};
export const factsSection = (rows: Fact[]): Section[] => (rows.length ? [{ kind: "facts", rows }] : []);

/** A table under what every row of it says alike: said once, over it. */
export const tabled = (made: ReturnType<typeof grid>): Section[] => (made ? [...factsSection(made.same.map((f) => (f.k ? f : { ...f, k: col("url") }))), made.section] : []);

/** What a call was given besides what its drawer draws: an argument each, as the universal reading says one. */
export const otherArgs = (args: Bag, drawn: readonly string[]): Fact[] =>
  Object.entries(args).flatMap(([k, v]): Fact[] => {
    const said = v === null || v === undefined || drawn.includes(k) || isSecret(k, v) || isUnread(v) || isBoilerplate(k, v) ? "" : oneLine(argOf(v));
    return said ? [{ k: labelOf(k), v: said }] : [];
  });

/** A list or a record as the names in it, where each has one (a person's, an issue's number); else as it is written. */
function insideOf(v: object): string {
  const all: unknown[] = Array.isArray(v) ? v : [v];
  const names = all.map((x) => word(x) || textAt(x, "name", "login", "title", "displayName", "email") || (numAt(x, "number") === undefined ? "" : `#${numAt(x, "number")}`));
  return names.every(Boolean) ? names.map(setting).join(", ") : argOf(v);
}
/** What a record says besides what is drawn of it, a fact each: whoever asked for a field finds it. One that is empty says nothing. */
export const othersOf = (r: Bag, drawn: ReadonlySet<string>): Fact[] =>
  Object.entries(openly(r)).flatMap(([k, v]): Fact[] => {
    if (drawn.has(k) || isSecret(k, v) || v === null || v === undefined || v === "" || (typeof v === "object" && !Object.keys(v).length)) return [];
    const label = labelOf(k);
    if (typeof v === "string" && TIME.test(v)) return factRows([[label, dayClock(msOf(v))]]);
    if (typeof v === "string" && httpsHref(v) && setting(v) === v) return linkFact(label, v);
    const said = typeof v === "object" ? insideOf(v) : typeof v === "string" && /^[A-Z]+(?:_[A-Z]+)*$/.test(v) ? stateWord(v) : argOf(v);
    return !said ? [] : [{ k: label, v: oneLine(said), ...(/^(?=.*\d)[\da-f]{7,64}$/.test(said) ? { mono: true } : {}) }];
  });
