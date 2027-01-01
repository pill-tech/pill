// The pure parts of Settings, Harnesses and API providers (R4B, R4C reads):
// how a sign-in finishes, a refused API provider said on the field it is
// about, a model catalog's tags, a harness's versions and the auto-selected
// naming model. No page and no hub here, so the unit tests read them as they
// are.

import { ago as sayAgo } from "../kit/say";
import { plainWords } from "../shell/refusals";
import "../i18n/catalogs/en/fleet";
import { t } from "../i18n/t";
import { nameComma } from "./commas";
import { agoWithin } from "./since";

// Kept where the first screen reads them without this file (`test/boot-budget.test.mjs`).
export { harnessName } from "../harnessNames";
export { mediaCapsTaken } from "./mediaCaps";

// ------------------------------------------------------------ providers.list

export type SignInWay = "browser" | "device" | "paste";
export type LandsOn = "code_page" | "loopback";
export type ApiWire = "anthropic" | "openai_compatible" | "gemini";
export type ApiPresetId = "anthropic" | "openai" | "openrouter" | "opencode" | "meta" | "custom";

export interface ModelCaps {
  supports_tools: boolean;
  supports_reasoning: boolean;
  supports_vision: boolean;
  /** PDFs, audio and video, as its provider or a member said: left out where no one did (it does not). */
  supports_pdf?: boolean;
  supports_audio?: boolean;
  supports_video?: boolean;
  context_window?: number | null;
  is_small_fast: boolean;
}
export type ModelCapsPatch = Partial<ModelCaps>;

export interface ApiPresetInfo {
  preset: ApiPresetId;
  label: string;
  wires: Array<{ wire: ApiWire; base_url: string }>;
  harnesses: string[];
  models: Array<{ wire: ApiWire; id: string; caps?: ModelCaps; tier?: string }>;
  keys_at?: string | null;
}

/** A subscription provider as `providers.list` gives it (the `providers()` view plus how it signs in). */
export interface ProviderInfo {
  id: string;
  name?: string;
  sign_in?: string;
  sign_in_ways?: SignInWay[];
  lands_on?: LandsOn;
  model_source?: "discovered" | "custom";
  [k: string]: unknown;
}

export interface ProvidersList {
  providers: ProviderInfo[];
  api_presets?: ApiPresetInfo[];
  harness_model_sources?: Record<string, string>;
}

/** The presets until the hub says its own (R4B `api_presets`): their fixed base URLs, wires and keys pages. */
export const API_PRESETS: ApiPresetInfo[] = [
  { preset: "anthropic", label: "Anthropic API", wires: [{ wire: "anthropic", base_url: "https://api.anthropic.com" }], harnesses: ["claude-code", "opencode", "pi"], models: [{ wire: "anthropic", id: "claude-opus-5-6" }, { wire: "anthropic", id: "claude-sonnet-5-6" }, { wire: "anthropic", id: "claude-haiku-5-5" }], keys_at: "https://console.anthropic.com/settings/keys" },
  { preset: "openai", label: "OpenAI API", wires: [{ wire: "openai_compatible", base_url: "https://api.openai.com" }], harnesses: ["codex", "opencode", "codex-security", "pi"], models: [{ wire: "openai_compatible", id: "gpt-6-sol" }, { wire: "openai_compatible", id: "gpt-6-luna" }], keys_at: "https://platform.openai.com/api-keys" },
  {
    preset: "openrouter",
    label: "OpenRouter",
    wires: [
      { wire: "anthropic", base_url: "https://openrouter.ai/api" },
      { wire: "openai_compatible", base_url: "https://openrouter.ai/api" },
    ],
    harnesses: ["claude-code", "codex", "opencode", "pi"],
    models: [
      { wire: "anthropic", id: "anthropic/claude-opus-5.6" },
      { wire: "anthropic", id: "anthropic/claude-sonnet-5.6" },
      { wire: "openai_compatible", id: "openai/gpt-6-sol" },
    ],
    keys_at: "https://openrouter.ai/settings/keys",
  },
  {
    preset: "opencode",
    label: "OpenCode Zen",
    wires: [
      { wire: "anthropic", base_url: "https://opencode.ai/zen" },
      { wire: "openai_compatible", base_url: "https://opencode.ai/zen" },
    ],
    harnesses: ["opencode", "claude-code", "codex", "pi"],
    models: [
      { wire: "anthropic", id: "claude-sonnet-5-6" },
      { wire: "openai_compatible", id: "gpt-6-sol" },
    ],
    keys_at: "https://opencode.ai/auth",
  },
  {
    // OpenCode and Pi alone where none is linked: a Meta key never moves a Muse Code signed in on its account onto metered API.
    preset: "meta",
    label: "Meta API",
    wires: [{ wire: "openai_compatible", base_url: "https://api.meta.ai" }],
    harnesses: ["opencode", "pi"],
    models: [
      { wire: "openai_compatible", id: "muse-wonder-1.0" },
      { wire: "openai_compatible", id: "muse-wonder-full-1.0" },
      { wire: "openai_compatible", id: "muse-ember-1.1" },
      { wire: "openai_compatible", id: "muse-spark-1.3" },
    ],
    keys_at: "https://dev.meta.ai",
  },
  { preset: "custom", get label() { return t("fleet.notificationsModel.custom"); }, wires: [], harnesses: [], models: [], keys_at: null },
];

export const WIRES: Array<{ value: ApiWire; name: string }> = [
  { value: "anthropic", name: "Anthropic Messages" },
  { value: "openai_compatible", name: "OpenAI Responses" },
  { value: "gemini", name: "Gemini API" },
];
export const wireName = (w: unknown) => WIRES.find((x) => x.value === w)?.name ?? "";

/** The harnesses an API provider may be the default for: each is offered where it speaks the provider's format. */
export const SCOPE_HARNESSES = ["claude-code", "codex", "codex-security", "opencode", "pi", "antigravity", "muse"];

// ------------------------------------------------------------ sign-in

/** How a sign-in finishes on this screen. */
export type SignInMode = "browser_code" | "browser_address" | "device" | "paste";

/**
 * The way a waiting sign-in finishes. The hub's own run decides first: a row whose `shape` is `device_code`, or a
 * link that came with a `code`, is entered on the provider's page. Otherwise a provider that signs in in the browser
 * lands on a code page (`code#state` pasted back) or a local address (the whole address pasted back); an older hub
 * that only says `oauth` lands on an address; anything else is a pasted token.
 */
export function signInMode(o: { ways?: readonly string[]; landsOn?: string | null; shape?: string | null; code?: string | null; oauth?: boolean }): SignInMode {
  if (o.shape === "device_code" || o.code) return "device";
  if (o.ways?.includes("browser")) return o.landsOn === "code_page" ? "browser_code" : "browser_address";
  if (!o.ways && o.oauth) return "browser_address";
  if (o.ways && !o.ways.includes("paste") && o.ways.includes("device")) return "device";
  return "paste";
}

/** A device sign-in's status line, from its row. */
export function deviceWords(state: unknown, cause?: unknown): string {
  switch (state) {
    case "waiting":
      return t("fleet.authModel.waitingEnterCode");
    case "checking":
      return t("fleet.authModel.checking");
    case "done":
      return t("fleet.authModel.signed");
    case "lapsed":
      return t("fleet.authModel.codeExpiredStartAgain");
    case "failed":
      return plainWords(cause, t("fleet.authModel.signFailed"));
    default:
      return "";
  }
}

// ------------------------------------------------------------ API providers

/**
 * Whether a custom base URL is one the hub takes (R4B `check_base_url`): `https://` anywhere, `http://` only to this
 * machine or a `.tail` name; no user, query, fragment or spaces. Empty when it is fine.
 */
export function baseUrlProblem(url: string): string {
  const u = url.trim();
  if (!u) return t("fleet.authModel.addBaseUrl");
  if (/\s/.test(u)) return t("fleet.authModel.baseUrlHasNoSpaces");
  let p: URL;
  try {
    p = new URL(u);
  } catch {
    return t("fleet.authModel.startHttps");
  }
  if (p.username || p.password) return t("fleet.authModel.leaveUserPasswordOutAddress");
  if (p.search || p.hash || /[?#]/.test(u)) return t("fleet.authModel.leaveQueryOutAddress");
  if (p.protocol === "https:") return "";
  if (p.protocol !== "http:") return t("fleet.authModel.startHttps");
  const host = p.hostname.toLowerCase();
  if (host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host === "::1" || host.endsWith(".tail")) return "";
  return t("fleet.authModel.useHttpsHttpOnlyMachine");
}

/** Model ids typed with commas or spaces between them, each once. */
export function idsOf(text: string): string[] {
  return [...new Set(text.split(/[\s,]+/).map((x) => x.trim()).filter(Boolean))];
}

/**
 * The workspace's name for a model a router writes with its vendor or a variant, as the hub reads it
 * (`normalise_model` and `canonical`): the last path part, no `:variant`, lower case, and Claude's dotted versions
 * with dashes. `anthropic/claude-opus-5.5` is `claude-opus-5-5`, `openai/gpt-6-sol` is `gpt-6-sol`. A plain id is its
 * own name.
 */
export function workspaceModelOf(id: string): string {
  let s = id.trim();
  if (!/[/:]/.test(s)) return s;
  s = s.toLowerCase();
  s = s.slice(s.lastIndexOf("/") + 1);
  const colon = s.indexOf(":");
  if (colon >= 0) s = s.slice(0, colon);
  if (s.startsWith("claude")) s = s.replace(/\./g, "-");
  return s.replace(/-+$/, "") || id.trim();
}

/**
 * The `models` an API provider serves, `{ name in the workspace: its id at the provider }` (empty: the same), from ids
 * as typed: a router's `vendor/model` is served under the workspace's name for it, so fallback finds it; `name=id`
 * names it outright.
 */
export function modelsMapOf(entries: readonly string[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const e of entries) {
    const eq = e.indexOf("=");
    const name = eq > 0 ? e.slice(0, eq).trim() : workspaceModelOf(e);
    const at = eq > 0 ? e.slice(eq + 1).trim() : e.trim();
    if (!name) continue;
    out[name] = !at || at === name ? "" : at;
  }
  return out;
}

/** What an address with no list of models asks for. */
export const wantsModel = (): string => t("fleet.authModel.wantsModel");
/** What is said of a model the provider answered for and turned down. */
export const refusedModel = (): string => t("fleet.authModel.refusedModel");

/** The longest label the hub takes (its `API_LABEL_MOST`). */
const API_LABEL_MOST = 80;
/** A provider's name as its label: a longer one cut to what the hub takes, as the hub cuts it itself. */
export const labelFrom = (name: string): string => [...name.trim()].slice(0, API_LABEL_MOST).join("").trimEnd();

export type ProviderField = "name" | "address" | "key" | "models" | "form";

/** A refused `api_provider.*`, said on the field it is about. */
export function providerRefusal(answer: { rejected?: { why?: unknown; field?: unknown; retry_later?: unknown } | undefined; reason?: unknown } | undefined): { field: ProviderField; words: string } {
  const r = answer?.rejected;
  const reason = typeof answer?.reason === "string" ? answer.reason : "";
  if (r?.why === "key_refused") {
    if (r.field === "key") return { field: "key", words: t("fleet.authModel.providerTurnedKeyDown") };
    // Nothing is wrong with the key or the address: it has no list, and wants a model named (an older hub says so of
    // the address), or it answered and turned the model named down.
    if (/lists no models/i.test(reason)) return { field: "models", words: wantsModel() };
    if (r.field === "models") return { field: "models", words: refusedModel() };
    return { field: "address", words: r.retry_later ? t("fleet.authModel.couldntReachTryAgainMoment") : t("fleet.authModel.nothingAnsweredAddress") };
  }
  if (r?.why === "exists") return { field: "name", words: t("fleet.authModel.accountAlreadyHasName") };
  if (r?.why === "signed_out") return { field: "form", words: t("fleet.authModel.couldntReachHubTryAgain") };
  const known: Array<[RegExp, ProviderField, string]> = [
    [/is not a provider's base URL/i, "address", t("fleet.authModel.useHttpsHttpOnlyMachine")],
    [/names its base URL|key goes only to/i, "address", t("fleet.authModel.addBaseUrl")],
    [/names its wire/i, "form", t("fleet.authModel.pickFormat")],
    [/does not speak/i, "form", t("fleet.authModel.providerDoesntSpeakFormat")],
    [/paste the provider's API key|no key/i, "key", t("fleet.authModel.pasteApiKey")],
    [/is not a model id|model id is empty/i, "models", t("fleet.authModel.modelIdsHaveNoSpaces")],
    [/serves at most|more than 200 models/i, "models", t("fleet.authModel.up200Models")],
    [/harness/i, "form", t("fleet.authModel.pickUp16Harnesses")],
    [/label/i, "name", t("fleet.authModel.keepLabelOneShortLine")],
  ];
  for (const [re, field, words] of known) if (re.test(reason)) return { field, words };
  return { field: "form", words: plainWords(reason.replace(/`([^`]*)`/g, "$1"), t("fleet.authModel.notAdded")) };
}

/** An API provider's last test, in words: works, works with models it lacks, or why not. */
export function testedWords(tested: { at?: number; ok?: boolean; cause?: string | null; missing?: string[] } | null | undefined, now: number): { words: string; bad: boolean } | null {
  if (!tested) return null;
  const when = tested.at ? agoWords(tested.at, now) : "";
  if (!tested.ok) return { words: plainWords(tested.cause, t("fleet.authModel.didntAnswer")), bad: true };
  if (tested.missing?.length) return { words: t("fleet.authModel.worksButDoesntList", { missing: tested.missing.join(nameComma()) }), bad: true };
  return { words: when ? t("fleet.authModel.worksChecked", { when }) : t("fleet.authModel.works"), bad: false };
}

// ------------------------------------------------------------ time

/** How long ago as the kit says it, inside a line: `just now`, `2 min ago`, `3 h ago`, `2 d ago`, then the date. "" when not known. */
export function agoWords(at: number, now: number): string {
  return agoWithin(sayAgo(at, now));
}

// ------------------------------------------------------------ the model catalog

export interface CatalogModel {
  id: string;
  source: "discovered" | "custom";
  enabled: boolean;
  display_name?: string | null;
  caps?: Partial<ModelCaps>;
  tier?: "small" | "standard" | "large";
  caps_set?: boolean;
  small_by_provider?: boolean;
  /** Why it is off: its provider refused it to this account. Turning it on clears it. */
  refused?: string | null;
  /**
   * Kept only because its provider refused a model the plan hides from its pickers: no member added it. Dropped when
   * the account signs in again; turning it on makes it the member's.
   */
  learned_hidden?: boolean;
}
export interface Discovery {
  at: number;
  ok: boolean;
  cause?: string | null;
  found: number;
}
export interface CatalogEntry extends CatalogModel {
  name: string;
}

/** An account's catalog as rows: on first, then by name. An account with no catalog yet reads as its served models. */
export function catalogOf(account: { catalog?: unknown; models?: unknown; kind?: unknown }): { models: CatalogEntry[]; discovery: Discovery | null } {
  const cat = (account.catalog ?? null) as { models?: Record<string, CatalogModel>; discovery?: Discovery | null } | null;
  const served = (account.models ?? {}) as Record<string, string>;
  const source = account.kind === "sign_in" ? "discovered" : "custom";
  const raw: Record<string, CatalogModel> = cat?.models && Object.keys(cat.models).length ? cat.models : Object.fromEntries(Object.entries(served).map(([n, id]) => [n, { id: id || n, source, enabled: true } as CatalogModel]));
  const models = Object.entries(raw)
    .map(([name, m]) => ({ ...m, name }))
    .sort((a, b) => Number(b.enabled) - Number(a.enabled) || a.name.localeCompare(b.name));
  return { models, discovery: cat?.discovery ?? null };
}

/**
 * Each model's label, by its name: its display name, else its name. A display name that another row shows too, or
 * that is another row's name or ID (trimmed, case aside), gives way to the row's own name, as the hub's rule has it.
 */
export function modelLabels(models: readonly (Pick<CatalogEntry, "name" | "display_name"> & { id?: string })[]): Map<string, string> {
  const fold = (s: string) => s.trim().toLowerCase();
  const rows = models.map((m) => ({ name: m.name, id: fold(m.id ?? m.name), own: fold(m.name), shown: m.display_name?.trim() || "" }));
  const shownBy = new Map<string, number>();
  for (const r of rows) if (r.shown) shownBy.set(fold(r.shown), (shownBy.get(fold(r.shown)) ?? 0) + 1);
  return new Map(
    rows.map((r, i) => {
      if (!r.shown) return [r.name, r.name];
      const shown = fold(r.shown);
      const clashes = (shownBy.get(shown) ?? 0) > 1 || rows.some((o, j) => j !== i && (o.own === shown || o.id === shown));
      return [r.name, clashes ? r.name : r.shown];
    }),
  );
}

/** `200K`, `1M`: a context window. */
export function contextWords(n: number): string {
  if (n >= 1e6) return `${+(n / 1e6).toFixed(n % 1e6 ? 1 : 0)}M`;
  if (n >= 1e3) return `${Math.round(n / 1e3)}K`;
  return String(n);
}

/** What a model takes beside text, by the capability that says so, in the order they are always listed. */
export const INPUT_CAPS = [
  { key: "supports_vision", get name() { return t("fleet.authModel.vision"); } },
  { key: "supports_pdf", name: "PDF" },
  { key: "supports_audio", get name() { return t("fleet.authModel.audio"); } },
  { key: "supports_video", get name() { return t("fleet.authModel.video"); } },
] as const;
/** What a model does, apart from what it takes. */
export const DOES_CAPS = [
  { key: "supports_tools", get name() { return t("fleet.authModel.tools"); } },
  { key: "supports_reasoning", get name() { return t("fleet.authModel.reasoning"); } },
  { key: "is_small_fast", get name() { return t("fleet.authModel.smallFast"); } },
] as const;
/** Every capability a member turns on or off, in the order its switches stand. */
export const CAP_FLAGS = [...DOES_CAPS, ...INPUT_CAPS] as const;

/** A context window as its field starts: short where that says it whole (`200K`), else to the token (`262144`). */
export function contextTyped(n: number | null | undefined): string {
  if (!n) return "";
  return parseContext(contextWords(n)) === n ? contextWords(n) : String(n);
}

/**
 * What an edit of a listed model's capabilities sends: only what differs from what it has, so nothing else becomes the
 * member's word (`{}`: nothing changed). An emptied context window is forgotten (0). Null when it isn't a number.
 */
export function capsEdit(now: Partial<ModelCaps> | undefined, draft: ModelCapsPatch, context: string): ModelCapsPatch | null {
  const out: ModelCapsPatch = {};
  for (const { key } of CAP_FLAGS) if (!!draft[key] !== !!now?.[key]) out[key] = !!draft[key];
  if (context.trim() !== contextTyped(now?.context_window)) {
    const window = parseContext(context);
    if (window === null) return null;
    if (window !== (now?.context_window ?? 0)) out.context_window = window;
  }
  return out;
}

/** What a model takes beside text that a screen speaks of: Vision always, PDFs, audio and video only where `media`. */
export const inputCaps = (media: boolean): readonly (typeof INPUT_CAPS)[number][] => (media ? INPUT_CAPS : INPUT_CAPS.filter((c) => c.key === "supports_vision"));

/**
 * A model's tags: what it can do, its context window and whether it is the small, fast one. PDF, Audio and Video only
 * where `media` (the hub offers `multimodal_input_controls`).
 */
export function capsTags(m: Pick<CatalogModel, "caps" | "tier">, media = false): string[] {
  const c: Partial<ModelCaps> = m.caps ?? {};
  const out: string[] = [];
  if (c.supports_tools) out.push(t("fleet.authModel.tools"));
  if (c.supports_reasoning) out.push(t("fleet.authModel.reasoning"));
  for (const i of inputCaps(media)) if (c[i.key]) out.push(i.name);
  if (c.context_window) out.push(t("fleet.authModel.context", { contextWords: contextWords(c.context_window) }));
  // Its capabilities' word, which a member can change; its tier only where they don't say.
  if (c.is_small_fast ?? m.tier === "small") out.push(t("fleet.authModel.small"));
  return out;
}

/** Whether a member added a model to the catalog by hand: not one kept only for a refusal of a hidden model. */
export function addedByHand(m: Pick<CatalogModel, "source" | "learned_hidden">): boolean {
  return m.source === "custom" && !m.learned_hidden;
}

/** A model an API provider lists itself: most of what its page has. */
export const listedWord = (): string => t("fleet.authModel.listedProvider");

/** Where a model in a catalog came from, in words. */
export function sourceWords(m: Pick<CatalogModel, "source" | "learned_hidden">, from: string, api: boolean): string {
  if (m.learned_hidden) return t("fleet.authModel.hidden");
  if (m.source === "custom") return t("fleet.notificationsModel.custom");
  return api ? listedWord() : from ? t("fleet.authModel.from", { from }) : t("fleet.authModel.discovered");
}

/** Why a model that is off is off where its provider refused it to the account, as the hub says it; "" otherwise. */
export function refusedWords(m: Pick<CatalogModel, "enabled" | "refused">): string {
  return m.enabled ? "" : (m.refused ?? "").trim();
}

/** What the last model look found, or why it failed. */
export function discoveryWords(d: Discovery | null | undefined, now: number): { words: string; bad: boolean } | null {
  if (!d) return null;
  if (!d.ok) return { words: plainWords(d.cause, t("fleet.authModel.couldntListModels")), bad: true };
  const when = agoWords(d.at, now);
  return { words: d.found ? (when ? t("fleet.authModel.listedWhen", { when }) : t("fleet.authModel.listed")) : t("fleet.authModel.noModelsFound"), bad: false };
}

/** A context window typed as `200K`, `1M` or `200000`; 0 forgets it. Null when it isn't a number. */
export function parseContext(text: string): number | null {
  const t = text.trim().replace(/[,_\s]/g, "").toLowerCase();
  if (!t) return 0;
  const m = /^(\d+(?:\.\d+)?)([km]?)$/.exec(t);
  if (!m) return null;
  const n = Math.round(Number(m[1]) * (m[2] === "k" ? 1e3 : m[2] === "m" ? 1e6 : 1));
  return n <= 100_000_000 ? n : null;
}

// ------------------------------------------------------------ harness versions (R4C)

export interface HarnessVersion {
  version: string;
  label: string;
  nodes: string[];
  current: boolean;
}
/**
 * Whether Pill can turn a harness's background compaction on or off, and whether it is on when the member has not said
 * (`background_compaction` on `harness.versions`' entry, the hub's `background_compaction_of`). An older hub leaves it
 * out.
 */
export interface BackgroundCompactionCapability {
  supported: boolean;
  default: boolean;
}
export interface HarnessVersions {
  harness: string;
  set: string;
  pinnable: boolean;
  versions: HarnessVersion[];
  note?: string | null;
  background_compaction?: BackgroundCompactionCapability;
  code_mode?: CodeModeCapability;
}

/**
 * Whether a harness compacts its context in the background, as the hub reads it (`HarnessSettings::
 * effective_background_compaction`): never where it cannot; the member's `"true"` or `"false"` on its row's
 * `settings.background_compaction` where they gave one; its default otherwise (an empty or other word included).
 */
export function backgroundCompactionOn(settings: unknown, capability: BackgroundCompactionCapability | undefined): boolean {
  return switchOn(settings, "background_compaction", capability);
}

/**
 * Whether Pill can turn a harness's Code Mode (its tool calls batched in one local script) on or off, and whether it is
 * on when the member has not said (`code_mode` on `harness.versions`' entry, beside `background_compaction`). An older
 * hub leaves it out.
 */
export interface CodeModeCapability {
  supported: boolean;
  default: boolean;
}

/**
 * Whether a harness runs in Code Mode, as the hub reads it (`HarnessSettings::effective_code_mode`): read exactly as
 * `backgroundCompactionOn` reads its own word, from the row's `settings.code_mode`.
 */
export function codeModeOn(settings: unknown, capability: CodeModeCapability | undefined): boolean {
  return switchOn(settings, "code_mode", capability);
}

/** A harness switch's reading: never where it cannot; the member's trimmed `"true"` / `"false"`; its default else. */
function switchOn(settings: unknown, key: string, capability: { supported: boolean; default: boolean } | undefined): boolean {
  if (!capability?.supported) return false;
  const said = settings && typeof settings === "object" ? (settings as Record<string, unknown>)[key] : undefined;
  const word = typeof said === "string" ? said.trim() : "";
  if (word === "true") return true;
  if (word === "false") return false;
  return Boolean(capability.default);
}

/** A harness's version choices: Latest first, then its real versions newest first, each with the nodes that have it. */
export function versionOptions(h: HarnessVersions | undefined, set: string): Array<{ value: string; name: string }> {
  const out: Array<{ value: string; name: string }> = [{ value: "latest", name: t("fleet.authModel.latest") }];
  const seen = new Set(["latest"]);
  for (const v of h?.versions ?? []) {
    if (!v.version || seen.has(v.version)) continue;
    if (h && !h.pinnable && v.version !== set) continue;
    seen.add(v.version);
    out.push({ value: v.version, name: v.nodes.length ? t("fleet.authModel.on", { label: v.label || v.version, nodes: v.nodes.join(nameComma()) }) : v.label || v.version });
  }
  if (set && !seen.has(set)) out.push({ value: set, name: set });
  return out;
}

// ------------------------------------------------------------ naming threads (R4C settings.defaults)

export interface RoleModelNow {
  model: string;
  harness?: string | null;
  effort?: string | null;
}
export interface JobDefaults {
  set: string;
  is_auto: boolean;
  effort_set?: string | null;
  auto?: RoleModelNow | null;
  in_use?: RoleModelNow | null;
}

/** The auto choice in words: `Auto (claude-haiku-5-5, low)`, or `Auto (Default model, low)` when it is the default model. */
export function autoWords(job: JobDefaults | null | undefined, defaultModel: string | null | undefined): string {
  const a = job?.auto;
  if (!a?.model) return t("fleet.authModel.auto");
  const model = defaultModel && a.model === defaultModel ? t("fleet.authModel.defaultModel") : a.model;
  return a.effort ? t("fleet.authModel.auto2", { model, effort: a.effort }) : t("fleet.authModel.auto3", { model });
}

/** The workspace's default model as `settings.defaults` gives it. */
export interface DefaultModel {
  model: string;
  harness?: string | null;
  effort?: string | null;
}

/** A default model's name, whether the hub gave `{ model, harness, effort }` or (an older one) the name alone. */
export function modelOf(d: DefaultModel | string | null | undefined): string | null {
  if (typeof d === "string") return d || null;
  return d && typeof d.model === "string" && d.model ? d.model : null;
}

/** Back to auto: the model `auto` with the harness and effort set before emptied, so the job picks its own (at low). */
export function autoOf(role: string): { role: string; model: "auto"; clear: Array<"harness" | "effort"> } {
  return { role, model: "auto", clear: ["harness", "effort"] };
}

/** Whether a role's model is unset or `auto`: the job auto-selects. */
export const isAuto = (model: unknown) => {
  const m = typeof model === "string" ? model.trim().toLowerCase() : typeof model === "object" && model ? String((model as { model?: unknown }).model ?? "").trim().toLowerCase() : "";
  return !m || m === "auto";
};
