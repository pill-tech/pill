// What the readings of Pill's own tools share (`coding.ts`, `workspace.ts`, `web.ts`): the chip the node gives such a
// call, a table of named columns, a post's first line, a time.

import { letters } from "../../../i18n/spacing";
import type { Fact, RowChip, Section, TableCol } from "../types";
import { answerOf, countOf } from "./universal";
import type { Kept, ToolCall } from "./universal";

export type Table = Extract<Section, { kind: "table" }>;

/** The most rows a list is made of (`ROWS_MOST`, `universal.ts`). */
export const LIST_MOST = 1000;

/** Whether a call is one of the engine's own kinds (`{ kind: "glob", … }`), not a tool's by its name. */
export const isEngines = (call: ToolCall): boolean => call.args.kind === call.tool;

/** Whether a call is Pill's own or its harness's: another server's tool of the same name is none of these. */
export const isOwn = (call: ToolCall): boolean => !call.server || call.server === "pill";

/**
 * The chip the node gives a call it has no words of its own for (`tool`, `row_hint.rs`): its records, counted by its
 * tool's name; none for a kind of the engine's. A folded line has the node's hint, so a reading that knows better says
 * so in its drawer's tally, never in a chip of its own.
 */
export function nodeChip(call: ToolCall, output: string, how: Kept = {}): RowChip | null {
  if (isEngines(call) || !output.trim()) return null;
  const n = answerOf(output, [], how).count;
  return n ? { count: countOf(call, n) } : null;
}

/** The widest a column kept on one line is, in letters, and the most all of them take: what names the row has the rest. */
const FIT_MOST = 16;
const FIT_ALL = 48;
/** A table's columns, each short one after the first kept on one line, so a long name beside it never breaks its words. */
function fitted(cols: readonly TableCol[], rows: readonly string[][]): TableCol[] {
  let room = FIT_ALL;
  return cols.map((c, at) => {
    // A time is drawn as how long ago it was, never as wide as it is written.
    const said = [c.label, ...(c.time ? [] : rows.map((r) => r[at]!))];
    // Its length first: a cell may be a page long, and only a short one is worth measuring.
    if (at === 0 || said.some((s) => s.length > FIT_MOST)) return c;
    const wide = Math.max(...said.map(letters));
    if (wide > Math.min(FIT_MOST, room)) return c;
    room -= wide;
    return { ...c, fit: true };
  });
}

/** Rows under named columns; a column nothing is said in is left out. Null for no rows. */
export function tableSection(cols: ReadonlyArray<TableCol>, rows: ReadonlyArray<Readonly<Record<string, string>>>): Table | null {
  const kept = cols.filter((c) => rows.some((r) => r[c.key]));
  if (!rows.length || !kept.length) return null;
  const cells = rows.slice(0, LIST_MOST).map((r) => kept.map((c) => r[c.key] ?? ""));
  return { kind: "table", cols: fitted(kept, cells), rows: cells };
}

/** A fact, where there is one to say. */
export const fact = (k: string, v: string, more: Partial<Fact> = {}): Fact[] => (v ? [{ k, v, ...more }] : []);

/** A time the hub gives in milliseconds, as a table's cell reads one; "" for anything else. */
export const isoOf = (v: unknown): string => (typeof v === "number" && Number.isSafeInteger(v) && v > 1e11 && v < 1e14 ? new Date(v).toISOString() : "");

/** The most of a text its first line is looked for in, and the most of that line that is said. */
const HEAD_MOST = 1000;
const LINE_MOST = 160;
/** The first line of what someone wrote, less its marks: what names a post in a list of them. */
export function firstLine(body: string): string {
  const line = body.slice(0, HEAD_MOST).split("\n").find((l) => l.trim()) ?? "";
  const said = line
    .trim()
    .replace(/^(?:#{1,6}|[-*>]) +/, "")
    .replace(/\[([^\][\n]{1,200})\]\([^()\s]{1,500}\)/g, "$1")
    .replace(/\*\*|__|`/g, "")
    .trim();
  return said.length > LINE_MOST ? `${said.slice(0, LINE_MOST).trimEnd()}\u2026` : said;
}
