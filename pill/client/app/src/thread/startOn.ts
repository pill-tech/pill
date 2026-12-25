// What new work runs on before a model is picked for it: the workspace's default model, else what the hub says it would
// run it on, the model last used first (`record::reduce::setup::new_work_model`). Until the hub answers, the device's own
// guess stands in, so a new thread opens on a model at once and sends the one it shows (`startModel.ts`).
// Pure, so the node tests read it with no page.

import type { Row } from "@pill/sync";
import { rowIn, stateIsFault } from "../kit/modelPick";
import type { RowIndex } from "../kit/modelPick";

/** A model, and the harness and effort it is run with. */
export interface StartOn {
  model: string;
  harness: string | null;
  effort: string | null;
}

const str = (v: unknown): string => (typeof v === "string" ? v : "");

/** A model as a row or an answer says it; none where it names none. */
export function startFrom(v: unknown): StartOn | null {
  const r = v && typeof v === "object" ? (v as Record<string, unknown>) : null;
  const model = str(r?.model).trim();
  return model ? { model, harness: str(r!.harness) || null, effort: str(r!.effort) || null } : null;
}

/**
 * What the member's threads ran on, the newest first: only threads a person wrote in (`joined_at`), never a contact's
 * conversation, nor one in a project the member keeps in a compartment (`walled`).
 */
export function usedModels(threads: readonly Row[], walled: ReadonlySet<string>): StartOn[] {
  const mine = threads.filter((t) => {
    const tag = t.assistant as { contact_tier?: unknown } | null | undefined;
    // Outside projects, only one the member began: a helper there may be of work kept in a compartment, which its row
    // here does not say.
    const open = str(t.project) ? !walled.has(str(t.project)) : (t.origin as { kind?: unknown } | null | undefined)?.kind === "member" && !t.parent;
    return !!t.joined_at && !!str(t.model) && (!tag || tag.contact_tier === "owner") && open;
  });
  mine.sort((a, b) => Number(b.last_at ?? 0) - Number(a.last_at ?? 0));
  return mine.map((t) => startFrom(t)!);
}

/**
 * Whether a thread or a role that names `harness` and no model runs: a harness in `needing` runs nothing with none named
 * (`run.rs` `needs_model`), unless the default set is one it runs. `needing` null: not said (an older hub, or not yet),
 * and the hub has the last word.
 */
export function runsAlone(harness: string, needing: readonly string[] | null, set: StartOn | null, index: RowIndex): boolean {
  if (!needing?.includes(harness)) return true;
  return !!set && (set.harness ? set.harness === harness : !!rowIn(index, { ...set, harness }));
}

/**
 * Whether what one of the Assistant's threads follows runs (`RunsBy.assistant`): null where no model is `chosen` for the
 * Assistant. One whose row names no model (`named` empty) runs as a new one does, on the default where that model cannot
 * (`runs`, the hub's `assistant_runs`). One whose row names that model waits for it, whatever the default is (`own`, its
 * `assistant_own_runs`). One whose row still names another runs on that one: null, as it follows none.
 */
export function assistantFor(chosen: StartOn | null, named: string, runs: boolean, own: boolean): boolean | null {
  if (!chosen) return null;
  if (!named) return runs;
  return named === chosen.model ? own : null;
}

/** What a thread would run on, as far as the device knows. */
export interface RunsBy {
  own: { model: string | null; harness: string | null };
  /** What the role it runs as names; null with none. */
  role: { model: string | null; harness: string | null } | null;
  /**
   * It follows a model chosen for the Assistant: whether that runs. Null where it follows none. Its row holds a copy of
   * that model, which stays there once it cannot run: false, the row's own (`own`) is that copy, and counts for nothing.
   */
  assistant: boolean | null;
  /** Nothing need be named: the hub has a harness of its own, or what runs is not known yet. */
  anything: boolean;
  /** Whether new work that names nothing has a model (`startOn`). */
  start: boolean;
  runsAlone: (harness: string) => boolean;
}

/**
 * Whether what is sent has something to run on, as the hub resolves it (`model_for`). A harness named alone stays that
 * harness: the hub puts no model there that nobody chose. Nor is another put in place of one chosen for the Assistant.
 */
export function canRunOn(o: RunsBy): boolean {
  const own = o.assistant === false && o.own.model ? { model: null, harness: null } : o.own;
  if (own.model || o.role?.model || o.assistant) return true;
  const harness = own.harness || o.role?.harness;
  if (harness) return o.runsAlone(harness);
  return o.anything || (o.assistant === null && o.start);
}

/** Whether the catalogue runs a model now: a row of it, and not one down or signed out. */
export const runsNow = (index: RowIndex, v: StartOn): boolean => {
  const row = rowIn(index, { ...v });
  return !!row && !stateIsFault(row.state);
};

/**
 * The model new work starts on. The default, as it is, where one is set: whether it runs is said where it is used, and
 * another is never put in its place. Else the hub's word (`hub`), where it `runs` here too: it goes by when the member
 * last wrote, on any device, which a thread's row here does not say (`last_at` moves as its agent speaks too). Until it
 * answers, or where this device knows it is down or signed out: `hint` (what this device last sent on), then the newest
 * of `used`, whichever `runs` first. With none of them running, the hub's word all the same: it is waited for, and no
 * send is held back. An effort a thread's row leaves out (a list holds rows cut) comes from the hint where it names the
 * same model in the same harness.
 */
export function startOn(o: { set: StartOn | null; used: readonly StartOn[]; hint: StartOn | null; hub: StartOn | null; runs: (v: StartOn) => boolean }): StartOn | null {
  if (o.set) return o.set;
  if (o.hub && o.runs(o.hub)) return o.hub;
  const found = [...(o.hint ? [o.hint] : []), ...o.used].find(o.runs) ?? o.hub;
  if (!found || found.effort || !o.hint?.effort) return found;
  return o.hint.model === found.model && o.hint.harness === found.harness ? { ...found, effort: o.hint.effort } : found;
}
