// A routine's runs as its rows say them, for the sidebar's count of failing routines and the Routines screens
// (`Runs.tsx`), which are fetched when one is opened.

import type { Row } from "@pill/sync";

/** A whole value that only says nothing: the words a template or the DOM prints for a missing value, or a bare dash. */
const JUNK = /^(?:undefined|null|nan|\[object(?: [^\]]*)?\]|[-\u2010-\u2015\u00b7\u2022]+)$/i;

/**
 * Any value as text that is safe to draw: a trimmed string, a finite number (`5,000`), else `fallback` (`""` when left
 * out). Never "undefined", "null", "NaN", "[object …]" or a bare dash.
 */
export function put(v: unknown, fallback = ""): string {
  if (typeof fallback !== "string" || JUNK.test(fallback.trim())) fallback = "";
  if (typeof v === "string") {
    const t = v.trim();
    return t && !JUNK.test(t) ? t : fallback;
  }
  if (typeof v === "number" && Number.isFinite(v)) return v.toLocaleString("en-US");
  if (typeof v === "bigint") return v.toLocaleString("en-US");
  return fallback;
}

const row = (v: unknown): Row => (v && typeof v === "object" && !Array.isArray(v) ? (v as Row) : {});
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/**
 * What says whether a routine is failing (`runsOf`, `failingRuns`), for a list snapshot of every run: the sidebar's mark
 * needs only that it is, never the words of the failure (`error`, `summary`), which can be long.
 */
export const RUN_MARK_PICKED: string[] = ["routine", "started", "ended", "infra", "result"];

/** A routine's runs, newest first. */
export function runsOf(runs: Row[], routine: string): Row[] {
  return runs.filter((x) => x.routine === routine).sort((a, b) => Number(b.started) - Number(a.started));
}

/** How many of its last runs failed, one after another, and since when; a run its machine failed is passed over. */
export function failing(runs: Row[]): { n: number; since: number; error: string } | null {
  return failingRuns(runs);
}

/**
 * How many of its last runs failed, one after another, and since when, `runs` newest first. A run its machine failed
 * (`infra`) and a test run neither count nor break the row, and never give the time or the error: the newest counted failure's
 * error, the oldest's start. `most`: the newest so many alone, where the hub counts fewer (it was resumed since).
 */
export function failingRuns(runs: Row[], most = Infinity): { n: number; since: number; error: string } | null {
  let n = 0;
  let first: Row | null = null;
  let last: Row | null = null;
  for (const x of (Array.isArray(runs) ? runs : []).map(row)) {
    // A test run says nothing of the real ones: trying a failing routine never makes it read as well.
    if (!x.ended || x.infra === true || x.result === "test") continue;
    if (x.result !== "failed" || n >= most) break;
    n++;
    first ??= x;
    last = x;
  }
  if (!n || !first || !last) return null;
  return { n, since: num(last.started) ?? 0, error: put(first.error) || put(first.summary) };
}
