// A hub's history, for the demo and the tests that look for what it holds: `pill-hub get events` answers a page at a
// time, the oldest first, so one answer alone is only the start of it. Kept here, not in test/: the review hub's image
// has this folder and no test (deploy/review-hub/Dockerfile).

import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");

/**
 * Every event of the hub on the folder `hub` after the revision `rev`, oldest first, page by page. `ask` makes the
 * call: the hub's own program, unless a test gives its own.
 */
export function hubEvents(hub, rev = 0, ask = get) {
  const all = [];
  for (let at = { rev }; ; ) {
    const page = ask(hub, { ...at, limit: 5000 });
    if (!page.ok) throw new Error(`get events: ${JSON.stringify(page).slice(0, 600)}`);
    for (const event of page.result) all.push(event);
    if (!page.has_more) return all;
    at = { rev: page.next_rev, after_seq: page.next_seq };
  }
}

/** One page. It is megabytes: past what `execFileSync` holds of a program's words unless told. */
const get = (hub, request) => JSON.parse(execFileSync(HUB, ["get", "events", JSON.stringify(request), "--data", hub], { maxBuffer: 1 << 28 }).toString());
