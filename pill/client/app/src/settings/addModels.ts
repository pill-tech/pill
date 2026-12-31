// What the Add models sheet lists and sends (AddModelsModal.tsx), for its three ways in: OpenCode and Pi over every
// source each runs on, and pill-router over the models it serves by API key. Pure, so the node tests read it with no page.

import type { Row } from "@pill/sync";
import { catalogOf, contextWords, modelLabels } from "./authModel";
import type { CatalogEntry } from "./authModel";
import { harnessId, isAiLab, isApiProvider, pillRouterModels, tierKinds } from "./harnessAuth";
import type { Auth } from "./harnessAuth";
import { harnessModelOverride, namedHarnesses, nativeBound, nativeModels, pillRouterModelDefaultFor, pillRouterRunsIn, runsOnProvider, sourceKey, speaksWith, wayWords } from "../thread/modelHarnesses";
import { familyOf, modelFamily, runsFamily } from "../thread/modelFamily";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

const str = (v: unknown) => (typeof v === "string" ? v : "");

export type Origin = "API" | "Subscription";
export type Cap = "Reasoning" | "Tools" | "Vision";
const SAID = { API: "settings.addModels.api", Subscription: "settings.pillRouter.subscription", Reasoning: "fleet.authModel.reasoning", Tools: "fleet.authModel.tools", Vision: "fleet.authModel.vision" } as const;
/** An origin or a capability as a chip says it; the word itself is what a filter and a search know it by. */
export const kindWord = (k: Origin | Cap): string => t(SAID[k]);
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
  /** Its ID at its provider, where that is not its name. */
  id?: string;
  label: string;
  origins: Origin[];
  caps: Cap[];
  /** `200K`, or nothing where it is not known. */
  context: string;
  available: boolean;
  on: boolean;
  /** Named by its ID here, on a provider that does not list it: it is added there as it is applied. */
  fresh?: boolean;
}

export const entryKey = (source: string, model: string) => `${source}\u0001${model}`;
/** The most models one `harness.set_models` takes (the hub's `HARNESS_MODELS_BATCH_MOST`). */
export const BATCH_MOST = 500;
/** The most models one API provider serves (the hub's `API_MODELS_MOST`). */
export const PROVIDER_MOST = 200;

const ORIGIN: Readonly<Record<string, Origin>> = { api: "API", subscription: "Subscription" };
/** How a model pill-router routes is paid for, as its tiers say it. */
export const originsOf = (m: Row): Origin[] => tierKinds(m).map((k) => ORIGIN[k]!);
/** What pill-router routes that a harness could have on: all the sheet lists of it, on or off there. */
export const routedTo = (harness: string, pillRouter: Row | null): Row[] => pillRouterModels(pillRouter).filter((m) => pillRouterRunsIn(harness, m) && speaksWith(harness, m));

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
function runsOn(harness: string, auth: Auth, model: string, id: string, row: Row | undefined, accounts: readonly Row[]): boolean {
  const named = row ? namedHarnesses(row) : [];
  if (named.length) return named.some((h) => harnessId(h) === harnessId(harness));
  const family = row ? familyOf(row, accounts) : (modelFamily(model) ?? modelFamily(id));
  return auth.mode === "api" ? runsOnProvider(harness, family) : runsFamily(harness, family);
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
    const make = (model: string, on: boolean, rest: Pick<AddEntry, "id" | "label" | "origins" | "caps" | "context" | "available">): AddEntry => ({ key: entryKey(source, model), source, from, model, on: harnessModelOverride(i.routing, i.harness, source, model) ?? on, ...rest });
    if (auth.mode === "pill_router") {
      return inOrder(
        routedTo(i.harness, i.pillRouter).map((m) => make(str(m.id), pillRouterModelDefaultFor(i.pillRouter, i.harness, m), { label: str(m.id), origins: originsOf(m), caps: routedCaps(m), context: contextOf(rows.get(str(m.id))), available: m.available !== false })),
      );
    }
    const account = auth.mode === "account" ? auth.account : auth.mode === "api" ? auth.provider : null;
    if (!account) return [];
    const listed = catalogOf(account).models;
    const labels = modelLabels(listed);
    // An AI lab's harness runs what its own list has, whatever a provider lists: one it does not fails the whole batch.
    const native = nativeBound(i.harness, auth, i.models, i.accounts, i.pillRouter);
    return inOrder(
      listed
        .filter((m) => runsOn(i.harness, auth, m.name, m.id ?? "", rows.get(m.name), i.accounts) && native(rows.get(m.name) ?? ({ name: m.name } as Row)))
        .map((m) =>
          make(m.name, !!m.enabled, {
            ...(m.id && m.id !== m.name ? { id: m.id } : {}),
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
      const origins = originsOf(m);
      if (!origins.includes("API")) return [];
      const model = str(m.id);
      return [{ key: entryKey("pill_router", model), source: "pill_router", from: "pill-router", model, label: model, origins, caps: routedCaps(m), context: contextOf(rows.get(model)), available: m.available !== false, on: m.enabled !== false }];
    }),
  );
}

/** A filter over the list: every row, one source's, those that can serve now, or those that can do one thing. */
export interface AddFilter {
  id: string;
  name: string;
  n: number;
}

/**
 * The filters a list offers, each with how many it holds: its sources where it has several, else what they can do.
 * `routed`: pill-router's own list, whose models come and go with what serves them. `keep`: a source that has its
 * filter with no model in it yet (one just added), so the list it is waited for in is its own, and where no other
 * source has a model either: a model is looked for at models.dev only on a filter that names one source.
 */
export function filtersOf(entries: readonly AddEntry[], by: "source" | "ability", routed = true, keep?: { source: string; from: string }): AddFilter[] {
  if (by === "source") {
    const from = new Map<string, AddFilter>();
    for (const e of entries) {
      const f = from.get(e.source);
      if (f) f.n++;
      else from.set(e.source, { id: `source:${e.source}`, name: e.from, n: 1 });
    }
    if (keep?.source && !from.has(keep.source)) from.set(keep.source, { id: `source:${keep.source}`, name: keep.from, n: 0 });
    return [{ id: "all", name: t("settingsInline.advancedWords.all"), n: entries.length }, ...(from.size > 1 || keep?.source ? from.values() : [])];
  }
  const caps = CAPS.map((c) => ({ id: `cap:${c}`, name: kindWord(c), n: entries.filter((e) => e.caps.includes(c)).length }));
  if (!routed) return [{ id: "all", name: t("settingsInline.advancedWords.all"), n: entries.length }, ...caps.filter((c) => c.n > 0)];
  return [{ id: "all", name: t("settings.addModels.allApi"), n: entries.length }, { id: "available", name: t("settings.updates.available2"), n: entries.filter((e) => e.available).length }, ...caps.filter((c) => c.n > 0)];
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
  const name = `${e.model} ${e.id ?? ""} ${e.label}`.toLowerCase();
  const all = [name, e.from, ...e.origins, ...e.caps, ...[...e.origins, ...e.caps].map(kindWord), e.context].join(" ").toLowerCase();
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
  name: "harness.set_models" | "pill_router.set_model" | "account.set_model";
  args: Record<string, unknown>;
}

/**
 * What Apply sends: a harness's changes in one batch a source (each its own word), or pill-router's own switches one by
 * one. A model named by its ID is added to its provider first, off, so no other harness there is given it; what
 * models.dev says of it is never sent, as the hub would keep that as the member's own word.
 */
export function applyCommands(entries: readonly AddEntry[], draft: Draft, harness: string | null): AddCommand[] {
  const moved = changedOf(entries, draft);
  if (harness === null) return moved.map((e) => ({ name: "pill_router.set_model", args: { model: e.model, enabled: draft.get(e.key)! } }));
  const out: AddCommand[] = moved.filter((e) => e.fresh).map((e) => ({ name: "account.set_model", args: { account: providerOfSource(e.source), model: e.model, enabled: false } }));
  for (const source of new Set(moved.map((e) => e.source))) {
    const of = moved.filter((e) => e.source === source);
    for (let i = 0; i < of.length; i += BATCH_MOST) {
      const some = of.slice(i, i + BATCH_MOST);
      out.push({ name: "harness.set_models", args: { harness: harnessId(harness), source, models: Object.fromEntries(some.map((e) => [e.model, draft.get(e.key)!])) } });
    }
  }
  return out;
}

/** The API provider a source is, by name; "" for any other. */
export const providerOfSource = (source: string): string => (source.startsWith("api:") ? source.slice(4) : "");

/** An API provider with more models ticked than it may serve, and how many: the hub takes none of the batch. */
export function overMost(entries: readonly AddEntry[], draft: Draft): number {
  const on = new Map<string, number>();
  for (const e of entries) if (providerOfSource(e.source) && tickedOf(e, draft)) on.set(e.source, (on.get(e.source) ?? 0) + 1);
  const most = Math.max(0, ...on.values());
  return most > PROVIDER_MOST ? most : 0;
}

// ------------------------------------------------------------ models a provider does not list

/** One model models.dev knows, as `models.search` answers it: what is not known is left out. */
export interface KnownModel {
  id: string;
  name?: string;
  context_window?: number;
  supports_tools?: boolean;
  supports_reasoning?: boolean;
  supports_vision?: boolean;
}

/** A source a model may be named on. */
export interface NamedOn {
  source: string;
  from: string;
  /** Every model it has, on or off, by its name there and its ID: never named a second time, which would turn it off. */
  has: ReadonlySet<string>;
  /** It has a list of models of its own. */
  lists: boolean;
}

/**
 * The API providers among a harness's sources a model may be named on by its ID. None for an AI lab's harness whose own
 * list is known: it runs nothing that list lacks, so what the provider lists of it is all there is. Muse Code's bounds
 * nothing off its own account (`nativeBound`).
 */
export function namedOn(i: Pick<EntriesInput, "harness" | "auths" | "models" | "accounts">): NamedOn[] {
  if (isAiLab(i.harness) && harnessId(i.harness) !== "muse" && nativeModels(i.harness, i.models, i.accounts)) return [];
  return i.auths.flatMap((a) => {
    const source = a.mode === "api" && a.provider && isApiProvider(a.provider) ? sourceKey(i.harness, a) : null;
    if (!source) return [];
    const provider = (a as { provider: Row }).provider;
    const found = (provider.catalog as Row | undefined)?.discovery as Row | null | undefined;
    const has = new Set([...catalogOf(provider).models.flatMap((m) => [m.name, m.id ?? ""]), ...Object.entries((provider.models as Record<string, string> | undefined) ?? {}).flat()]);
    return [{ source, from: wayWords(a, i), has, lists: found?.ok === true && Number(found.found ?? 0) > 0 }];
  });
}

/** A model named by its ID on a provider, as a row: off until it is ticked. */
export function freshEntry(on: NamedOn, known: KnownModel): AddEntry {
  const caps = CAPS.filter((k) => (k === "Reasoning" ? known.supports_reasoning : k === "Tools" ? known.supports_tools : known.supports_vision));
  return { key: entryKey(on.source, known.id), source: on.source, from: on.from, model: known.id, label: known.name ?? known.id, origins: ["API"], caps, context: known.context_window ? contextWords(known.context_window) : "", available: true, on: false, fresh: true };
}

/** What models.dev found that the harness may run and the provider does not have, as rows. */
export const knownEntries = (found: readonly KnownModel[], on: NamedOn, harness: string): AddEntry[] =>
  found.filter((m) => m.id && runsOnProvider(harness, modelFamily(m.id)) && !on.has.has(m.id)).map((m) => freshEntry(on, m));

/** What was typed as an ID to add on a provider: none while it has a space in it, is one the list has, or may not run. */
export function typedEntry(typed: string, on: NamedOn, harness: string): AddEntry | null {
  const id = typed.trim();
  if (id.length < 2 || /\s/.test(id) || !runsOnProvider(harness, modelFamily(id)) || on.has.has(id)) return null;
  return freshEntry(on, { id });
}

/** models.dev is searched from this many characters. */
const TYPED_LEAST = 2;

/**
 * What is looked for at models.dev as it is typed, or "": only with one source to name a model on. A provider with a
 * list of its own is asked first, so only what no row there answers; one with none, whatever it has already.
 */
export function asksFor(typed: string, naming: readonly NamedOn[], matches: number): string {
  const q = typed.trim();
  return naming.length === 1 && q.length >= TYPED_LEAST && (!matches || !naming[0]!.lists) ? q : "";
}

/** What the sheet draws, in this order. */
export interface SheetRows {
  /** The sources' own that answer what was typed, and those named here before that do. */
  matches: AddEntry[];
  /** Found at models.dev. */
  known: AddEntry[];
  /** What was typed, as an ID to add. */
  typed: AddEntry[];
  /** Ticked here, and no answer to what was typed: last, so they push none of the answers out of sight. */
  selected: AddEntry[];
}

/**
 * The sheet's rows for what was typed. A row found at models.dev or typed stays in its own part once it is ticked, until
 * something else is typed: nothing moves from under the hand that ticked it.
 */
export function sheetRows(i: { typed: string; filter: string; harness: string; /** The sources' own. */ listed: readonly AddEntry[]; /** Named here and ticked, by row. */ fresh: readonly AddEntry[]; naming: readonly NamedOn[]; /** models.dev's answer to it. */ found: readonly KnownModel[]; draft: Draft }): SheetRows {
  const drawn = new Set<string>();
  const once = (rows: readonly AddEntry[]) => rows.filter((e) => !drawn.has(e.key) && !!drawn.add(e.key));
  const own = once(shownEntries(i.listed, i.filter, i.typed));
  const known = i.naming.length === 1 ? once(shownEntries(knownEntries(i.found, i.naming[0]!, i.harness), i.filter, "")) : [];
  const typed = once(i.naming.map((n) => typedEntry(i.typed, n, i.harness)).filter((e): e is AddEntry => !!e));
  const matches = [...own, ...once(shownEntries(i.fresh, i.filter, i.typed))];
  const selected = i.typed.trim() ? once(shownEntries([...i.listed, ...i.fresh].filter((e) => i.draft.get(e.key) === true), i.filter, "")) : [];
  return { matches, known, typed, selected };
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
