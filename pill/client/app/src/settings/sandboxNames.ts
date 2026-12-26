// What a person reads a cloud sandbox by, from its row of `sandboxes.list`: Settings' list and page, and the Terminal's
// picker and tabs. Pure, with no imports of the app, so the Terminal loads nothing of Settings and a test reads it alone.

import type { Row } from "@pill/sync";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/** An id or a name made of one (`thr_…`, `pill-thr_…`, `job_…`, `pill-job-…`, `sbx_…`, `bx_…`), or a numbered stand-in: never shown. */
const INTERNAL = /^(?:pill-)?(?:thr|job|sbx|bx|prj|plc|nod)_[0-9A-HJKMNP-TV-Z]{10,}$|^pill-job-\S+$/i;
export const isInternalName = (v: unknown): boolean => {
  const t = str(v).trim();
  return !t || INTERNAL.test(t) || /^Sandbox \d+$/i.test(t);
};

/**
 * What a person reads a sandbox by: a thread's by its title, a job's by its command, else its own name (a provider's
 * friendly one, never an id), else `fallback` ("Sandbox 3" in a list, by its place).
 */
export function sandboxDisplayName(s: Row, fallback: string): string {
  const own = isInternalName(s.name) ? "" : str(s.name).trim();
  const title = str(s.thread_title).trim();
  const job = str(s.job_name).trim();
  const kind = str(s.kind);
  if (kind === "thread") return title || own || "Untitled thread";
  if (kind === "job") return job || own || title || fallback;
  return title || job || own || fallback;
}
