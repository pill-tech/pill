// Which harnesses can run a model, as the hub decides it (`could_run` in the
// record): never a model that is off, one served only by accounts that are
// off, or a harness not added or without a sign-in or provider that is on.
// And how a picker row says it: the harness's mark and name always,
// the provider only where the harness runs on whichever one it is given
// (OpenCode, Pi), after the name. Pure, so the picker, Dictation, @-mentions
// and the unit tests read one answer. A harness put on the workspace's
// pill-router runs only the models it serves that harness (the hub's
// `pill_router_serves`); every other harness is as it would be with no
// pill-router at all. Codex Security never runs, nor lists, a model that may
// be Antigravity's, Google's or Gemini's, or another maker's than OpenAI's,
// whatever names it (the owner's anti-ban rule, its third layer). Each harness
// may also turn a model on or off for itself alone on the provider it shares
// with others (`routing.harness_models`, the hub's
// `harness_allows_model_on_source`); `routing` is the workspace's, null where
// there is none, and with no harness's choice kept nothing is narrowed.

import type { Row } from "@pill/sync";
import { knownHarnessName } from "../harnessNames";
import { CODEX_SECURITY, PILL_ROUTER_UNREACHABLE, accountCapable, accountLabel, harnessId, isAntigravityAccount, isAiLab, providerNameFor, runsBare, severalAuths, signInOf, signsInOnNodes, tierKinds } from "../settings/harnessAuth";
import type { Auth, NamedAmong } from "../settings/harnessAuth";
import { blockedForCodexSecurity, familyOf, modelFamily, runsFamily } from "./modelFamily";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/composer";

const str = (v: unknown) => (typeof v === "string" ? v : "");

/** The harnesses that have a name for a model (`names.harnesses`), each once. */
export function namedHarnesses(model: Row): string[] {
  const names = ((model.names as Row | undefined)?.harnesses as Row[] | undefined) ?? [];
  return [...new Set(names.map((n) => str(n.harness)).filter(Boolean))];
}

/** A sign-in kept on one machine for its member's own turns: never one the gateway uses. */
const ownTurns = (a: Row) => (a.serves as Row | undefined)?.kind === "own_turns";

/** An account the hub may run a turn on: one of the gateway's, not switched off. */
export const isOn = (a: Row) => !ownTurns(a) && a.state !== "off";

/** A model's state as the hub keeps it (`{ state: "off" }`), or as a bare word on an older row. */
export function modelState(model: Row): string {
  const s = model.state as Row | string | undefined;
  if (!s) return "up";
  return typeof s === "string" ? s : str(s.kind ?? s.state) || "up";
}

/** A model the hub has switched off: no account serves it, or every one that does is off. */
export const isOffModel = (model: Row) => modelState(model) === "off";

/** Whether an account serves a model: it lists it, or the model names it. */
export function serves(account: Row, model: Row): boolean {
  // A key looked up, not every key listed: the picker asks this for every model under every account.
  const models = account.models as Row | undefined;
  const listed = !!models && Object.prototype.hasOwnProperty.call(models, str(model.name));
  return listed || ((model.accounts as unknown[] | undefined) ?? []).includes(str(account.name));
}

/** Whether an account that is on serves a model. */
export const servedOn = (model: Row, accounts: readonly Row[]) => accounts.some((a) => isOn(a) && serves(a, model));

/** The account a harness's auth runs it on, when there is one. */
const authAccount = (auth: Auth): Row | null => (auth.mode === "account" ? auth.account : auth.mode === "api" ? auth.provider : null);

/** One model pill-router routes, as the workspace row keeps it (`pill_router.models`, by canonical id). */
export function routedModel(pillRouter: Row | null, model: string): Row | null {
  const m = ((pillRouter?.models ?? {}) as Record<string, Row>)[model.trim()];
  return m && typeof m === "object" ? m : null;
}

const wiresOf = (m: Row) => ((m.wires as unknown[] | undefined) ?? []).filter((w): w is string => typeof w === "string");

/**
 * Whether a harness can send its requests for a model in a wire pill-router serves it in (the hub's `speaks_with`):
 * Claude Code Anthropic's alone, Codex and Muse Code OpenAI's Responses alone, the rest any HTTP wire. Antigravity (a
 * leased account) none. Codex Security the Responses API alone, and never to a model pill-router serves on Antigravity's
 * leased account or one of Antigravity's or Gemini's (`pillRouterModelBlockedForCodexSecurity`).
 */
export function speaksWith(harness: string, m: Row): boolean {
  const id = harnessId(harness);
  if (id === "antigravity" || PILL_ROUTER_UNREACHABLE.includes(id)) return false;
  const wires = wiresOf(m);
  if (id === "claude-code") return wires.includes("anthropic");
  if (id === CODEX_SECURITY) return wires.includes("openai_responses") && !pillRouterModelBlockedForCodexSecurity(m);
  if (id === "codex" || id === "muse") return wires.includes("openai_responses");
  return wires.some((w) => w !== "antigravity_grant");
}

/**
 * Whether pill-router's model is one Codex Security may never run (the hub's
 * `pill_router_model_blocked_for_codex_security`): one Antigravity's broker leases (`antigravity_grant`, whatever other
 * wire it is served in besides), one pill-router lists for Antigravity, one whose id or any alias is blocked
 * (`blockedForCodexSecurity`), or one not of OpenAI's family (`gpt-oss-*` and GLM on a pooled router among them).
 */
export function pillRouterModelBlockedForCodexSecurity(m: Row): boolean {
  const named = ((m.harnesses as unknown[] | undefined) ?? []).filter((h): h is string => typeof h === "string");
  const aliases = ((m.aliases as unknown[] | undefined) ?? []).filter((a): a is string => typeof a === "string");
  return (
    wiresOf(m).includes("antigravity_grant") ||
    named.some((h) => harnessId(h) === "antigravity") ||
    [str(m.id), ...aliases].some(blockedForCodexSecurity) ||
    modelFamily(str(m.id)) !== "codex"
  );
}

/**
 * Whether a harness may run a model pill-router routes (the hub's `pill_router_model_runs_in`): Antigravity only those
 * leased to it (`antigravity_grant`), whatever maker's, since it reaches pill-router over no HTTP wire; else only the
 * harnesses pill-router names for it, where it names some; else any but another maker's.
 */
export function pillRouterRunsIn(harness: string, m: Row): boolean {
  const id = harnessId(harness);
  if (id === "antigravity") return wiresOf(m).includes("antigravity_grant");
  if (id === CODEX_SECURITY && pillRouterModelBlockedForCodexSecurity(m)) return false;
  const named = ((m.harnesses as unknown[] | undefined) ?? []).filter((h): h is string => typeof h === "string");
  if (named.length) return named.some((h) => harnessId(h) === id);
  return runsFamily(id, modelFamily(str(m.id)));
}

/**
 * Whether the workspace's pill-router serves a model (by canonical id) to a harness now (the hub's
 * `pill_router_serves`): connected and on, the model routed and left on, the harness may run it and speaks a wire it
 * is served in. Never by whether it is available this minute: out of quota for now, it is still the harness's.
 */
export function pillRouterServes(pillRouter: Row | null, model: string, harness: string): boolean {
  if (!pillRouter || pillRouter.enabled === false) return false;
  const m = routedModel(pillRouter, model);
  if (!m || m.enabled === false) return false;
  return pillRouterRunsIn(harness, m) && (harnessId(harness) === "antigravity" || speaksWith(harness, m));
}

/**
 * Whether pill-router's model is on for a harness until the harness says otherwise (the hub's
 * `pill_router_model_default_for`): the member's switch of it there and, for Muse Code, a subscription among its tiers
 * or Meta's own family, so any other served by API key alone waits to be turned on. A pill-router that says no model's
 * tiers leaves the switch to decide.
 */
export function pillRouterModelDefaultFor(pillRouter: Row | null, harness: string, m: Row): boolean {
  if (m.enabled === false) return false;
  if (harnessId(harness) !== "muse" || tierKinds(m).includes("subscription") || modelFamily(str(m.id)) === "muse") return true;
  return Object.values((pillRouter?.models ?? {}) as Record<string, Row>).every((x) => !x || typeof x !== "object" || !tierKinds(x).length);
}

/** Each harness's own choice of models: `[harness][source][model] -> on` (the hub's `Routing::harness_models`). */
type HarnessModels = Record<string, Record<string, Record<string, unknown>>>;

function harnessModelsOf(routing: unknown): HarnessModels {
  const hm = (routing as Row | null | undefined)?.harness_models;
  return hm && typeof hm === "object" ? (hm as HarnessModels) : {};
}

/**
 * The source a harness runs its models on, as `routing.harness_models` keys it (the hub's `source_key_for_auth`):
 * `account`, `pill_router` or `api:<provider>`; null where it has nothing to run on (no provider, or one since removed,
 * or Pi, on API providers alone, with none set up).
 */
export function sourceKey(harness: string, auth: Auth): string | null {
  if (auth.mode === "account") return "account";
  if (auth.mode === "api") return auth.provider ? `api:${str(auth.provider.name)}` : null;
  if (auth.mode === "pill_router") return "pill_router";
  return API_ONLY.includes(harnessId(harness)) ? null : "account";
}

/** A harness's own word on a model on a source (the hub's `harness_model_override`), or null where it has none. */
export function harnessModelOverride(routing: unknown, harness: string, source: string, model: string): boolean | null {
  const id = harnessId(harness);
  for (const [h, sources] of Object.entries(harnessModelsOf(routing))) {
    if (harnessId(h) !== id) continue;
    const on = (sources?.[source] as Record<string, unknown> | undefined)?.[model.trim()];
    if (typeof on === "boolean") return on;
  }
  return null;
}

/**
 * Whether an API provider's own switch has a model on (the hub's `account_model_default`): as its catalog has it where
 * it lists the model, else whether it serves it at all (an account of old, or a model linked to it by hand). A
 * provider that lists no models at all serves whatever it is asked (the hub's `harness_model_enabled`).
 */
function providerModelOn(account: Row, model: string): boolean {
  const entries = (((account.catalog as Row | undefined)?.models as Row | undefined) ?? {}) as Row;
  const served = ((account.models as Row | undefined) ?? {}) as Row;
  if (!Object.keys(entries).length && !Object.keys(served).length) return true;
  if (Object.prototype.hasOwnProperty.call(entries, model)) return (entries[model] as Row | undefined)?.enabled !== false;
  return Object.prototype.hasOwnProperty.call(served, model);
}

/**
 * Whether a harness has a model on, on the source it runs on now (the hub's `harness_allows_model_on_source`): its own
 * word, else the source's switch every harness on it shares.
 */
export function harnessModelOn(harness: string, auth: Auth, model: string, routing: unknown = null, pillRouter: Row | null = null): boolean {
  const source = sourceKey(harness, auth);
  if (!source) return true;
  const own = harnessModelOverride(routing, harness, source, model);
  if (own !== null) return own;
  if (auth.mode === "pill_router") {
    const m = routedModel(pillRouter, model);
    return !m || pillRouterModelDefaultFor(pillRouter, harness, m);
  }
  if (auth.mode === "api") return !!auth.provider && providerModelOn(auth.provider, model.trim());
  if (auth.mode === "account" && auth.account) {
    const entry = ((((auth.account.catalog as Row | undefined)?.models as Row | undefined) ?? {}) as Row)[model.trim()] as Row | undefined;
    // Off by its provider's refusal is no switch: that is `offOwnSignIn`'s to say.
    return !entry || entry.enabled !== false || !!entry.refused;
  }
  return true;
}

/**
 * `pillRouterServes`, with the harness's own choice of the model on pill-router (the hub's `pill_router_serves_for`):
 * on for it though the member left it off for the rest, or off for it though on for the rest.
 */
export function pillRouterServesFor(pillRouter: Row | null, model: string, harness: string, routing: unknown = null): boolean {
  if (!pillRouter || pillRouter.enabled === false) return false;
  const m = routedModel(pillRouter, model);
  if (!m) return false;
  const on = harnessModelOverride(routing, harness, "pill_router", str(m.id) || model) ?? pillRouterModelDefaultFor(pillRouter, harness, m);
  return on && pillRouterRunsIn(harness, m) && (harnessId(harness) === "antigravity" || speaksWith(harness, m));
}

/**
 * Whether a harness on pill-router is offered a model it routes, as the picker and the hub's `could_run` have it:
 * pill-router serves it that model (`pillRouterServes`), and the model is not another maker's (`runsFamily`), for a
 * model no account serves and no harness names, as pill-router's own are. Antigravity and Muse Code are spared the family
 * gate: each is served only what is leased to it or named for it, whatever maker's (`SOURCE_GRANTED`). A harness's page
 * lists these, so the page never shows a model the picker leaves out or the hub refuses, nor one the harness turned off
 * for itself (`routing.harness_models`), so its count agrees with its own Models switches.
 */
export function pillRouterOffers(pillRouter: Row | null, model: string, harness: string, routing: unknown = null): boolean {
  // With `routing`, the harness's own word on the model wins over pill-router's switch (`pillRouterServesFor`).
  const serves = pillRouterServesFor(pillRouter, model, harness, routing);
  return serves && (SOURCE_GRANTED.includes(harnessId(harness)) || runsFamily(harness, modelFamily(model.trim())));
}

/**
 * Whether pill-router routes a model a harness could run were every switch on, pill-router's own and the harness's
 * (`pillRouterOffers` with the model turned on for the harness alone). By it the harness's pill-router panel says
 * "0 on" where each was turned off, and "None yet" only where there is nothing it could run (#29238 m1).
 */
export function pillRouterCouldOffer(pillRouter: Row | null, model: string, harness: string): boolean {
  const m = routedModel(pillRouter, model);
  if (!m) return false;
  const id = str(m.id) || model.trim();
  return pillRouterOffers(pillRouter, model, harness, { harness_models: { [harness]: { pill_router: { [id]: true } } } });
}

/** The makers' harnesses that may run another maker's model where their source gives it them (the hub's `SOURCE_GRANTED_HARNESSES`). */
const SOURCE_GRANTED: readonly string[] = ["antigravity", "muse"];

/** Whether a harness may run a model of `family` on an API provider that serves it: Muse Code any maker's (the hub's `api_provider_grants`), the rest as `runsFamily`. */
export const runsOnProvider = (harness: string, family: string | null): boolean => harnessId(harness) === "muse" || runsFamily(harness, family);

/**
 * Whether the source a harness is on gives it a model whatever maker's (the hub's `source_grants`): pill-router, one it
 * leases Antigravity or names Muse Code for; an API provider, any for Muse Code (which it serves is asked besides).
 * Every other harness, and these on their own accounts, stay held to their family.
 */
function sourceGrants(harness: string, auth: Auth, model: string, pillRouter: Row | null, routing: unknown = null): boolean {
  if (auth.mode === "pill_router") return SOURCE_GRANTED.includes(harnessId(harness)) && pillRouterServesFor(pillRouter, model, harness, routing);
  return auth.mode === "api" && !!auth.provider && harnessId(harness) === "muse";
}

/**
 * Whether pill-router refuses a model to a harness on it (the hub's `pill_router_refuses`). Antigravity on a
 * pill-router that has synced no models yet runs on its leased account as it would on its own: nothing narrows it.
 */
function pillRouterRefuses(harness: string, model: string, pillRouter: Row | null, routing: unknown = null): boolean {
  const unsynced = Object.keys((pillRouter?.models ?? {}) as Row).length === 0;
  if (harnessId(harness) === "antigravity" && unsynced) return false;
  return !pillRouterServesFor(pillRouter, model, harness, routing);
}

/** The harnesses that run on an API provider alone (the hub's `API_ONLY_HARNESSES`): with none named, they are not set up. Pi. */
export const API_ONLY: readonly string[] = ["pi"];

/**
 * Whether a harness can run a turn, as the hub has it (`auth_ready`): the account or API provider its auth names, there
 * and not off. With nothing named, Pi is not set up, nor is a harness an official account signs in (Claude Code,
 * Codex, Antigravity, Muse Code, OpenCode) with no sign-in at the hub; a harness a member added runs on its node's own
 * sign-in. Stricter than `auth_ready` on purpose for the account harnesses with no sign-in at the hub: the hub would
 * run one on its node's isolated home, which holds no sign-in unless a member made one there, so it is not offered
 * (every account harness signs in once, at the hub: `signsInOnNodes` names none).
 * On pill-router: while it is connected and on, and the harness reaches it (`auth_ready_with`).
 */
export function setUp(harness: string, auth: Auth, pillRouter: Row | null = null): boolean {
  // An account harness with no account at the hub is not set up: it signs in once, at the hub (`signsInOnNodes` names
  // none, so no node's own sign-in stands in for it).
  if (auth.mode === "account") return auth.account ? isOn(auth.account) : signsInOnNodes(harness);
  if (auth.mode === "api") return !!auth.provider && isOn(auth.provider);
  if (auth.mode === "pill_router") return !!pillRouter && pillRouter.enabled !== false && !PILL_ROUTER_UNREACHABLE.includes(harnessId(harness));
  return !API_ONLY.includes(harnessId(harness)) && (!accountCapable(harness) || signsInOnNodes(harness));
}

/**
 * Whether a harness runs on a sign-in its node keeps, which the hub holds no account of (the hub's `keeps_own_sign_in`):
 * not an account harness, not Pi, and not put on an API provider or pill-router. A harness a member added. Muse Code
 * and OpenCode are account harnesses (signed in once at the hub), so neither is one.
 */
export function keepsOwnSignIn(harness: string, auth: Auth): boolean {
  return !accountCapable(harness) && !API_ONLY.includes(harnessId(harness)) && auth.mode !== "api" && auth.mode !== "pill_router";
}

/**
 * A model the accounts that know it have switched off (no account on serves it), or the hub keeps as off. A provider's
 * refusal (a catalog entry's `refused`) is no switch: it keeps only the harnesses on that account from the model
 * (`offOwnSignIn`), as the hub's `switched_off` has it.
 */
function switchedOff(model: Row, accounts: readonly Row[]): boolean {
  if (isOffModel(model)) return true;
  const name = str(model.name);
  const listed = (a: Row) => {
    const entries = (((a.catalog as Row | undefined)?.models as Row | undefined) ?? {}) as Row;
    if (!Object.prototype.hasOwnProperty.call(entries, name)) return false;
    return !(entries[name] as Row | undefined)?.refused;
  };
  const knows = (a: Row) => !ownTurns(a) && (serves(a, model) || listed(a));
  return accounts.some(knows) && !servedOn(model, accounts);
}

/** On an API provider, or pill-router, that does not serve the model: it runs only what that serves it. */
function onOtherProvider(harness: string, auth: Auth, model: Row, pillRouter: Row | null, routing: unknown = null): boolean {
  if (!harnessModelOn(harness, auth, str(model.name), routing, pillRouter)) return true;
  if (auth.mode === "api") return !auth.provider || !serves(auth.provider, model);
  if (auth.mode === "pill_router") return pillRouterRefuses(harness, str(model.name), pillRouter, routing);
  return false;
}

/** A provider's name as the hub compares it (`provider_is`): `codex`, `openai` and `chatgpt` are one. */
const canonProvider = (p: string) => {
  const s = p.toLowerCase().replace(/[^a-z0-9]/g, "");
  return s === "openai" || s === "chatgpt" ? "codex" : s;
};

/**
 * Whether an account is a sign-in whose plan decides which models a harness may run on it (the hub's
 * `sign_in_scopes_models`): a Codex sign-in, a ChatGPT account, whose backend refuses a model its plan does not serve
 * though an API key or a router serves it.
 */
export function signInScopesModels(account: Row): boolean {
  return str(account.kind) === "sign_in" && canonProvider(str(account.provider)) === "codex";
}

/**
 * Whether a harness runs on a sign-in of its own at the hub that is known not to serve a model (the hub's
 * `off_own_sign_in`). The sign-in is entitled to the model where its provider never refused it there and it serves the
 * model (by its name or one of the harness's own names for it), or, on a sign-in whose plan decides what it runs
 * (`signInScopesModels`), hides it from its pickers (not listed off). Not entitled, the harness is barred where
 * pill-router alone made the row (`from_pill_router`); where pill-router, connected and on, routes it while no account
 * on serves it; where the sign-in's subscription listed its models and no harness has a name for the model; or, on a
 * sign-in whose plan decides what it runs, where its provider refused it, or its subscription listed its models while
 * another account serves it. Muse Code on its own sign-in is so never offered a model only pill-router routes.
 */
export function offOwnSignIn(harness: string, auth: Auth, model: Row, accounts: readonly Row[], pillRouter: Row | null = null): boolean {
  if (auth.mode !== "account" || !auth.account) return false;
  const own = auth.account;
  if (str(own.kind) !== "sign_in") return false;
  const scoped = signInScopesModels(own);
  const name = str(model.name);
  const catalog = (own.catalog as Row | undefined) ?? {};
  const entries = (catalog.models as Row | undefined) ?? {};
  const entry = Object.prototype.hasOwnProperty.call(entries, name) ? (entries[name] as Row | undefined) : undefined;
  const refused = !!entry?.refused;
  if (scoped && refused) return true;
  const discovery = catalog.discovery as Row | undefined;
  const hidden = ((discovery?.hidden as unknown[] | undefined) ?? []).map(str);
  // Only a sign-in whose plan decides what it runs (Codex) serves what it hides: Muse Code's hidden image models never.
  const hiddenCounts = scoped && (!entry || (!entry.refused && entry.enabled !== false));
  const id = harnessId(harness);
  const harnessNames = ((model.names as Row | undefined)?.harnesses as Row[] | undefined) ?? [];
  const ownNames = harnessNames
    .filter((n) => harnessId(str(n.harness)) === id)
    .map((n) => str(n.name).trim())
    .filter(Boolean);
  const served = (own.models as Row | undefined) ?? {};
  const entitled =
    !refused &&
    (serves(own, model) ||
      [name, ...ownNames].some(
        (n) => Object.prototype.hasOwnProperty.call(served, n) || Object.values(served).some((there) => str(there).trim() === n) || (hiddenCounts && hidden.includes(n)),
      ));
  if (entitled) return false;
  const listed = discovery?.ok === true;
  const servedElsewhere = accounts.some((a) => str(a.name) !== str(own.name) && isOn(a) && serves(a, model));
  const routed = !!pillRouter && pillRouter.enabled !== false && !!routedModel(pillRouter, name);
  const fromPillRouter = model.from_pill_router === true;
  if (fromPillRouter || (routed && !servedElsewhere)) return true;
  if (listed && harnessNames.length === 0) return true;
  return scoped && listed && servedElsewhere;
}

/**
 * The harnesses, of those added and set up, that can run a model, as the hub has it. A model that is off (or whose
 * accounts are all off) runs only in a harness it names that keeps its own sign-in (one a member added; never Muse Code,
 * an account harness).
 * A harness on an API provider runs only that provider's models, whatever names it has. Otherwise the names decide; a
 * model with none goes to the harnesses whose sign-in or API provider is on and serves it; one no account serves, to
 * any. One served only by accounts that are off runs nowhere. With no names, a maker's model (Claude, GPT, Gemini,
 * Muse) never runs in another maker's harness (`runsFamily`): a shared router offers Claude to OpenCode, never to Codex,
 * unless the harness's source gives it the model whatever maker's (`sourceGrants`: Antigravity and Muse Code on
 * pill-router, Muse Code on an API provider). A harness on pill-router runs only what pill-router serves it
 * (`pillRouterServes`); `pillRouter` is the workspace's (`workspace.pill_router`), null where none is connected.
 * A harness on a Codex (ChatGPT) sign-in never runs a model that sign-in is known not to serve, named for it or not
 * (`offOwnSignIn`).
 */
export function couldRun(model: Row, added: readonly string[], accounts: readonly Row[], authOf: (harness: string) => Auth, pillRouter: Row | null = null, routing: unknown = null): string[] {
  const several = new Map(added.map((h) => [h, waysOf(h, accounts, routing)] as const));
  return couldRunOn(model, added, several, accounts, authOf, pillRouter, routing).map((r) => r.harness);
}

/**
 * Whether a harness on pill-router could run a model but for its being off for it by default
 * (`pillRouterModelDefaultFor`), the member having it on there: its page lists it, off, to be turned on.
 */
export function offByDefault(model: Row, harness: string, accounts: readonly Row[], auth: Auth, pillRouter: Row | null): boolean {
  const name = str(model.name);
  const m = auth.mode === "pill_router" ? routedModel(pillRouter, name) : null;
  if (!m || m.enabled === false || pillRouterModelDefaultFor(pillRouter, harness, m)) return false;
  return couldRun(model, [harness], accounts, () => auth, pillRouter, { harness_models: { [harness]: { pill_router: { [str(m.id) || name.trim()]: true } } } }).length > 0;
}

/** One source of a harness on several: how it gets in there, and the source as `source` names it on the wire. */
export interface Way {
  source: string;
  auth: Auth;
}

/** The sources of a harness on several at once, in the order a turn tries them; null for one on its one auth. */
export function waysOf(harness: string, accounts: readonly Row[], routing: unknown): Way[] | null {
  const ways = severalAuths(harness, accounts, routing)?.flatMap((auth) => {
    const source = sourceKey(harness, auth);
    return source ? [{ source, auth }] : [];
  });
  return ways?.length ? ways : null;
}

/**
 * How a turn of `model` gets in, in `harness`: its one auth, or on several sources the one named (`source`) where it runs
 * the model, else the first that does, as the hub passes a pinned one over (`resolve_turn_auth`).
 */
export function authOn(model: Row | undefined, harness: string, source: string | null, accounts: readonly Row[], auth: Auth, pillRouter: Row | null, routing: unknown): Auth {
  const ways = waysOf(harness, accounts, routing);
  if (!ways) return auth;
  const runs = (w: Way) => !model || runnable(model, [harness], accounts, () => w.auth, pillRouter, routing).length > 0;
  const named = ways.find((w) => w.source === source);
  return (named && runs(named) ? named : (ways.find(runs) ?? ways[0]!)).auth;
}

/** Each harness that could run a model and, for one on several sources, those of them that run it (`ways`). */
function couldRunOn(model: Row, added: readonly string[], several: ReadonlyMap<string, Way[] | null>, accounts: readonly Row[], authOf: (harness: string) => Auth, pillRouter: Row | null, routing: unknown): Array<{ harness: string; ways: Way[] | null }> {
  const may = added.filter((h) => harnessId(h) !== CODEX_SECURITY || !blockedForCodexSecurityRow(model, accounts, authOf(h), pillRouter));
  const one = new Set(runnable(model, may.filter((h) => !several.get(h)), accounts, authOf, pillRouter, routing));
  return may.flatMap((harness): Array<{ harness: string; ways: Way[] | null }> => {
    const all = several.get(harness);
    if (!all) return one.has(harness) ? [{ harness, ways: null }] : [];
    // Each source judged alone, as the hub judges a turn put on it: a model one refuses may still run on another.
    const ways = all.filter((w) => runnable(model, [harness], accounts, () => w.auth, pillRouter, routing).length > 0);
    return ways.length ? [{ harness, ways }] : [];
  });
}

/**
 * Whether Codex Security may never run a model row, failing closed (the hub's `blocked_for_codex_security`, asked of
 * every name it goes by): its name, a provider's or a harness's name for it, an id an account that may serve it
 * serves it as, or its maker family as the hub reads it (`familyOf`); or the account Codex Security is put on is
 * Antigravity's or Google's.
 */
function blockedForCodexSecurityRow(model: Row, accounts: readonly Row[], auth: Auth, pillRouter: Row | null): boolean {
  const on = authAccount(auth);
  if (on && isAntigravityAccount(on)) return true;
  // An API provider at the workspace's pill-router is pill-router: held to its stricter rule, whatever it lists.
  if (on && auth.mode === "api" && pointsAtPillRouter(on, pillRouter) && pillRouterBlocksForCodexSecurity(on, model, pillRouter)) return true;
  const names = (model.names as Row | undefined) ?? {};
  const given = [...((names.providers as Row[] | undefined) ?? []), ...((names.harnesses as Row[] | undefined) ?? [])].map((n) => str(n.name));
  const gateway = accounts.filter((a) => !ownTurns(a));
  const name = str(model.name);
  const servedAs = gateway.flatMap((a) => {
    const served = ((a.models as Row | undefined) ?? {})[name];
    const listed = (((a.catalog as Row | undefined)?.models as Row | undefined) ?? {})[name] as Row | undefined;
    return [str(served), str(listed?.id)];
  });
  if ([name, ...given, ...servedAs].filter((n) => n.trim()).some(blockedForCodexSecurity)) return true;
  // Served only by Antigravity's or Google's accounts: never Codex Security's, whatever its name says.
  const by = gateway.filter((a) => serves(a, model));
  return by.length > 0 && by.every(isAntigravityAccount);
}

/**
 * Whether a harness's own Models list leaves a model out whatever was saved for it there: Codex Security never lists
 * one it may not run by any name it goes by, the ids accounts serve it as among them (`blockedForCodexSecurityRow`),
 * though a setting kept from before names it.
 */
export function hiddenFromHarness(harness: string, model: Row, accounts: readonly Row[], auth: Auth, pillRouter: Row | null = null): boolean {
  return harnessId(harness) === CODEX_SECURITY && blockedForCodexSecurityRow(model, accounts, auth, pillRouter);
}

/** An address's host and port, as one compares them: every loopback name is one; a scheme's own port is filled in. */
function hostPort(address: string): string | null {
  try {
    const u = new URL(address.trim());
    const host = u.hostname.toLowerCase().replace(/^\[|\]$/g, "");
    const loopback = host === "localhost" || host === "::1" || /^127\./.test(host);
    const port = u.port || (u.protocol === "https:" ? "443" : u.protocol === "http:" ? "80" : "");
    return `${loopback ? "loopback" : host}:${port}`;
  } catch {
    return null;
  }
}

/**
 * Whether an API provider's base URL is the workspace's pill-router (its host and port; the path aside): added by hand
 * as a custom provider, it still serves what pill-router serves, Antigravity's leases and open weights among them.
 */
export function pointsAtPillRouter(account: Row, pillRouter: Row | null): boolean {
  const router = hostPort(str(pillRouter?.url));
  if (!router) return false;
  const api = (account.api as Row | undefined) ?? {};
  return [str(api.base_url), str(account.address)].some((a) => a.trim() !== "" && hostPort(a) === router);
}

/**
 * The pill-router models an id names: by its canonical key or `id`, or any of its `aliases` (one router's `gpt-best`
 * may be an alias of a model Antigravity's broker leases). Case aside, trimmed.
 */
function routedByAnyName(pillRouter: Row | null, id: string): Row[] {
  const want = id.trim().toLowerCase();
  if (!want) return [];
  const all = Object.entries((pillRouter?.models ?? {}) as Record<string, Row>).filter(([, m]) => m && typeof m === "object");
  return all
    .filter(([key, m]) => {
      const aliases = ((m.aliases as unknown[] | undefined) ?? []).filter((a): a is string => typeof a === "string");
      return [key, str(m.id), ...aliases].some((n) => n.trim().toLowerCase() === want);
    })
    .map(([key, m]) => ({ ...m, id: str(m.id) || key }));
}

/**
 * The pill-router models an id names exactly as it is written (its canonical key or `id`, or an alias), trimmed: what
 * pill-router itself resolves a request's model by, so what counts as listed (the hub's `resolves_exact`).
 */
function routedExactly(pillRouter: Row | null, id: string): Row[] {
  const want = id.trim();
  if (!want) return [];
  return Object.entries((pillRouter?.models ?? {}) as Record<string, Row>)
    .filter(([, m]) => m && typeof m === "object")
    .filter(([key, m]) => {
      const aliases = ((m.aliases as unknown[] | undefined) ?? []).filter((a): a is string => typeof a === "string");
      return [key, str(m.id), ...aliases].some((n) => n.trim() === want);
    })
    .map(([key, m]) => ({ ...m, id: str(m.id) || key }));
}

/**
 * Whether Codex Security may not run a model through an API provider at pill-router, failing closed as the hub's
 * `pill_router_provider_refusal` does. No pill-router connected, or one switched off, blocks it. Every id it may be sent
 * as there (the id the provider serves it as, the id its catalog lists it as, its own name) must be one pill-router lists
 * exactly (an id or alias), and every model it lists so must be switched on and served to Codex Security (`speaksWith`);
 * blocked besides where any pill-router model the id names in any case is one Codex Security may never run
 * (`pillRouterModelBlockedForCodexSecurity`), or the id is itself blocked. One blocked id blocks it.
 */
function pillRouterBlocksForCodexSecurity(provider: Row, model: Row, pillRouter: Row | null): boolean {
  if (!pillRouter || pillRouter.enabled === false) return true;
  const name = str(model.name);
  const served = str(((provider.models as Row | undefined) ?? {})[name]).trim();
  const listed = ((((provider.catalog as Row | undefined)?.models as Row | undefined) ?? {})[name] as Row | undefined) ?? undefined;
  const ids = [...new Set([served, str(listed?.id).trim(), name.trim()].filter(Boolean))];
  if (!ids.length) return true;
  return ids.some((id) => {
    const routed = routedExactly(pillRouter, id);
    if (routed.length === 0) return true;
    if (blockedForCodexSecurity(id)) return true;
    if (routedByAnyName(pillRouter, id).some(pillRouterModelBlockedForCodexSecurity)) return true;
    return routed.some((m) => m.enabled === false || pillRouterModelBlockedForCodexSecurity(m) || !speaksWith(CODEX_SECURITY, m));
  });
}

/** `couldRun` for the harnesses Codex Security's anti-ban rule leaves it. */
function runnable(model: Row, added: readonly string[], accounts: readonly Row[], authOf: (harness: string) => Auth, pillRouter: Row | null, routing: unknown = null): string[] {
  if (switchedOff(model, accounts)) {
    // No account serves it: only a harness it names that keeps its own sign-in, which no account serves anyway.
    const own = namedHarnesses(model).map(harnessId);
    return added.filter((h) => own.includes(harnessId(h)) && keepsOwnSignIn(h, authOf(h)) && harnessModelOn(h, authOf(h), str(model.name), routing, pillRouter));
  }
  // Never one the harness turned off for itself on what it runs on (`harnessModelOn`, inside `onOtherProvider`).
  const ready = added.filter((h) => setUp(h, authOf(h), pillRouter) && !onOtherProvider(h, authOf(h), model, pillRouter, routing));
  const named = namedHarnesses(model).map(harnessId);
  if (named.length) return ready.filter((h) => named.includes(harnessId(h)) && !offOwnSignIn(h, authOf(h), model, accounts, pillRouter));
  const family = familyOf(model, accounts.filter((a) => !ownTurns(a)));
  const fits = ready.filter((h) => runsFamily(h, family) || sourceGrants(h, authOf(h), str(model.name), pillRouter, routing));
  // Served by no account: any that fits, but one on a sign-in whose provider refused it (`offOwnSignIn`).
  if (!accounts.some((a) => !ownTurns(a) && serves(a, model))) return fits.filter((h) => !offOwnSignIn(h, authOf(h), model, accounts, pillRouter));
  if (!servedOn(model, accounts)) return [];
  return fits.filter((h) => {
    if (authOf(h).mode === "pill_router") return pillRouterServesFor(pillRouter, str(model.name), h, routing);
    const on = authAccount(authOf(h));
    return !!on && isOn(on) && serves(on, model);
  });
}

/** The harnesses that run on whichever provider they are given: their rows say which. */
export const PROVIDER_SHOWN: readonly string[] = ["opencode", "pi"];

/** A harness's name as a person reads it; one this client does not know, as it is named. */
export const harnessLabel = (harness: string) => knownHarnessName(harnessId(harness)) ?? harness;

/** What an OpenCode or Pi row on pill-router names as its provider. */
export const PILL_ROUTER_PROVIDER = "pill-router";

/** What one picker row shows beside the model: the harness, and the provider for OpenCode and Pi (null for the rest). */
export interface ModelRowFace {
  harness: string;
  name: string;
  provider: string | null;
}

/**
 * A provider as a row names it, by its label (`providerLabel`). `among`: the
 * harness it is a source of, so two keys of one label are told apart as its picker does (`OpenRouter (Acme)`).
 */
export function providerWords(account: Row, among?: NamedAmong): string {
  return among && account.api ? providerNameFor(account, among) : accountLabel(account);
}

/**
 * A row's face. The provider is the one the harness runs on when it is on and serves the model, else the first account
 * on that does, by the name a person knows it as; never one switched off, and none where nothing on serves it. On
 * pill-router that serves it: pill-router.
 */
export function rowFace(model: Row, harness: string, accounts: readonly Row[], auth: Auth, pillRouter: Row | null = null, routing: unknown = null): ModelRowFace {
  const face: ModelRowFace = { harness, name: harnessLabel(harness), provider: null };
  if (!PROVIDER_SHOWN.includes(harnessId(harness))) return face;
  if (auth.mode === "pill_router") return { ...face, provider: pillRouterServesFor(pillRouter, str(model.name), harness, routing) ? PILL_ROUTER_PROVIDER : null };
  if (auth.mode === "api" && auth.provider && isOn(auth.provider) && serves(auth.provider, model)) return { ...face, provider: providerWords(auth.provider) };
  const by = accounts.find((a) => isOn(a) && serves(a, model));
  return { ...face, provider: by ? providerWords(by) : null };
}

/**
 * The models an AI lab's harness lists itself, by every name it knows them by (the hub's `harness_native_models`): those
 * its nodes listed (`from_harness`, `listed_by`) and those its sign-in at the hub listed on its last look. Codex
 * Security's are Codex's. Null for another harness, and while neither list has come: nothing is bound by it then.
 */
export function nativeModels(harness: string, models: readonly Row[], accounts: readonly Row[]): ReadonlySet<string> | null {
  if (!isAiLab(harness)) return null;
  const lister = harnessId(harness) === CODEX_SECURITY ? "codex" : harnessId(harness);
  const out = new Set<string>();
  const add = (n: unknown) => void (str(n).trim() && out.add(str(n).trim()));
  for (const m of models) {
    const by = [str(m.from_harness), ...((m.listed_by as unknown[] | undefined) ?? []).map(str)].filter(Boolean);
    if (!by.some((h) => harnessId(h) === lister)) continue;
    add(m.name);
    for (const n of ((m.names as Row | undefined)?.harnesses as Row[] | undefined) ?? []) if (harnessId(str(n.harness)) === lister) add(n.name);
  }
  const catalog = signInOf(lister, accounts)?.catalog as Row | undefined;
  if ((catalog?.discovery as Row | undefined)?.ok === true)
    for (const [name, entry] of Object.entries((catalog?.models ?? {}) as Record<string, Row>)) {
      add(name);
      add(entry?.id);
    }
  return out.size ? out : null;
}

/**
 * Whether a harness's own list lets it run a model where it runs now (the hub's `native_bound_applies` and
 * `harness_native_allows`): asked only of an AI lab's harness on an API provider or pill-router, by the model's name,
 * the id it is served as there, the harness's name for it, or an alias pill-router routes it by. Its own account says
 * what it runs, and Antigravity on pill-router runs on a leased account, whose broker does. Muse Code is bound by neither:
 * it lists Meta's models alone, and off its own account runs what its source gives it.
 */
export function nativeBound(harness: string, auth: Auth, models: readonly Row[], accounts: readonly Row[], pillRouter: Row | null): (model: Row) => boolean {
  const id = harnessId(harness);
  const bound = id !== "muse" && (auth.mode === "api" || (auth.mode === "pill_router" && id !== "antigravity"));
  const native = bound ? nativeModels(harness, models, accounts) : null;
  if (!native) return () => true;
  const lister = id === CODEX_SECURITY ? "codex" : id;
  return (model) => {
    const name = str(model.name).trim();
    const names = [name, ...(((model.names as Row | undefined)?.harnesses as Row[] | undefined) ?? []).filter((n) => [lister, id].includes(harnessId(str(n.harness)))).map((n) => str(n.name).trim())];
    if (auth.mode === "api" && auth.provider) {
      names.push(str(((auth.provider.models as Row | undefined) ?? {})[name]).trim());
      names.push(str(((((auth.provider.catalog as Row | undefined)?.models as Row | undefined) ?? {})[name] as Row | undefined)?.id).trim());
    }
    if (auth.mode === "pill_router") names.push(...((routedModel(pillRouter, name)?.aliases as unknown[] | undefined) ?? []).map((a) => str(a).trim()));
    return names.some((n) => !!n && native.has(n));
  };
}

/** The words for a source of a harness on several: Account, pill-router, or the API provider's own name. */
export const wayWords = (auth: Auth, among?: NamedAmong): string => (auth.mode === "account" ? t("composer.wait.account") : auth.mode === "pill_router" ? PILL_ROUTER_PROVIDER : auth.mode === "api" && auth.provider ? providerWords(auth.provider, among) : "");

/** A model under a harness that runs it and, where the harness is on several sources, on one of them. */
export interface RunRow {
  harness: string;
  model: Row;
  way?: Way;
  /** Another of the harness's sources runs the same model: the row says which it is. */
  doubled?: boolean;
}

/**
 * The picker's rows: each model under every added harness that can run it, harness by harness in the order given, a
 * model's rows in the catalogue's order. A harness on several sources has a row for each that runs the model, together,
 * in the order a turn tries them.
 */
export function pickerRows(models: readonly Row[], added: readonly string[], accounts: readonly Row[], authOf: (harness: string) => Auth, pillRouter: Row | null = null, routing: unknown = null): RunRow[] {
  const several = new Map(added.map((h) => [h, waysOf(h, accounts, routing)] as const));
  const native = new Map(added.filter(isAiLab).map((h) => [h, nativeBound(h, authOf(h), models, accounts, pillRouter)] as const));
  const by = new Map<string, RunRow[]>();
  for (const model of models) {
    for (const { harness, ways } of couldRunOn(model, added, several, accounts, authOf, pillRouter, routing)) {
      if (native.get(harness)?.(model) === false) continue;
      if (!by.has(harness)) by.set(harness, []);
      const rows = by.get(harness)!;
      if (!ways) rows.push({ harness, model });
      else for (const way of ways) rows.push(ways.length > 1 ? { harness, model, way, doubled: true } : { harness, model, way });
    }
  }
  return added.filter((h) => by.has(h)).flatMap((h) => by.get(h)!);
}

/**
 * The models Dictation's cleanup may run on: any an added, set-up harness runs, a harness's own sign-in model too
 * (cleanup runs through the harness as a thread's turn would, as the hub's `set_cleanup` takes it). Only a harness
 * that runs system jobs bare (`runsBare`): never Codex Security or Muse Code.
 */
export function cleanupModels(models: readonly Row[], added: readonly string[], accounts: readonly Row[], authOf: (harness: string) => Auth, pillRouter: Row | null = null, routing: unknown = null): Row[] {
  const bare = added.filter(runsBare);
  return models.filter((m) => couldRun(m, bare, accounts, authOf, pillRouter, routing).length > 0);
}

/** A picker row as it is drawn: its harness and model, the words it shows, and its key in the list. */
export interface PickRow {
  /** `harness \u0001 model`, and `\u0001 source` for a harness on several: the listbox's value for the row. */
  key: string;
  harness: string;
  model: Row;
  /** The source it runs on, for a harness on several (`account`, `pill_router`, `api:<provider>`). */
  source?: string;
  /** Another source of its harness runs the same model. */
  doubled?: boolean;
  name: string;
  /** The model's name in lower case, for the search. */
  lower: string;
  face: ModelRowFace;
  /** What the row says of its model beside the harness (`Down`, `Limited`), or nothing. */
  state: string;
}

/** A row's key: the harness and the model's name (and its source, for a harness on several), split by what no name contains. */
export const rowKey = (harness: string, name: string, source?: string | null) => (source ? `${harness}\u0001${name}\u0001${source}` : `${harness}\u0001${name}`);

/** A row's key taken apart: its harness and its model's name (null for a key that names no model). */
export function splitKey(key: string): [string, string | null] {
  const [harness = "", name] = key.split("\u0001");
  return [harness, name ?? null];
}

/**
 * The picker's rows with what each shows. A row is the very object it was last time (`kept`, by key) while its model,
 * face and state are unchanged, so a list keyed by its rows redraws only the rows that changed when the accounts or
 * the models move under an open picker.
 */
export function faceRows(rows: readonly RunRow[], accounts: readonly Row[], authOf: (harness: string) => Auth, stateOf: (model: Row) => string, kept: ReadonlyMap<string, PickRow>, pillRouter: Row | null = null, routing: unknown = null): PickRow[] {
  // Named once a source, not once a row.
  const said = new Map<Way, string>();
  const words = (harness: string, way: Way) => said.get(way) ?? (said.set(way, wayWords(way.auth, { harness, accounts })), said.get(way)!);
  return rows.map(({ harness, model, way, doubled }) => {
    const name = str(model.name);
    const key = rowKey(harness, name, way?.source);
    const face = way ? { harness, name: harnessLabel(harness), provider: words(harness, way) } : rowFace(model, harness, accounts, authOf(harness), pillRouter, routing);
    const state = stateOf(model);
    const was = kept.get(key);
    if (was && was.model === model && was.state === state && was.face.name === face.name && was.face.provider === face.provider && !!was.doubled === !!doubled) return was;
    return { key, harness, model, name, lower: name.toLowerCase(), face, state, ...(way ? { source: way.source } : {}), ...(doubled ? { doubled } : {}) };
  });
}

/** The rows whose model's name holds what was typed (any case); all of them, the same array, for nothing typed. */
export function findRows(rows: readonly PickRow[], typed: string): readonly PickRow[] {
  const q = typed.trim().toLowerCase();
  return q ? rows.filter((r) => r.lower.includes(q)) : rows;
}

/**
 * The row a choice lights: its harness's, else (a choice saved with no harness) the first row of its model; none when
 * the model is not listed.
 */
export function pickedRow(rows: readonly PickRow[], model: string, harness: string | null): string | undefined {
  let first: PickRow | undefined;
  for (const r of rows) {
    if (r.name !== model) continue;
    if (r.harness === harness) return r.key;
    first ??= r;
  }
  return harness ? undefined : first?.key;
}

/**
 * The harness an effort picked alone is sent with: the choice's own, else (a choice saved with no harness) the harness
 * of the row the picker lights for it (`lit`, from `pickedRow`). The hub takes a model named with no harness only where
 * one harness runs it, so an effort sent with none on a model two harnesses run would be refused.
 */
export function effortHarness(harness: string | null, lit: string | undefined): string | null {
  if (harness || !lit) return harness;
  const [h, name] = splitKey(lit);
  return name === null ? null : h;
}
