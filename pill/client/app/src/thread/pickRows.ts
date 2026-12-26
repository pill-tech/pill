// The model picker's catalogue, pure: the hub's models under the harnesses that run them (`modelHarnesses.ts`), in the
// kit picker's shape (`kit/modelPick.ts`), worked out once per change of what it stands on and shared by every picker
// on the screen (`pickerData.ts`), with its lookups. Pure but for the memos, so the node tests read it with Solid's own.

import { createMemo } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import type { Auth } from "../settings/harnessAuth";
import { indexRows } from "../kit/modelPick";
import type { PickRow as KitRow, RowIndex } from "../kit/modelPick";
import { faceRows, modelState, pickerRows } from "./modelHarnesses";
import type { PickRow } from "./modelHarnesses";

/** What a row says of its model beside the harness: an off model is never listed, so it has no word. */
export function stateOf(m: Row): string {
  const kind = modelState(m);
  if (kind === "down") return "Down";
  if (kind === "limited") return "Limited";
  if (kind === "sign_in") return "Sign in again";
  return "";
}

/** A model's efforts as its row has them, low to high, blanks dropped. */
export const effortsOf = (model: Row | undefined): string[] => ((model?.efforts as unknown[] | undefined) ?? []).filter((e): e is string => typeof e === "string" && !!e);

/** A model's speeds (service tiers) as its row has them (`Model.speeds`), blanks dropped: none where not known. */
export const speedsOf = (model: Row | undefined): string[] => ((model?.speeds as unknown[] | undefined) ?? []).filter((e): e is string => typeof e === "string" && !!e);

/**
 * The picker's rows in the kit's shape. A row unchanged since last time (`faceRows` hands back the very same object)
 * maps to the very same kit row, so an open list redraws only what changed.
 */
export function kitRows(rows: readonly PickRow[], kept: ReadonlyMap<PickRow, KitRow>): KitRow[] {
  return rows.map((r) => {
    const was = kept.get(r);
    if (was) return was;
    const out: KitRow = { harness: r.harness, harnessName: r.face.name, model: r.name, name: r.name };
    if (r.face.provider) out.provider = r.face.provider;
    if (r.source) out.source = r.source;
    if (r.doubled) out.doubled = true;
    const es = effortsOf(r.model);
    if (es.length) out.efforts = es;
    const ss = speedsOf(r.model);
    if (ss.length) out.speeds = ss;
    if (r.state) out.state = r.state;
    return out;
  });
}

/**
 * The rows a picker that offers fewer models shows: the shared rows whose model `keep` lets through, asked once per
 * model, not once per row. Every row of a model it keeps is kept: whether a harness runs a model never depends on the
 * other models offered (`pickerRows`).
 */
export function rowsFor(base: readonly KitRow[], models: readonly Row[], keep: (model: Row) => boolean, keepHarness?: (harness: string) => boolean): KitRow[] {
  const allowed = new Set<string>();
  for (const m of models) if (keep(m)) allowed.add(typeof m.name === "string" ? m.name : "");
  return base.filter((r) => allowed.has(r.model) && (!keepHarness || keepHarness(r.harness)));
}

/** What the catalogue stands on: read inside its memo, so a change of any of them works it out again, once. */
export interface CatalogueInput {
  models: Accessor<readonly Row[]>;
  added: Accessor<readonly string[]>;
  accounts: Accessor<readonly Row[]>;
  authOf: (harness: string) => Auth;
  pillRouter: () => Row | null;
  /** The workspace's routing, for each harness's own choice of models on what it runs on (`routing.harness_models`). */
  routing?: () => unknown;
}

export interface Catalogue {
  /** Every model under every harness that runs it, in the kit picker's shape. */
  rows: Accessor<readonly KitRow[]>;
  /** The lookups over `rows`, made with them. */
  index: Accessor<RowIndex>;
  /** How many times `rows` has been worked out: for the tests and the bench. */
  builds: () => number;
}

/**
 * The shared catalogue: one memo for every picker that reads it. Lazy: nothing is worked out until a picker reads it
 * (a shut chip's face reads the lookups, an opening picker the rows), so a screen whose pickers name no model (a
 * project's composer, place only) works out nothing; while any chip reads it, it stays, worked out once per change.
 */
export function makeCatalogue(i: CatalogueInput): Catalogue {
  // A row that did not change is the same object (`faceRows`, then `kitRows`).
  let kept = new Map<string, PickRow>();
  let kitKept = new Map<PickRow, KitRow>();
  let built = 0;
  const rows = createMemo<readonly KitRow[]>(() => {
    const as = i.accounts();
    const pr = i.pillRouter();
    const routing = i.routing?.() ?? null;
    const faced = faceRows(pickerRows(i.models(), i.added(), as, i.authOf, pr, routing), as, i.authOf, stateOf, kept, pr, routing);
    kept = new Map(faced.map((r) => [r.key, r] as const));
    const out = kitRows(faced, kitKept);
    kitKept = new Map(faced.map((r, n) => [r, out[n]!] as const));
    built++;
    return out;
  }, { lazy: true });
  const index = createMemo(() => indexRows(rows()), { lazy: true });
  return { rows, index, builds: () => built };
}

/** The model, harness, effort and speed a choice holds, beside where it runs. */
interface Chosen {
  model: string | null;
  harness: string | null;
  effort: string | null;
  /** The speed (service tier): none is Standard. */
  speed?: string | null;
  /** The source, for a harness on several: none is the first that runs the model. */
  source?: string | null;
}

/**
 * A model change applied to a choice: where it runs (`place`, `target`) is kept as it was. The speed goes with the
 * model it was picked for: a value that names none (a picker that offers no speed) leaves the choice at Standard.
 */
export function withModel<C extends Chosen>(c: C, v: Chosen): C {
  const out: C = { ...c, model: v.model, harness: v.harness, effort: v.effort };
  if (v.speed) out.speed = v.speed;
  else delete (out as Chosen).speed;
  // The source goes with the model it was picked for too.
  if (v.source) out.source = v.source;
  else delete (out as Chosen).source;
  return out;
}

/** Where it runs applied to a choice: the model, its harness and its effort are kept as they were. */
export const withPlace = <C extends Chosen>(c: C, at: { place?: string | null; target?: string | null }): C => ({ ...c, ...at });
