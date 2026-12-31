// How the drawers say a number of things. The words themselves are the thread's catalogs' (`thread.native.*`), said in the
// app's language as they are drawn. A noun a command gave (`6 records`, `2 instances`) is its own word, and stays it.

import { t as say } from "../../i18n/t";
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
    case "row":
      return n === 1 ? say("thread.native.rows.one") : say("thread.native.rows.many", { n });
    default:
      return say("thread.native.counted", { n, noun: n === 1 ? unit : manyOf(unit) });
  }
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
