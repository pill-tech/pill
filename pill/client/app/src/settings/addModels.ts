// What the Add models sheet lists and sends (AddModelsModal.tsx), for its three ways in: OpenCode and Pi over every
// source each runs on, and pill-router over the models it serves by API key. Pure, so the node tests read it with no page.

import type { Row } from "@pill/sync";
import { catalogOf, contextWords, modelLabels } from "./authModel";
import type { CatalogEntry } from "./authModel";
import { harnessId, isApiProvider, pillRouterModels, tierKinds } from "./harnessAuth";
import type { Auth } from "./harnessAuth";
import { harnessModelOverride, namedHarnesses, pillRouterRunsIn, sourceKey, speaksWith, wayWords } from "../thread/modelHarnesses";
import { familyOf, modelFamily, runsFamily } from "../thread/modelFamily";

const str = (v: unknown) => (typeof v === "string" ? v : "");

export type Origin = "API" | "Subscription";
export type Cap = "Reasoning" | "Tools" | "Vision";
export const CAPS: readonly Cap[] = ["Reasoning", "Tools", "Vision"];

/** One model on one source: what a row of the sheet is. */
export interface AddEntry {
  /** The source and the model: a model on two sources is two rows. */
  key: string;
  /** `account`, `pill_router` or `api:<provider>`. */
  source: string;
  /** The source as a person reads it. */
  from: string;
  /** The model's name on its source: what is sent. */
  model: string;
  label: string;
  origins: Origin[];
  caps: Cap[];
  /** `200K`, or nothing where it is not known. */
  context: string;
  available: boolean;
  on: boolean;
}

export const entryKey = (source: string, model: string) => `${source}\u0001${model}`;
/** The most models one `harness.set_models` takes (the hub's `HARNESS_MODELS_BATCH_MOST`). */
export const BATCH_MOST = 500;

const ORIGIN: Readonly<Record<string, Origin>> = { api: "API", subscription: "Subscription" };

function routedCaps(m: Row): Cap[] {
  const takes = ((m.input as Row | undefined)?.modalities as unknown[] | undefined) ?? [];
  const out: Cap[] = [];
  if (((m.efforts as unknown[] | undefined) ?? []).length) out.push("Reasoning");
  if (m.http_tools_supported === true) out.push("Tools");
  if (takes.includes("image")) out.push("Vision");
  return out;
}

function listedCaps(m: CatalogEntry): Cap[] {
  const c = m.caps ?? {};
  return CAPS.filter((k) => (k === "Reasoning" ? c.supports_reasoning : k === "Tools" ? c.supports_tools : c.supports_vision));
}

/** By name alone: where a row's own switch turns it off, it stays where it is (`SourcedModels`). */
export const byName = (a: AddEntry, b: AddEntry) => a.label.localeCompare(b.label) || a.model.localeCompare(b.model);
/** On first, then by name; a row keeps its place while the sheet is open, whatever is ticked. */
const inOrder = (rows: AddEntry[]) => rows.sort((a, b) => Number(b.on) - Number(a.on) || byName(a, b));

/** Whether the hub would take a listed model turned on for a harness (`provider_model_runs_in`): one it refuses fails the whole batch. */
function runsOn(harness: string, model: string, id: string, row: Row | undefined, accounts: readonly Row[]): boolean {
  if (!row) return runsFamily(harness, modelFamily(model) ?? modelFamily(id));
  const named = namedHarnesses(row);
  return named.length ? named.some((h) => harnessId(h) === harnessId(harness)) : runsFamily(harness, familyOf(row, accounts));
}

export interface EntriesInput {
  harness: string;
  auths: readonly Auth[];
  models: readonly Row[];
  accounts: readonly Row[];
  pillRouter: Row | null;
  routing: unknown;
}

/** Every model a harness could have on, on each source it runs on: `on` as the hub has it, its own word over the source's. */
export function harnessEntries(i: EntriesInput): AddEntry[] {
  const rows = new Map(i.models.map((m) => [str(m.name), m] as const));
  return i.auths.flatMap((auth) => {
    const source = sourceKey(i.harness, auth);
    if (!source) return [];
    const from = wayWords(auth, i);
    const make = (model: string, on: boolean, rest: Pick<AddEntry, "label" | "origins" | "caps" | "context" | "available">): AddEntry => ({ key: entryKey(source, model), source, from, model, on: harnessModelOverride(i.routing, i.harness, source, model) ?? on, ...rest });
    if (auth.mode === "pill_router") {
      const all = pillRouterModels(i.pillRouter);
      return inOrder(
        all
          .filter((m) => pillRouterRunsIn(i.harness, m) && speaksWith(i.harness, m))
          .map((m) => make(str(m.id), m.enabled !== false, { label: str(m.id), origins: tierKinds(m).map((k) => ORIGIN[k]!), caps: routedCaps(m), context: contextOf(rows.get(str(m.id))), available: m.available !== false })),
      );
    }
    const account = auth.mode === "account" ? auth.account : auth.mode === "api" ? auth.provider : null;
    if (!account) return [];
    const listed = catalogOf(account).models;
    const labels = modelLabels(listed);
    return inOrder(
      listed
        .filter((m) => runsOn(i.harness, m.name, m.id ?? "", rows.get(m.name), i.accounts))
        .map((m) =>
          make(m.name, !!m.enabled, {
            label: labels.get(m.name) ?? m.name,
            origins: [auth.mode === "account" ? "Subscription" : "API"],
            caps: listedCaps(m),
            context: m.caps?.context_window ? contextWords(m.caps.context_window) : contextOf(rows.get(m.name)),
            available: !m.refused,
          }),
        ),
    );
  });
}

const contextOf = (row: Row | undefined) => (typeof row?.context_window === "number" && row.context_window > 0 ? contextWords(row.context_window) : "");

/** pill-router's own models it serves by API key, each with the switch every harness on it shares. */
export function routerApiEntries(pillRouter: Row | null, models: readonly Row[]): AddEntry[] {
  const rows = new Map(models.map((m) => [str(m.name), m] as const));
  const all = pillRouterModels(pillRouter);
  return inOrder(
    all.flatMap((m) => {
      const kinds = tierKinds(m);
      if (!kinds.includes("api")) return [];
      const model = str(m.id);
      return [{ key: entryKey("pill_router", model), source: "pill_router", from: "pill-router", model, label: model, origins: kinds.map((k) => ORIGIN[k]!), caps: routedCaps(m), context: contextOf(rows.get(model)), available: m.available !== false, on: m.enabled !== false }];
    }),
  );
}

/** A filter over the list: every row, one source's, those that can serve now, or those that can do one thing. */
export interface AddFilter {
  id: string;
  name: string;
  n: number;
}

/** The filters a list offers, each with how many it holds: its sources where it has several, else what they can do. */
export function filtersOf(entries: readonly AddEntry[], by: "source" | "ability"): AddFilter[] {
  if (by === "source") {
    const from = new Map<string, AddFilter>();
    for (const e of entries) {
      const f = from.get(e.source);
      if (f) f.n++;
      else from.set(e.source, { id: `source:${e.source}`, name: e.from, n: 1 });
    }
    return [{ id: "all", name: "All", n: entries.length }, ...(from.size > 1 ? from.values() : [])];
  }
  const caps = CAPS.map((c) => ({ id: `cap:${c}`, name: c, n: entries.filter((e) => e.caps.includes(c)).length }));
  return [{ id: "all", name: "All API", n: entries.length }, { id: "available", name: "Available", n: entries.filter((e) => e.available).length }, ...caps.filter((c) => c.n > 0)];
}

const passes = (e: AddEntry, filter: string) => (filter === "all" ? true : filter === "available" ? e.available : filter.startsWith("cap:") ? e.caps.includes(filter.slice(4) as Cap) : filter === `source:${e.source}`);

/** Whether `token`'s letters come in order in `text`, close together: `snt46` finds `sonnet-4-6`. */
function near(token: string, text: string): boolean {
  if (token.length < 3) return false;
  for (let start = text.indexOf(token[0]!); start >= 0; start = text.indexOf(token[0]!, start + 1)) {
    let at = start;
    let k = 1;
    while (k < token.length) {
      at = text.indexOf(token[k]!, at + 1);
      if (at < 0) break;
      k++;
    }
    if (k === token.length && at - start < token.length * 2 + 2) return true;
  }
  return false;
}

/** How well a row answers what was typed: 2 where every word is in it, 1 where some only nearly is, 0 for none. */
export function matchOf(e: AddEntry, typed: string): 0 | 1 | 2 {
  const name = `${e.model} ${e.label}`.toLowerCase();
  const all = [name, e.from, ...e.origins, ...e.caps, e.context].join(" ").toLowerCase();
  let best: 1 | 2 = 2;
  for (const token of typed.trim().toLowerCase().split(/\s+/).filter(Boolean)) {
    if (all.includes(token)) continue;
    if (!near(token.replace(/[^a-z0-9]/g, ""), name.replace(/[^a-z0-9 ]/g, ""))) return 0;
    best = 1;
  }
  return best;
}

/** The rows a filter and what was typed leave, in the list's order, whole matches before near ones. */
export function shownEntries(entries: readonly AddEntry[], filter: string, typed: string): AddEntry[] {
  const kept = entries.filter((e) => passes(e, filter));
  if (!typed.trim()) return kept;
  const by = kept.map((e) => [e, matchOf(e, typed)] as const);
  return [...by.filter(([, m]) => m === 2), ...by.filter(([, m]) => m === 1)].map(([e]) => e);
}

/** The ticks a member moved, by row; a row put back as it was is no change, nor one the hub has since put there. */
export type Draft = ReadonlyMap<string, boolean>;
export const tickedOf = (e: AddEntry, draft: Draft) => draft.get(e.key) ?? e.on;
export const changedOf = (entries: readonly AddEntry[], draft: Draft) => entries.filter((e) => draft.has(e.key) && draft.get(e.key) !== e.on);
export function withTicks(entries: readonly AddEntry[], draft: Draft, ticks: ReadonlyArray<readonly [string, boolean]>): Draft {
  const on = new Map(entries.map((e) => [e.key, e.on] as const));
  const next = new Map(draft);
  for (const [key, want] of ticks) {
    if (on.get(key) === want) next.delete(key);
    else next.set(key, want);
  }
  return next;
}

export interface AddCommand {
  name: "harness.set_models" | "pill_router.set_model";
  args: Record<string, unknown>;
}

/** What Apply sends: a harness's changes in one batch a source (each its own word), or pill-router's own switches one by one. */
export function applyCommands(entries: readonly AddEntry[], draft: Draft, harness: string | null): AddCommand[] {
  const moved = changedOf(entries, draft);
  if (harness === null) return moved.map((e) => ({ name: "pill_router.set_model", args: { model: e.model, enabled: draft.get(e.key)! } }));
  const out: AddCommand[] = [];
  for (const source of new Set(moved.map((e) => e.source))) {
    const of = moved.filter((e) => e.source === source);
    for (let i = 0; i < of.length; i += BATCH_MOST) {
      const some = of.slice(i, i + BATCH_MOST);
      out.push({ name: "harness.set_models", args: { harness: harnessId(harness), source, models: Object.fromEntries(some.map((e) => [e.model, draft.get(e.key)!])) } });
    }
  }
  return out;
}

/** Whether a provider has a model already, on or off: in its catalog, or served from before it had one. */
export const hasModel = (provider: Row, model: string): boolean => [(provider.catalog as Row | undefined)?.models, provider.models].some((all) => !!all && Object.hasOwn(all as object, model));

/**
 * The API providers among a harness's sources a model may be named on by hand: a custom one whose models the hub could
 * not list. Never a sign-in, a preset, or one whose catalog was found.
 */
export function customIdProviders(auths: readonly Auth[]): Row[] {
  return auths.flatMap((a) => {
    if (a.mode !== "api" || !a.provider || !isApiProvider(a.provider) || (a.provider.api as Row).preset !== "custom") return [];
    const found = ((a.provider.catalog as Row | undefined)?.discovery ?? null) as Row | null;
    return found?.ok === true && Number(found.found ?? 0) > 0 ? [] : [a.provider];
  });
}
