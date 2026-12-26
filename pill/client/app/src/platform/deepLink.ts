// `pill://` links and pill.link pairing links: read strictly (anything not exactly one of these is null, never a guess),
// and built back. A link reaches the app from a notification, a QR code, another app or the OS, so every id is checked
// against one safe alphabet and every relay must be https (plain http only on this machine). Pure, tested with no page.
//
//   pill://inbox/<ask_or_notice>          pill://thread/<thread>         pill://discussion/<thread>
//   pill://task/<item>[?outcome=<out>]    any of these may add ?project=<prj>
//   pill://settings/updates               a release found (exactly this page of Settings, no other)
//   pill://share                          what another app shared in
//   pill://inbox   pill://home   pill://project/<prj>   pill://new[?project=<prj>]
//                                         a widget's taps (Wave N7b): never in a notification
//   pill://intent/<ask|dictate|inbox>     a Shortcut, Siri, the Action Button or a widget's Dictate (ask/dictate may
//                                         add ?project=<prj>); only a matching native `share.intent` record makes it
//                                         start anything (`bridgeRuntime.ts`, `intentFor`). There is no bare
//                                         `pill://dictate`: a link alone never starts the microphone.
//   pill://pair?relay=<origin>&hub=<id>#k=<hub key>&t=<token>
//   https://pill.link/pair/<hub>#k=…&t=…  (and pill.link's redirect, `…/connect?relay=<origin>&hub=<id>#k=…&t=…`)

import type { DeepLinkTarget } from "./types";
// By path, never `@pill/sync`: the platform layer compiles alone in its tests (as `chat/group.ts` reads `frames`).
import { isTailscaleIp } from "../../../sync/src/tailnet";

/** An id a link may carry: what the hub's ids are made of (`ask_01M9…`), nothing that could climb or split a path. */
export const SAFE_ID = /^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/;
/** A hub's id on pill.link: 32 characters of `a-z2-7`. */
export const HUB_ID = /^[a-z2-7]{32}$/;
/** A relay pairing link's key: the hub's Ed25519 key, 43 characters of base64url. */
const RELAY_KEY = /^[A-Za-z0-9_-]{43}$/;
/** A direct pairing link's key. */
const DIRECT_KEY = /^hpk_[A-Za-z0-9_-]{1,128}$/;
/** A pairing token. */
const TOKEN = /^[A-Za-z0-9_.~-]{1,512}$/;

export const PILL_LINK = "https://pill.link";
const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]", "::1"]);

const PATH_KINDS = ["inbox", "thread", "discussion", "task"] as const;
type PathKind = (typeof PATH_KINDS)[number];
const INTENT_ACTIONS = ["ask", "dictate", "inbox"] as const;

const MAX_LINK = 4096;

/**
 * Lower case for ASCII letters only. `toLowerCase` folds more than ASCII (the Kelvin sign `K` becomes `k`), and Java
 * and Swift fold differently again: a link's scheme and kind are compared the one way every device compares them.
 */
export const asciiLower = (s: string): string => s.replace(/[A-Z]/g, (c) => String.fromCharCode(c.charCodeAt(0) + 32));

function params(text: string): URLSearchParams | null {
  try {
    return new URLSearchParams(text);
  } catch {
    return null;
  }
}

/** One query parameter's value when it is a safe id, else undefined; a value present but unsafe makes `bad` true. */
function idParam(q: URLSearchParams, name: string, bad: { v: boolean }): string | undefined {
  const all = q.getAll(name);
  if (all.length === 0) return undefined;
  const v = all[0]!;
  if (all.length > 1 || !SAFE_ID.test(v)) bad.v = true;
  return v;
}

/** A relay's origin when it is one a link may name: https, or plain http on this machine; no name or password. */
export function safeRelay(raw: string): string | null {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if (url.username || url.password) return null;
  if (url.protocol === "https:") return url.origin;
  if (url.protocol === "http:" && LOOPBACK.has(url.hostname)) return url.origin;
  return null;
}

/** A pairing link's fragment (`k=…&t=…`) when both are well formed, for a relay key or a direct one. */
function pairFragment(hash: string, relay: boolean): { k: string; t: string } | null {
  const f = params(hash.replace(/^#/, ""));
  if (!f) return null;
  const k = f.get("k") ?? "";
  const t = f.get("t") ?? "";
  if (!(relay ? RELAY_KEY : DIRECT_KEY).test(k) || !TOKEN.test(t)) return null;
  // An intake token (`sit_…`) is a secret link's, never a pairing's, wherever it is found (VC-3 Review 1 P2-1).
  if (/^sit_/i.test(t)) return null;
  return { k, t };
}

function relayPair(relay: string, hub: string, hash: string): DeepLinkTarget | null {
  const origin = safeRelay(relay);
  const f = pairFragment(hash, true);
  if (!origin || !HUB_ID.test(hub) || !f) return null;
  return { kind: "pair", link: `${origin}/pair/${hub}#k=${f.k}&t=${f.t}` };
}

/** Splits `rest` (after `scheme://`) into its path, query and fragment. */
function split(rest: string): { path: string; query: string; hash: string } {
  const h = rest.indexOf("#");
  const beforeHash = h < 0 ? rest : rest.slice(0, h);
  const hash = h < 0 ? "" : rest.slice(h);
  const q = beforeHash.indexOf("?");
  return { path: q < 0 ? beforeHash : beforeHash.slice(0, q), query: q < 0 ? "" : beforeHash.slice(q + 1), hash };
}

function parsePill(rest: string): DeepLinkTarget | null {
  const { path, query, hash } = split(rest);
  const parts = path.split("/");
  const head = asciiLower(parts[0] ?? "");
  const q = params(query);
  if (!q) return null;

  if (head === "share") return parts.length === 1 && !query && !hash ? { kind: "share" } : null;

  if (head === "intent") {
    // Exactly `intent/<action>`, an optional trailing slash aside; no fragment; `project` alone, on ask or dictate.
    if (parts.length === 3 && parts[2] === "") parts.pop();
    if (parts.length !== 2 || hash) return null;
    const action = asciiLower(parts[1] ?? "");
    if (!(INTENT_ACTIONS as readonly string[]).includes(action)) return null;
    const bad = { v: false };
    const project = action === "inbox" ? undefined : idParam(q, "project", bad);
    for (const key of q.keys()) if (key !== "project" || action === "inbox") bad.v = true;
    if (bad.v) return null;
    return { kind: "intent", action: action as (typeof INTENT_ACTIONS)[number], ...(project ? { project } : {}) };
  }
  if (head === "settings") {
    // Exactly `settings/updates`, an optional trailing slash aside: a link never opens another page of Settings.
    if (parts.length === 3 && parts[2] === "") parts.pop();
    return parts.length === 2 && asciiLower(parts[1]!) === "updates" && !query && !hash ? { kind: "updates" } : null;
  }
  const widget = parseWidget(head, parts, q, query, hash);
  if (widget !== undefined) return widget;

  if (head === "pair") {
    if (parts.length !== 1) return null;
    const relay = q.getAll("relay");
    const hub = q.getAll("hub");
    if (relay.length !== 1 || hub.length !== 1) return null;
    return relayPair(relay[0]!, hub[0]!, hash);
  }

  if (!(PATH_KINDS as readonly string[]).includes(head)) return null;
  // Exactly `<kind>/<id>`, an optional trailing slash aside; no fragment.
  if (parts.length === 3 && parts[2] === "") parts.pop();
  if (parts.length !== 2 || hash) return null;
  const id = parts[1]!;
  if (!SAFE_ID.test(id)) return null;
  const bad = { v: false };
  const project = idParam(q, "project", bad);
  const outcome = head === "task" ? idParam(q, "outcome", bad) : undefined;
  for (const key of q.keys()) if (key !== "project" && !(head === "task" && key === "outcome")) bad.v = true;
  if (bad.v) return null;
  const kind = head as PathKind;
  if (kind === "task") return { kind, id, ...(project ? { project } : {}), ...(outcome ? { outcome } : {}) };
  return { kind, id, ...(project ? { project } : {}) };
}

/**
 * A widget's own links (Wave N7b), exactly: `pill://inbox` and `pill://home` with nothing after them, a project by its
 * id (a trailing slash aside), and `pill://new` with at most one safe `project`. Undefined for a head that is none of
 * these, so `pill://inbox/<ask>` still reads as an ask (and `pill://dictate` is nothing: a widget's Dictate goes through
 * the native `share.intent` handoff, `pill://intent/dictate`).
 */
function parseWidget(head: string, parts: string[], q: URLSearchParams, query: string, hash: string): DeepLinkTarget | null | undefined {
  if ((head === "inbox" || head === "home") && parts.length === 1) return query || hash ? null : head === "inbox" ? { kind: "inboxList" } : { kind: "home" };
  if (head === "home") return null;
  if (head === "project") {
    if (parts.length === 3 && parts[2] === "") parts.pop();
    if (parts.length !== 2 || query || hash || !SAFE_ID.test(parts[1]!)) return null;
    return { kind: "project", id: parts[1]! };
  }
  if (head === "new") {
    if (parts.length !== 1 || hash) return null;
    const bad = { v: false };
    const project = idParam(q, "project", bad);
    for (const key of q.keys()) if (key !== "project") bad.v = true;
    if (bad.v) return null;
    return { kind: "new", ...(project ? { project } : {}) };
  }
  return undefined;
}

function parsePillLink(url: URL, raw: string): DeepLinkTarget | null {
  const hash = raw.includes("#") ? raw.slice(raw.indexOf("#")) : "";
  // `https://pill.link/pair/<hub>#k=…&t=…`
  const pair = /^\/pair\/([^/]+)\/?$/.exec(url.pathname);
  if (pair && !url.search) return relayPair(PILL_LINK, pair[1]!, hash);
  // pill.link's redirect: `…/connect?relay=<origin>&hub=<id>#k=…&t=…`
  if (/^\/connect\/?$/.test(url.pathname)) {
    const relay = url.searchParams.getAll("relay");
    const hub = url.searchParams.getAll("hub");
    if (relay.length !== 1 || hub.length !== 1) return null;
    return relayPair(relay[0]!, hub[0]!, hash);
  }
  return null;
}

/**
 * Where a link leads, or null when it is not exactly one of Pill's own links. `pill://` links and pill.link's pairing
 * links only: a link to any other site is never treated as Pill's (`parsePairingText` reads a direct hub's link).
 */
export function parseDeepLink(raw: string): DeepLinkTarget | null {
  if (typeof raw !== "string") return null;
  const text = raw.trim();
  if (!text || text.length > MAX_LINK || /[\s\u0000-\u001f\u007f]/.test(text)) return null;
  const scheme = /^([A-Za-z][A-Za-z0-9+.-]*):\/\//.exec(text);
  if (!scheme) return null;
  const name = asciiLower(scheme[1]!);
  if (name === "pill") return parsePill(text.slice(scheme[0].length));
  if (name !== "https") return null;
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return null;
  }
  if (url.username || url.password || url.port) return null;
  const host = url.hostname.toLowerCase();
  if (host !== "pill.link" && host !== "www.pill.link") return null;
  return parsePillLink(url, text);
}

/**
 * A QR code's text (or a pasted link) as a pairing link: a `pill://pair` or pill.link link, or a direct hub's own
 * (`https://<hub>/#k=hpk_…&t=…`; plain http on this machine, or at a Tailscale address, `100.64.0.0/10` or
 * `fd7a:115c:a1e0::/48`, whose traffic WireGuard carries encrypted). Null for anything else, so a code that is no Pill
 * pairing link is never opened.
 */
export function parsePairingText(raw: string): DeepLinkTarget | null {
  const link = parseDeepLink(raw);
  if (link) return link.kind === "pair" ? link : null;
  if (typeof raw !== "string") return null;
  const text = raw.trim();
  if (!text || text.length > MAX_LINK || /[\s\u0000-\u001f\u007f]/.test(text)) return null;
  const at = text.indexOf("#");
  if (at < 0) return null;
  let url: URL;
  try {
    url = new URL(text.slice(0, at));
  } catch {
    return null;
  }
  if (url.username || url.password) return null;
  // A hub's secret intake link (`/secret#k=hpk_…&t=…`) carries an intake token, never a pairing one (VC-3).
  if (/^\/secret(\/|$)/i.test(url.pathname) || url.hostname.toLowerCase() === "secrets.pill.link") return null;
  const secure = url.protocol === "https:" || (url.protocol === "http:" && (LOOPBACK.has(url.hostname) || isTailscaleIp(url.hostname)));
  if (!secure) return null;
  const f = pairFragment(text.slice(at), false);
  if (!f) return null;
  const base = `${url.origin}${url.pathname}${url.search}`;
  return { kind: "pair", link: `${base}#k=${f.k}&t=${f.t}` };
}

/** A link to an ask or notice, thread, discussion, task, Settings' Updates, the share inbox, a widget's target or a
 * Shortcut; never a pairing link. */
export function buildDeepLink(target: Exclude<DeepLinkTarget, { kind: "pair" }>): string {
  if (target.kind === "share") return "pill://share";
  if (target.kind === "intent") {
    if (!(INTENT_ACTIONS as readonly string[]).includes(target.action)) throw new Error("not an intent action");
    if (target.project === undefined || target.action === "inbox") return `pill://intent/${target.action}`;
    if (!SAFE_ID.test(target.project)) throw new Error("not a safe project id");
    return `pill://intent/${target.action}?project=${target.project}`;
  }
  if (target.kind === "inboxList") return "pill://inbox";
  if (target.kind === "home") return "pill://home";
  if (target.kind === "updates") return "pill://settings/updates";
  if (target.kind === "new") {
    if (target.project === undefined) return "pill://new";
    if (!SAFE_ID.test(target.project)) throw new Error("not a safe project id");
    return `pill://new?project=${target.project}`;
  }
  if (target.kind === "project") {
    if (!SAFE_ID.test(target.id)) throw new Error(`not a safe id: ${JSON.stringify(target.id)}`);
    return `pill://project/${target.id}`;
  }
  if (!SAFE_ID.test(target.id)) throw new Error(`not a safe id: ${JSON.stringify(target.id)}`);
  const q = new URLSearchParams();
  if (target.project !== undefined) {
    if (!SAFE_ID.test(target.project)) throw new Error("not a safe project id");
    q.set("project", target.project);
  }
  if (target.kind === "task" && target.outcome !== undefined) {
    if (!SAFE_ID.test(target.outcome)) throw new Error("not a safe outcome id");
    q.set("outcome", target.outcome);
  }
  const query = q.toString();
  return `pill://${target.kind}/${target.id}${query ? `?${query}` : ""}`;
}

/**
 * Whether a link may sit in a notification: an ask or notice, a thread, a discussion, a task or Settings' Updates, never a pairing link
 * (a notification must not be able to pair the app with another hub), the share inbox nor a Shortcut's (a notification
 * must not be able to start a dictation).
 */
export function isNotificationLink(raw: string): boolean {
  if (typeof raw !== "string" || raw !== raw.trim() || asciiLower(raw.slice(0, 7)) !== "pill://") return false;
  const t = parseDeepLink(raw);
  return !!t && (NOTIFICATION_KINDS as readonly string[]).includes(t.kind);
}

/** What a notification may open: never a pairing link, the share inbox or a widget's own targets. */
const NOTIFICATION_KINDS = ["inbox", "thread", "discussion", "task", "updates"] as const;

/**
 * The app's own address (`route.ts`) a link opens: `#/inbox/<ask>`, `#/[p/<project>/]t/<thread>` (a discussion is a
 * thread too), `#/[p/<project>/]o/<outcome>/i/<item>`, `#/settings/updates`; a widget's: `#/inbox`, `#/`, `#/p/<project>` and the new
 * thread's composer `#/[p/<project>/]new`.
 * Null for a task with no outcome, the share inbox, a Shortcut's link and a pairing link, which the app handles itself.
 */
export function hashFor(target: DeepLinkTarget): string | null {
  const enc = encodeURIComponent;
  const inProject = (t: { project?: string }) => (t.project ? `#/p/${enc(t.project)}/` : "#/");
  switch (target.kind) {
    case "inbox":
      return `#/inbox/${enc(target.id)}`;
    case "thread":
    case "discussion":
      return `${inProject(target)}t/${enc(target.id)}`;
    case "task":
      return target.outcome ? `${inProject(target)}o/${enc(target.outcome)}/i/${enc(target.id)}` : null;
    case "inboxList":
      return "#/inbox";
    case "home":
      return "#/";
    case "updates":
      return "#/settings/updates";
    case "project":
      return `#/p/${enc(target.id)}`;
    case "new":
      return `${inProject(target)}new`;
    default:
      return null;
  }
}
