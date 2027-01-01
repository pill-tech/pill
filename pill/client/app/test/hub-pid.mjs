// The demo's hub process, found by the data it runs on, for the tests that pause it (`SIGSTOP`) to hold every answer and
// the seed that waits for it to end: only that demo's `pill-hub run`, never another hub on the same machine (a parallel
// test's, a developer's own).

import { readFileSync, readdirSync } from "node:fs";
import { resolve } from "node:path";

/** The pid of the `pill-hub run` on `hub`, or null with none. One that ended and is not reaped yet says no command line: none. */
function find(hub) {
  let procs;
  try {
    procs = readdirSync("/proc");
  } catch {
    throw new Error("finding the demo's hub needs Linux's /proc (where these tests run, on Boat): run this test there");
  }
  for (const d of procs) {
    if (!/^\d+$/.test(d)) continue;
    try {
      const argv = readFileSync(`/proc/${d}/cmdline`, "utf8").split("\0");
      if (!argv[0]?.endsWith("pill-hub") || argv[1] !== "run") continue;
      if (readFileSync(`/proc/${d}/environ`, "utf8").split("\0").some((v) => v.startsWith("PILL_HUB_DATA=") && resolve(v.slice(14)) === resolve(hub))) return Number(d);
    } catch {
      // Gone, or not ours to read.
    }
  }
  return null;
}

/**
 * The pid of the `pill-hub run` whose `PILL_HUB_DATA` is `hub` (Linux, as the tests run: read from `/proc`). Paused
 * (`SIGSTOP`), every command the page sends waits on the line, drawn ahead of the hub, as when the line is down.
 */
export function hubPid(hub) {
  const pid = find(hub);
  if (pid === null) throw new Error(`no hub running on ${hub}`);
  return pid;
}

/** Waits until no hub runs on `hub`: it drains for up to 10 s once asked to stop, and closes its databases as it ends. */
export async function hubGone(hub, withinMs = 30_000) {
  const until = Date.now() + withinMs;
  for (let pid; (pid = find(hub)) !== null; await new Promise((r) => setTimeout(r, 50)))
    if (Date.now() > until) throw new Error(`the hub on ${hub} (pid ${pid}) still runs ${withinMs} ms after it was asked to stop`);
}
