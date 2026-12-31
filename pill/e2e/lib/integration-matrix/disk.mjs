// How fast the disk a run installs on takes a small write, timed as the run
// starts: a machine whose disk has stalled fails installs by the dozen at
// their time limits, and its log then says so apart from any plugin's own
// fault. A diagnostic only: it fails nothing and is no finding.

import { randomBytes } from "node:crypto";
import { open, rm } from "node:fs/promises";
import { join } from "node:path";

const MIB = 1024 * 1024;

/**
 * Writes `mib` MiB to a file in `dir`, each one synced, for at most `budgetMs`, and removes it. `{ mib, of, ms,
 * slowest_sync_ms }`: what was synced, out of how much, in how long; `stalled` when time ran out first, even inside a
 * sync that never ends; `error` when it could not be written. Never throws.
 */
export async function diskCheck(dir, { mib = 16, budgetMs = 10_000, openFile = open } = {}) {
  const path = join(dir, `disk-check-${process.pid}`);
  const block = randomBytes(MIB);
  const r = { mib: 0, of: mib, ms: 0, slowest_sync_ms: 0 };
  const t0 = performance.now();
  let over = false;
  const write = async () => {
    try {
      const f = await openFile(path, "w");
      try {
        while (r.mib < mib && !over) {
          await f.appendFile(block);
          const t = performance.now();
          await f.sync();
          r.slowest_sync_ms = Math.max(r.slowest_sync_ms, Math.round(performance.now() - t));
          r.mib++;
        }
      } finally {
        await f.close();
      }
    } finally {
      await rm(path, { force: true });
    }
  };
  let timer;
  const late = new Promise((res) => {
    timer = setTimeout(() => res({ stalled: true }), budgetMs);
  });
  const ended = await Promise.race([write().then(() => ({}), (e) => ({ error: String(e?.message ?? e).slice(0, 200) })), late]);
  clearTimeout(timer);
  over = true;
  // A copy: a write still under way changes nothing said here.
  return { ...r, ms: Math.round(performance.now() - t0), ...ended };
}

/** What `diskCheck` found, on one line of the log. */
export function diskLine(d) {
  if (d.error) return `disk at start: could not be checked: ${d.error}`;
  if (d.stalled) return `disk at start: STALLED, ${d.mib} of ${d.of} MiB written and synced in ${(d.ms / 1000).toFixed(1)} s: suspect this machine before a plugin for any timeout in this run`;
  return `disk at start: ${d.mib} MiB written and synced in ${d.ms} ms (${Math.round((d.mib * 1000) / Math.max(1, d.ms))} MiB/s, slowest sync ${d.slowest_sync_ms} ms)`;
}
