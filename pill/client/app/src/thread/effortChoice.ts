// What a thread's model choice asks of the hub: the model, harness and effort a new thread starts on
// (`thread.create`), and what a change to a thread's choice hands it off to (`thread.handoff`). Pure, so the node
// tests read it with no page. The speed (service tier) rides with them: a member's own pick, Standard by default.

import { sameHarness } from "./handoffHints";
import { clampSpeed, harnessApplies, harnessSpeeds, pickedSpeed } from "../kit/modelPick";

/** The part of a picker's choice these read. */
export interface Chosen {
  model: string | null;
  harness: string | null;
  effort: string | null;
  /** The speed picked: none (`null`, or left out) is Standard. */
  speed?: string | null;
  /** The source picked, for a harness on several (OpenCode, Pi): none, the first of them that runs the model. */
  source?: string | null;
  place: string | null;
}

type Sourced = { model?: unknown; harness?: unknown; source?: unknown };

/**
 * The source a change says, or nothing: only one the member picked. With another model or harness the hub drops the one
 * it had, so the one picked with them is said; on the same ones, a new one. The one it has is never sent again (the hub
 * keeps a source since switched off, but takes none there anew), and none picked is never a clearing: it is a value that
 * says nothing of its source.
 */
export function sourceSaid(now: Sourced, was: Sourced): string | undefined {
  const to = String(now.source || "");
  const moved = (now.model || null) !== (was.model || null) || !sameHarness(String(now.harness || ""), String(was.harness || ""));
  return to && (moved || to !== String(was.source || "")) ? to : undefined;
}

/**
 * The model, harness and effort a new thread is made on: only what the member picked, and nothing in a project
 * (its discussions run on Hive's).
 */
export function createdOn(c: Chosen, picked: boolean, inProject: boolean): { model?: string; harness?: string; effort?: string; speed?: string; source?: string } {
  if (inProject || !picked) return {};
  // A speed only with the model it was picked for; Standard is said by leaving it out.
  const speed = c.model ? pickedSpeed(c.speed) : null;
  return { ...(c.model ? { model: c.model } : {}), ...(c.harness ? { harness: c.harness } : {}), ...(c.effort ? { effort: c.effort } : {}), ...(speed ? { speed } : {}), ...(c.model && c.source ? { source: c.source } : {}) };
}

/**
 * What a new thread's picker shows and sends. Until a model is picked, what new work starts on (`start`) stands where
 * the model goes: where it runs may be picked before any model is known. Once anything is picked, the start model's
 * speed is not carried with it: only a speed the member picks is sent.
 */
export function shownChoice<C extends Chosen>(choice: C, picked: boolean, inProject: boolean, start: Partial<Chosen>): C {
  if (inProject || choice.model) return choice;
  return { ...choice, ...start, ...(picked ? { speed: null } : {}) };
}

/**
 * The `thread.handoff` a change of a thread's choice from `was` to `c` sends; null when neither its model, its harness,
 * its effort nor its place changed. In a project the model, harness and effort are Hive's: only the place moves.
 *
 * A new model goes with the harness picked for it, where the picker names one: the hub refuses a model two or more
 * harnesses run with none named. The same model in another harness is a handoff too, and says the model with the
 * harness, so the harness never goes with another model than the one picked.
 *
 * On a new model, an effort left out lets the hub keep the thread's own where that model offers it and drop it where
 * it does not: none (the picker dropped one the model does not offer) and the same one as before are left out, and
 * only a newly picked one is said. On the same model, an effort alone is a handoff too, and none (`""`) clears the
 * thread's own, so it inherits again.
 *
 * The speed goes with the model it was picked for (`ThreadHandoff.speed`): on a new model only a speed faster than
 * Standard is said (left out, the hub clears the thread's own); on the same model a change of speed alone is a handoff
 * too, and Standard is said as `standard`, the thread's own pick, so it never goes back to inheriting a faster one.
 *
 * The source goes with the model and harness it was picked for (`ThreadHandoff.source`, `sourceSaid`): a change of it
 * alone is a handoff too, and a change of anything else on the same ones says nothing of it, so the hub keeps it.
 */
export function handoffOf(thread: string, c: Chosen, was: Chosen, inProject: boolean): Record<string, string | null> | null {
  const model = !inProject && c.model !== was.model;
  const harnessNow = c.harness ?? null;
  const harnessBefore = was.harness ?? null;
  const harnessMoved = !inProject && harnessNow !== null && harnessNow !== harnessBefore;
  const harness = (model || harnessMoved) && harnessNow !== null;
  const now = c.effort ?? null;
  const before = was.effort ?? null;
  const effort = inProject ? undefined : model ? (now !== null && !same(now, before) ? now : undefined) : !same(now, before) ? (now ?? "") : undefined;
  const speedNow = pickedSpeed(c.speed);
  const speed = inProject || !c.model ? undefined : model ? (speedNow ?? undefined) : speedNow !== pickedSpeed(was.speed) ? (speedNow ?? "standard") : undefined;
  const place = c.place !== was.place;
  const source = inProject || !c.model ? undefined : sourceSaid(c, was);
  if (!model && !harness && effort === undefined && speed === undefined && source === undefined && !place) return null;
  return {
    thread,
    ...(model || (harness && c.model) ? { model: c.model } : {}),
    ...(harness ? { harness: harnessNow } : {}),
    ...(effort !== undefined ? { effort } : {}),
    ...(speed !== undefined ? { speed } : {}),
    ...(source !== undefined ? { source } : {}),
    ...(place ? { place: c.place } : {}),
  };
}

/** Two efforts are the same, whatever their case; none is the same as none only. */
function same(a: string | null, b: string | null): boolean {
  return a === null || b === null ? a === b : a.toLowerCase() === b.toLowerCase();
}

/**
 * The effort a model picked in the picker starts with: the one chosen before where the new model offers it, in the
 * model's own spelling; none where it does not.
 */
export function keptEffort(effort: string | null, offered: readonly string[]): string | null {
  if (!effort) return null;
  return offered.find((e) => e.toLowerCase() === effort.toLowerCase()) ?? null;
}

/** A model and the effort set with it: a role's, the Assistant's or the workspace default's. */
export interface SetWith {
  model: string | null;
  effort: string | null;
}

/** Efforts by rank, lowest first: as `pill_proto::catalog::EFFORT_ORDER`. */
export const EFFORT_ORDER: readonly string[] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

/** Where an effort is in {@link EFFORT_ORDER}, whatever its case; null for one of no known name (`catalog::effort_rank`). */
function effortRank(effort: string): number | null {
  const at = EFFORT_ORDER.indexOf(effort.trim().toLowerCase());
  return at < 0 ? null : at;
}

/**
 * The effort of `offered` nearest `asked`, in the model's spelling (`runner::clamp_effort`): the highest at or below
 * it, else the lowest above it, by {@link EFFORT_ORDER}. `none` only when `none` was asked; an effort of no known
 * name, asked or offered, is never clamped to or from.
 */
export function clampEffort(asked: string, offered: readonly string[]): string | null {
  const rank = effortRank(asked);
  if (rank === null) return null;
  const none = effortRank("none");
  const ranked: [number, string][] = [];
  for (const e of offered) {
    const r = effortRank(e);
    if (r !== null && (r !== none || rank === none)) ranked.push([r, e]);
  }
  // As Rust's `max_by_key` (the last of equals) and `min_by_key` (the first of equals).
  let below: [number, string] | null = null;
  let above: [number, string] | null = null;
  for (const at of ranked) {
    if (at[0] <= rank) {
      if (!below || at[0] >= below[0]) below = at;
    } else if (!above || at[0] < above[0]) above = at;
  }
  return (below ?? above)?.[1] ?? null;
}

/**
 * The effort a thread's next turn asks, as the hub works it out (`runner/context.rs::turn_effort`), in `model`'s
 * spelling. In line: the thread's own, its role's fallback's (`fallbacks`: on one of their models, never the role's
 * own), its role's, the Assistant's (`assistant`: only for a thread that follows the Assistant) and the workspace
 * default's (on its model alone).
 *
 * The first of the thread's own, the fallback's and the role's that `model` offers is asked. Else one of them set for
 * this very model (a role with no model of its own counts as set for whichever model it runs on) is clamped to the
 * nearest the model offers ({@link clampEffort}) before the Assistant's or the default's is looked at: an effort set
 * lower down for the model never stands in for one asked higher up. A role bound to another model is not clamped
 * ahead of them. Then the Assistant's, as named or (set for this model) clamped; then the default's as named. Failing
 * all of these, the first in line that can be clamped is.
 *
 * Where the model says nothing of its efforts, the thread's own and a fallback's stand, and the others only on the
 * model they were set with: a role with no model of its own passes its effort to no such model.
 */
export function effectiveEffort(o: { own: string | null; role: SetWith | null; fallbacks?: readonly SetWith[]; assistant: SetWith | null; default: SetWith | null; model: string | null; efforts: readonly string[] }): string | null {
  if (!o.model) return null;
  const given = (e: string | null | undefined) => (e && e.trim() ? e.trim() : null);
  const offered = (e: string) => keptEffort(e, o.efforts);
  const fallback = o.role?.model === o.model ? undefined : (o.fallbacks ?? []).find((f) => f.model === o.model);
  const at = (effort: string | null, itsModel: boolean): [string, boolean] | null => (effort ? [effort, itsModel] : null);
  const own = at(given(o.own), true);
  const fromFallback = at(given(fallback?.effort), true);
  const fromRole = o.role ? at(given(o.role.effort), o.role.model === o.model) : null;
  const fromAssistant = o.assistant ? at(given(o.assistant.effort), o.assistant.model === o.model) : null;
  const fromDefault = o.default?.model === o.model ? at(given(o.default.effort), true) : null;
  const line = [own, fromFallback, fromRole, fromAssistant, fromDefault].filter((e): e is [string, boolean] => e !== null);
  if (!o.efforts.length) return line.find(([, itsModel]) => itsModel)?.[0] ?? null;
  // In the thread's tier a role with no model of its own clamps too.
  const roleUnbound = o.role != null && given(o.role.model) === null;
  const roleInTier = fromRole && roleUnbound ? at(fromRole[0], true) : fromRole;
  const threadTier = [own, fromFallback, roleInTier].filter((e): e is [string, boolean] => e !== null);
  for (const [effort] of threadTier) {
    const named = offered(effort);
    if (named) return named;
  }
  for (const [effort, itsModel] of threadTier) {
    const clamped = itsModel ? clampEffort(effort, o.efforts) : null;
    if (clamped) return clamped;
  }
  if (fromAssistant) {
    const [effort, itsModel] = fromAssistant;
    const named = offered(effort) ?? (itsModel ? clampEffort(effort, o.efforts) : null);
    if (named) return named;
  }
  const named = fromDefault ? offered(fromDefault[0]) : null;
  if (named) return named;
  for (const [effort] of line) {
    const clamped = clampEffort(effort, o.efforts);
    if (clamped) return clamped;
  }
  return null;
}

/** A model and the speed set with it: a role's, a fallback's, the Assistant's or the workspace default's. */
export interface SpeedWith {
  model: string | null;
  speed: string | null;
}

/**
 * The speed a thread's next turn asks of `model`, offered at `speeds`, as the hub works it out
 * (`runner/context.rs::turn_speed`): whoever owns the pick owns it whole, none included (none is Standard, never a cue
 * to look further). The thread's own pick (`standard` too) on whichever model it runs; Standard on a model the thread
 * chose itself (`chosen`) with no pick; on one of its role's fallbacks, that fallback's; on its role's own model, the
 * role's; on the Assistant's model (`assistant`: only for a thread that follows it), the Assistant's; on the default
 * model, the default's. Then clamped down to what the model is offered at (`clampSpeed`): never faster than picked,
 * and Standard on a model whose speeds are not known. Then as its harness sends it (`speed_option`, `harnessApplies`):
 * any on Codex, Fast alone on Claude Code, none elsewhere. `harness` left out: as picked, before the harness.
 */
export function effectiveSpeed(o: { own: string | null; chosen: boolean; role: SpeedWith | null; fallbacks?: readonly SpeedWith[]; assistant: SpeedWith | null; default: SpeedWith | null; model: string | null; speeds: readonly string[]; harness?: string | null }): string | null {
  if (!o.model) return null;
  const given = (s: string | null | undefined) => (s && s.trim() ? s.trim() : null);
  const fallback = o.role && o.role.model !== o.model ? (o.fallbacks ?? []).find((f) => f.model === o.model) : undefined;
  let picked: string | null;
  if (given(o.own)) picked = given(o.own);
  else if (o.chosen) picked = null;
  else if (fallback) picked = given(fallback.speed);
  else if (o.role && o.role.model === o.model) picked = given(o.role.speed);
  else if (o.assistant && o.assistant.model === o.model) picked = given(o.assistant.speed);
  else picked = o.default && o.default.model === o.model ? given(o.default.speed) : null;
  const clamped = clampSpeed(picked, o.speeds);
  return o.harness === undefined ? clamped : harnessApplies(o.harness, clamped);
}

/**
 * The speed a pick made over an inherited one says as the member's own: none where the pick only carries the speed
 * shown (`shown`, the default's or what a choice follows) as far as the picked model and harness offer it
 * (`clampSpeed` of `offered`): a change of effort or of harness twin never writes the default's faster speed down
 * unasked. A speed the member picked (other than that) stands. `offered`: the picked model's speeds, `harness` its
 * harness (`harnessSpeeds`). `from`: the harness the shown speed is set with, where known: what is carried is the speed
 * it runs at there (`harnessApplies`), so Fast pressed over an Ultra Fast that runs at Standard is the member's.
 */
export function unaskedSpeed(picked: string | null | undefined, shown: string | null | undefined, offered: readonly string[], harness: string | null | undefined, from?: string | null): string | null {
  const p = pickedSpeed(picked);
  if (!p || !pickedSpeed(shown)) return p;
  // The shown speed itself (a change of place alone, on a model or harness whose speeds are not known here), or as far
  // as the picked model and harness offer it.
  const ran = from ? harnessApplies(from, clampSpeed(shown, offered)) : shown;
  return p === pickedSpeed(shown) || p === clampSpeed(ran, harnessSpeeds(harness, offered)) ? null : p;
}
