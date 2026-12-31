// How the drawers say a number of things. The words themselves are the thread's catalogs' (`thread.native.*`), said in the
// app's language as they are drawn. A noun a command gave (`6 records`, `2 instances`) is its own word, and stays it.

import { t as say } from "../../i18n/t";
import { dayClock, hm } from "../../times";
import "../../i18n/catalogs/en/thread";
import type { Status } from "./types";

export { say };

/** One of a noun of a command's as many: `policy` is `policies`, `address` `addresses`. */
export const manyOf = (one: string): string => (/[^aeiou]y$/.test(one) ? one.replace(/y$/, "ies") : /(?:s|x|ch|sh)$/.test(one) ? `${one}es` : `${one}s`);

/** `n` of a thing: one the app has words for, else the command's own noun. */
export function counted(unit: string, n: number): string {
  switch (unit) {
    case "pr":
      return n === 1 ? say("thread.native.prs.one") : say("thread.native.prs.many", { n });
    case "issue":
      return n === 1 ? say("thread.native.issues.one") : say("thread.native.issues.many", { n });
    case "result":
      return n === 1 ? say("thread.native.results.one") : say("thread.native.results.many", { n });
    case "match":
      return n === 1 ? say("thread.native.matches.one") : say("thread.native.matches.many", { n });
    case "file":
      return n === 1 ? say("thread.native.files.one") : say("thread.native.files.many", { n });
    case "wiki":
      return say(n === 1 ? "thread.native.tool.docs.one" : "thread.native.tool.docs.many", { n });
    case "row":
      return n === 1 ? say("thread.native.rows.one") : say("thread.native.rows.many", { n });
    default:
      return say("thread.native.counted", { n, noun: n === 1 ? unit : manyOf(unit) });
  }
}

/** A day with no time of day: what the clock says of its noon, less that, and its year only where it is not this one. Its midnight may be none: where clocks change then, the day begins at 01:00. */
export function dayOf(ms: number | undefined): string {
  if (ms === undefined) return "";
  const day = new Date(ms).setHours(12, 0, 0, 0);
  // Said from another day of this year: from its own, the clock says the time alone.
  const now = new Date();
  const from = new Date(now.getFullYear(), new Date(day).getMonth() ? 0 : 1, 1).getTime();
  return dayClock(day, from).replace(/,? 12:00$/, "");
}

const DAY = 86_400_000;
/** The longest ago that is said as so many days: past it nobody counts them. */
const AGO_MOST = 90 * DAY;
/** A moment by its day, where how long ago it was says less: over three months past, or still to come (by its hour where that is today). "" for any other. */
export function farSaid(at: number, now = Date.now()): string {
  if (at > now + 60_000) return new Date(at).toDateString() === new Date(now).toDateString() ? hm(at) : dayOf(at);
  return now - at > AGO_MOST ? dayOf(at) : "";
}

/** A code is a name, not an amount: never `1,000`. */
export const exitSaid = (code: number): string => say("thread.native.exit", { code: String(code) });

/** How an action stands, in a word. */
export function statusSaid(status: Status): string {
  switch (status) {
    case "sent":
      return say("thread.native.sent");
    case "delivered":
      return say("thread.native.delivered");
    case "started":
      return say("thread.native.started");
    case "exit 0":
      return exitSaid(0);
  }
}
