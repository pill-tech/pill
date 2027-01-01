// How a harness gets in, in the system window's Harnesses tab: the one
// official account a harness signs in with (Claude Code to Claude, Codex to
// OpenAI, Antigravity to Google), and the API providers the hub holds by key
// (Anthropic API, OpenAI API, OpenRouter, OpenCode Zen, or any other base
// URL), each with its models (found by its harness or added by hand, each on
// or off) and its upkeep. One sign-in a provider: signing in again signs the
// same account in again.
//
// A sign-in goes the way its provider offers (`providers.list`
// `sign_in_ways`, `lands_on`, and the `sign_in` row's own `shape`): the
// provider's page in the browser, then the code it shows or the address the
// browser landed on pasted back; a device code entered on the provider's
// page while the hub waits; or, tucked away, a token or auth file pasted.
// It needs no node: the hub runs it. An API provider's key is pasted once
// with `api_provider.add`: the hub tries it first and keeps it under a name
// of its own, never in a row.
//
// Every change is a record command (`account.*`, `api_provider.*`,
// `harness.set_auth`), so an agent changes the same things as tools.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Provider, Row } from "@pill/sync";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { reachOf, resetsOf } from "@pill/sync";
import { plainWords } from "../shell/refusals";
import { link as hubLine, send, the, useRow, useRows } from "../sync";
import { hasFeature } from "../features";
import { onHubSwitch } from "../shell/hubSwitch";
import { useModel } from "../model";
import { Select } from "../Select";
import { Ic, now, str } from "../ui";
import { FormRow, Picks, SelectIn, Sheet, TextIn, Why, uid, useAct } from "./Form";
import { Btn } from "../kit/Button";
import { Sheet as KitSheet } from "../kit/Sheet";
import { phone } from "../kit/frame";
import { Row as LRow, Sec } from "../kit/Row";
import { Confirm } from "./Overlay";
import { closeDetail, openDetail } from "./detail";
import { place, replacePlace, settingsAt } from "../route";
import { ReachSection, ReachSheet, useReachRows } from "./Reach";
import { toast } from "../kit/Toast";
import {
  API_PRESETS,
  SCOPE_HARNESSES,
  listedWord,
  wantsModel,
  labelFrom,
  WIRES,
  addedByHand,
  baseUrlProblem,
  DOES_CAPS,
  capsEdit,
  capsTags,
  contextTyped,
  inputCaps,
  catalogOf,
  deviceWords,
  discoveryWords,
  harnessName,
  idsOf,
  modelLabels,
  modelsMapOf,
  parseContext,
  providerRefusal,
  refusedWords,
  signInMode,
  sourceWords,
  testedWords,
  wireName,
} from "./authModel";
import type { ApiPresetInfo, ApiWire, CatalogEntry, ModelCapsPatch, ProviderField, ProviderInfo, ProvidersList, SignInMode, SignInWay } from "./authModel";
import { bareAddress, customWhere, freeName, presetsFor, startsWith, wirePath, wiresOf } from "./addProvider";
import type { Added, ForHarness } from "./addProvider";
import { createPinned } from "./steady";
import { SwitchSays, createModelSwitches } from "./modelSwitches";
import { VirtualRows, createFind } from "./virtualList";
import { copyText } from "../clipboard";
import { CaptureStatus, NotWorking, PasteHelp, helpTitle } from "./CaptureStatus";
import { PROVIDER_PORTS, accountCapture, captureOffered, followFinish, forgetCapture, holdAccount, openCaught, opensHere, pageOpened, startCaught } from "./accountCapture";
import type { StartedSignIn } from "./accountCapture";
import { finishedElsewhere, linkMiss, linkRefused, loopbackOf, offersHelp, openPage } from "./oauthCapture";
import { LEASED_WORDS, accountProviderOf, hadSignIn, isAiLabSignIn, isApiProvider, isLeased, isSignIn, onOffArgs, providerLabel, providerNames, providerOf, scopedHarnesses, signInOf, signInSteps, signOutWords, signedIn, speaks } from "./harnessAuth";
import { sourcesOn } from "./sourcesOn";
import { hubAccounts, mediaCaps, readAccounts, useAuthOf } from "./accountsRead";
import { picksModels } from "./picksModels";
import "../design/accounts.css";
import "../design/r5b-accounts-usage.css";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { andNames } from "./listWords";
import { factComma, nameComma } from "./commas";
import { bracketed, labelled } from "../i18n/join";

export { readAccounts, useAuthOf };

// ------------------------------------------------------------ the ledger's rows (section 7.12, "A page is a ledger")

/**
 * One fact on a page of Models: its name on the column's start edge and what it is at the end, in the second colour
 * (the fault colour on a fault), one line; `code` sets the value in the code face. `trail` is what the row ends with
 * instead (a value with its button, a switch). Every row draws its own `li`, a hairline between it and the next.
 */
export function Fact(props: { name: JSX.Element; value?: JSX.Element; fault?: boolean; code?: boolean; second?: JSX.Element; trail?: JSX.Element; title?: string; class?: string }): JSX.Element {
  const cls = () => ["u-set-v", props.fault ? "fault" : "", props.code ? "cd" : ""].filter(Boolean).join(" ");
  return (
    <li class={props.class}>
      <LRow
        name={props.name}
        second={props.second}
        trail={
          props.trail ?? (
            <span class={cls()} title={props.title}>
              {props.value}
            </span>
          )
        }
      />
    </li>
  );
}

/** A switch at a row's end: the kit's switch, named for a screen reader by `label`, never a row of its own words. */
export function RowSwitch(props: { label: string; checked: boolean; disabled?: boolean; describedBy?: string; onCheckedChange: (on: boolean) => void }): JSX.Element {
  return (
    <Toggle class="u-switch" checked={props.checked} aria-label={props.label} aria-describedby={props.describedBy} disabled={props.disabled} onCheckedChange={(on: boolean) => props.onCheckedChange(on)}>
      <i />
    </Toggle>
  );
}

// ------------------------------------------------------------ what can be added

export interface Sub {
  /** The hub's id for the provider (`providers.list`). */
  id: string;
  name: string;
  /** What an account of it names as its provider: the hub's id, or a name it knows the provider by. */
  provider: string;
  /** Other names an account may give for it. */
  aliases?: string[];
  plans: string[];
  format: string;
  address: string;
  /** The harness it is mainly used from: its usual name first, then names it goes by. */
  harness: string[];
  /** Where its token, or the auth file holding it, comes from. */
  paste: string;
  /** What pasting it shares with the machine it came from, said beside the token. */
  shares?: string;
  /** How an older hub said it signs in: `oauth`, its own page in the browser; `paste`, a token pasted back. */
  signIn?: "oauth" | "paste";
  /** How it signs in (R4B): the browser, a device code, a pasted token. */
  ways?: SignInWay[];
  /** Where a browser sign-in lands: a page showing a code, or an address on the person's machine. */
  landsOn?: string;
  /** Where its models come from: its harness lists them, or they are named by hand. */
  source?: string;
}

/**
 * Subscriptions until the hub says its own list. The hub holds each and reaches it its provider's own way. An empty
 * `address` is the hub's to fill: the provider's own endpoint lives only in the hub's descriptor
 * (`providers/<id>.json`, sent by `providers.list`), and `account.add` with no address takes it from there.
 */
export const SUBSCRIPTIONS: Sub[] = [
  {
    id: "claude",
    name: "Claude",
    provider: "anthropic",
    aliases: ["claude"],
    plans: ["Pro", "Max"],
    format: "messages",
    address: "https://api.anthropic.com",
    harness: ["claude-code", "claude"],
    get paste() { return t("settings.auth.runAndPaste", { command: "claude setup-token" }); },
    get shares() { return t("settings.auth.pastedCredentialsFileSharesSign"); },
    signIn: "paste",
  },
  {
    id: "codex",
    name: "ChatGPT",
    provider: "openai",
    aliases: ["codex", "chatgpt"],
    plans: ["Plus", "Pro"],
    format: "responses",
    address: "",
    harness: ["codex", "codex-security"],
    get paste() { return t("settings.auth.pasteCodexAuthJson"); },
    get shares() { return t("settings.auth.sharesSignChatgptCodexSecurity"); },
    signIn: "paste",
  },
  {
    id: "google-antigravity",
    name: "Antigravity",
    provider: "google-antigravity",
    aliases: ["antigravity"],
    plans: ["Free", "Pro", "Ultra"],
    format: "gemini",
    address: "",
    harness: ["antigravity"],
    get paste() { return t("settings.auth.pasteTokenFileAntigravitySaved"); },
    signIn: "oauth",
  },
  {
    id: "opencode",
    name: "OpenCode",
    provider: "opencode",
    aliases: ["opencode-go", "opencode-zen"],
    plans: ["Free", "Go"],
    format: "responses",
    address: "https://opencode.ai/zen/v1",
    harness: ["opencode"],
    paste: "",
    signIn: "oauth",
    ways: ["device"],
    source: "discovered",
  },
];

/** The hub's own lists (`providers.list`), once it has answered, and the line it came on. */
const [hubList, setHubList] = createSignal<{ link: number; list: ProvidersList } | null>(null, { ownedWrite: true });
/** The line an ask is out on: one ask a line, however many screens read the list. */
let askingOn = -1;

/** Asks the hub for its providers, once a line, until it answers: an older hub, or one offline, leaves the static list. */
function askProviders(wait = 500): void {
  const on = hubLine();
  if (hubList()?.link === on || askingOn === on) return;
  let p: ReturnType<typeof the>;
  try {
    p = the();
  } catch {
    return;
  }
  askingOn = on;
  const asked: Promise<ProvidersList> = p
    .read<ProvidersList>("providers.list", {})
    .then((got) => (Array.isArray(got?.providers) ? got : Promise.reject(new Error("does not answer"))))
    .catch(() => p.providers().then((providers) => ({ providers: providers as unknown as ProviderInfo[] })));
  asked
    .then((list) => {
      if (hubLine() === on) setHubList(() => ({ link: on, list }));
    })
    .catch((e: unknown) => {
      // A hub that does not answer this ask never will: the static list stands.
      if (/does not answer|does not know/.test(String((e as { message?: unknown })?.message ?? e))) return;
      setTimeout(() => {
        if (askingOn === on) askingOn = -1;
        if (hubLine() === on) askProviders(Math.min(wait * 2, 10_000));
      }, wait);
    });
}

/** The provider's own entry made a subscription: its static one's harness and words, the hub's endpoint, plans and ways in. */
export function subscriptionsFrom(list: Array<Provider | ProviderInfo> | null): Sub[] {
  if (!list?.length) return SUBSCRIPTIONS;
  const named = (sub: Sub, p: { id: string }) => [sub.id, sub.provider, ...(sub.aliases ?? [])].some((n) => squash(n) === squash(p.id));
  const fromHub = list.map((raw): Sub => {
    const p = raw as Provider & ProviderInfo;
    const known = SUBSCRIPTIONS.find((sub) => named(sub, p));
    return {
      ...(known ?? { id: p.id, provider: p.id, harness: [], paste: "" }),
      id: p.id,
      name: known?.name ?? str(p.name),
      format: str(p.format),
      address: str(p.address),
      plans: p.plans?.length ? p.plans.map((plan) => plan.name) : (known?.plans ?? []),
      signIn: p.sign_in === "oauth" ? "oauth" : "paste",
      ...(Array.isArray(p.sign_in_ways) ? { ways: p.sign_in_ways } : {}),
      ...(p.lands_on ? { landsOn: p.lands_on } : {}),
      ...(p.model_source ? { source: p.model_source } : {}),
    };
  });
  // What the static list knows and the hub's does not yet name stays on offer.
  const rest = SUBSCRIPTIONS.filter((sub) => !list.some((p) => named(sub, p)));
  return [...fromHub, ...rest];
}

/**
 * Whether the hub signs in `provider` itself: it lists it in `providers.list`. Muse Code is in no static list, so an
 * older hub (which holds no Muse Code account) never shows account controls that would not work.
 */
export function hubSignsIn(provider: string): boolean {
  askProviders();
  return (hubList()?.list.providers ?? []).some((p) => str((p as { id?: unknown }).id) === provider);
}

/** The subscriptions on offer: the hub's list once it has answered, the static one until then. */
export function subscriptions(): Sub[] {
  askProviders();
  return subscriptionsFrom(hubList()?.list.providers ?? null);
}

/** The API presets on offer: the hub's once it has answered, the static ones until then. */
function apiPresets(): ApiPresetInfo[] {
  askProviders();
  const own = hubList()?.list.api_presets;
  return own?.length ? own : API_PRESETS;
}

/** A preset's name on its tile and sheet: `Custom` for the one with no fixed base URL. */
const presetName = (p: ApiPresetInfo) => (p.preset === "custom" ? t("settingsInline.settings.custom2") : p.label);

// ------------------------------------------------------------ words

/** How long until a time, as the boards write it: `40 min`, `2 h 10 min`, `3 d`. */
export function until(at: number, from: number): string {
  const m = Math.max(0, Math.round((at - from) / 60_000));
  if (m < 1) return "now";
  if (m < 60) return t("settings.auth.min", { m });
  if (m < 24 * 60) return m % 60 ? t("settings.auth.hMin", { m: Math.floor(m / 60), m2: m % 60 }) : t("settings.auth.h", { m: m / 60 });
  return t("settings.auth.d", { m: Math.round(m / (24 * 60)) });
}

const pct = (share: unknown) => Math.round(Math.min(1, Math.max(0, Number(share ?? 0))) * 100);

/** The standard windows by the names a person reads (`five_hour` is `5-hour`). Maps, so `constructor` is no window. */
const WINDOW_NAMES = (): ReadonlyMap<string, string> => new Map([
  ["five_hour", "5-hour"],
  ["seven_day", t("settings.auth.weekly")],
  ["monthly", t("settings.sandboxes.monthly")],
]);
/** A window kept to a model or family as the hubs name it: `seven_day_opus` (Claude's own), `fable-week` and `3p-week`
 * (`quota/claude.rs`, `quota/antigravity.rs`), `gemini-5h`, `gemini-3.8-flash-day`; each by its span and its scope. */
const SCOPED_WINDOWS: ReadonlyArray<{ re: RegExp; span: string }> = [
  { re: /^five_hour_([a-z0-9]+(?:[_-][a-z0-9]+)*)$/i, span: "5-hour" },
  { re: /^seven_day_([a-z0-9]+(?:[_-][a-z0-9]+)*)$/i, get span() { return t("settings.auth.weekly"); } },
  { re: /^monthly_([a-z0-9]+(?:[_-][a-z0-9]+)*)$/i, get span() { return t("settings.sandboxes.monthly"); } },
  { re: /^([a-z0-9.]+(?:-[a-z0-9.]+)*)-5h$/i, span: "5-hour" },
  { re: /^([a-z0-9.]+(?:-[a-z0-9.]+)*)-week$/i, get span() { return t("settings.auth.weekly"); } },
  { re: /^([a-z0-9.]+(?:-[a-z0-9.]+)*)-day$/i, get span() { return t("settings.sandboxes.daily"); } },
];
/** A model's own quota (`gemini-4-neon-high-quota`): its model, then quota. */
const QUOTA_WINDOW = /^([a-z0-9.]+(?:-[a-z0-9.]+)*)-quota$/i;
/** What a window is kept to, where a plain capital would read wrong: whole, then word by word. */
const SCOPE_NAMES: ReadonlyMap<string, string> = new Map([["oauth_apps", "OAuth apps"]]);
const SCOPE_WORDS: ReadonlyMap<string, string> = new Map([
  ["3p", "3P"],
  ["oauth", "OAuth"],
]);
const scopeWords = (scope: string): string =>
  SCOPE_NAMES.get(scope.toLowerCase()) ??
  scope
    .split(/[_-]/)
    .map((w) => SCOPE_WORDS.get(w.toLowerCase()) ?? w.charAt(0).toUpperCase() + w.slice(1))
    .join(" ");
/**
 * A window by the name a person reads: a standard one by its words (`seven_day` is `Weekly`), one kept to a model or
 * family by both (`seven_day_opus` is `Weekly (Opus)`, `fable-week` is `Weekly (Fable)`, `gemini-5h` is `5-hour
 * (Gemini)`), a model's quota by its model (`gemini-3.8-flash-quota` is `Gemini 3.8 Flash quota`); any other as named.
 */
export function windowName(name: string): string {
  const plain = WINDOW_NAMES().get(name);
  if (plain !== undefined) return plain;
  for (const { re, span } of SCOPED_WINDOWS) {
    const m = re.exec(name);
    if (m?.[1]) return bracketed(span, scopeWords(m[1]));
  }
  const quota = QUOTA_WINDOW.exec(name);
  if (quota?.[1]) return t("settings.auth.quota", { scopeWords: scopeWords(quota[1]) });
  return name;
}

/** Where an account's models come from, as the hub's read says. */
export const modelSourceOf = (name: string) => str(hubAccounts()?.got.accounts?.find((a) => str(a.name) === name)?.model_source);

/** The models a window limits: none for a whole-account window. */
const modelsOf = (w: Row) => {
  const k = (w.kind ?? {}) as Row;
  return k.kind === "scoped" ? ((k.models as string[] | undefined) ?? []) : [];
};

/** A window's scope in words: the models it limits, or none for a whole-account window. */
const scopeOf = (w: Row) => modelsOf(w).join(", ");

/**
 * A window's scope as its row says it: a few models by name, a family (`gemini-5h` over a dozen models) by how many,
 * and nothing where the window's own name already is its one model (`gemini-3.8-flash-day`).
 */
export function scopeShown(w: Row): string {
  const models = modelsOf(w);
  const name = str(w.name);
  if (!models.length || (models.length === 1 && name.startsWith(models[0]!))) return "";
  return models.length <= 3 ? models.join(nameComma()) : t("settings.auth.models", { n: models.length });
}

// ------------------------------------------------------------ the sign-in links

/**
 * The sign-in addresses the hub sent this device (`sign_in_link`, or the answer to `account.sign_in`), by account:
 * the page to open, and the code to enter there. Held for this session only: the account's `sign_in` row says how
 * the sign-in stands.
 */
export const [links, setLinks] = createSignal<Record<string, { link: string; code?: string }>>({}, { ownedWrite: true });
// Another hub's accounts may go by the same names.
onHubSwitch(() => setLinks({}));

/** Forgets the page and code kept for an account removed here. */
function forgetLink(account: string): void {
  const { [account]: _gone, ...rest } = links();
  setLinks(rest);
  void forgetCapture(account);
}

/**
 * Starts (or starts again) an account's sign-in, keeping the page and code its answer carries for this device.
 * `provider`: its hub id, by which this device knows the port to catch its return on (`startCaught`); a device code has
 * none to catch.
 */
export async function startSignIn(account: string, shape?: string, provider?: string): Promise<string> {
  const start = async (port?: number, still: () => boolean = () => true): Promise<StartedSignIn> => {
    try {
      const a = await send("account.sign_in", { account, ...(shape ? { shape } : {}), ...(port ? { redirect_port: port } : {}) }).answer;
      if (!a.ok) return { why: plainWords((a as { reason?: unknown }).reason, t("settingsInline.harnesses.notSigned")) || t("settingsInline.harnesses.notSigned") };
      const out = (a.output ?? {}) as Row;
      // Called off or started again meanwhile: its page is no longer the one to open.
      if (str(out.link) && still()) setLinks({ ...links(), [account]: { link: str(out.link), ...(str(out.code) ? { code: str(out.code) } : {}) } });
      return { why: "", link: str(out.link), lapsesAt: Number(out.lapses_at ?? 0) };
    } catch {
      return { why: t("settingsInline.settings.couldntReachHubTryAgain") };
    }
  };
  return shape === "device_code" ? (await start()).why : startCaught(account, provider, start);
}

// ------------------------------------------------------------ signing in

/** A name as providers are matched: `Claude Code`, `claude-code` and `claude_code` are one. */
const squash = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

/** An Antigravity sign-in as an older record kept it (Google in `acp`, or at antigravity.google): the hub adopts it. */
export function legacyAntigravity(a: Row): boolean {
  const p = str(a.provider).trim().toLowerCase();
  if (p === "google-antigravity") return false;
  const google = p === "google" || p === "antigravity";
  return (google && str(a.format).trim().toLowerCase() === "acp") || str(a.address).toLowerCase().includes("antigravity.google");
}

/** The subscription an account was added from: by its provider (any name it goes by), else by its address. */
export function subOf(a: Row, subs: Sub[] = subscriptions()): Sub | undefined {
  const p = squash(legacyAntigravity(a) ? "google-antigravity" : str(a.provider));
  return (
    (p ? subs.find((s) => [s.id, s.provider, ...(s.aliases ?? [])].some((n) => squash(n) === p)) : undefined) ??
    (str(a.address) ? subs.find((s) => !!s.address && s.address === str(a.address)) : undefined)
  );
}

/** The words on the button that opens a provider's own sign-in page. */
const openWords = (sub: Sub | undefined) => (sub?.id.startsWith("google-") ? t("settings.auth.openGoogleSign") : t("settings.auth.openSignPage"));

/** A sign-in with nothing to catch: a code, a token. */
const NOT_CAUGHT: ReturnType<typeof accountCapture> = { phase: "off", word: "", asking: false, why: "", help: false };

/** How an account's waiting sign-in finishes here. */
export function modeOf(sub: Sub | undefined, row: Row | undefined, code: string | undefined): SignInMode {
  return signInMode({ ways: sub?.ways, landsOn: sub?.landsOn, shape: str(row?.shape), code, oauth: sub?.signIn === "oauth" });
}

/**
 * A waiting sign-in, finished the way its provider offers. A device code is shown large, with the page to enter it
 * on and how it stands; nothing is pasted. A browser sign-in opens the provider's page, then takes the code it shows
 * or the address the browser landed on. A token or auth file is the fallback, tucked away (or the only way, for a
 * provider with no other). Cancel calls the sign-in off. What is typed goes to the hub, which keeps it in no row.
 */
export function SignInPanel(props: { account: Row; sub: Sub | undefined; row: Row }): JSX.Element {
  const name = () => str(props.account.name);
  // What the member signs in to, as they know it: the provider, never the name the account is kept under.
  const shown = () => props.sub?.name ?? name();
  const link = () => links()[name()];
  const mode = () => modeOf(props.sub, props.row, link()?.code);
  const [landed, setLanded] = createSignal("");
  const [file, setFile] = createSignal("");
  const [refresh, setRefresh] = createSignal("");
  const [tokenUrl, setTokenUrl] = createSignal("");
  const [byFile, setByFile] = createSignal(false);
  const [again, setAgain] = createSignal({ busy: false, why: "" });
  // What the hub refused the paste with, as it said it.
  let refusal = "";
  // Whether it was the link the browser landed on, of a sign-in whose return is caught: refused in a link's own words.
  let byLink = false;
  const { why, busy, act, setWhy } = useAct(() => t("settingsInline.harnesses.notSigned"), (r) => ((refusal = r), (byLink && linkRefused(r)) || plainWords(r, "")));
  const off = useAct(() => t("settings.places.notCalledOff"), (r) => plainWords(r, ""));
  const id = uid("si");
  // Copy says Copied for a moment once the code is on the clipboard (the app's own copy, with its fallback for a plain
  // http hub and the webviews), never before; a copy that failed says nothing.
  const [copied, setCopied] = createSignal(false);
  let copiedFor: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(copiedFor));
  const copy = (code: string) =>
    void copyText(code).then((ok) => {
      if (ok !== true) return;
      setCopied(true);
      clearTimeout(copiedFor);
      copiedFor = setTimeout(() => setCopied(false), COPIED_MS);
    });
  const paste = () => mode() === "paste";
  // How its return stands to be caught, and this device listening for it as long as this is shown.
  const capture = createMemo(() => (mode() === "browser_address" ? accountCapture(name(), link()?.link) : NOT_CAUGHT));
  const auto = () => capture().phase !== "off";
  createEffect(name, (account) => holdAccount(account));
  /** Whether there is a link to paste at all: not once its return is here, nor of a sign-in that is over. */
  const pastable = () => capture().phase !== "finishing" && capture().phase !== "ended" && !capture().asking;
  /** Asked for in the form itself: nothing listens, or one begun there is not finished. */
  const pasteShown = () => pastable() && (capture().phase === "paste" || !!landed());
  // "Not working?": how to paste the link instead, over the panel, which goes on waiting under it. Closed by the member it
  // calls nothing off; it goes by itself once there is nothing to paste, or the sign-in is another.
  const [asked, setAsked] = createSignal(false);
  const [linkBack, setLinkBack] = createSignal("");
  const [miss, setMiss] = createSignal("");
  const helping = () => asked() && auto() && pastable();
  // How often it was closed: what the hub says of a link sent before the last time is nobody's to read any more.
  let closed = 0;
  const closeHelp = () => {
    closed += 1;
    setAsked(false);
    setLinkBack("");
    setMiss("");
    setWhy("");
  };
  // Keyed on a memo, as an effect never compares: read straight off the rows, each sync of the account would close it.
  const helpedWith = createMemo(() => `${pastable()} ${name()} ${link()?.link ?? ""}`);
  createEffect(helpedWith, () => void (captureOffered() && closeHelp()), { defer: true });
  // What was pasted in the form is of the sign-in it was pasted for, never of one started since.
  const signInNow = createMemo(() => `${name()} ${link()?.link ?? ""}`);
  createEffect(signInNow, () => void (captureOffered() && setLanded("")), { defer: true });
  let helpField: HTMLElement | undefined;
  const pasted = () => (paste() || byFile() ? file() : pastable() ? landed() : "").trim();
  const clear = () => (setLanded(""), setFile(""), setRefresh(""), setTokenUrl(""), closeHelp());
  const save = async () => {
    const landedOn = auto() && !paste() && !byFile();
    const wrong = landedOn ? wrongWith(pasted()) : "";
    setMiss(wrong);
    if (wrong) return;
    const args: Record<string, unknown> = { account: name(), pasted: pasted() };
    if ((paste() || byFile()) && refresh().trim()) args.refresh_token = refresh().trim();
    if (paste() && tokenUrl().trim()) args.token_url = tokenUrl().trim();
    await hand(args, landedOn);
  };
  /** Where its link comes back to. With no page here (loaded since), by the port listened on and the provider's own host. */
  const comesBack = (): { site: string; redirect?: string } => {
    const at = loopbackOf(link()?.link);
    if (at) return { site: `${at.host}:${at.port}`, redirect: at.redirect };
    const port = link() ? undefined : capture().port;
    if (!port) return { site: "" };
    const site = `${PROVIDER_PORTS[props.sub?.id ?? ""]?.host ?? "127.0.0.1"}:${port}`;
    return { site, redirect: `http://${site}/` };
  };
  const wrongWith = (back: string) => linkMiss(back, comesBack().redirect);
  /** The link pasted over the panel: what is plainly wrong with it is said at once, the rest is the hub's to say. */
  const finishLink = async () => {
    if (busy()) return;
    const back = linkBack().trim();
    const wrong = wrongWith(back);
    setMiss(wrong);
    if (wrong) return void helpField?.querySelector("input")?.focus({ preventScroll: true });
    const sentAt = closed;
    await hand({ account: name(), pasted: back }, true);
    if (closed !== sentAt) return void setWhy("");
    // Refused: the field was held while it was out, which drops a caret in it.
    if (helping() && !phone()) requestAnimationFrame(() => helpField?.querySelector("input")?.focus({ preventScroll: true }));
  };
  const hand = async (args: Record<string, unknown>, link: boolean) => {
    refusal = "";
    byLink = link;
    if (await act("account.finish_sign_in", args)) return clear();
    // Its return was caught as this was pasted: that one finishes it, and nothing went wrong here.
    if (captureOffered() && finishedElsewhere({ ok: false, reason: refusal })) {
      setWhy("");
      clear();
      followFinish(name());
    }
  };
  // Cancel calls the sign-in off; a first one (nothing signed in before) takes its account with it, so no row is left
  // standing that was never signed in.
  const cancel = () => {
    clear();
    void forgetCapture(name());
    const first = !hadSignIn(props.account);
    void off.act("account.cancel_sign_in", { account: name() }).then((ok) => {
      if (!ok || !first) return;
      // The row as it stands now: one signed in meanwhile (at the provider, on another device) is kept, and the hub
      // removes this one only while it is still at this revision.
      const row = props.account;
      if (!row || hadSignIn(row)) return;
      const was = str(row.name);
      void send("account.remove", { account: was }, { expect: [{ row: { kind: "account", id: was }, rev: Number(row.rev ?? 0) }] })
        .answer.catch(() => null)
        .then(() => (forgetLink(was), readAccounts()));
    });
  };
  // No page on this device (another device started it, or the page was loaded since): the hub sends a new one.
  const fresh = async (shape?: string) => {
    setAgain({ busy: true, why: "" });
    setAgain({ busy: false, why: await startSignIn(name(), shape, props.sub?.id) });
  };
  const token = () => (
    <>
      <FormRow label={paste() ? t("settingsInline.auth.token") : t("settings.auth.tokenFile")} id={`${id}-t`} help={props.sub?.paste || t("settings.auth.tokenAuthFileHolding")}>
        <TextIn id={`${id}-t`} type="password" value={file()} onInput={setFile} placeholder={t("settings.auth.tokenAuthFile")} code required={paste()} />
      </FormRow>
      <Show when={paste() && props.sub?.shares}>
        <p class="q">{props.sub!.shares}</p>
      </Show>
      <FormRow label={t("settings.auth.refreshToken")} id={`${id}-r`}>
        <TextIn id={`${id}-r`} type="password" value={refresh()} onInput={setRefresh} placeholder={t("settings.places.optional")} code />
      </FormRow>
    </>
  );
  // The one thing to press, until what it brings back is here.
  const strong = () => !pasted();
  const opener = () => (
    <Show
      when={capture().phase === "ended" ? undefined : link()}
      fallback={
        <button type="button" class={strong() ? "btn pri acx-go" : "btn acx-go"} disabled={again().busy} onClick={() => void fresh()}>
          {capture().phase === "ended" ? t("settingsInline.settings.tryAgain") : openWords(props.sub)}
        </button>
      }
    >
      {(l) => (
        <Show
          when={!capture().asking}
          fallback={
            <button type="button" class="btn pri acx-go" disabled>
              {openWords(props.sub)}
            </button>
          }
        >
          <a
            class={strong() ? "btn pri acx-go" : "btn acx-go"}
            href={l().link}
            target="_blank"
            rel="noreferrer noopener"
            onClick={(e) => {
              const page = l().link;
              if (!auto()) return;
              if (!opensHere(page)) return pageOpened(name());
              // A phone's app opens it over itself, listening; one that can't after all opens it as the link does.
              e.preventDefault();
              openAgain(page);
            }}
          >
            {openWords(props.sub)}
          </a>
        </Show>
      )}
    </Show>
  );
  /** Its page once more: over the app where the device opens it itself, listening, else in the browser. */
  const openAgain = (page: string) => {
    if (opensHere(page)) return void openCaught(name(), page).then((ok) => ok || openPage(page));
    pageOpened(name());
    openPage(page);
  };
  const landing = () => (
    <>
      <span class="sr" id={`${id}-a`}>
        {mode() === "browser_code" ? t("settings.auth.codeSignPage") : auto() ? t("settings.auth.linkLand") : t("settings.auth.addressLand")}
      </span>
      <TextIn
        id={`${id}-a`}
        inputMode={mode() === "browser_code" ? "text" : "url"}
        value={landed()}
        onInput={(v) => (setLanded(v), setMiss(""))}
        placeholder={mode() === "browser_code" ? t("settings.auth.pasteCode") : auto() ? t("settings.auth.pasteLinkLand") : t("settings.auth.pasteAddressLand")}
        code
      />
    </>
  );
  return (
    <Show
      when={mode() !== "device"}
      fallback={
        <div class="stf acx-dev" role="group" aria-label={t("settings.auth.finishSigning", { shown: shown() })}>
          <Show
            when={link()?.code}
            fallback={
              <button type="button" class="btn pri acx-go" disabled={again().busy} onClick={() => void fresh("device_code")}>
                {t("settingsInline.auth.getCode")}
              </button>
            }
          >
            {(code) => (
              <>
                <span class="kl" id={`${id}-c`}>
                  {t("settings.auth.enterCodeSignPage")}
                </span>
                <div class="acx-code-row">
                  <output class="acx-code num" aria-labelledby={`${id}-c`}>
                    {code()}
                  </output>
                  <button type="button" class="btn ton acx-cp" aria-label={t("settings.auth.copyCode", { code: code() })} onClick={() => copy(code())}>
                    <Ic i={copied() ? "i-check" : "i-copy"} class="ic s" />
                    <span aria-hidden="true">{copied() ? t("settingsInline.auth.copied") : t("settingsInline.form.copy")}</span>
                  </button>
                  {/* Said once to a screen reader as it is copied; going back to Copy says nothing. */}
                  <span class="sr" role="status" aria-live="polite">
                    {copied() ? t("settingsInline.auth.codeCopied") : ""}
                  </span>
                </div>
                <a class="btn pri acx-go" href={link()!.link} target="_blank" rel="noreferrer noopener">
                  {openWords(props.sub)}
                </a>
              </>
            )}
          </Show>
          <p class={props.row.state === "failed" ? "q acx-dst bad" : "q acx-dst"} role="status" aria-live="polite">
            {deviceWords(props.row.state, props.row.cause)}
          </p>
          <Why why={again().why || off.why()} />
          <div class="set stfa">
            <button type="button" class="btn ton" disabled={off.busy() || props.row.state === "checking"} onClick={cancel}>
              {t("settingsInline.form.cancel")}
            </button>
          </div>
        </div>
      }
    >
      <Sheet class={auto() ? "oac-f" : undefined} label={t("settings.auth.finishSigning", { shown: shown() })} ok={t("settingsInline.harnesses.sign2")} why={(helping() ? "" : miss() || why()) || again().why || off.why()} busy={busy() || off.busy()} can={!!pasted()} noOk={auto() && !byFile() && !pasted() && !pasteShown()} onSubmit={() => void save()} onCancel={cancel}>
        <Show when={!paste()} fallback={token()}>
          <Show when={!byFile()}>
            <Show
              when={auto()}
              fallback={
                <div class="acx-open">
                  {opener()}
                  {landing()}
                </div>
              }
            >
              <div class="oac">
                <div class="oac-go">
                  <Show when={capture().phase !== "finishing"}>{opener()}</Show>
                  <div class="oac-line" data-bare={capture().word || offersHelp(capture()) ? undefined : ""}>
                    <CaptureStatus view={capture()} />
                    <Show when={offersHelp(capture())}>
                      <NotWorking dialog shown={capture().help && !pasteShown()} onClick={() => setAsked(true)} />
                    </Show>
                  </div>
                  <Show when={capture().phase === "ended" && capture().why}>
                    <p class="oac-why" role="alert">
                      {capture().why}
                    </p>
                  </Show>
                </div>
                <Show when={pasteShown()}>
                  <div class="acx-open">{landing()}</div>
                </Show>
              </div>
            </Show>
          </Show>
          <details
            class="psx"
            onToggle={(e) => {
              setByFile(e.currentTarget.open);
              // What was wrong with a link is said of the link's field alone, never of a token's.
              setMiss("");
              if (byLink) setWhy("");
            }}
          >
            <summary>
              <Ic i="i-chev" class="ic s" />
              {t("settings.auth.pasteTokenAuthFileInstead")}
            </summary>
            <div class="psxb">{token()}</div>
          </details>
        </Show>
        <Show when={paste()}>
          <details class="psx">
            <summary>
              <Ic i="i-chev" class="ic s" />
              {t("settings.auth.renewal")}
            </summary>
            <div class="psxb">
              <FormRow label={t("settings.auth.tokenUrl")} id={`${id}-u`}>
                <TextIn id={`${id}-u`} type="url" value={tokenUrl()} onInput={setTokenUrl} placeholder={t("settings.places.optional")} code />
              </FormRow>
            </div>
          </details>
        </Show>
      </Sheet>
      {/* Beside the form, never in it: Enter in its field would send both. */}
      <KitSheet
        class="oac-help"
        open={helping()}
        title={helpTitle(false)}
        onClose={closeHelp}
        initialFocus={phone() ? undefined : ".u-input"}
        foot={
          <>
            <Btn onClick={closeHelp}>{t("settingsInline.auth.keepWaiting")}</Btn>
            <Btn kind="pri" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={() => void finishLink()}>
              {t("settingsInline.auth.finish")}
            </Btn>
          </>
        }
      >
        <PasteHelp
          site={comesBack().site}
          value={linkBack()}
          onInput={(v) => {
            setLinkBack(v);
            setMiss("");
            setWhy("");
          }}
          error={miss() || why()}
          busy={busy()}
          onOpen={() => (link() ? openAgain(link()!.link) : void fresh())}
          onFinish={() => void finishLink()}
          field={(el) => (helpField = el)}
        />
      </KitSheet>
    </Show>
  );
}

// ------------------------------------------------------------ adding

/** A field's refusal, said under it. `id`: what its field is described by meanwhile. */
function FieldWhy(props: { why: string; id?: string }): JSX.Element {
  return (
    <Show when={props.why}>
      <p class="why acx-fw" role="alert" id={props.id}>
        {props.why}
      </p>
    </Show>
  );
}

/**
 * What each model can do, as typed: what it does and what it takes beside text, a row each on the same columns, then its
 * context window. A capability is its switch and its name, either one pressed.
 */
function CapsFields(props: { id: string; caps: ModelCapsPatch; context: string; onCaps: (c: ModelCapsPatch) => void; onContext: (v: string) => void }): JSX.Element {
  type Cap = (typeof DOES_CAPS)[number] | ReturnType<typeof inputCaps>[number];
  // PDFs, audio and video only where the hub offers them and keeps what is said of them.
  const inputs = () => inputCaps(hasFeature("multimodal_input_controls") && mediaCaps());
  const switches = (caps: () => readonly Cap[]) => (
    <div class="acx-capw">
      <div class="acx-caps">
        <For each={caps()}>
          {(c) => {
            const fid = `${props.id}-${c.key}`;
            return (
              <label class="acx-cap">
                <Toggle class="u-switch" checked={!!props.caps[c.key]} aria-labelledby={fid} onCheckedChange={(on: boolean) => props.onCaps({ ...props.caps, [c.key]: on })}>
                  <i />
                </Toggle>
                <span class="kl" id={fid}>
                  {c.name}
                </span>
              </label>
            );
          }}
        </For>
      </div>
    </div>
  );
  return (
    <>
      <FormRow label={t("settings.auth.supports")} id={`${props.id}-s`}>
        {switches(() => DOES_CAPS)}
      </FormRow>
      <FormRow label={t("settings.auth.input")} id={`${props.id}-n`}>
        {switches(inputs)}
      </FormRow>
      <FormRow label={t("settings.auth.contextWindow")} id={`${props.id}-w`} help={t("settings.auth.mostTokensModelReadsOnce")}>
        <label class="fld num acx-ctx">
          <input type="text" inputmode="numeric" autocorrect="off" spellcheck="false" placeholder="200K" value={props.context} aria-labelledby={`${props.id}-w`} onInput={(e) => props.onContext(e.currentTarget.value)} />
        </label>
      </FormRow>
    </>
  );
}

/** The caps as sent: only what was set, with a context window parsed (`0` forgets it). */
function capsPatchOf(caps: ModelCapsPatch, context: string): ModelCapsPatch | null {
  const out: ModelCapsPatch = { ...caps };
  const ctx = parseContext(context);
  if (ctx === null) return null;
  if (context.trim()) out.context_window = ctx;
  return out;
}

/** The keyboard is in use: the focus follows what it pressed. A finger's never brings its keys up unasked. */
const byKeys = () => document.documentElement.dataset.kbd !== undefined;
/** The focus on `find()` once it is drawn, where nothing else has it. */
function focusSoon(find: () => HTMLElement | null | undefined): void {
  requestAnimationFrame(() => {
    const at = document.activeElement;
    if (!at || at === document.body || !(at as HTMLElement).matches("input, select, textarea")) find()?.focus();
  });
}

interface AddingFor {
  /** The harness it is added for, whose card or page names it: no harness is asked for. */
  harness?: ForHarness;
  /** Adding it takes that harness off what it runs on now: the button says so. */
  switches?: boolean;
  onAdded: (added: Added) => void;
}

/**
 * An API provider added with its key (`api_provider.add`, `verify: true`). A preset fixes its base URL; a custom
 * one names its own and its wire. The hub tries the key first and keeps it, under a name of its own, only when the
 * provider takes it. Refused, the field it is about says why; a provider that lists no models is asked for one by its
 * ID. Its models are picked once it is there (AddModelsModal.tsx): a preset starts with its own few.
 */
function ApiProviderSheet(props: AddingFor & { preset: ApiPresetInfo; back: () => void }): JSX.Element {
  const p = props.preset;
  const custom = p.preset === "custom";
  const accounts = useRows("account", () => ({ kind: "account", order: [{ field: "name" }] }));
  const [typedName, setTypedName] = createSignal<string | null>(null);
  const name = () => typedName() ?? (custom ? "" : freeName(p.label, accounts()));
  const [address, setAddress] = createSignal("");
  const wires = wiresOf(p, props.harness?.id);
  const [wire, setWire] = createSignal<ApiWire>(wires[0] ?? "openai_compatible");
  const [key, setKey] = createSignal("");
  const suggested = (w: ApiWire) => startsWith(p, w, props.harness?.id);
  // A hub whose models are not picked after it is added: they are named here, as before.
  const [models, setModels] = createSignal<string | null>(null);
  const typedModels = () => models() ?? suggested(wire()).join(", ");
  /** It lists no models: one is named by its ID, to check the key with. */
  const [asked, setAsked] = createSignal(false);
  const [model, setModel] = createSignal("");
  const [harnesses, setHarnesses] = createSignal<string[]>([...p.harnesses]);
  const [trying, setTrying] = createSignal(false);
  const [err, setErr] = createSignal<{ field: ProviderField; words: string } | null>(null);
  const id = uid("ap");
  const at = (f: ProviderField) => (err()?.field === f ? err()!.words : "");
  const base = () => (custom ? address().trim() : (p.wires.find((w) => w.wire === wire())?.base_url ?? ""));
  // Another address, or format, may well list its models: one is asked for only where that is known of it.
  const elsewhere = () => (setAsked(false), setModel(""), setErr(null));
  const pickWire = (w: string) => {
    setWire(w as ApiWire);
    setHarnesses((hs) => hs.filter((h) => speaks(h, w)));
    elsewhere();
  };
  const can = () => !!name().trim() && !!key().trim() && (!custom || !!address().trim()) && (!asked() || !!model().trim()) && !trying();
  const save = async () => {
    setErr(null);
    if (custom) {
      const bad = baseUrlProblem(address());
      if (bad) return void setErr({ field: "address", words: bad });
    }
    const named = asked() ? model().trim() : "";
    if (/\s/.test(named)) return void setErr({ field: "models", words: t("fleet.authModel.modelIdsHaveNoSpaces") });
    setTrying(true);
    const provider = name().trim();
    const args: Record<string, unknown> = {
      name: provider,
      preset: p.preset,
      wire: wire(),
      // Named as the workspace names it, so a harness knows a router's `vendor/model`; the ID typed is what is sent there.
      models: modelsMapOf(named ? [named] : picksModels() ? suggested(wire()) : idsOf(typedModels())),
      harnesses: scopedHarnesses(asRow(), props.harness ? [props.harness.id] : harnesses()),
      verify: true,
      key: key().trim(),
      // An older hub calls one with no label "Custom provider".
      ...(custom ? { base_url: base(), label: labelFrom(provider) } : {}),
    };
    try {
      const a = await send("api_provider.add", args).answer;
      if (a.ok) {
        setKey("");
        void readAccounts();
        return props.onAdded({ provider, named: !!named });
      }
      const why = providerRefusal(a as { rejected?: { why?: unknown; field?: unknown; retry_later?: unknown }; reason?: unknown });
      // It wants one named, or turned down the one it was given: either way its ID is asked for.
      const ask = why.field === "models" && picksModels();
      if (ask) setAsked(true);
      if (!ask || why.words !== wantsModel()) setErr(why);
      requestAnimationFrame(() => {
        if (ask) form?.querySelector<HTMLElement>(`input[aria-labelledby="${id}-m"]`)?.focus();
        // What was refused may have made the form longer: its buttons stay in sight.
        form?.querySelector(".stfa")?.scrollIntoView({ block: "nearest" });
      });
    } catch {
      setErr({ field: "form", words: t("settingsInline.settings.couldntReachHubTryAgain") });
    } finally {
      setTrying(false);
    }
  };
  let form: HTMLDivElement | undefined;
  onSettled(() => {
    if (byKeys()) focusSoon(() => form?.querySelector<HTMLElement>("input"));
  });
  // Codex Security is never offered to an Antigravity or Google provider (the owner's anti-ban rule), by its name too.
  const asRow = () => ({ name: name().trim(), provider: p.preset, api: { wire: wire(), base_url: base() } });
  const scope = () => scopedHarnesses(asRow(), SCOPE_HARNESSES.filter((h) => speaks(h, wire()))).map((h) => ({ value: h, name: harnessName(h) }));
  const NameField = () => (
    <>
      <FormRow label={t("settingsInline.devices.name")} id={`${id}-n`}>
        <TextIn id={`${id}-n`} value={name()} onInput={(v) => (setTypedName(v), setErr(null))} placeholder={t("settings.auth.myProvider")} required />
      </FormRow>
      <FieldWhy why={at("name")} />
    </>
  );
  const FormatField = () => (
    <Show when={wires.length > 1}>
      <FormRow label={t("settings.auth.format")} id={`${id}-f`}>
        <SelectIn id={`${id}-f`} value={wire()} options={wires.map((w) => ({ value: w, name: `${wireName(w)}\u2002\u2002${wirePath(w)}` }))} onChange={pickWire} />
      </FormRow>
    </Show>
  );
  const KeyField = () => (
    <>
      <FormRow label={t("settings.sandboxes.apiKey")} id={`${id}-k`}>
        <TextIn id={`${id}-k`} type="password" value={key()} onInput={(v) => (setKey(v), setErr(null))} placeholder={t("settings.auth.pasteKey")} code required />
        <Show when={p.keys_at}>
          <a class="u-btn quiet acx-keys" href={p.keys_at!} target="_blank" rel="noreferrer noopener">
            <span>{t("settings.auth.getKey")}</span>
          </a>
        </Show>
      </FormRow>
      <FieldWhy why={at("key")} />
      <Show when={asked()}>
        <FormRow label={t("settings.addModelsModal.modelId2")} id={`${id}-m`} hint={wantsModel()}>
          <TextIn id={`${id}-m`} hint={`${id}-m-h`} why={at("models") ? `${id}-m-w` : undefined} value={model()} onInput={(v) => (setModel(v), setErr(null))} placeholder="llama-4-70b" code required />
        </FormRow>
        <FieldWhy why={at("models")} id={`${id}-m-w`} />
      </Show>
    </>
  );
  return (
    <div ref={(el) => (form = el)}>
      <Sheet title={presetName(p)} label={props.harness ? t("settings.harnesses.addProviderTo", { label: props.harness.label }) : t("settings.auth.add", { presetName: presetName(p) })} ok={props.switches ? t("settings.auth.addSwitch") : t("settingsInline.form.add")} why={at("form")} busy={trying()} can={can()} onSubmit={() => void save()} cancel={t("settingsInline.places.back")} holdCancel={trying()} onCancel={props.back}>
        <Show
          when={custom}
          fallback={
            <>
              <code class="acx-url acx-at">{bareAddress(base())}</code>
              <KeyField />
              <NameField />
              <FormatField />
            </>
          }
        >
          <NameField />
          <FormRow label={t("settings.auth.baseUrl")} id={`${id}-u`}>
            <TextIn id={`${id}-u`} type="url" value={address()} onInput={(v) => (setAddress(v), elsewhere())} placeholder="https://api.example.com" code required /> {/* taste-skill-ignore: the shape of a base URL, not data */}
          </FormRow>
          <FieldWhy why={at("address")} />
          <FormatField />
          <KeyField />
        </Show>
        <Show when={!custom}>
          <FieldWhy why={at("address")} />
        </Show>
        <Show when={!picksModels()}>
          <FormRow label={t("settings.harnesses.models2")} id={`${id}-ms`} help={t("settings.auth.modelIdsProviderSeparatedCommas")}>
            <TextIn id={`${id}-ms`} value={typedModels()} onInput={(v) => (setModels(v), setErr(null))} placeholder={t("settings.places.optional")} code />
          </FormRow>
          <FieldWhy why={at("models")} />
        </Show>
        <Show when={!props.harness}>
          <DefaultFor id={`${id}-h`} options={scope()} value={harnesses()} onChange={setHarnesses} />
        </Show>
        <p class="q acx-try" role="status" aria-live="polite">
          {trying() ? t("settings.auth.checkingKey") : ""}
        </p>
      </Sheet>
    </div>
  );
}

/** The harnesses a provider is the default for: what the hub reads the list for, and all it does (`single_harness_auth`). */
function DefaultFor(props: { id: string; options: Array<{ value: string; name: string }>; value: string[]; onChange: (v: string[]) => void }): JSX.Element {
  return (
    <FormRow label={t("settings.auth.defaultFor")} id={props.id} hint={t("settings.auth.ifNothingElseSetUp")}>
      <Picks label={t("settings.auth.defaultFor")} options={props.options} value={props.value} onChange={props.onChange} />
    </FormRow>
  );
}

/**
 * Adding an API provider from a preset, or a custom one by its base URL (`Add provider`): a ledger like every page of
 * Models (section 7.12, "A page is a ledger"), a row a preset with where it lands, then Cancel; the preset's sheet takes
 * the page's place once one is picked, and Back is to that row. Onboarding draws the same flow. Added for one harness
 * (`harness`), it offers only what that harness can run on. With `onPillRouter` (pill-router not connected yet),
 * pill-router is offered first, above the presets: the one way in that serves every harness.
 */
export function AddProviderFlow(props: AddingFor & { done: () => void; onPillRouter?: () => void }): JSX.Element {
  const [preset, setPreset] = createSignal<ApiPresetInfo | null>(null);
  const id = uid("apl");
  let root: HTMLDivElement | undefined;
  const back = () => {
    const was = preset()?.preset;
    setPreset(null);
    focusSoon(() => root?.querySelector<HTMLElement>(`.acx-preset[data-preset="${was}"] button`));
  };
  return (
    <div class="u-set-col u-set-models acx acx-add" ref={(el) => (root = el)}>
      <Show
        when={preset()}
        fallback={
          <>
            <Show when={props.onPillRouter}>
              {(go) => (
                <Sec title={t("settings.auth.router")} id={`${id}-r`} class="u-set-sec acx-router">
                  <ul class="u-list acx-rows" aria-labelledby={`${id}-r`}>
                    <li class="acx-pr">
                      <LRow name={t("settings.harnessAuth.pillRouter")} second={t("settings.auth.localRemote")} trail={<span class="u-set-v">{t("settingsInline.harnesses.notConnected")}</span>} chevron onClick={() => go()()} />
                    </li>
                  </ul>
                </Sec>
              )}
            </Show>
            <Sec title={t("settings.auth.apiProviders")} id={id} class="u-set-sec">
              <ul class="u-list acx-rows" aria-label={t("settings.auth.apiProviders")}>
                <For each={presetsFor(apiPresets(), props.harness?.id)}>
                  {(p) => (
                    <li class="acx-preset" data-preset={p.preset}>
                      <LRow name={presetName(p)} second={bareAddress(p.wires[0]?.base_url) || t("settings.auth.anyBaseUrl")} chevron onClick={() => setPreset(p)} />
                    </li>
                  )}
                </For>
              </ul>
              <div class="u-set-foot">
                <Btn onClick={props.done}>{t("settingsInline.form.cancel")}</Btn>
              </div>
            </Sec>
          </>
        }
      >
        {(p) => <ApiProviderSheet preset={p()} harness={props.harness} switches={props.switches} back={back} onAdded={props.onAdded} />}
      </Show>
    </div>
  );
}

// ------------------------------------------------------------ an account's parts

/**
 * Its windows: how much is used, and when each resets. A row a window (the caller's `u-list` holds them): its name over
 * when it resets (and what it covers, or that it is not current), the meter and its share at the row's end.
 */
export function UsageWindows(props: { account: Row }): JSX.Element {
  const windows = () => (props.account.windows as Row[] | undefined) ?? [];
  return (
    <For each={windows()}>
      {(w) => {
        const scope = () => scopeShown(w);
        const second = () => [w.resets_at ? t("settings.auth.resets", { until: until(Number(w.resets_at), now()) }) : "", scope(), str(w.error) ? t("settings.auth.notCurrent") : ""].filter(Boolean).join(factComma());
        const title = () => [scope() ? scopeOf(w) : "", str(w.error)].filter(Boolean).join("\n");
        const named = () => windowName(str(w.name));
        return (
          <li class="acx-uw">
            <LRow
              name={named()}
              second={second() ? <span title={title() || undefined}>{second()}</span> : undefined}
              trail={
                <span class="acx-meter">
                  <span class="ub" role="meter" aria-label={t("settings.auth.used", { named: named() })} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct(w.used)}>
                    <i style={{ width: `${pct(w.used)}%` }} />
                  </span>
                  <span class="u-set-v num">{pct(w.used)}%</span>
                </span>
              }
            />
          </li>
        );
      }}
    </For>
  );
}

/**
 * A listed model's capabilities, changed in place under its row (`account.set_model` with `caps`): as they stand now,
 * and only what was changed is sent. The hub keeps a member's word through every refresh.
 */
function CapsEditor(props: { account: string; model: CatalogEntry; label: string; done: () => void }): JSX.Element {
  // As it stood when opened: a refresh meanwhile never moves what is being changed.
  const now = props.model.caps ?? {};
  const [caps, setCaps] = createSignal<ModelCapsPatch>({ ...now });
  const [context, setContext] = createSignal(contextTyped(now.context_window));
  const { why, busy, act, setWhy } = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r, ""));
  const id = uid("ce");
  // Closed while its save was on its way (another model's editor opened), its answer closes nothing.
  let here = true;
  onCleanup(() => (here = false));
  const save = async () => {
    const patch = capsEdit(now, caps(), context());
    if (patch === null) return void setWhy(t("settings.auth.writeContextWindowTokensLike"));
    if (Object.keys(patch).length && !(await act("account.set_model", { account: props.account, model: props.model.name, caps: patch }))) return;
    void readAccounts();
    if (here) props.done();
  };
  return (
    <Sheet class="acx-edit" label={t("settings.auth.capabilities2", { label: props.label })} ok={t("settingsInline.settings.save")} why={why()} busy={busy()} onSubmit={() => void save()} onCancel={props.done}>
      <CapsFields id={id} caps={caps()} context={context()} onCaps={setCaps} onContext={setContext} />
    </Sheet>
  );
}

/** The harness a subscription's models come from, by name: `Claude` for a Claude sign-in. */
function fromWords(sub: Sub | undefined): string {
  const h = sub?.harness[0];
  return h ? harnessName(h) : (sub?.name ?? "");
}

/**
 * Its models, from its catalog: each on or off, where it came from, what it can do. A subscription's harness lists
 * its own (refreshed on demand); an API provider's listed models are offered off; a model added by hand carries the
 * capabilities typed for it and is the only kind removed.
 */
export function ModelsPanel(props: { account: Row; sub: Sub | undefined; discovers: boolean; /** The heading of the Models section it stands in (an account's or an API provider's page): the panel draws none of its own. */ labelledBy: string }): JSX.Element {
  const name = () => str(props.account.name);
  const shown = () => props.sub?.name ?? name();
  const api = () => !!props.account.api;
  const cat = createMemo(() => catalogOf(props.account));
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r, ""));
  const look = useAct(() => t("settings.auth.couldntLook"), (r) => plainWords(r, ""));
  const id = uid("mx");
  const [adding, setAdding] = createSignal("");
  /** The model whose removal is being asked about: removing asks first (section 7.12, Models: "Remove {model}?"). */
  const [removing, setRemoving] = createSignal<{ model: string; label: string } | null>(null);
  const removeModel = (r: { model: string; label: string }) =>
    void act("account.remove_model", { account: name(), model: r.model }).then((ok) => {
      setRemoving(null);
      void readAccounts();
      if (ok) toast(t("settings.settings.removed", { label: r.label }));
    });
  const [modelId, setModelId] = createSignal("");
  const [display, setDisplay] = createSignal("");
  const [caps, setCaps] = createSignal<ModelCapsPatch>({});
  const [context, setContext] = createSignal("");
  const [addWhy, setAddWhy] = createSignal("");
  const found = () => discoveryWords(cat().discovery, now());
  // Its models can be asked for once it holds a credential (signed in, or a key pasted); until then the button waits,
  // and the line beside it says why, in place, so the list under it never moves.
  const ready = () => !!str(props.account.credential).trim() && props.account.state !== "sign_in";
  const status = () => (look.busy() ? t("settings.auth.looking") : look.why() || (ready() ? (found()?.words ?? "") : api() ? t("settings.auth.addKeyListModels") : t("settings.auth.signListModels")));
  const add = async () => {
    const model = adding().trim();
    if (!model) return;
    const at = (modelId().trim() || model).trim();
    if (/\s/.test(at)) return void setAddWhy(modelId().trim() ? t("settings.auth.idsHaveNoSpaces") : t("settings.auth.addIdProviderNoSpaces"));
    const patch = capsPatchOf(caps(), context());
    if (patch === null) return void setAddWhy(t("settings.auth.writeContextWindowTokensLike"));
    setAddWhy("");
    const ok = await act("account.set_model", {
      account: name(),
      model,
      ...(modelId().trim() ? { id: modelId().trim() } : {}),
      ...(display().trim() ? { display_name: display().trim() } : {}),
      ...(Object.keys(patch).length ? { caps: patch } : {}),
      enabled: true,
    });
    if (ok) (setAdding(""), setModelId(""), setDisplay(""), setCaps({}), setContext(""), readAccounts());
  };
  const labels = createMemo(() => modelLabels(cat().models));
  const switches = createModelSwitches({
    lane: () => `account:${name()}`,
    command: (model, on) => ({ name: "account.set_model", args: { account: name(), model, enabled: on } }),
    rev: () => Number(props.account.rev ?? 0),
    named: (model) => labels().get(model) ?? model,
  });
  // On first, then by name, as the page opens; then each stays where it is, whatever is switched, and those a refresh
  // finds join at the end.
  const pinned = createPinned(name, () => cat().models, (m) => m.name, (a, b) => a.name.localeCompare(b.name));
  const enabled = createMemo(() => new Map(cat().models.map((m) => [m.name, m.enabled] as const)));
  const count = createMemo(() => switches.tally(enabled()));
  const { q, type, asked, found: listed } = createFind(pinned, (m) => `${m.name} ${m.id} ${labels().get(m.name) ?? ""}`);
  /** Whether any row ends with Remove: every other one then keeps its room, so the switches stand in one column. */
  const removes = createMemo(() => api() || cat().models.some(addedByHand));
  // What each can do is changed by hand on its row: where models are picked as a provider is added, or a member sets
  // PDFs, audio and video too.
  const edits = () => hasFeature("multimodal_input_controls") || (api() && picksModels());
  /** The model whose capabilities are open to change, under its row. */
  const [changing, setChanging] = createSignal("");
  // Closed for good where the hub stops offering them: offered again on the same page, it does not open by itself.
  createEffect(
    edits,
    (offered) => {
      if (!offered) setChanging("");
    },
  );
  const row = (m: () => CatalogEntry) => {
    const label = () => labels().get(m().name) ?? m().name;
    const on = () => switches.on(m().name, m().enabled);
    const refused = () => (on() || switches.why(m().name) ? "" : refusedWords(m()));
    // On a provider's own page every model is one it lists: only what is not is said.
    const from = () => (api() && sourceWords(m(), "", true) === listedWord() ? "" : sourceWords(m(), fromWords(props.sub), api()));
    // Open to change, what its switches say is not said twice.
    const tags = () => (open() ? [] : capsTags(m(), hasFeature("multimodal_input_controls")));
    const says = () => !!refused() || !!switches.why(m().name);
    const whyId = uid("mr");
    const editId = uid("me");
    const open = createMemo(() => edits() && changing() === m().name);
    // A row a model: its name over where it came from and what it can do (and why the provider refuses it, in the
    // fault colour), its switch and the button that removes it at the row's end.
    return (
      <li class="acx-m" data-model={m().name}>
        <LRow
          name={<span title={label() !== m().name ? (m().id !== m().name ? `${m().name} (${m().id})` : m().name) : m().id !== m().name ? m().id : undefined}>{label()}</span>}
          second={
            <>
              <Show when={from() || tags().length}>
                <span class={sourcesOn() ? "acx-mt acx-quiet" : "acx-mt"}>
                  <Show when={from()}>{(w) => <span class={addedByHand(m()) ? "tag acx-src own" : "tag acx-src"}>{w()}</span>}</Show>
                  <For each={tags()}>{(t) => <span class="tag">{t}</span>}</For>
                </span>
              </Show>
              <Show when={refused()}>
                <span class="acx-why fault" id={whyId}>
                  {refused()}
                </span>
              </Show>
              <SwitchSays of={switches} model={m().name} id={whyId} />
            </>
          }
          trail={
            <span class="u-set-acts acx-mx">
              <Show when={edits()}>
                <button type="button" id={`${editId}-b`} class="u-ib" data-tip={t("settings.auth.capabilities")} aria-label={t("settings.auth.capabilities2", { label: label() })} aria-expanded={open() ? "true" : "false"} aria-controls={open() ? editId : undefined} onClick={() => setChanging(open() ? "" : m().name)}>
                  <Ic i="i-edit" class="u-ic" />
                </button>
              </Show>
              <RowSwitch
                checked={on()}
                label={t("settings.auth.on", { label: label() })}
                describedBy={says() ? whyId : undefined}
                onCheckedChange={(v: boolean) => switches.press(m().name, v)}
              />
              <Show when={addedByHand(m()) || api()} fallback={<Show when={removes()}><span class="acx-nb" aria-hidden="true" /></Show>}>
                <button type="button" class="u-ib" data-tip={t("settingsInline.settings.remove3")} aria-label={t("settings.auth.remove", { label: label(), shown: shown() })} disabled={busy()} onClick={() => setRemoving({ model: m().name, label: label() })}>
                  <Ic i="i-x" class="u-ic" />
                </button>
              </Show>
            </span>
          }
        />
        <Show when={open()}>
          <div id={editId}>
            <CapsEditor account={name()} model={m()} label={label()} done={() => (setChanging(""), document.getElementById(`${editId}-b`)?.focus())} />
          </div>
        </Show>
      </li>
    );
  };
  return (
    <>
    <Show when={cat().models.length}>
      <span class="u-set-note">{t("settings.harnesses.modelsOn", { n: count(), n2: cat().models.length })}</span>
    </Show>
    <div class="acx-models" role="group" aria-labelledby={props.labelledBy}>
      <Show when={props.discovers}>
        <div class="acx-mh">
          <span class={(found()?.bad && ready()) || look.why() ? "q bad" : "q"} role="status" aria-live="polite" title={status() || undefined}>
            {status()}
          </span>
          <Btn class="acx-rf" disabled={look.busy() || !ready()} onClick={() => void look.act("account.discover_models", { account: name() }).then(() => readAccounts())}>
            {t("settings.auth.refreshModels")}
          </Btn>
        </div>
      </Show>
      <Show when={cat().models.length > 8}>
        <div class="u-set-bar">
          <label class="u-set-find">
            <span class="sr">{t("settings.harnesses.searchModels")}</span>
            <input class="u-input" type="search" autocorrect="off" spellcheck="false" value={q()} placeholder={t("settings.harnesses.searchModels")} onInput={(e) => type(e.currentTarget.value)} />
          </label>
        </div>
      </Show>
      <Show when={asked() && !listed().length}>
        <p class="u-set-none" role="status">{t("settings.harnesses.noModelCalled", { q: asked() })}</p>
      </Show>
      <ul class="u-list acx-rows acx-ml" data-models aria-labelledby={props.labelledBy}>
        <VirtualRows each={listed()} by={(m) => m.name} keepKey={changing()}>
          {(m) => row(m)}
        </VirtualRows>
        {/* An AI lab's sign-in takes no model by hand: its harness lists its own, and runs nothing else. OpenCode's takes
            one until the Add models sheet is there in its place. */}
        <Show when={!isAiLabSignIn(props.account) && !(sourcesOn() && isSignIn(props.account))}>
        <li class="acx-addrow">
          <form
            class="acx-addm"
            onSubmit={(e) => {
              e.preventDefault();
              void add();
            }}
          >
            <div class="acx-ar">
              <label class="acx-af">
                <span class="sr">{t("settings.auth.modelServes", { shown: shown() })}</span>
                <input class="u-input" type="text" placeholder={t("settings.auth.addModel")} autocorrect="off" spellcheck="false" value={adding()} onInput={(e) => (setAdding(e.currentTarget.value), setAddWhy(""))} />
              </label>
              <Btn type="submit" disabled={!adding().trim() || busy()}>
                {t("settingsInline.form.add")}
              </Btn>
            </div>
            <Show when={adding().trim()}>
              <details class="psx acx-more">
                <summary>
                  <Ic i="i-chev" class="ic s" />
                  {t("settings.auth.idCapabilities")}
                </summary>
                <div class="psxb">
                  <FormRow label={t("settings.auth.idProvider")} id={`${id}-i`}>
                    <TextIn id={`${id}-i`} value={modelId()} onInput={setModelId} placeholder={adding().trim()} code />
                  </FormRow>
                  <FormRow label={t("settings.auth.displayName")} id={`${id}-d`}>
                    <TextIn id={`${id}-d`} value={display()} onInput={setDisplay} placeholder={t("settings.places.optional")} />
                  </FormRow>
                  <CapsFields id={`${id}-c`} caps={caps()} context={context()} onCaps={setCaps} onContext={setContext} />
                </div>
              </details>
            </Show>
            <FieldWhy why={addWhy()} />
          </form>
        </li>
        </Show>
      </ul>
      <Show when={!removing()}>
        <Why why={why()} />
      </Show>
      <Confirm
        open={!!removing()}
        title={t("settings.settings.remove2", { label: removing()?.label ?? "" })}
        lead={t("settings.auth.goesEveryHarnessHas")}
        ok={t("settingsInline.settings.remove3")}
        strong
        busy={busy()}
        why={removing() ? why() : ""}
        onCancel={() => setRemoving(null)}
        onOk={() => removing() && removeModel(removing()!)}
      />
    </div>
    </>
  );
}

/** An API provider's label and harnesses (`api_provider.update`). */
function ApiEditSheet(props: { account: Row; done: () => void }): JSX.Element {
  const api = (props.account.api ?? {}) as Row;
  const name = str(props.account.name);
  // One an older hub called "Custom provider" has no label of its own yet.
  const [label, setLabel] = createSignal(providerLabel(props.account) === name && str(api.label) !== name ? "" : str(api.label));
  const saved = (api.harnesses as string[] | undefined) ?? [];
  const [harnesses, setHarnesses] = createSignal<string[]>([...saved]);
  const { why, busy, act } = useAct(() => t("settingsInline.settings.notSaved"), (r) => providerRefusal({ rejected: undefined, reason: r }).words);
  const id = uid("ax");
  const options = () => scopedHarnesses(props.account, [...new Set([...SCOPE_HARNESSES.filter((h) => speaks(h, api.wire)), ...saved])]).map((h) => ({ value: h, name: harnessName(h) }));
  const save = async () => {
    if (await act("api_provider.update", { name, label: label().trim(), harnesses: scopedHarnesses(props.account, harnesses()), verify: false })) (readAccounts(), props.done());
  };
  return (
    <Sheet label={t("settings.auth.change", { name })} ok={t("settingsInline.settings.save")} why={why()} busy={busy()} onSubmit={() => void save()} onCancel={props.done}>
      <FormRow label={t("settings.settings.label")} id={`${id}-l`}>
        <TextIn id={`${id}-l`} value={label()} onInput={setLabel} placeholder={providerLabel(props.account)} />
      </FormRow>
      <DefaultFor id={`${id}-h`} options={options()} value={harnesses()} onChange={setHarnesses} />
    </Sheet>
  );
}

/** A new key for an API provider (`api_provider.update { key }`): tried first, then kept in place of the old one. */
function RotateKeySheet(props: { account: Row; done: () => void }): JSX.Element {
  const name = str(props.account.name);
  const [key, setKey] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const id = uid("rk");
  const save = async () => {
    setBusy(true);
    setWhy("");
    try {
      const a = await send("api_provider.update", { name, key: key().trim(), verify: true }).answer;
      if (a.ok) return void (setKey(""), readAccounts(), props.done());
      const r = providerRefusal(a as { rejected?: { why?: unknown; field?: unknown; retry_later?: unknown }; reason?: unknown });
      // Checked with a model it has on, and named on its page: this sheet has no field for one.
      setWhy(r.field === "models" ? (r.words === wantsModel() ? t("settings.auth.addModelFirst") : t("settings.auth.checkedModelRefused")) : r.words);
    } catch {
      setWhy(t("settingsInline.settings.couldntReachHubTryAgain"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Sheet label={t("settings.auth.newKey", { name })} ok={t("settings.auth.saveKey")} why={why()} busy={busy()} can={!!key().trim()} onSubmit={() => void save()} onCancel={props.done}>
      <FormRow label={t("settings.sandboxes.apiKey")} id={`${id}-k`}>
        <TextIn id={`${id}-k`} type="password" value={key()} onInput={(v) => (setKey(v), setWhy(""))} placeholder={t("settings.auth.pasteNewKey")} code required />
      </FormRow>
    </Sheet>
  );
}

// ------------------------------------------------------------ what uses it

/** What the line of a sign-in the hub cannot use says: the hub's own cause when it is plain words. */
/** Where a press inside Models goes. While the area Models is on screen its own `go` takes it, else the window's
 *  detail as shipped. A detail key maps onto the area's path: a harness, `api:<name>` a provider, `pr:` pill-router,
 *  `pr:connect` connecting it. */
type ModelsAt = (path: string[], opts?: { replace?: boolean }) => void;
const [modelsGoOf, setModelsGoOf] = createSignal<ModelsAt | null>(null, { ownedWrite: true });
export const setModelsGo = (go: ModelsAt | null): void => void setModelsGoOf(() => go);
/** Whether the area Models is on screen: its pages draw the ledger's own sections where the window draws a sheet. */
export const inModelsArea = (): boolean => modelsGoOf() !== null;
export function modelsPathOf(key: string): string[] {
  if (key === "pr:connect") return ["provider", "add", "router"];
  if (key === "pr:") return ["provider", "router"];
  if (key.startsWith("api:")) return ["provider", key.slice(4)];
  return [key];
}
export function openModels(key: string, title: string): void {
  const modelsGo = modelsGoOf();
  if (modelsGo) modelsGo(modelsPathOf(key));
  else openDetail("Harnesses", key, title);
}
/** As `openModels`, but in place of the page on screen: a step that hands on by itself (Connect, once connected) is
 *  left out of the history, so Back from where it went goes where the step came from, never to a step that sends it
 *  on again. */
export function swapModels(key: string, title: string): void {
  const at = place().screen;
  if (modelsGoOf() && at.kind === "settings-page" && at.area === "models") replacePlace(settingsAt("models", ...modelsPathOf(key)));
  else openModels(key, title);
}
/** Back to the page Models. `replace`: in place of the page on screen, for a page that is gone (a provider removed), so
 *  Back from Models never lands on it to be sent on to Models again. */
export function closeModels(opts?: { replace?: boolean }): void {
  const modelsGo = modelsGoOf();
  if (modelsGo) modelsGo([], opts);
  else closeDetail();
}

export const SIGN_IN_AGAIN = () => t("settings.auth.signAgainSoHubCan");

/** How long Copy says Copied once a device code is on the clipboard. */
export const COPIED_MS = 1500;

/** The models an account serves, by name. */
const servedBy = (a: Row) => Object.keys((a.models as Record<string, string> | undefined) ?? {});

/** Whether a model setting (`{model, harness}`, or a bare name) names one of these models. */
const names = (setting: unknown, models: Set<string>) => {
  const m = typeof setting === "string" ? setting : str((setting as Row | null | undefined)?.model);
  return !!m && models.has(m);
};

/**
 * What uses an account, in plain words: the roles whose model (or a fallback) it serves, each with its project's
 * name when a project's own; the Assistant and Home threads when their model is one of its; Dictation when its
 * cleanup runs on one. Never an id.
 */
export function usedByWords(account: Row, of: { roles: Row[]; workspace: Row | undefined; dictation: Row | null | undefined; project: (id: string) => string }): string[] {
  const models = new Set(servedBy(account));
  if (!models.size) return [];
  const out: string[] = [];
  for (const r of of.roles) {
    const fallbacks = (r.fallbacks as Row[] | undefined) ?? [];
    if (!names(r.model, models) && !fallbacks.some((f) => names(f, models))) continue;
    const scope = (r.scope ?? {}) as Row;
    const role = str(r.name) || t("settings.auth.role");
    out.push(scope.kind === "project" && str(scope.project) ? t("settings.auth.in", { role, project: of.project(str(scope.project)) }) : role);
  }
  const ws = of.workspace;
  if (ws && names(ws.assistant_model ?? ws.default_model, models)) out.push(t("settings.auth.assistant"));
  if (ws && names(ws.default_model, models)) out.push(t("settings.auth.homeThreads"));
  const cleanup = (of.dictation?.cleanup ?? {}) as Row;
  if (cleanup.enabled && names(cleanup.model, models)) out.push(t("settings.auth.dictation"));
  return [...new Set(out)];
}

/** What uses an account, short: two names at most, then how many more (all of them in its title). */
export function usedShort(used: string[]): string {
  if (!used.length) return t("settings.auth.nothingYet");
  if (used.length <= 2) return andNames(used);
  return t("settings.auth.more", { used: used.slice(0, 2).join(nameComma()), n: used.length - 2 });
}

/** Which projects may use an account, in plain words, as its reach says (no mid-dots, no ids). */
export function projectsWords(row: Row, name: { project: (id: string) => string; compartment: (id: string) => string }): string {
  const reach = reachOf(row);
  const p = reach.projects;
  const parts: string[] = [];
  if (p.kind === "all") parts.push(reach.except?.length ? t("settings.auth.allProjectsBut", { except: reach.except.map(name.project).join(nameComma()) }) : t("settingsInline.projectPage.allProjects"));
  if (p.kind === "only") parts.push(p.projects.length ? p.projects.map(name.project).join(nameComma()) : t("settings.auth.noProject"));
  if (p.kind === "compartments") parts.push(p.compartments.map(name.compartment).join(nameComma()));
  if (p.kind === "none") parts.push(t("settings.auth.noProject"));
  if (reach.threads.kind === "none" && p.kind === "none") return t("settingsInline.auth.nothing");
  return parts.join(factComma());
}


// ------------------------------------------------------------ a harness's account

/** The subscription a provider's sign-in is made from, by the provider's id. */
export function subFor(provider: string): Sub | undefined {
  return subscriptions().find((x) => x.id === provider) ?? subOf({ provider });
}

/** Running threads on an account, by its name. */
function useRunningOn(): (account: string) => number {
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  return (account) => running().filter((t) => str((t.account as Row | undefined)?.name) === account).length;
}

/** Whether an account's models are discovered (Refresh models), by the hub's word or its provider's: `AccountPage`'s Models section reads it. */
export function accountDiscovers(account: Row): boolean {
  return modelSourceOf(str(account.name)) === "discovered" || subFor(providerOf(account))?.source === "discovered";
}

/**
 * A harness's one sign-in. With none, Sign in adds it under the provider's name and starts it, on the hub, so it needs
 * no node. With one, how it stands, the sign-in waiting on the member, and Sign in again or Sign out: signing in again
 * signs the same account in again, never a second one. Its models are never listed here: the harness's page has its own
 * Models section, and the account's page its own (`AccountPage`), so a page never shows two model lists.
 */
export function AccountPanel(props: {
  harness: string;
  label: string;
  accounts: Row[];
  /**
   * Its one account drawn as one button, never as a row of a list of one (the rebuilt setup guide): what it signs in
   * with, as a member knows it (`ChatGPT`). `beside`: the other way in, next to it.
   */
  direct?: string;
  beside?: JSX.Element;
  /** The account itself, by name: the panel acts on it alone, never on the harness's sign-in (an account's own page; review 2 of U5-B, R2-4). */
  account?: string;
  /** Drawn as one source of a harness on several (MultiSource.tsx): its row takes this name, what is said of it, and the switch. Off, it is that row alone. */
  source?: { name: string; id: string; on: boolean; notes: readonly string[]; end: JSX.Element };
  /** Opens the account's own page (its models, usage and resets): a harness's page passes it; the account's page and onboarding do not. */
  onManageAccount?: (accountName: string) => void;
}): JSX.Element {
  const idle = () => !!props.source && !props.source.on;
  const named = () => (props.account !== undefined ? (props.accounts.find((a) => str(a.name) === props.account) ?? null) : null);
  const provider = () => (props.account !== undefined ? (named() ? providerOf(named()!) : "") : (accountProviderOf(props.harness) ?? ""));
  const sub = () => subFor(provider());
  const account = () => (props.account !== undefined ? (named() ?? undefined) : signInOf(props.harness, props.accounts));
  const name = () => str(account()?.name);
  const signIns = useRows("sign_in", () => ({ kind: "sign_in" }));
  // The harnesses added: a sign-in two of them share says so when it is signed out (`signOutWords`).
  const harnessRows = useRows("harness", () => ({ kind: "harness" }));
  const outWords = () => signOutWords(props.label, provider(), banked(), harnessRows().filter((h) => h.state !== "available").map((h) => str(h.name)));
  const runningOn = useRunningOn();
  const [starting, setStarting] = createSignal({ busy: false, why: "" });
  const [tried, setTried] = createSignal(false);
  const [asking, setAsking] = createSignal(false);
  const add = useAct(() => t("settingsInline.harnesses.notSigned"), (r) => plainWords(r, ""));
  const { why, busy, act } = useAct(() => t("settings.auth.notSignedOut"), (r) => plainWords(r, ""));
  const onOff = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r, ""));
  const switchTo = (on: boolean) => {
    const a = account();
    if (!a) return;
    const { name: command, args } = onOffArgs(a, on);
    void onOff.act(command, args).then(() => readAccounts());
  };
  const waiting = () => signIns().find((x) => x.account === name() && (x.state === "waiting" || x.state === "checking"));
  // The latest sign-in that ended: an older failure is not what the account is now.
  const ended = () =>
    signIns()
      .filter((x) => x.account === name() && ["done", "failed", "lapsed"].includes(str(x.state)))
      .reduce<Row | undefined>((x, y) => (!x || Number(y.created_rev ?? 0) > Number(x.created_rev ?? 0) ? y : x), undefined);
  const link = () => links()[name()];
  const mode = () => modeOf(sub(), waiting(), link()?.code);
  // The sign-in added here, until its row comes back: pressed again before then, it is signed in, not added twice. Once
  // its row is in it is forgotten, so a row removed after (Remove, a first sign-in called off) is added again.
  let added = "";
  let hadRow = false;
  createEffect(account, (a) => {
    // In: forgotten. Gone again (Cancel, Remove, elsewhere): forgotten too, so the next Sign in adds it again.
    if (a || hadRow) added = "";
    hadRow = !!a;
  });
  // A press while one is on its way does nothing: checked as plain state, so two presses in one tick are one too.
  let pressing = false;
  const start = async () => {
    if (pressing || starting().busy) return;
    pressing = true;
    try {
      await startNow();
    } finally {
      pressing = false;
    }
  };
  const startNow = async () => {
    setTried(true);
    setStarting({ busy: true, why: "" });
    const s = sub();
    let target = "";
    // An account's own page signs that account in again, never the harness's first sign-in, nor a new one.
    const steps =
      props.account !== undefined
        ? [{ name: "account.sign_in", args: { account: props.account } }]
        : added && !account()
          ? [{ name: "account.sign_in", args: { account: added } }]
          : signInSteps(props.harness, props.accounts, { id: provider(), format: s?.format ?? "", address: s?.address ?? "" });
    for (const step of steps) {
      if (step.name !== "account.add") {
        target = str(step.args.account);
        continue;
      }
      if (await add.act(step.name, step.args)) added = str(step.args.name);
      // Added already, elsewhere or by a press whose answer was lost: signed in all the same.
      else if (add.rejected() !== "exists") return void setStarting({ busy: false, why: add.why() });
    }
    setStarting({ busy: false, why: await startSignIn(target, undefined, s?.id) });
  };
  const signOut = async () => {
    if (await act("account.remove", { account: name() })) {
      setAsking(false);
      void readAccounts();
    }
  };
  // A first sign-in that never finished: removed at once, nothing to ask (no sign-in, models or resets go with it).
  // Removed only while it is still at this revision: never one whose sign-in just finished at the provider or elsewhere.
  const rm = useAct(() => t("settings.auth.couldntRemoveSign"), (r) => plainWords(r, ""));
  const removeFirst = async () => {
    const a = account();
    if (!a) return;
    const was = name();
    setTried(false);
    added = "";
    if (await rm.act("account.remove", { account: was }, { kind: "account", row: a })) (forgetLink(was), void readAccounts());
  };
  // What signing out takes with it, said before it is done.
  const banked = () => {
    const a = account();
    return a ? resetsOf(a, now()).length : 0;
  };
  // How the last sign-in ended: shown after one started here, and otherwise only while it failed.
  const result = () => {
    if (waiting()) return undefined;
    const e = ended();
    // A sign-in the member called off is no result to say, whether or not this device started it.
    if (e && /called off/i.test(str(e.cause))) return undefined;
    if (link()) return e;
    return e && e.state !== "done" && (account()?.state === "sign_in" || tried()) ? e : undefined;
  };
  // Direct, one on its way keeps the focus (K21) until what it opens is there to take it; `start` passes over a second press.
  const held = () => (direct() && starting().busy ? "true" : undefined);
  const signInButton = (label: string, strong = false) => (
    <Btn kind={strong ? "pri" : undefined} class="acx-go" aria-label={labelled(label, props.label)} disabled={!direct() && starting().busy} aria-disabled={held()} onClick={() => void start()}>
      {label}
    </Btn>
  );
  /** Whether the panel under the row says how its sign-in stands: said there, never beside its name as well. */
  const panelSays = () => {
    if (mode() !== "browser_address") return false;
    const { phase, word } = accountCapture(name(), link()?.link);
    return phase !== "off" && phase !== "paste" && (phase !== "idle" || !!word);
  };
  const line = (): { line: string; bad?: boolean; act?: JSX.Element } => {
    const a = account();
    if (starting().why) return { line: starting().why, bad: true, act: signInButton(a ? t("settingsInline.settings.tryAgain") : t("settingsInline.harnesses.sign2"), !a) };
    if (!a) return { line: t("settingsInline.harnesses.notSigned"), act: signInButton(t("settingsInline.harnesses.sign2"), true) };
    // Leased from pill-router's grant broker: nothing to sign in to here.
    if (isLeased(a)) return { line: a.state === "off" ? t("settingsInline.advancedWords.off") : LEASED_WORDS() };
    const w = waiting();
    // Checking never traps it: a wedged or lapsed check can always be started over.
    if (w && w.state === "checking")
      return Number(w.lapses_at ?? 0) > 0 && Number(w.lapses_at) <= now() ? { line: t("settings.auth.signLapsed"), bad: true, act: signInButton(t("settingsInline.harnesses.sign2")) } : { line: t("settings.auth.signing"), act: signInButton(t("settingsInline.settings.tryAgain")) };
    // A device code is shown large under it: the row says what to do, never the code again.
    if (w && panelSays()) return { line: "" };
    if (w) return { line: mode() === "device" ? (link()?.code ? t("settings.auth.finishSigning2") : t("settings.auth.waitingCode")) : mode() === "paste" ? t("settings.auth.pasteToken") : t("settings.auth.finishSigning2") };
    const r = result();
    if (r?.state === "done") return { line: t("settingsInline.devices.signed") };
    if (r) return { line: r.state === "lapsed" ? t("settings.auth.signLapsed") : plainWords(r.cause, t("settings.auth.signFailed")), bad: true, act: signInButton(signedIn(a) ? t("settingsInline.settings.tryAgain") : t("settingsInline.harnesses.sign2")) };
    // Never signed in: not signed in, its cause where it has one, never "Sign in again".
    if (!signedIn(a) && !hadSignIn(a)) return { line: plainWords(a.cause, t("settingsInline.harnesses.notSigned")), bad: !!str(a.cause).trim(), act: signInButton(t("settingsInline.harnesses.sign2"), !str(a.cause).trim()) };
    if (!signedIn(a)) return { line: plainWords(a.cause, SIGN_IN_AGAIN()), bad: true, act: signInButton(t("settingsInline.harnesses.sign2")) };
    if (a.state === "limited") return { line: a.until ? t("settings.auth.limited", { until: until(Number(a.until), now()) }) : t("settings.auth.limited2") };
    if (a.state === "off") return { line: t("settingsInline.advancedWords.off") };
    return { line: t("settingsInline.devices.signed") };
  };
  // Drawn as one button: a leased account is not signed in to here, so it keeps its row and its switch.
  const direct = () => !!props.direct && !(account() && isLeased(account()!));
  // While the sign-in waits on the member its own panel says what to do.
  const open = () => account() && waiting()?.state === "waiting";
  // The button says that nothing is signed in; only what went wrong, or how it stands, is said over it.
  const said = () => {
    const l = line();
    if (open() || (!account() && !l.bad) || l.line === t("settingsInline.harnesses.notSigned")) return "";
    return l.line === t("settingsInline.devices.signed") && str(account()?.plan) ? `${l.line}${factComma()}${str(account()!.plan)}` : l.line;
  };
  // The one thing to press now, held as what it is, so its button stays the same one while a press is on its way.
  const next = createMemo((): "" | "sign_in" | "again" => {
    if (!direct() || open()) return "";
    const l = line();
    return !l.act ? "" : waiting()?.state === "checking" && !l.bad ? "again" : "sign_in";
  });
  const manage = (label: string) => (
    <Btn class="acx-manage" aria-label={t("settings.auth.manageAccount", { label })} onClick={() => props.onManageAccount?.(name())}>
      {t("settings.auth.manageAccount2")}
    </Btn>
  );
  // The sign-in is flat rows of the page it stands on (section 7.12, "A page is a ledger"): the provider over its plan,
  // how it stands at the row's end with the one thing to press now, the sign-in waiting on the member under it, then
  // Manage account, Sign in again and Sign out under them. Nothing is boxed.
  return (
    <div class={{ "acx-panel": true, "acx-acct": true, "acx-one": direct() }} role="group" aria-label={sub()?.name ?? props.label}>
      <Show when={direct()}>
        <p class={line().bad ? "acx-said fault" : "acx-said"} role="status">
          {said()}
        </p>
        <Show when={next() === "sign_in"}>
          <Btn kind="pri" class="acx-go" aria-disabled={held()} onClick={() => void start()}>
            {t("settings.auth.sign", { direct: props.direct! })}
          </Btn>
        </Show>
        <Show when={next() === "again"}>{signInButton(t("settingsInline.settings.tryAgain"))}</Show>
      </Show>
      <Show when={!direct()}>
        <ul class="u-list acx-rows">
          <Fact
            class="acx-state"
            name={props.source?.name ?? sub()?.name ?? props.label}
            second={
              props.source ? (
                <span class="ms-says" id={props.source.id}>
                  <Show when={line().line}>
                    <span class={line().bad && !idle() ? "acx-why fault" : "ms-tok"} role="status">
                      {line().line}
                    </span>
                  </Show>
                  <For each={[str(account()?.plan), ...props.source.notes].filter(Boolean)}>{(n) => <span class="ms-tok">{n}</span>}</For>
                </span>
              ) : (
                str(account()?.plan) || undefined
              )
            }
            trail={
              <span class="u-set-acts">
                <Show when={!props.source && line().line}>
                  <span class={line().bad ? "u-set-v fault" : "u-set-v"} role="status">
                    {line().line}
                  </span>
                </Show>
                {idle() ? undefined : line().act}
                {props.source?.end}
              </span>
            }
          />
          <Show when={account() && isLeased(account()!) ? account() : undefined}>
            {(a) => <Fact name={t("settings.places.on")} trail={<RowSwitch checked={a().state !== "off"} label={t("settings.auth.on", { label: props.label })} disabled={onOff.busy()} onCheckedChange={(on: boolean) => switchTo(on)} />} />}
          </Show>
        </ul>
      </Show>
      <Show when={!idle() && account() && waiting()?.state === "waiting" ? waiting() : undefined}>
        {(w) => <SignInPanel account={account()!} sub={sub()} row={w()} />}
      </Show>
      <Show when={idle() ? undefined : account()}>
        {(a) => (
          <>
            <Show when={isLeased(a())}>
              <Why why={onOff.why()} />
              {/* A leased account has nothing to sign in to here: Manage account is its one way to its own page. */}
              <Show when={props.onManageAccount}>
                <div class="u-set-foot acx-acts">{manage(props.label)}</div>
              </Show>
            </Show>
            <Show when={!asking()}>
              <Why why={why()} />
            </Show>
            {/* Sign out where there is a sign-in to leave (one that lapsed keeps it): never on a first sign-in still
                waiting or failed, where Cancel, Sign in or Try again is the way. */}
            <Show when={!isLeased(a()) && hadSignIn(a())}>
              <div class="u-set-foot acx-acts">
                {/* Its models, usage and resets are the account's own page: one tap there, never a second list here. */}
                <Show when={props.onManageAccount && !waiting() && signedIn(a())}>{manage(props.label)}</Show>
                <Show when={!waiting() && signedIn(a())}>
                  <Btn aria-label={t("settings.auth.signAgain", { label: props.label })} onClick={() => void start()}>
                    {t("settingsInline.deviceConnections.signAgain")}
                  </Btn>
                </Show>
                <Btn aria-label={outWords().name} onClick={() => setAsking(true)}>
                  {t("settingsInline.devices.signOut")}
                </Btn>
              </div>
            </Show>
            {/* A first sign-in that ended (failed, lapsed, called off) leaves nothing to sign out of: Remove takes the row. */}
            <Show when={!direct()}>
              <Show when={!isLeased(a()) && !hadSignIn(a()) && !waiting() && !starting().busy}>
                <div class="u-set-foot acx-acts">
                  <Btn aria-label={t("settings.auth.removeSign", { label: props.label })} disabled={rm.busy()} onClick={() => void removeFirst()}>
                    {t("settings.auth.removeSign2")}
                  </Btn>
                </div>
                <Why why={rm.why()} />
              </Show>
            </Show>
            <Confirm
              open={asking()}
              title={outWords().title}
              lead={outWords().lead}
              ok={t("settingsInline.devices.signOut")}
              strong
              busy={busy()}
              why={asking() ? why() : ""}
              onCancel={() => setAsking(false)}
              onOk={() => void signOut()}
            >
              <Show when={runningOn(name())}>
                <div class="stp-b hnpf">
                  <section class="stp-g">
                    <h2>
                      {t("settings.updates.runningThreads")}{" "}<span class="num">{runningOn(name())}</span>
                    </h2>
                  </section>
                </div>
              </Show>
            </Confirm>
          </>
        )}
      </Show>
      <Show when={direct() && !open()}>{props.beside}</Show>
    </div>
  );
}

// ------------------------------------------------------------ API providers

/** How an API provider stands, for its row and its page: off, or a failed connection test. */
export function providerLine(a: Row): { line: string; bad: boolean } {
  if (a.state === "off") return { line: t("settingsInline.advancedWords.off"), bad: false };
  const one = testedWords(((a.api ?? {}) as Row).tested as Parameters<typeof testedWords>[0], now());
  return one?.bad ? { line: one.words, bad: true } : { line: "", bad: false };
}

/**
 * An API provider's own page (`api:<name>` on Harnesses): its address, wire, the harnesses running on it, its
 * connection, models and upkeep, and removing it. `harnesses`: those running on it now, by their labels.
 */
export function ProviderPage(props: { name: string; accounts: Row[]; harnesses: string[] }): JSX.Element {
  const a = () => props.accounts.find((x) => str(x.name) === props.name) ?? ({ name: props.name } as Row);
  const name = props.name;
  const api = () => (a().api ?? {}) as Row;
  const roles = useRows("role", () => ({ kind: "role", order: [{ field: "name" }] }));
  const dictation = useRow("dictation", () => "dictation");
  const reachNames = useReachRows().name;
  const m = useModel();
  const runningOn = useRunningOn();
  const [panel, setPanel] = createSignal<"" | "edit" | "reach" | "rotate">("");
  const [asking, setAsking] = createSignal(false);
  /** Turning it off asks first (section 7.12, Models: "Turn off {provider}?"), with what runs on it. */
  const [turningOff, setTurningOff] = createSignal(false);
  const turnOff = () => void act("account.turn_off", { account: name }).then(() => setTurningOff(false));
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r, ""));
  const test = useAct(() => t("settingsInline.auth.notTested"), (r) => plainWords(r, ""));
  const used = createMemo(() => usedByWords(a(), { roles: roles(), workspace: m.workspace(), dictation: dictation(), project: reachNames.project }));
  const tested = () => testedWords(api().tested as Parameters<typeof testedWords>[0], now());
  const remove = async () => {
    if (await act("api_provider.remove", { name })) {
      setAsking(false);
      void readAccounts();
      closeModels({ replace: true });
    }
  };
  const label = () => (providerLabel(a()) !== name ? providerLabel(a()) : "");
  // What starts on it with nothing else set up (Edit's `Default for`), where that is not what runs on it now.
  const starts = () => [...new Set(((api().harnesses as string[] | undefined) ?? []).map((h) => harnessName(h)))].sort();
  const alike = () => starts().join("\u0001") === [...props.harnesses].sort().join("\u0001");
  const line = () => providerLine(a());
  const running = () => runningOn(name);
  const ids = { p: uid("pp"), m: uid("pm") };
  // A ledger like every page of Models (section 7.12, "A page is a ledger"): the provider's facts, its models, who may
  // use it, and Remove last, alone. A sheet open (Edit, Change key, Change projects) takes the page's place.
  return (
    <div class="u-set-col u-set-models acx">
      <Show
        when={panel() === ""}
        fallback={
          panel() === "reach" ? (
            <ReachSheet target={{ kind: "account", account: name }} row={a()} name={name} done={() => setPanel("")} />
          ) : panel() === "rotate" ? (
            <RotateKeySheet account={a()} done={() => setPanel("")} />
          ) : (
            <ApiEditSheet account={a()} done={() => setPanel("")} />
          )
        }
      >
        <Sec title={t("settingsInline.places.provider")} id={ids.p} class="u-set-sec acx-prov">
          <div class="u-set-head-act u-set-acts">
            <Btn aria-label={t("settings.auth.change", { name })} onClick={() => setPanel("edit")}>
              {t("settings.auth.edit")}
            </Btn>
            <Show when={!inModelsArea()}>
              <Btn aria-label={t("settings.auth.changeProjects", { name })} onClick={() => setPanel("reach")}>
                {t("settings.auth.changeProjects2")}
              </Btn>
            </Show>
            <Btn aria-label={t("settings.auth.newKey", { name })} onClick={() => setPanel("rotate")}>
              {t("settings.auth.changeKey")}
            </Btn>
          </div>
          <ul class="u-list acx-rows" aria-labelledby={ids.p}>
            {/* How it stands, said once: not while On says it is off, nor when Connection says the same failure. */}
            <Show when={line().line && a().state !== "off" && !(tested()?.bad && line().line === tested()?.words)}>
              <Fact name={t("settings.updates.state")} value={line().line} fault={line().bad} />
            </Show>
            <Show when={label()}>
              <Fact name={t("settings.settings.label")} value={label()} />
            </Show>
            <Fact name={t("settings.auth.baseUrl")} value={str(a().address)} code title={str(a().address)} />
            <Fact name={t("settings.auth.format")} value={WIRES.find((w) => w.value === api().wire)?.name ?? ""} />
            <Fact class="acx-wrap" name={t("settings.harnesses.harnesses2")} value={props.harnesses.length ? props.harnesses.join(nameComma()) : t("settingsInline.projectPage.none")} title={props.harnesses.join(nameComma()) || undefined} />
            <Show when={!alike()}>
              <Fact class="acx-wrap" name={t("settings.auth.defaultFor")} value={starts().join(nameComma()) || t("settingsInline.projectPage.none")} title={starts().join(nameComma()) || undefined} />
            </Show>
            <Fact
              class="acx-conn"
              name={t("settingsInline.devices.connection")}
              trail={
                <span class="u-set-acts">
                  <span class={tested()?.bad ? "u-set-v fault" : "u-set-v"} role="status" aria-live="polite">
                    {test.busy() ? t("settings.auth.testing") : (tested()?.words ?? t("settings.auth.notTestedYet"))}
                  </span>
                  <Btn disabled={test.busy()} onClick={() => void test.act("api_provider.test", { name }).then(() => readAccounts())}>
                    {t("settingsInline.auth.testConnection")}
                  </Btn>
                </span>
              }
            />
            <Fact class="acx-used" name={t("settingsInline.detailParts.used")} value={usedShort(used())} title={used().length > 2 ? used().join(nameComma()) : undefined} />
            <Show when={!inModelsArea()}>
              <Fact name={t("settingsInline.settings.projects")} value={projectsWords(a(), reachNames)} />
            </Show>
            <Fact
              name={t("settings.places.on")}
              trail={<RowSwitch checked={a().state !== "off"} label={t("settings.auth.on", { label: name })} onCheckedChange={(on: boolean) => (on ? void act("account.turn_on", { account: name }) : setTurningOff(true))} />}
            />
          </ul>
          <Why why={test.why()} />
          <Show when={!asking()}>
            <Why why={why()} />
          </Show>
        </Sec>
        <Sec title={t("settings.harnesses.models2")} id={ids.m} class="u-set-sec acx-models-sec">
          <ModelsPanel account={a()} sub={undefined} discovers labelledBy={ids.m} />
        </Sec>
        <Show when={inModelsArea()}>
          <ReachSection target={{ kind: "account", account: name }} row={a()} name={name} />
        </Show>
        <div class="u-set-danger acx-danger">
          <Btn kind="danger" disabled={busy()} onClick={() => setAsking(true)}>
            {t("settingsInline.form.remove", { name })}
          </Btn>
        </div>
      </Show>
      <Confirm
        open={turningOff()}
        title={t("settings.places.turnOff", { name })}
        lead={props.harnesses.length ? t("settings.auth.harnessesStopRunningUntilAgain") : t("settings.auth.nothingRunsUntilAgain")}
        ok={t("settings.places.turnOff2")}
        strong
        busy={busy()}
        why={turningOff() ? why() : ""}
        onCancel={() => setTurningOff(false)}
        onOk={turnOff}
      >
        <Show when={props.harnesses.length || running()}>
          <div class="stp-b hnpf">
            <Show when={props.harnesses.length}>
              <section class="stp-g">
                <h2>{t("settings.auth.harnesses")}</h2>
                <ul>
                  <For each={props.harnesses}>{(h) => <li>{h}</li>}</For>
                </ul>
              </section>
            </Show>
            <Show when={running()}>
              <section class="stp-g">
                <h2>
                  {t("settings.updates.runningThreads")}{" "}<span class="num">{running()}</span>
                </h2>
              </section>
            </Show>
          </div>
        </Show>
      </Confirm>
      <Confirm
        open={asking()}
        title={t("settingsInline.detailParts.remove", { name })}
        lead={props.harnesses.length ? t("settings.auth.harnessesStopRunningUntilChoose") : t("settings.auth.keyDeletedHub")}
        ok={t("settingsInline.settings.remove3")}
        strong
        busy={busy()}
        why={asking() ? why() : ""}
        onCancel={() => setAsking(false)}
        onOk={() => void remove()}
      >
        <Show when={props.harnesses.length || running()}>
          <div class="stp-b hnpf">
            <Show when={props.harnesses.length}>
              <section class="stp-g">
                <h2>{t("settings.auth.harnesses")}</h2>
                <ul>
                  <For each={props.harnesses}>{(h) => <li>{h}</li>}</For>
                </ul>
              </section>
            </Show>
            <Show when={running()}>
              <section class="stp-g">
                <h2>
                  {t("settings.updates.runningThreads")}{" "}<span class="num">{running()}</span>
                </h2>
              </section>
            </Show>
          </div>
        </Show>
      </Confirm>
    </div>
  );
}

/** Where a custom provider is and the format it speaks, a word each: its name says neither. Nothing for a preset. */
export function whereSays(a: Row): JSX.Element | undefined {
  const words = customWhere(a);
  return words.length ? (
    <span class="ms-says ms-where" title={str(a.address)}>
      <For each={words}>{(w) => <span class="ms-tok">{w}</span>}</For>
    </span>
  ) : undefined;
}

/**
 * The API provider a harness runs on: one of the hub's that can serve it (Claude Code's speak Anthropic, Codex's
 * OpenAI's Responses), picked with `harness.set_auth`. With none yet, the way to add one.
 */
export function ApiPicker(props: { harness: string; label: string; options: Row[]; current: string; onPick: (provider: string) => Promise<boolean>; onAdd: () => void }): JSX.Element {
  const [asked, setAsked] = createSignal<string | null>(null);
  const value = () => asked() ?? props.current;
  const listed = () => props.options.some((o) => str(o.name) === value());
  const chosen = () => props.options.find((o) => str(o.name) === value());
  const labels = createMemo(() => providerNames(props.options));
  const tested = () => testedWords((chosen()?.api as Row | undefined)?.tested as Parameters<typeof testedWords>[0], now());
  const pick = async (name: string) => {
    if (!name || name === props.current) return;
    setAsked(name);
    await props.onPick(name);
    setAsked(null);
  };
  // Flat rows of the page it stands on: the provider picked (a pill at the row's end) and how it answered last, then
  // the way to add another under them.
  return (
    <div class="acx-panel hx-api" role="group" aria-label={t("settings.auth.apiProvider", { label: props.label })}>
      <Show when={props.options.length} fallback={<p class="u-set-none">{t("settings.auth.noApiProviderYet")}</p>}>
        <ul class="u-list acx-rows">
          <Fact
            class="u-set-choice"
            name={t("settingsInline.places.provider")}
            second={chosen() ? whereSays(chosen()!) : undefined}
            trail={
              <Select
                class="hx-sel"
                aria-label={t("settings.auth.apiProvider", { label: props.label })}
                value={listed() ? value() : ""}
                placeholder={!listed() ? t("settings.auth.chooseProvider") : undefined}
                disabled={!!asked()}
                options={props.options.map((o) => ({ value: str(o.name), name: labels().get(str(o.name)) ?? str(o.name) }))}
                onChange={(v) => void pick(v)}
              />
            }
          />
          {/* Not while the provider is off: its last check is stale. Whoever draws the picker says how it stands above it:
              the harness's page in Settings (its off cue and Open provider settings) and the guide's Harnesses step
              (its own off cue), as pill-router's panel hides its Connection while off. */}
          <Show when={chosen()?.state !== "off" && chosen() && tested()}>{(one) => <Fact name={t("settingsInline.devices.connection")} value={one().words} fault={one().bad} />}</Show>
        </ul>
      </Show>
      <div class="u-set-foot">
        <Btn onClick={props.onAdd}>{t("settings.harnesses.addProvider")}</Btn>
      </div>
    </div>
  );
}
