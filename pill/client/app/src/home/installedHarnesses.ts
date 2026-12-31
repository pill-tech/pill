// The harnesses Set up Pill offers in one tap: those a connected machine has installed that the workspace has not
// added, and only ones Pill supports. Pure, so it is tested with no page.

import { shippedHarness } from "../onboarding/data";

/** A name as setup compares it: `Claude Code`, `claude-code` and `claudecode` are one harness. */
export const squash = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

/** The engine's test harness: it stands in for a real one in tests and is never offered. */
const TEST_HARNESS = "mock";

const text = (v: unknown) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

/** A harness Pill ships. */
export const shipped = (name: string) => !!shippedHarness(name);

/**
 * Whether Pill supports a harness, as Set up Pill offers it: one of the workspace's harness `rows` (available or
 * added) by name as written anywhere, or one Pill ships. The `allowed` of {@link installedHarnesses}.
 */
export const known =
  (rows: ReadonlyArray<Record<string, unknown>>) =>
  (name: string): boolean =>
    rows.some((h) => squash(text(h.name)) === squash(name)) || shipped(name);

/**
 * Each installed harness once, signed in when any machine says so; none the workspace has, never the test one, never
 * a tool read for its usage alone (Memory's, not setup's), never one whose version Pill rules out (`error` beside a
 * `version`), which its first use installs anew (one that said no version still runs: the node's `runs_on_machine`),
 * and only those `allowed` says Pill supports (by default the harnesses it ships). An older machine also names harnesses Pill does not ship (Devin, Hermes, Cursor): never
 * offered.
 */
export function installedHarnesses(
  machines: ReadonlyArray<Record<string, unknown>>,
  has: (name: string) => boolean,
  allowed: (name: string) => boolean = shipped,
): Array<{ harness: string; signedIn: boolean }> {
  const out = new Map<string, { harness: string; signedIn: boolean }>();
  for (const machine of machines) {
    for (const h of (machine.harnesses as Array<Record<string, unknown>> | undefined) ?? []) {
      const harness = text(h.harness);
      const key = squash(harness);
      if (!h.installed || (h.error && h.version) || h.usage_only === true || !key || key === TEST_HARNESS || !allowed(harness) || has(harness)) continue;
      out.set(key, { harness, signedIn: !!h.signed_in || !!out.get(key)?.signedIn });
    }
  }
  return [...out.values()];
}
