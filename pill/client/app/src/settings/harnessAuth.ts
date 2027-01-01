// Each harness's one way in: its own official account (Claude Code, Codex,
// Antigravity, Muse Code, OpenCode), one API provider the hub holds, or the workspace's
// pill-router (chosen, never fallen back to). Pure, as the hub decides
// it (`routing.harnesses` on the workspace row first, then the harness's
// sign-in, then the first API provider that lists it), so the screens and
// the unit tests read the same answer. No page and no hub here.

import type { Row } from "@pill/sync";
import type { ApiWire } from "./authModel";
import { harnessName } from "../harnessNames";
import { plainWords } from "../shell/refusals";
import "../i18n/catalogs/en/fleet";
import { t } from "../i18n/t";
import { factComma, nameComma, sentences } from "./commas";

const str = (v: unknown) => (typeof v === "string" ? v : "");
/** `Claude Code`, `claude-code` and `claude_code` are one name. */
const squash = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

export type AuthMode = "account" | "api" | "pill_router";

/** Codex Security's id (the hub's `CODEX_SECURITY`): `codex-security`, `codex_security`, `Codex Security` all name it. */
export const CODEX_SECURITY = "codex-security";

/**
 * The harnesses that may run on the workspace's pill-router (the hub's `PILL_ROUTER_SHIPPED`): Muse Code and Codex
 * Security over OpenAI's Responses API. Codex Security is held there to OpenAI's own models alone
 * (`speaksWith`, `pillRouterRunsIn`, `pillRouterModelBlockedForCodexSecurity`).
 */
export const PILL_ROUTER_HARNESSES: readonly string[] = ["claude-code", "codex", "opencode", "pi", "antigravity", "muse", CODEX_SECURITY];
/** Harnesses pill-router can serve nothing (the hub's `PILL_ROUTER_UNREACHABLE`): their settings never point at the gateway. None shipped now. */
export const PILL_ROUTER_UNREACHABLE: readonly string[] = [];
/** Harnesses that run on API providers alone (the hub's `API_ONLY_HARNESSES`): no sign-in of their own to go back to. Pi. */
const API_ONLY_HARNESSES: readonly string[] = ["pi"];

/** Where pill-router answers on this machine unless told otherwise (the hub's `pill_router::DEFAULT_URL`). */
export const PILL_ROUTER_DEFAULT_URL = "http://127.0.0.1:8317";

/**
 * The harnesses an official account signs in, each with the provider it signs in to. Codex Security signs in with
 * Codex's ChatGPT account (after Codex, so an OpenAI sign-in's own harness stays Codex: `harnessOfAccount`).
 */
export const ACCOUNT_HARNESSES: Readonly<Record<string, string>> = { "claude-code": "claude", codex: "codex", [CODEX_SECURITY]: "codex", antigravity: "google-antigravity", muse: "muse", opencode: "opencode" };
/**
 * Harnesses the screens offer a sign-in on each node for: none. Every account harness (Claude Code, Codex, Antigravity,
 * Muse Code, OpenCode) signs in once, at the hub, and its nodes run on the hub's grant. The hub may still honour a
 * sign-in a node kept from before (its own `SIGNS_IN_ON_NODES`), but nothing here asks for one.
 */
export const SIGNS_IN_ON_NODES: readonly string[] = [];
/** Whether a harness may be signed in on each node (`SIGNS_IN_ON_NODES`). */
export const signsInOnNodes = (harness: string) => SIGNS_IN_ON_NODES.includes(harnessId(harness));
/** Those that may also run on an API provider instead: the toggle between the two is theirs alone. */
export const TOGGLE_HARNESSES: readonly string[] = ["claude-code", "codex", CODEX_SECURITY, "antigravity", "muse", "opencode"];
/** The other names a sign-in account's provider may go by on an older row. */
const PROVIDER_NAMES: Readonly<Record<string, readonly string[]>> = {
  claude: ["claude", "anthropic"],
  codex: ["codex", "openai", "chatgpt"],
  "google-antigravity": ["google-antigravity", "antigravity"],
  muse: ["muse", "muse-code", "meta"],
  opencode: ["opencode", "opencode-go", "opencode-zen"],
};
/** The wires an API provider may speak to serve a harness, as the hub has them; a harness not named takes Anthropic or OpenAI's. */
export const WIRES_FOR: Readonly<Record<string, readonly ApiWire[]>> = { "claude-code": ["anthropic"], codex: ["openai_compatible"], [CODEX_SECURITY]: ["openai_compatible"], antigravity: ["openai_compatible", "gemini"], muse: ["openai_compatible"], opencode: ["anthropic", "openai_compatible"] };
const OTHER_WIRES: readonly ApiWire[] = ["anthropic", "openai_compatible"];
/** Whether a harness can run on an API provider of `wire`. */
export const speaks = (harness: string, wire: unknown) => (WIRES_FOR[harnessId(harness)] ?? OTHER_WIRES).includes(wire as ApiWire);
const HARNESS_NAMES: Readonly<Record<string, string>> = {
  claudecode: "claude-code",
  claude: "claude-code",
  codex: "codex",
  codexcli: "codex",
  chatgpt: "codex",
  codexsecurity: CODEX_SECURITY,
  antigravity: "antigravity",
  agy: "antigravity",
  googleantigravity: "antigravity",
  muse: "muse",
  musecode: "muse",
  opencode: "opencode",
};

/** A harness's id as the hub has it: `Claude`, `Claude Code` and `claude@2.1` are `claude-code`, `ChatGPT` is `codex`; any other trimmed, in lowercase. */
export function harnessId(name: string): string {
  const bare = name.trim().split("@")[0] ?? "";
  return HARNESS_NAMES[squash(bare)] ?? bare.trim().toLowerCase();
}

/** Whether a harness, as written anywhere, is Codex Security (the hub's `is_codex_security`). */
export const isCodexSecurity = (harness: string) => harnessId(harness) === CODEX_SECURITY;

/**
 * Whether an account may be Antigravity's, Google's or Gemini's, read as the hub's
 * `account_blocked_for_codex_security` reads it: by its provider, its name, the wire or format it speaks, where it is
 * reached, or being leased from pill-router's grant broker. Codex Security is never put on one, whatever models it
 * lists.
 */
export function isAntigravityAccount(a: Row): boolean {
  const provider = squash(str(a.provider));
  const api = (a.api as Row | undefined) ?? {};
  const address = `${str(a.address)} ${str(api.base_url)}`.toLowerCase();
  return (
    ["googleantigravity", "google", "gemini"].includes(provider) ||
    provider.includes("antigravity") ||
    provider.includes("gemini") ||
    str(a.name).toLowerCase().includes("antigravity") ||
    str(a.format).trim().toLowerCase() === "gemini" ||
    str(api.wire) === "gemini" ||
    address.includes("googleapis.com") ||
    address.includes("generativelanguage") ||
    a.leased === true
  );
}

/**
 * A provider's harnesses without Codex Security where the provider is Antigravity's or Google's (`isAntigravityAccount`):
 * what the add and edit sheets offer and send, so such a provider is never scoped to it, nor keeps it.
 */
export function scopedHarnesses(account: Row, harnesses: readonly string[]): string[] {
  return isAntigravityAccount(account) ? harnesses.filter((h) => !isCodexSecurity(h)) : [...harnesses];
}

/**
 * Whether a harness can run a hub system job (Memory, Naming, Dictation cleanup) bare, with no tool of any kind (the
 * hub's `runs_bare`). Codex Security, Muse Code and one a member added never are.
 */
export const runsBare = (harness: string) => ["claude-code", "codex", "opencode", "pi", "antigravity"].includes(harnessId(harness));

/** The provider a harness's account signs in to, or null for a harness that runs on API providers alone. */
export function accountProviderOf(harness: string): string | null {
  return ACCOUNT_HARNESSES[harnessId(harness)] ?? null;
}

export const accountCapable = (harness: string) => accountProviderOf(harness) !== null;
/** Whether a harness never reaches the gateway (the hub's `gateway_unreachable`): no API provider or pill-router serves it, and it runs on its own sign-in alone. */
export const gatewayUnreachable = (harness: string) => PILL_ROUTER_UNREACHABLE.includes(harnessId(harness));
/** Whether a harness runs on API providers alone (Pi). */
export const apiOnly = (harness: string) => API_ONLY_HARNESSES.includes(harnessId(harness));
/**
 * Whether a harness a member added never reaches the gateway by its own settings (the hub's `api_unreachable_here`):
 * not one pill ships, with settings that name neither the gateway's `{address}` nor the thread's `{token}`. The hub
 * puts it on no API provider, so it runs on its own sign-in alone. One with no settings is taken at its word.
 */
export function settingsUnreachable(harness: string, settings: unknown): boolean {
  if (accountCapable(harness) || apiOnly(harness) || gatewayUnreachable(harness) || PILL_ROUTER_HARNESSES.includes(harnessId(harness))) return false;
  if (!settings || typeof settings !== "object") return false;
  const values = Object.values(settings as Record<string, unknown>);
  return values.length > 0 && !values.some((v) => typeof v === "string" && (v.includes("{address}") || v.includes("{token}")));
}
/** Whether a harness runs on its own sign-in alone: one a member added whose settings never reach the gateway. */
export const ownSignInOnly = (harness: string, settings?: unknown) => gatewayUnreachable(harness) || settingsUnreachable(harness, settings);
export const hasToggle = (harness: string) => TOGGLE_HARNESSES.includes(harnessId(harness));
/**
 * What a harness's Account side shows: the hub's account panel, unless it signs in on each node and the hub offers no
 * sign-in of it; and, for one that signs in on each node, every node's own sign-in below it while `nodePanel` says so.
 * No harness signs in on each node now (`SIGNS_IN_ON_NODES` is empty), so every one shows the hub's panel alone.
 */
export function accountViews(harness: string, hubAccount: boolean, nodePanel: boolean): { account: boolean; nodes: boolean } {
  const onNodes = signsInOnNodes(harness);
  return { account: !onNodes || hubAccount, nodes: onNodes && nodePanel };
}
/** Whether a harness's page offers pill-router as its way in. */
export const pillRouterCapable = (harness: string) => PILL_ROUTER_HARNESSES.includes(harnessId(harness));

/**
 * How the workspace's pill-router stands, from its row (`workspace.pill_router`): not connected, switched off, wanting
 * a key (it refused the one it was given, or none), not answering, not looked at yet, or answering.
 */
export type PillRouterState = "none" | "off" | "key" | "down" | "checking" | "ok";
export function pillRouterState(pr: Row | null | undefined): PillRouterState {
  if (!pr) return "none";
  if (pr.enabled === false) return "off";
  const status = pr.status as Row | null | undefined;
  if (!status) return "checking";
  if (status.ok === true) return "ok";
  return status.data_plane_protected === true ? "key" : "down";
}

/** Every model pill-router's last sync found, on or off, sorted by canonical id. */
export function pillRouterModels(pr: Row | null | undefined): Row[] {
  const all = (pr?.models ?? {}) as Record<string, Row>;
  return Object.entries(all)
    .map(([id, m]) => ({ ...m, id: str(m.id) || id }))
    .sort((x, y) => (str(x.id) < str(y.id) ? -1 : str(x.id) > str(y.id) ? 1 : 0));
}

/** What pill-router's row in Harnesses says on its right: Off, its models (or Connected), Key needed, Unreachable or Checking. */
export function pillRouterMeta(pr: Row | null | undefined): { words: string; bad: boolean } {
  const state = pillRouterState(pr);
  if (state === "off") return { words: t("fleet.placesWords.off"), bad: false };
  if (state === "key") return { words: t("fleet.harnessAuth.keyNeeded"), bad: true };
  if (state === "down") return { words: t("fleet.harnessAuth.unreachable"), bad: true };
  if (state === "checking" || state === "none") return { words: t("fleet.authModel.checking"), bad: false };
  const n = pillRouterModels(pr).filter((m) => m.enabled !== false).length;
  return { words: n === 1 ? t("fleet.authModel.n1Model") : n > 0 ? t("fleet.harnessAuth.models", { n }) : t("fleet.harnessAuth.connected"), bad: false };
}

/** How a model is served, as a person reads it: each wire pill-router serves it in. */
const WIRE_WORDS: Readonly<Record<string, string>> = { anthropic: "Anthropic", openai_responses: "Responses", openai_chat: "Chat", antigravity_grant: "Antigravity" };
export function wireTags(m: Row): string[] {
  return ((m.wires as unknown[] | undefined) ?? []).map((w) => WIRE_WORDS[str(w)] ?? "").filter(Boolean);
}

const INPUT_WORDS = (): ReadonlyArray<readonly [string, string]> => [["image", t("fleet.authModel.vision")], ["pdf", "PDF"], ["audio", t("fleet.authModel.audio")], ["video", t("fleet.authModel.video")]];
/**
 * What a model pill-router routes takes beside text, as a person reads it: only what `input.modalities` lists (deny by
 * default), never what a tier merely advertises.
 */
export function inputModalityTags(m: Row): string[] {
  const list = (m.input as Row | null | undefined)?.modalities;
  return Array.isArray(list) ? INPUT_WORDS().filter(([token]) => list.includes(token)).map(([, word]) => word) : [];
}

/** What pill-router said of itself, in a few words: its models, Antigravity broker, Key protected or Open. */
export function pillRouterTraits(status: Row | null | undefined, models: number): string[] {
  const out = [models === 1 ? t("fleet.authModel.n1Model") : t("fleet.harnessAuth.models2", { models })];
  if (status?.antigravity_broker === true) out.push(LEASED_PROVIDER_LABEL());
  if (status?.data_plane_protected === true) out.push(t("fleet.harnessAuth.keyProtected"));
  else if (status?.data_plane_protected === false) out.push(t("fleet.harnessAuth.open"));
  return out;
}

/** What a look at a pill-router before connecting it found (`pill_router.probe`), in a line: what answered, or why not. */
export function probeWords(found: { status?: Row | null; models?: unknown[] | null } | null | undefined): { words: string; bad: boolean } {
  const status = found?.status ?? null;
  if (!status) return { words: t("fleet.harnessAuth.noAnswer"), bad: true };
  if (status.ok !== true) return { words: routerRefusal(status.cause, t("fleet.harnessAuth.didntAnswerPillRouter")), bad: true };
  const version = str(status.version);
  return { words: [t("fleet.harnessAuth.reachable", { v: version ? t("fleet.harnessAuth.version", { version }) : "" }), ...pillRouterTraits(status, (found?.models ?? []).length)].join(factComma()), bad: false };
}

/** The longest address pill-router is given (the hub's `PILL_ROUTER_URL_MOST`). */
export const PILL_ROUTER_URL_MOST = 2048;

/** What plain `http://` is for, said when an address is refused for it. */
export const ROUTER_NEAR_WORDS = () => t("fleet.harnessAuth.useHttpsHttpOnlyMachine");

/** An IPv4 address's four parts, as Rust's `Ipv4Addr` reads one (no leading zeros), or null for any other text. */
function ipv4(host: string): number[] | null {
  const parts = host.split(".");
  if (parts.length !== 4 || !parts.every((p) => /^(0|[1-9]\d{0,2})$/.test(p))) return null;
  const n = parts.map(Number);
  return n.every((x) => x <= 255) ? n : null;
}

/** An IPv6 address's first group and whether it is `::1`, by the platform's own parser; null for one that isn't. */
function ipv6(host: string): { first: number; loopback: boolean } | null {
  try {
    const shown = new URL(`http://[${host}]/`).hostname.replace(/^\[|\]$/g, "");
    const head = shown.startsWith("::") ? "0" : (shown.split(":")[0] ?? "0");
    return { first: parseInt(head || "0", 16), loopback: shown === "::1" };
  } catch {
    return null;
  }
}

/**
 * A host plain `http://` may go to (the hub's `near_host`): this machine (loopback, `localhost`, `*.localhost`), a
 * private network (10/8, 172.16/12, 192.168/16, IPv6 fc00::/7) or the tailnet (100.64/10, `*.ts.net`, `*.tail`).
 */
export function nearHost(host: string): boolean {
  const h = host.replace(/^\[/, "").replace(/\]$/, "").toLowerCase();
  if (h === "localhost" || h.endsWith(".localhost") || h.endsWith(".ts.net") || h.endsWith(".tail")) return true;
  const v4 = ipv4(h);
  if (v4) {
    const [a, b] = v4 as [number, number];
    return a === 127 || a === 10 || (a === 172 && b >= 16 && b < 32) || (a === 192 && b === 168) || (a === 100 && b >= 64 && b < 128);
  }
  const v6 = h.includes(":") ? ipv6(h) : null;
  return !!v6 && (v6.loopback || (v6.first & 0xfe00) === 0xfc00);
}

/**
 * What is wrong with a pill-router address, in plain words, as the hub's `check_pill_router_url` would refuse it; ""
 * for one it takes. `https://` to any host; plain `http://` only to a near host (`nearHost`). Never a user name or
 * password, a query or fragment, a space, an empty host or part of one, a port that isn't one, another scheme, or more
 * than 2048 characters.
 */
export function routerUrlProblem(given: string): string {
  const url = given.trim();
  if (!url) return t("fleet.harnessAuth.givePillRoutersAddress");
  const beforeQuery = url.split(/[?#]/)[0] ?? "";
  if (beforeQuery.includes("@")) return ROUTER_WORDS.userinfo;
  if (new TextEncoder().encode(url).length > PILL_ROUTER_URL_MOST) return ROUTER_WORDS.long;
  if (/[\s\p{Cc}]/u.test(url)) return ROUTER_WORDS.space;
  const at = url.indexOf("://");
  if (at < 0) return ROUTER_WORDS.scheme;
  const scheme = url.slice(0, at).toLowerCase();
  const rest = url.slice(at + 3);
  if (scheme !== "https" && scheme !== "http") return ROUTER_WORDS.scheme;
  if (rest.includes("?") || rest.includes("#")) return ROUTER_WORDS.query;
  const authority = rest.split("/")[0] ?? "";
  if (!authority) return ROUTER_WORDS.host;
  let host: string;
  let port: string | null = null;
  if (authority.startsWith("[")) {
    const close = authority.indexOf("]");
    if (close < 0) return ROUTER_WORDS.host;
    host = authority.slice(1, close);
    if (!host.includes(":") || !ipv6(host)) return ROUTER_WORDS.host;
    const after = authority.slice(close + 1);
    if (after) {
      if (!after.startsWith(":")) return ROUTER_WORDS.port;
      port = after.slice(1);
    }
  } else {
    const colon = authority.indexOf(":");
    host = colon < 0 ? authority : authority.slice(0, colon);
    port = colon < 0 ? null : authority.slice(colon + 1);
    if (!host || !/^[A-Za-z0-9._-]+$/.test(host)) return ROUTER_WORDS.host;
    if (host.split(".").some((label) => !label || /^-+$/.test(label))) return ROUTER_WORDS.host;
  }
  if (port !== null && (!/^\d+$/.test(port) || Number(port) < 1 || Number(port) > 65535)) return ROUTER_WORDS.port;
  if (scheme === "http" && !nearHost(host)) return ROUTER_NEAR_WORDS();
  return "";
}

/** Why an address is refused, in plain words, by what the hub says of it (`check_pill_router_url`). */
const ROUTER_WORDS = {
  get userinfo() { return t("fleet.harnessAuth.leaveUserNamePasswordOut"); },
  get long() { return t("fleet.harnessAuth.addressTooLong"); },
  get space() { return t("fleet.harnessAuth.takeSpacesOutAddress"); },
  get scheme() { return t("fleet.harnessAuth.startAddressHttpsHttp"); },
  get query() { return t("fleet.harnessAuth.leaveOutAnythingAfterAddress"); },
  get host() { return t("fleet.harnessAuth.giveHostNameSuchRouter"); },
  get port() { return t("fleet.harnessAuth.usePort165535"); },
} as const;

/** The hub's words about pill-router (a refused address, a probe's cause, a refused change), each said plainly. */
const ROUTER_REFUSALS = (): ReadonlyArray<readonly [RegExp, string]> => [
  [/user name or password/i, ROUTER_WORDS.userinfo],
  [/plain http:\/\//i, ROUTER_NEAR_WORDS()],
  [/longer than \d+ characters/i, ROUTER_WORDS.long],
  [/space or a control character/i, ROUTER_WORDS.space],
  [/begins with https:\/\//i, ROUTER_WORDS.scheme],
  [/no query or fragment/i, ROUTER_WORDS.query],
  [/its port is not a port/i, ROUTER_WORDS.port],
  [/names no host|host is not|host has an empty part/i, ROUTER_WORDS.host],
  [/is not an address pill-router can be reached at/i, ROUTER_NEAR_WORDS()],
  [/give pill-router's address/i, t("fleet.harnessAuth.givePillRoutersAddress")],
  [/re-enter pill-router's API key/i, t("fleet.harnessAuth.pasteKeyAgainClearMove")],
  [/rejected the API key/i, t("fleet.harnessAuth.pillRouterTurnedKeyDown")],
  [/requires an API key/i, t("fleet.harnessAuth.pillRouterNeedsApiKey")],
  // A TLS handshake that failed, by its class: what is wrong with the certificate, and what to do. Only an untrusted
  // one is fixed by trusting its CA, and the hub reads the system's certificates once, as it starts.
  [/UnknownIssuer|certificate was not trusted/i, t("fleet.harnessAuth.pillRoutersCertificateIsntTrusted")],
  [/NotValidForName|does not match this address/i, t("fleet.harnessAuth.pillRoutersCertificateIsntAddress")],
  [/CaUsedAsEndEntity|is a CA certificate/i, t("fleet.harnessAuth.pillRouterShowsCaCertificate")],
  [/certificate is expired or not yet valid/i, t("fleet.harnessAuth.pillRoutersCertificateHasExpired")],
  [/did not speak TLS/i, t("fleet.harnessAuth.nothingSpeaksTlsHttpsAddress")],
  [/TLS handshake failed/i, t("fleet.harnessAuth.pillRoutersTlsHandshakeFailed")],
  [/could not be reached at its address/i, t("fleet.harnessAuth.nothingAnsweredAddress")],
  // A lease's own (`grant_broker`): `pill-router [at <url>] cannot be reached: …` (the hub leaves the address off a
  // thread's screen), `… did not answer within 30 s`.
  [/pill-router(?: at \S+)? cannot be reached/i, t("fleet.harnessAuth.nothingAnsweredPillRoutersAddress")],
  [/did not answer (?:in time|within)/i, t("fleet.harnessAuth.pillRouterDidntAnswerTime")],
  [/with a redirect/i, t("fleet.harnessAuth.pillRouterSentRedirectGive")],
  [/names another service|is not pill-router/i, t("fleet.harnessAuth.somethingOtherThanPillRouter")],
  [/cannot go in a header/i, t("fleet.harnessAuth.keyHasCharactersKeyCant")],
  [/JSON the hub cannot read|answer could not be read|answer is larger than|answered \d+ at/i, t("fleet.harnessAuth.pillRouterAnsweredWayHub")],
  // A lease asked for while pill-router moved (`grants::stale_lease`): any of the three, never said as only one of them.
  [/changed, switched off or disconnected/i, t("fleet.harnessAuth.pillRouterWasChangedSwitched")],
  [/is not connected/i, t("fleet.harnessAuth.pillRouterIsntConnected")],
  [/pill-router is switched off/i, t("fleet.harnessAuth.pillRouterOff")],
];

/**
 * The hub's words about pill-router as the member reads them: an address it refused, why a look failed, a change it
 * turned down. One it doesn't know is said as `plainWords` says any refusal, never with paths, codes or JSON.
 */
export function routerRefusal(reason: unknown, fallback: string): string {
  const raw = (typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "").trim();
  return routerWords(raw) || plainWords(raw, fallback);
}

/** The words for the hub's words about pill-router that `routerRefusal` knows, or "" for any it doesn't. */
export function routerWords(reason: string): string {
  for (const [re, words] of ROUTER_REFUSALS()) if (re.test(reason)) return words;
  return "";
}

/** What the Change connection sheet holds: the address in its field, a key pasted, and whether Clear key is on. */
export interface RouterChange {
  url: string;
  key: string;
  clear: boolean;
}

/** Whether the address in the field is another than pill-router's, as the hub compares them (trimmed, no `/` at its end). */
export function routerMoved(pr: Row, url: string): boolean {
  const plain = (u: string) => u.trim().replace(/\/+$/, "");
  return !!url.trim() && plain(url) !== plain(str(pr.url));
}

/** Moved with a key kept and neither a new key nor Clear key: the hub refuses it, as its key goes only where it was given. */
export function changeRouterNeedsKey(pr: Row, c: RouterChange): boolean {
  return routerMoved(pr, c.url) && pr.has_key === true && !c.key.trim() && !c.clear;
}

/**
 * What Save sends (`pill_router.update`): the address where it moved, a key pasted, or `clear_key` where Clear key is on
 * with no key pasted and one kept. Null for nothing changed, or a move the hub would refuse (`changeRouterNeedsKey`).
 */
export function changeRouterArgs(pr: Row, c: RouterChange): Record<string, unknown> | null {
  const key = c.key.trim();
  const moved = routerMoved(pr, c.url);
  const clear = c.clear && !key && pr.has_key === true;
  if ((!moved && !key && !clear) || changeRouterNeedsKey(pr, c)) return null;
  return { ...(moved ? { url: c.url.trim() } : {}), ...(key ? { key } : {}), ...(clear ? { clear_key: true } : {}) };
}

/** A sign-in account's provider by its own id (`anthropic` on an older row is `claude`), else as it is named. */
export function providerOf(account: Row): string {
  const p = squash(str(account.provider));
  for (const [id, names] of Object.entries(PROVIDER_NAMES)) if (names.some((n) => squash(n) === p)) return id;
  return str(account.provider);
}

/** Whether an account is named only as its provider (`opencode`, `muse`, `codex-2`, as `signInName` adds one). */
export function namedAsProvider(name: string): boolean {
  const bare = squash(name.replace(/-\d+$/, ""));
  return !!bare && Object.values(PROVIDER_NAMES).some((names) => names.some((n) => squash(n) === bare));
}

/**
 * Whether the hub's link for a sign-in leaves the member where they are rather than opening the account's own page:
 * in onboarding, on that account's page already, or on the page of the harness it signs in (its sign-in by name, or
 * one named for the harness's provider: the link may come before the account's row does). `at` is the Settings path.
 */
export function signInLinkStays(screen: string, at: readonly string[], account: string, accounts: readonly Row[]): boolean {
  if (screen === "onboarding") return true;
  if (at[0] !== "models") return false;
  if (at[1] === "provider") return at[2] === account;
  if (at.length !== 2 || !at[1]) return false;
  const harness = at[1];
  const provider = accountProviderOf(harness);
  if (!provider) return false;
  if (str(signInOf(harness, accounts)?.name) === account) return true;
  const row = accounts.find((a) => str(a.name) === account);
  if (row) return isSignIn(row) && providerOf(row) === provider;
  // No row yet: one named for the harness's provider, as Sign in adds it.
  const bare = squash(account.replace(/-\d+$/, ""));
  return (PROVIDER_NAMES[provider] ?? [provider]).some((n) => squash(n) === bare);
}

/** The harness a sign-in account serves, or null for one no harness here signs in with. */
export function harnessOfAccount(account: Row): string | null {
  const p = providerOf(account);
  return Object.entries(ACCOUNT_HARNESSES).find(([, provider]) => provider === p)?.[0] ?? null;
}

/**
 * The harness an account's own page speaks for: the one its sign-in serves (`harnessOfAccount`), unless the workspace has
 * not added that one while it has added another harness sharing the sign-in (OpenAI's, which Codex Security shares
 * with Codex): then that one, so the page never shows Codex as if it were added. `added`: the harnesses added.
 */
export function accountPageHarness(account: Row, added: readonly string[]): string | null {
  const own = harnessOfAccount(account);
  if (!own) return null;
  const ids = added.map(harnessId);
  if (ids.includes(own)) return own;
  return harnessesSharing(ACCOUNT_HARNESSES[own] ?? "").find((h) => h !== own && ids.includes(h)) ?? own;
}

export const isSignIn = (a: Row) => a.kind === "sign_in";
export const isApiProvider = (a: Row) => a.kind === "key" && !!a.api && typeof a.api === "object";
const byName = (x: Row, y: Row) => (str(x.name) < str(y.name) ? -1 : str(x.name) > str(y.name) ? 1 : 0);
const rev = (a: Row) => (typeof a.created_rev === "number" ? a.created_rev : Number.MAX_SAFE_INTEGER);
/** A sign-in kept on one machine (`serves: own_turns`, retired) is not the hub's to use. */
const ownTurns = (a: Row) => (a.serves as Row | undefined)?.kind === "own_turns";

/** A sign-in leased turn by turn from pill-router's grant broker: the hub holds no sign-in of it, and makes and removes it itself. */
export const isLeased = (a: Row | null | undefined) => !!a && a.leased === true;

/** A harness's one sign-in account: one leased from the grant broker first, as the hub runs on that; else the first made whose provider is the harness's. */
export function signInOf(harness: string, accounts: readonly Row[]): Row | undefined {
  const provider = accountProviderOf(harness);
  if (!provider) return undefined;
  const leasedFirst = (x: Row, y: Row) => Number(isLeased(y)) - Number(isLeased(x));
  return accounts.filter((a) => isSignIn(a) && !ownTurns(a) && providerOf(a) === provider).sort((x, y) => leasedFirst(x, y) || rev(x) - rev(y) || byName(x, y))[0];
}

/**
 * Whether Antigravity's turns run on accounts that are not the member's own to verify or sign in: a pool's (pill-router's,
 * or one leased), or an API provider's, which may be one too. The hub hands out no address of theirs either.
 */
export function antigravityPooled(accounts: readonly Row[], routing: unknown): boolean {
  const { mode } = effectiveAuth("antigravity", accounts, routing);
  return mode === "pill_router" || mode === "api" || isLeased(signInOf("antigravity", accounts));
}

/** What a leased sign-in's row says while it is on. */
export const LEASED_WORDS = () => t("fleet.harnessAuth.viaPillRouter");

/** What a leased sign-in is called on screen: the grant broker it is leased from, never its row's name (`pill-router-antigravity`). */
export const LEASED_PROVIDER_LABEL = (): string => t("fleet.harnessAuth.antigravityBroker");

/**
 * Whether a leased sign-in is one the workspace's pill-router takes the place of: pill-router is connected and on, its
 * last look says it leases Antigravity's account, and Antigravity runs on it. Antigravity then has one provider,
 * pill-router, never the leased row beside it (the hub retires that row too).
 */
export function isLeasedSuperseded(a: Row | null | undefined, pillRouter: Row | null | undefined, antigravityAuth: Auth): boolean {
  return isLeased(a) && !!pillRouter && pillRouter.enabled !== false && (pillRouter.status as Row | null | undefined)?.antigravity_broker === true && antigravityAuth.mode === "pill_router";
}

/** What switching an account on or off sends: a leased sign-in has no sign-in or sign-out, only this. */
export function onOffArgs(account: Row, on: boolean): { name: "account.turn_on" | "account.turn_off"; args: { account: string } } {
  return { name: on ? "account.turn_on" : "account.turn_off", args: { account: str(account.name) } };
}

/** The label an older hub gave a custom provider added with none: it says less than its name. */
const CUSTOM_LABEL = "Custom provider";

/** An API provider's name on screen: its label, else the name it was added under. */
export function providerLabel(a: Row): string {
  const api = a.api as Row | undefined;
  const label = str(api?.label);
  return (api?.preset === "custom" && label === CUSTOM_LABEL ? "" : label) || str(a.name);
}

/** API providers by their label, the name added under beside a label two share (`OpenRouter (Acme)`). */
export function providerNames(list: readonly Row[]): Map<string, string> {
  const count = new Map<string, number>();
  for (const a of list) count.set(providerLabel(a), (count.get(providerLabel(a)) ?? 0) + 1);
  return new Map(list.map((a) => [str(a.name), (count.get(providerLabel(a)) ?? 0) > 1 && providerLabel(a) !== str(a.name) ? `${providerLabel(a)} (${str(a.name)})` : providerLabel(a)]));
}

const PROVIDER_LABELS: Readonly<Record<string, string>> = { claude: "Claude", codex: "OpenAI", "google-antigravity": "Antigravity", muse: "Muse", opencode: "OpenCode" };

/** An account by what a person knows it as: its provider for a sign-in, its label for an API provider, never an id. */
export function accountLabel(a: Row): string {
  if (isSignIn(a)) return PROVIDER_LABELS[providerOf(a)] ?? str(a.name);
  if (isApiProvider(a)) return providerLabel(a);
  return str(a.name);
}

/** Whether an API provider lists a harness among those it serves. */
const lists = (a: Row, harness: string) => (((a.api as Row | undefined)?.harnesses as unknown[] | undefined) ?? []).some((h) => typeof h === "string" && harnessId(h) === harnessId(harness));

/** Whether an API provider speaks a wire a harness can use. */
const fits = (a: Row, harness: string) => {
  return isApiProvider(a) && speaks(harness, (a.api as Row).wire) && !(isCodexSecurity(harness) && isAntigravityAccount(a));
};

/**
 * The API providers that can serve a harness, by name: Claude Code's speak Anthropic, Codex's OpenAI's Responses,
 * Antigravity's OpenAI-compatible or the Gemini API. Codex Security's never include an Antigravity or Google one.
 */
export function apiProvidersFor(harness: string, accounts: readonly Row[]): Row[] {
  return accounts.filter((a) => fits(a, harness)).sort(byName);
}

/** The harness a provider is named for, and the workspace's accounts its picker draws its options from. */
export interface NamedAmong {
  harness: string;
  accounts: readonly Row[];
}

/**
 * An API provider as a harness's own picker names it: `OpenRouter (Acme)` where two it can run on share a label, else
 * the label alone (as with no accounts to tell by). Its row, its off cue and its picker all say this one name.
 */
export function providerNameFor(provider: Row, among?: NamedAmong): string {
  return (among && providerNames(apiProvidersFor(among.harness, among.accounts)).get(str(provider.name))) || providerLabel(provider);
}

/** The route the member set for a harness (`routing.harnesses`), by its id or the name its row has. */
export function routeOf(routing: unknown, harness: string): { mode: AuthMode; provider?: string } | null {
  const all = ((routing as Row | null | undefined)?.harnesses ?? null) as Record<string, Row> | null;
  if (!all || typeof all !== "object") return null;
  const key = Object.keys(all).find((k) => k === harness) ?? Object.keys(all).find((k) => harnessId(k) === harnessId(harness));
  const r = key ? all[key] : undefined;
  if (!r || (r.mode !== "account" && r.mode !== "api" && r.mode !== "pill_router")) return null;
  if (r.mode === "pill_router") return { mode: "pill_router" };
  return r.mode === "api" ? { mode: "api", ...(str(r.provider) ? { provider: str(r.provider) } : {}) } : { mode: "account" };
}

export type Auth =
  | { mode: "account"; account: Row | null; explicit: boolean }
  | { mode: "api"; provider: Row | null; name: string; explicit: boolean }
  | { mode: "pill_router"; explicit: boolean }
  | { mode: "none" };

/**
 * How a harness runs now, as the hub decides it: the route the member set wins (pill-router only ever by it); else a harness with an account runs
 * on its sign-in when there is one; else on the first API provider (by name) that lists it, one that is on before one
 * switched off; else it is not set up.
 */
export function effectiveAuth(harness: string, accounts: readonly Row[], routing: unknown): Auth {
  const r = routeOf(routing, harness);
  if (r?.mode === "pill_router") return { mode: "pill_router", explicit: true };
  if (r?.mode === "account" && accountCapable(harness)) return { mode: "account", account: signInOf(harness, accounts) ?? null, explicit: true };
  // Its own sign-in on the node, chosen over a provider that lists it: one a member added.
  if (r?.mode === "account" && !apiOnly(harness)) return { mode: "none" };
  // On API with its provider gone (or none named): stays on API with none, never its account or another provider.
  if (r?.mode === "api") {
    const p = r.provider ? accounts.find((a) => str(a.name) === r.provider && fits(a, harness)) : undefined;
    return { mode: "api", provider: p ?? null, name: r.provider ?? "", explicit: true };
  }
  const own = signInOf(harness, accounts);
  if (own) return { mode: "account", account: own, explicit: false };
  const off = (a: Row) => (a.state === "off" ? 1 : 0);
  const first = accounts.filter((a) => lists(a, harness) && fits(a, harness)).sort((x, y) => off(x) - off(y) || byName(x, y))[0];
  if (first) return { mode: "api", provider: first, name: str(first.name), explicit: false };
  return { mode: "none" };
}

/** One harness's auth as `accounts.list` gives it (`harness_auth`): what the hub runs it on now. */
export type HubAuth = { mode: "account"; account?: string } | { mode: "api"; provider?: string } | { mode: "pill_router" } | { mode: "not_set_up" };

/** A harness's entry in the hub's `harness_auth`, by its id or the name its row has. */
function hubEntry(hub: unknown, harness: string): Row | null {
  if (!hub || typeof hub !== "object") return null;
  const all = hub as Record<string, Row>;
  const key = Object.keys(all).find((k) => k === harness) ?? Object.keys(all).find((k) => harnessId(k) === harnessId(harness));
  const e = key ? all[key] : undefined;
  return e && typeof e === "object" ? e : null;
}

/**
 * How a harness runs now, as the hub's own read says it (`harness_auth`), with the rows it names; null when the read
 * has no entry for it. An account mode with no account is a harness set to its account with nothing signed in yet.
 */
export function authFromHub(harness: string, accounts: readonly Row[], routing: unknown, hub: unknown): Auth | null {
  const e = hubEntry(hub, harness);
  if (!e) return null;
  const route = routeOf(routing, harness);
  if (e.mode === "not_set_up") return { mode: "none" };
  if (e.mode === "pill_router") return { mode: "pill_router", explicit: true };
  if (e.mode === "account") {
    const named = str(e.account);
    const account = named ? (accounts.find((a) => isSignIn(a) && str(a.name) === named) ?? signInOf(harness, accounts) ?? null) : null;
    return { mode: "account", account, explicit: route?.mode === "account" };
  }
  if (e.mode === "api") {
    // No provider: the one chosen is gone or can't serve it, named as the member chose it.
    const on = str(e.provider);
    const found = (on && accounts.find((a) => isApiProvider(a) && str(a.name) === on)) || null;
    // Codex Security is never on an Antigravity or Google provider, whatever the hub's answer says (as `fits`).
    const provider = found && isCodexSecurity(harness) && isAntigravityAccount(found) ? null : found;
    return { mode: "api", provider, name: on || (route?.mode === "api" ? (route.provider ?? "") : ""), explicit: route?.mode === "api" };
  }
  return null;
}

/** How a harness runs now: the hub's answer when it has given one, else worked out from the rows as the hub would. */
export function authOf(harness: string, accounts: readonly Row[], routing: unknown, hub: unknown): Auth {
  return authFromHub(harness, accounts, routing, hub) ?? effectiveAuth(harness, accounts, routing);
}

/**
 * What the hub's auth answer depends on: when it changes, the answer is read again and the old one not shown. Of the
 * workspace's pill-router, only whether it is connected, where, on and keyed: the hub's `harness_auth` reads none of
 * its sync (status, models), so a five-minute sync never reads every harness's auth again.
 */
export function authKey(accounts: readonly Row[], routing: unknown, pillRouter: Row | null = null): string {
  const of = (a: Row) => [str(a.name), str(a.kind), str(a.provider), str(a.state), JSON.stringify((a.api as Row | undefined)?.harnesses ?? null), String((a.api as Row | undefined)?.wire ?? "")].join("|");
  const pr = pillRouter ? [str(pillRouter.url), pillRouter.enabled !== false, pillRouter.has_key === true] : null;
  // Only where one is on several sources: every other workspace's key is as it was.
  const several = (routing as Row | null | undefined)?.harness_sources ?? null;
  return JSON.stringify([accounts.map(of).sort(), (routing as Row | null | undefined)?.harnesses ?? null, ...(pr ? [pr] : []), ...(several ? [{ several }] : [])]);
}

/** Whether a sign-in account holds a sign-in the hub can use. */
export const signedIn = (a: Row | null | undefined) => !!a && a.state !== "sign_in";

/**
 * Whether an account has a sign-in to leave: signed in now, or once (a credential or plan kept from it). A first sign-in
 * still waiting, failed, lapsed or called off has none: it offers Remove, never Sign out, and is never a fault.
 */
export const hadSignIn = (a: Row | null | undefined): boolean => !!a && (signedIn(a) || !!str(a.credential).trim() || !!str(a.plan).trim());

/**
 * Whether a harness can run on its auth now: a sign-in the hub can use, an API provider it has, or pill-router connected
 * and on. A sign-in or API provider a member switched off is none: the hub refuses its turns (its `switched_off`).
 */
export function runnable(auth: Auth, pillRouter: Row | null = null): boolean {
  if (auth.mode === "account") return signedIn(auth.account) && auth.account?.state !== "off";
  if (auth.mode === "pill_router") return !!pillRouter && pillRouter.enabled !== false;
  return auth.mode === "api" && !!auth.provider && auth.provider.state !== "off";
}

/** On API with no provider it can run on: its provider was removed (no name), or the one named can't serve it. Its turns are refused. */
export const apiOff = (auth: Auth): auth is { mode: "api"; provider: null; name: string; explicit: boolean } => auth.mode === "api" && !auth.provider;

/**
 * A harness with an account that speaks no wire (the hub's `HarnessKind.wires` empty): no API provider can serve it,
 * so it runs on its account alone. None does today (Muse Code speaks OpenAI's Responses API, as Codex does); kept for
 * one a later hub may add.
 */
export const accountAlone = (harness: string) => accountCapable(harness) && (WIRES_FOR[harnessId(harness)]?.length ?? OTHER_WIRES.length) === 0;

/**
 * What a harness's page says while its turns are refused for how it gets in; empty while it can run. On API with no
 * provider it can run on, what to choose instead; on API with its provider turned off, to turn it on or choose another;
 * set to API where none can serve it (a harness with an account and
 * no toggle, should one come), that it runs on its account alone, with no provider to offer.
 */
export function offWords(harness: string, label: string, auth: Auth, pillRouter: Row | null = null, settings?: unknown, accounts?: readonly Row[]): string {
  // Left on API or pill-router (by an older hub, or before its settings were known): neither can serve it. Its page
  // offers its own sign-in back.
  if (ownSignInOnly(harness, settings) && (auth.mode === "api" || auth.mode === "pill_router")) return t("fleet.harnessAuth.cantRunApiProviderPill", { label });
  if (auth.mode === "pill_router") {
    const alt = hasToggle(harness) ? t("fleet.harnessAuth.switchAccountApiProvider") : t("fleet.harnessAuth.chooseApiProvider");
    const state = pillRouterState(pillRouter);
    if (state === "none") return t("fleet.harnessAuth.pillRouterIsntConnectedSo", { label, alt });
    if (state === "off") return t("fleet.harnessAuth.pillRouterOffSoCant", { label, alt });
    if (state === "key") return t("fleet.harnessAuth.pillRouterNeedsApiKey2", { label });
    if (state === "down") return t("fleet.harnessAuth.pillRouterIsntAnsweringSo", { label });
    return "";
  }
  if (auth.mode === "api" && accountAlone(harness)) return t("fleet.harnessAuth.runsOwnAccountAlone", { label });
  // Its provider is still there but turned off: the hub refuses its turns until it is on again.
  if (auth.mode === "api" && auth.provider?.state === "off") {
    const alt = hasToggle(harness) ? t("fleet.harnessAuth.chooseAnotherProviderSwitchAccount") : t("fleet.harnessAuth.chooseAnotherProvider");
    return t("fleet.harnessAuth.offSoCantRunTurn", { providerNameFor: providerNameFor(auth.provider, accounts && { harness, accounts }), label, alt });
  }
  if (!apiOff(auth)) return "";
  const instead = hasToggle(harness) ? t("fleet.harnessAuth.chooseAnotherProviderSwitchAccount2") : t("fleet.harnessAuth.chooseAnotherProvider2");
  // With none named: its provider was removed, or pill-router was disconnected from under it (the hub leaves it on API
  // with none, never back on what it ran on before). Either way, what is true is that none is set.
  const pick = hasToggle(harness) ? t("fleet.harnessAuth.chooseProviderSwitchAccount") : t("fleet.harnessAuth.chooseProvider");
  return auth.name ? t("fleet.harnessAuth.cantRun", { name: auth.name, label, instead }) : t("fleet.harnessAuth.noApiProviderSet", { pick });
}

/** What a harness on pill-router says on its row, by how pill-router stands. */
const PILL_ROUTER_WORDS: Readonly<Record<PillRouterState, { words: string; bad: boolean }>> = {
  ok: { words: "pill-router", bad: false },
  checking: { words: "pill-router", bad: false },
  none: { get words() { return t("fleet.harnessAuth.pillRouterNotConnected"); }, bad: true },
  off: { get words() { return t("fleet.harnessAuth.pillRouterOff2"); }, bad: true },
  key: { get words() { return t("fleet.harnessAuth.pillRouterKeyNeeded"); }, bad: true },
  down: { get words() { return t("fleet.harnessAuth.pillRouterUnreachable"); }, bad: true },
};

/**
 * A harness's auth in a few words, for its row: Signed in (Via pill-router where leased), API and the provider, Off
 * (API with no provider), pill-router and how it stands, or Not set up. `nodeSignIn` is how a harness signed in on
 * each node stands there (Muse Code): said in place of Not set up when the hub keeps no account for it, never over a
 * route the member set (API, pill-router) nor an account the hub keeps. `among` names its provider as its picker does.
 */
export function authWords(auth: Auth, pillRouter: Row | null = null, nodeSignIn: { words: string; bad: boolean } | null = null, among?: NamedAmong): { words: string; bad: boolean } {
  if (auth.mode === "pill_router") return PILL_ROUTER_WORDS[pillRouterState(pillRouter)];
  if (auth.mode === "account") {
    if (!auth.account) return nodeSignIn ?? { words: t("fleet.harnessAuth.notSetUp"), bad: false };
    if (isLeased(auth.account)) return auth.account.state === "off" ? { words: t("fleet.placesWords.off"), bad: false } : { words: LEASED_WORDS(), bad: false };
    if (signedIn(auth.account)) return { words: t("fleet.authModel.signed"), bad: false };
    // A first sign-in that never finished is no fault (the harness is not set up yet); one the hub gave a cause is.
    return hadSignIn(auth.account) || !!str(auth.account.cause).trim() ? { words: t("fleet.harnessAuth.signAgain"), bad: true } : { words: t("fleet.harnessAuth.notSetUp"), bad: false };
  }
  if (auth.mode === "api") return auth.provider ? { words: t("fleet.harnessAuth.api", { providerNameFor: providerNameFor(auth.provider, among) }), bad: false } : { words: t("fleet.placesWords.off"), bad: true };
  return nodeSignIn ?? { words: t("fleet.harnessAuth.notSetUp"), bad: false };
}

/**
 * What a harness's row ends in (the page Models, the guide's Harnesses step): its source, or in the fault colour what
 * stops it ("Off" with no provider set, "{provider}: Off" or "{sign-in}: Off" while it is switched off, a provider's
 * fault). `among` names its provider as its picker and its off cue do.
 */
export function harnessRowWords(auth: Auth, pillRouter: Row | null, nodeSignIn: { words: string; bad: boolean } | null = null, among?: NamedAmong): { words: string; bad: boolean } {
  if (auth.mode === "api" && auth.provider?.state === "off") return { words: t("fleet.harnessAuth.off", { providerNameFor: providerNameFor(auth.provider, among) }), bad: true };
  if (auth.mode === "account" && auth.account?.state === "off") return { words: t("fleet.harnessAuth.off2", { accountLabel: accountLabel(auth.account) }), bad: true };
  return authWords(auth, pillRouter, nodeSignIn, among);
}

/**
 * What choosing an auth sends (`harness.set_auth`); null for an API choice with no provider or for a harness no API
 * provider serves, an account for a harness on API providers alone, or pill-router for one it can't serve. `account`
 * for a harness with no account of its own (one a member added) puts it back on its own sign-in.
 */
export function setAuthArgs(harness: string, mode: AuthMode, provider?: string | null): { harness: string; mode: AuthMode; provider?: string } | null {
  if (mode === "account") return accountCapable(harness) || !apiOnly(harness) ? { harness, mode } : null;
  if (mode === "pill_router") return pillRouterCapable(harness) ? { harness, mode } : null;
  return provider && !gatewayUnreachable(harness) ? { harness, mode, provider } : null;
}

/** Whether a harness can be put on pill-router from here: one pill-router serves, never one left on its own sign-in. */
export const pillRouterRoutable = (harness: string, settings?: unknown) => pillRouterCapable(harness) && !ownSignInOnly(harness, settings);

/**
 * What switching a harness off pill-router sends: its account (or its own sign-in) where it has one; for a harness on
 * API providers alone (Pi), the first provider that can serve it, one on before one switched off. Null where nothing
 * else can take it: the hub refuses an account for an API-only harness, and an API route with no provider.
 */
export function pillRouterOffArgs(harness: string, accounts: readonly Row[]): { harness: string; mode: AuthMode; provider?: string } | null {
  if (!apiOnly(harness)) return setAuthArgs(harness, "account");
  const off = (a: Row) => (a.state === "off" ? 1 : 0);
  const first = [...apiProvidersFor(harness, accounts)].sort((x, y) => off(x) - off(y))[0];
  return first ? setAuthArgs(harness, "api", str(first.name)) : null;
}

/** The name a first sign-in is added under: the provider's id, or the next free one after it. */
export function signInName(provider: string, accounts: readonly Row[]): string {
  const taken = new Set(accounts.map((a) => str(a.name)));
  if (!taken.has(provider)) return provider;
  for (let n = 2; ; n++) if (!taken.has(`${provider}-${n}`)) return `${provider}-${n}`;
}

/** What one provider's sign-in is added with: how its address is reached. */
export interface SignInSub {
  id: string;
  format: string;
  address: string;
}

/**
 * The commands that sign a harness in: one sign-in a provider, so a second is never added. With one already, it signs
 * in again (`account.sign_in`); with none, it is added under the provider's name, then signed in.
 */
export function signInSteps(harness: string, accounts: readonly Row[], sub: SignInSub): Array<{ name: string; args: Record<string, unknown> }> {
  const own = signInOf(harness, accounts);
  if (own) return [{ name: "account.sign_in", args: { account: str(own.name) } }];
  const provider = accountProviderOf(harness) ?? sub.id;
  const name = signInName(provider, accounts);
  return [
    { name: "account.add", args: { name, provider, kind: "sign_in", format: sub.format, address: sub.address, serves: { kind: "any" }, models: {} } },
    { name: "account.sign_in", args: { account: name } },
  ];
}

/** The banked resets a sign-out takes with it. */
const bankedGo = (n: number): string => (n === 1 ? t("fleet.harnessAuth.n1BankedResetGoes") : t("fleet.harnessAuth.bankedResetsGo", { banked: String(n) }));

/** What signing out of a harness's account says it takes with it: its sign-in and models, and any banked resets. */
export function signOutLead(banked: number): string {
  const lead = t("fleet.harnessAuth.signModelsRemoved");
  return banked <= 0 ? lead : sentences(lead, bankedGo(banked));
}

/** The harnesses that sign in with a provider's account (`ACCOUNT_HARNESSES`): Codex and Codex Security share OpenAI's. */
export function harnessesSharing(provider: string): string[] {
  return Object.entries(ACCOUNT_HARNESSES)
    .filter(([, p]) => p === provider)
    .map(([h]) => h);
}

/**
 * What Sign out asks before it removes a sign-in, and what its button is named (`name`). One that several harnesses the
 * workspace has added share (OpenAI's, when Codex and Codex Security are both added) is named as the account, and
 * says each loses it: signing out on one harness's page signs the others out too. `added`: the harnesses added (left
 * out: every harness that signs in with it); with fewer than two of them added, it reads as any harness's own.
 */
export function signOutWords(label: string, provider: string, banked: number, added?: readonly string[]): { title: string; lead: string; name: string } {
  const ids = added?.map(harnessId);
  const sharing = harnessesSharing(provider).filter((h) => !ids || ids.includes(h));
  if (sharing.length < 2) return { title: t("fleet.harnessAuth.signOut", { label }), lead: signOutLead(banked), name: t("fleet.harnessAuth.signOut2", { label }) };
  const names = sharing.map(harnessName);
  const who = names.length === 2 ? t("fleet.overlay.and", { names: names[0]!, names2: names[1]! }) : t("fleet.overlay.and", { names: names.slice(0, -1).join(nameComma()), names2: names.at(-1)! });
  const account = PROVIDER_LABELS[provider] ?? label;
  const shared = t(sharing.length === 2 ? "fleet.harnessAuth.allUseSignSigningOut.yes" : "fleet.harnessAuth.allUseSignSigningOut.no", { who });
  return {
    name: t("fleet.harnessAuth.signOut3", { account }),
    title: t("fleet.harnessAuth.signOut4", { account }),
    lead: banked <= 0 ? shared : sentences(shared, bankedGo(banked)),
  };
}

// ------------------------------------------------------------ several sources at once (OpenCode, Pi)

/**
 * The harnesses that run on several sources at once (the hub's `MULTI_SOURCE_HARNESSES`): OpenCode on its own account,
 * pill-router and any API providers, Pi on the same without an account. Each source keeps its own models.
 */
export const MULTI_SOURCE_HARNESSES: readonly string[] = ["opencode", "pi"];
export const isMultiSource = (harness: string) => MULTI_SOURCE_HARNESSES.includes(harnessId(harness));

/** The AI labs' own harnesses (the hub's `AI_LAB_HARNESSES`): one source at a time, and only the models each lists itself. */
export const AI_LAB_HARNESSES: readonly string[] = ["claude-code", "codex", CODEX_SECURITY, "muse", "antigravity"];
export const isAiLab = (harness: string) => AI_LAB_HARNESSES.includes(harnessId(harness));

/** The sign-ins of the AI labs' own harnesses (the hub's `AI_LAB_SIGN_IN_PROVIDERS`): each harness lists its own models. */
export const AI_LAB_SIGN_IN_PROVIDERS: readonly string[] = ["claude", "codex", "muse", "google-antigravity"];
export const isAiLabSignIn = (a: Row) => isSignIn(a) && AI_LAB_SIGN_IN_PROVIDERS.includes(providerOf(a));

/** The most API providers one harness runs on at once (the hub's `HARNESS_SOURCES_PROVIDERS_MOST`). */
export const SOURCES_PROVIDERS_MOST = 32;

/** A multi-source harness's sources, as `harness.set_sources` takes them and `routing.harness_sources` keeps them. */
export interface HarnessSources {
  account: boolean;
  pill_router: boolean;
  /** API providers by name, in the order a turn tries them. */
  providers: string[];
}

/** The sources a member chose for a multi-source harness (`routing.harness_sources`); null while it goes by its one auth. */
export function chosenSources(harness: string, routing: unknown): HarnessSources | null {
  if (!isMultiSource(harness)) return null;
  const all = (routing as Row | null | undefined)?.harness_sources as Record<string, Row> | null | undefined;
  if (!all || typeof all !== "object") return null;
  const key = Object.keys(all).find((k) => harnessId(k) === harnessId(harness));
  const s = key ? all[key] : undefined;
  if (!s || typeof s !== "object") return null;
  const providers = ((s.providers as unknown[] | undefined) ?? []).filter((p): p is string => typeof p === "string" && !!p);
  return { account: s.account === true, pill_router: s.pill_router === true, providers };
}

/**
 * Each source a harness was put on with others, in the order a turn tries them (the hub's `explicit_sources`): its
 * account, pill-router, then each API provider still there that can serve it. Null for a harness on its one auth, and
 * for one whose every chosen source is gone (the hub reads its one auth then too).
 */
export function severalAuths(harness: string, accounts: readonly Row[], routing: unknown): Auth[] | null {
  const chosen = chosenSources(harness, routing);
  if (!chosen) return null;
  const out: Auth[] = [];
  if (chosen.account && !apiOnly(harness)) out.push({ mode: "account", account: signInOf(harness, accounts) ?? null, explicit: true });
  if (chosen.pill_router) out.push({ mode: "pill_router", explicit: true });
  for (const name of new Set(chosen.providers)) {
    const provider = accounts.find((a) => str(a.name) === name && fits(a, harness));
    if (provider) out.push({ mode: "api", provider, name, explicit: true });
  }
  return out.length ? out : null;
}

/** Every way a harness runs now: each of its several sources, else its one auth, or none where it is not set up. */
export function sourceAuths(harness: string, accounts: readonly Row[], routing: unknown, auth: Auth): Auth[] {
  const several = severalAuths(harness, accounts, routing);
  if (several) return several;
  return auth.mode === "none" || (auth.mode === "api" && !auth.provider) ? [] : [auth];
}

/**
 * What a multi-source harness runs on now, as its page's switches start: only sources still there. One not set up yet
 * is on its account (the hub's `harness_sources`), so its page has Sign in; Pi, with none, is on nothing.
 */
export function sourcesNow(harness: string, accounts: readonly Row[], routing: unknown, auth: Auth): HarnessSources {
  const on = sourceAuths(harness, accounts, routing, auth);
  return {
    account: on.some((a) => a.mode === "account") || (!on.length && auth.mode === "none" && !apiOnly(harness)),
    pill_router: on.some((a) => a.mode === "pill_router"),
    providers: on.flatMap((a) => (a.mode === "api" && a.provider ? [str(a.provider.name)] : [])),
  };
}

export const sourcesCount = (s: HarnessSources) => Number(s.account) + Number(s.pill_router) + s.providers.length;
/** What a harness runs on now, told apart from anything else it could: its sources, or its one way in. */
export const waysKey = (auth: Auth, sources: HarnessSources | undefined): string =>
  sources ? JSON.stringify([sources.account, sources.pill_router, ...sources.providers]) : JSON.stringify([auth.mode, auth.mode === "api" ? auth.name : ""]);

export const sameSources = (a: HarnessSources, b: HarnessSources) => a.account === b.account && a.pill_router === b.pill_router && a.providers.join("\u0001") === b.providers.join("\u0001");

/** One source on or off: `account`, `pill_router`, or an API provider by name (a new one tried last). */
export function withSource(s: HarnessSources, source: "account" | "pill_router" | { provider: string }, on: boolean): HarnessSources {
  if (source === "account") return { ...s, account: on };
  if (source === "pill_router") return { ...s, pill_router: on };
  const rest = s.providers.filter((p) => p !== source.provider);
  return { ...s, providers: on ? (s.providers.includes(source.provider) ? s.providers : [...rest, source.provider]) : rest };
}

/**
 * What `harness.set_sources` is sent, or null where the hub would refuse it: a harness on one source at a time, no
 * source at all, or more providers than it takes. Pi has no account, so none is ever named for it.
 */
export function setSourcesArgs(harness: string, s: HarnessSources): { harness: string; account: boolean; pill_router: boolean; providers: string[] } | null {
  if (!isMultiSource(harness)) return null;
  const sent = { ...s, account: s.account && !apiOnly(harness) };
  if (!sourcesCount(sent) || sent.providers.length > SOURCES_PROVIDERS_MOST) return null;
  return { harness: harnessId(harness), ...sent };
}

/**
 * A multi-source harness on or off pill-router, its other sources kept (`harness.set_auth` would drop them). Off its
 * only source it goes back to its account or, for one with none (Pi), the first API provider that can serve it; null
 * where nothing else can.
 */
export function routerSourceArgs(harness: string, s: HarnessSources, on: boolean, accounts: readonly Row[]): ReturnType<typeof setSourcesArgs> {
  const next = withSource(s, "pill_router", on);
  if (sourcesCount(next)) return setSourcesArgs(harness, next);
  if (!apiOnly(harness)) return setSourcesArgs(harness, { ...next, account: true });
  const back = pillRouterOffArgs(harness, accounts)?.provider;
  return back ? setSourcesArgs(harness, { ...next, providers: [back] }) : null;
}

/**
 * What a one-tap way in sends (the guide, the connect page): `harness.set_auth`, or for a harness on several sources
 * (`sources`: what it is on) the way added to them, as `harness.set_auth` would drop the rest: a second API provider
 * joins the first, never takes its place. Null where the hub would refuse it.
 */
export function wayInCommand(harness: string, mode: AuthMode, sources: HarnessSources | undefined, provider?: string): { name: "harness.set_auth" | "harness.set_sources"; args: Record<string, unknown> } | null {
  if (!sources) {
    const args = setAuthArgs(harness, mode, provider);
    return args && { name: "harness.set_auth", args };
  }
  if (mode === "api" && !provider) return null;
  const args = setSourcesArgs(harness, withSource(sources, mode === "api" ? { provider: provider! } : mode, true));
  return args && { name: "harness.set_sources", args: { ...args } };
}

/** Whether a harness can run now on any of its sources (`runnable`), its one auth where it is on no several. */
export const runsNow = (harness: string, accounts: readonly Row[], routing: unknown, auth: Auth, pillRouter: Row | null): boolean => (severalAuths(harness, accounts, routing) ?? [auth]).some((a) => runnable(a, pillRouter));

/**
 * Whether the hub takes several sources for a harness: its record of settings lists `harness.set_sources`. An older
 * hub does not, and its pages stay on one source. Read from the record, never by sending to see.
 */
export function harnessSourcesTaken(settings: readonly Row[] | null | undefined): boolean {
  return (settings ?? []).some((s) => ((s.commands as Row[] | undefined) ?? []).some((c) => c.name === "harness.set_sources"));
}

/**
 * Where pill-router serves a model from: `subscription`, `api`, in its route's order; `[]`, none set up. Read only where
 * several sources are offered (`sourcesOn`), so always of a hub that keeps `tier_kinds`: one left off the row is none,
 * never the kinds of its input's tiers, which name tiers no longer set up too.
 */
export function tierKinds(m: Row): Array<"subscription" | "api"> {
  const given = Array.isArray(m.tier_kinds) ? (m.tier_kinds as unknown[]) : [];
  return [...new Set(given.map((k) => str(k).trim().toLowerCase()))].filter((k): k is "subscription" | "api" => k === "subscription" || k === "api");
}

/** Commands the hub no longer takes: nothing here sends them. */
export const REMOVED_COMMANDS: readonly string[] = ["account.prioritize_unlock", "workspace.set_routing", "workspace.set_api_routing", "account.set_order", "account.set_cap"];

/** One answer of the hub's kept for a set of rows: what it said, and which read it was (they count up). */
export interface KeptAnswer<T> {
  got: T;
  n: number;
}

/**
 * The answers kept after read `n` (asked for the rows `key`) comes back with `got`. An answer never replaces a newer
 * one for its rows, whatever order they arrive in. A read asked with no key (`again`: after a change the rows may not
 * show) outdates every answer asked before it, for any rows; never one asked after it. The `cap` newest are kept.
 */
export function keptAnswers<T>(was: ReadonlyMap<string | null, KeptAnswer<T>>, key: string | null, got: T, n: number, again: boolean, cap = 8): ReadonlyMap<string | null, KeptAnswer<T>> {
  const mine = was.get(key);
  if (mine && mine.n > n) return was;
  const next = new Map<string | null, KeptAnswer<T>>();
  for (const [k, a] of was) if (k !== key && !(again && a.n < n)) next.set(k, a);
  next.set(key, { got, n });
  if (next.size > cap) {
    const oldest = [...next.entries()].sort((a, b) => a[1].n - b[1].n).slice(0, next.size - cap);
    for (const [k] of oldest) next.delete(k);
  }
  return next;
}

/**
 * pill-router's own model switches, as a key: Auto moves with them too (R1 M2). Every routed model, on or off
 * (`id:1`, `id:0`), so a sync that drops one left off moves it as well (#29238 m2).
 */
export const pillRouterSwitches = (ws: Row | null | undefined): string =>
  Object.entries(((ws?.pill_router as Row | undefined)?.models ?? {}) as Record<string, Row>)
    .map(([k, v]) => `${k}:${v?.enabled !== false ? 1 : 0}`)
    .sort()
    .join(",");
