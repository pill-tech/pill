// Claude Code's prompt cache lifetime, a role's and a thread's own (`prompt_cache_ttl`): which harness a role or a
// thread runs on, as only Claude Code's has one to set, and a thread's choice said (`thread.set_prompt_cache_ttl`).

import type { PickValue, RowIndex } from "../kit/modelPick";
import { shownHarness } from "../kit/modelPick";
import { toast } from "../kit/Toast";
import { sendSaid } from "../shell/sendSaid";
import { CACHE_TTLS } from "../settings/advancedWords";

/** The harness whose prompt cache has a lifetime to set. */
export const CACHE_HARNESS = "claude-code";

/**
 * The harness work runs on: that of the first of `picks` (a thread's own, then its role's, then what new work starts
 * on) that names a harness or a model, where the model has a row to say it; none while nothing does.
 */
export function runsOnHarness(index: RowIndex, ...picks: Array<Partial<PickValue> | null | undefined>): string | null {
  const pick = picks.find((p) => p?.harness || p?.model);
  return pick ? shownHarness(index, { model: pick.model ?? null, harness: pick.harness ?? null, effort: null }) : null;
}

/** What a thread's or a role's row names to run on, for `runsOnHarness`. */
export const pickOf = (r: Record<string, unknown> | null | undefined): Partial<PickValue> => ({ model: typeof r?.model === "string" ? r.model || null : null, harness: typeof r?.harness === "string" ? r.harness || null : null });

/** "Automatic" as a thread's menu says it: with its role's lifetime where that has one ("Automatic (1 hour)"). */
export const automaticWord = (roleTtl: string): string => (roleTtl ? `Automatic (${CACHE_TTLS.find((t) => t.value === roleTtl)?.name ?? roleTtl})` : "Automatic");

/** A thread's own lifetime ("1h", "5m"), or its role's again (""), said at once in a toast; a refusal says so in its place. */
export function setPromptCacheSaid(thread: string, ttl: string, name: string): void {
  const said = toast(`Prompt cache: ${name}`);
  sendSaid("thread.set_prompt_cache_ttl", { thread, prompt_cache_ttl: ttl || null }, "Couldn't change prompt cache", said);
}
