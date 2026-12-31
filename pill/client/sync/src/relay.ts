// The pill.link relay, from the client's side: reading a pairing link of
// either kind, and a WebSocket-shaped line over an end-to-end encrypted
// stream through the relay, so `Line`, `Engine` and `pair` work through it
// unchanged (`docs/places.md`, `vendor/pill-link/docs/protocol.md`).
//
// A direct link names the hub's own address and its `hpk_` key:
//   https://hub.example.com/#k=hpk_0123456789abcdef0123&t=pd_…
// A relay link names the relay, the hub's id and its Ed25519 key, which this
// screen checks end to end before anything is sent:
//   https://pill.link/pair/<hub_id>#k=<43 characters>&t=pd_…
// The fragment never leaves the screen: browsers do not send it.

import { isTailscaleIp } from "./tailnet.js";
import { HubKeyMismatchError, PillLinkTunnel, TunnelError, base64urlDecode, hubIdFromKey, parsePairingLink } from "./pill_link/tunnel.js";
import type { DialNews, EarlyKey, TunnelOptions } from "./pill_link/tunnel.js";

export { HubKeyMismatchError, TunnelError } from "./pill_link/tunnel.js";
export type { TunnelOptions } from "./pill_link/tunnel.js";

/** The relay a link goes through when it names none of its own. */
export const DEFAULT_RELAY = "https://pill.link";

/**
 * The largest message a line through the relay takes from the hub, and the
 * hub from it once welcomed: what the feed takes over a socket
 * (`inbound_most`, 36 MiB), so a dictation is as large either way.
 */
export const RELAY_MAX_MESSAGE = 36 * 1024 * 1024;
/** The most received-but-unread bytes a line through the relay holds: a whole largest message and room besides. */
export const RELAY_MAX_QUEUED = 48 * 1024 * 1024;
/**
 * How long a dial through the relay may take before it is given up: the
 * relay's answer and then the hub's (each up to 30 s), not a socket's 10 s.
 */
export const RELAY_DIAL_MOST = 65_000;

/**
 * Whether `host` (a URL's `hostname`) is this machine: where a plain http hub address is allowed. Exactly
 * `localhost`, `127.0.0.0/8` or `[::1]`, as the hub reads one (`proto/src/api.rs` `loopback`, and `routes.ts`
 * `isLoopbackHost`, kept apart so the two files do not import each other).
 */
function isLoopback(host: string): boolean {
  const h = host.toLowerCase().replace(/^\[|\]$/g, "");
  return h === "localhost" || h === "::1" || /^127\.(25[0-5]|2[0-4]\d|1?\d?\d)\.(25[0-5]|2[0-4]\d|1?\d?\d)\.(25[0-5]|2[0-4]\d|1?\d?\d)$/.test(h);
}


/** A pairing link to the hub's own address. */
export interface DirectPairLink {
  mode: "direct";
  /** The hub's address, such as `https://hub.example.com` (no trailing `/`). */
  hubUrl: string;
  /** Its feed, `ws(s)://…/`. */
  feedUrl: string;
  /** The hub's key as the link names it (`hpk_…`). */
  hubKey: string;
  /** The one-time pairing token. */
  token: string;
}

/** A pairing link through a relay. */
export interface RelayPairLink {
  mode: "relay";
  /** The relay's origin (and base path, if any), such as `https://pill.link`. */
  relayUrl: string;
  /** What the relay routes the hub by: 32 characters of `a-z2-7`. */
  hubId: string;
  /** The hub's Ed25519 key: 43 characters of base64url, checked end to end. */
  hubKey: string;
  token: string;
}

export type PairLink = DirectPairLink | RelayPairLink;

/** How a paired device reaches its hub, kept beside its token. */
export type HubConnection = { mode: "direct"; url: string } | { mode: "relay"; relayUrl: string; hubId: string; hubKey: string };

/** A link that is not a pairing link, and why. */
export class PairLinkError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "PairLinkError";
  }
}

/**
 * Reads a pairing link of either kind. A link whose key is the hub's `hpk_`
 * key is a direct one: the hub's address, `#k=` and `#t=`, as today. Any
 * other is a relay link, read exactly as the relay's own clients read it,
 * and refused when malformed or when its key is not the key of the hub its
 * path names, before its token is ever sent.
 */
export async function parsePairLink(raw: string): Promise<PairLink> {
  const text = raw.trim();
  const hashAt = text.indexOf("#");
  if (hashAt < 0) throw new PairLinkError("a pairing link has #k= and #t= after its address");
  const fragment = new URLSearchParams(text.slice(hashAt + 1));
  const hubKey = fragment.get("k")?.trim() ?? "";
  if (!hubKey) throw new PairLinkError("no k= in the link");
  if (!hubKey.startsWith("hpk_")) {
    let link;
    try {
      link = await parsePairingLink(text);
    } catch (e) {
      throw new PairLinkError(e instanceof Error ? e.message : String(e));
    }
    if (!link.token) throw new PairLinkError("no t= in the link");
    return { mode: "relay", relayUrl: link.relay, hubId: link.hubId, hubKey: link.hubKey, token: link.token };
  }
  let url: URL;
  try {
    url = new URL(text.slice(0, hashAt));
  } catch {
    throw new PairLinkError("not an address");
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") throw new PairLinkError("not an http(s) link");
  // Plain http carries the token and the feed unencrypted: only to a hub on
  // this machine, or at a Tailscale address (`100.64.0.0/10`,
  // `fd7a:115c:a1e0::/48`), whose traffic WireGuard carries encrypted. A hub
  // elsewhere is reached over https, or through a relay.
  if (url.protocol === "http:" && !isLoopback(url.hostname) && !isTailscaleIp(url.hostname)) {
    throw new PairLinkError("a plain http link is for a hub on this machine or the tailnet alone: use https");
  }
  if (url.username || url.password) throw new PairLinkError("a pairing link has no name or password in it");
  const token = fragment.get("t")?.trim() ?? "";
  if (!token) throw new PairLinkError("no t= in the link");
  // A direct link names the hub's address; an older form put `/pair` after it.
  const path = url.pathname.replace(/\/+$/, "").replace(/\/pair$/, "");
  const hubUrl = `${url.protocol}//${url.host}${path}`;
  const feedUrl = `${url.protocol === "https:" ? "wss:" : "ws:"}//${url.host}${path}/`;
  return { mode: "direct", hubUrl, feedUrl, hubKey, token };
}

/** How a device paired through `link` reaches its hub from then on. */
export function connectionOf(link: PairLink): HubConnection {
  return link.mode === "relay" ? { mode: "relay", relayUrl: link.relayUrl, hubId: link.hubId, hubKey: link.hubKey } : { mode: "direct", url: link.feedUrl };
}

/** Where a line through a relay goes: the relay and the hub's key. */
export interface RelayTarget {
  relayUrl: string;
  hubKey: string;
}

/** The address a line through a relay is named by (what `EngineOptions.url` holds): for logs and names alone. */
export function relayLineUrl(target: RelayTarget & { hubId?: string }): string {
  return `${target.relayUrl.replace(/\/+$/, "")}/pair/${target.hubId ?? "hub"}`;
}

/**
 * What is known of the way through a relay to a hub, so the next dial takes fewer round trips. Only ever a shortcut: a
 * wrong one costs a round trip or a dial, never the hub. Kept in memory, and on the device with the way that answered
 * last (`LastRoute.relay`).
 */
export interface RelayHint {
  /** The region the relay said the hub is in: named as it is dialled, so the relay looks nowhere else first. */
  region?: string;
  /** The relay says it takes the end-to-end hello in the WebSocket upgrade. */
  hello?: boolean;
  /**
   * Until when the hello is not sent there all the same (milliseconds since 1970): dials with it did not open. Apart from
   * what the relay says it takes, as the browser, or a proxy on the way, may not.
   */
  noCarry?: number;
  /**
   * While it was left out, a dial without it opened, and none with it has since: the way works and the hello in the
   * upgrade does not, so the next dials that fail with it leave it out for `NO_CARRY_FOR`.
   */
  opensWithout?: true;
  /** The key the hub gave to say the line's hello to, inside the end-to-end one. */
  early?: EarlyHint;
  /** When the relay last said its part of this (milliseconds since 1970). */
  at: number;
}

/** A hub's short-lived key (`relay_early_key` in its welcome), as it is kept: nothing secret. */
export interface EarlyHint {
  /** Its name and the key, unpadded base64url. */
  id: string;
  key: string;
  /** When the hub will have wiped its half, by this device's clock (milliseconds since 1970). */
  until: number;
  /** How many times running the hub did not read what was said to it. */
  refused?: number;
}

/** How long what a relay said is gone by before it is asked again, once a line is open. */
const RELAY_HINT_FOR = 60 * 60_000;
/** How many dials in a row with the hello in their upgrade may fail to open before it is left out: one may be the network (a phone waking up). */
const CARRY_MISSES = 2;
/** How long it is left out then, at first: a browser is not told a refused upgrade from a network that is down. */
const NO_CARRY_FIRST = 10 * 60_000;
/** How long once that is told (`RelayHint.opensWithout`), or the relay took the upgrade and not the hello. */
const NO_CARRY_FOR = 24 * 60 * 60_000;
/**
 * How many times running a hub may leave unread what is said to one key before no more is said to it. One may be a hub
 * that started again, and its welcome gives another key; more are this device's clock, which the next key does not mend
 * either, but by then it may be right.
 */
const EARLY_REFUSALS = 2;
/** The longest a key is kept, whatever is said of it. */
const EARLY_KEY_MOST = 48 * 60 * 60_000;

const hints = new Map<string, RelayHint>();
const misses = new Map<string, number>();
const hintWatchers = new Set<(target: RelayTarget) => void>();
const hintKey = (t: RelayTarget): string => `${t.relayUrl.replace(/\/+$/, "")} ${t.hubKey}`;

/** Reads a hint kept on the device; null for anything else. */
export function readRelayHint(v: unknown): RelayHint | null {
  if (!v || typeof v !== "object") return null;
  const { region, hello, noCarry, opensWithout, early, at } = v as Record<string, unknown>;
  if (typeof at !== "number" || !Number.isFinite(at)) return null;
  const key = readEarly(early);
  const now = Date.now();
  return {
    at,
    ...(isRegion(region) ? { region } : {}),
    ...(hello === true ? { hello } : {}),
    // Further off than it is ever put: a clock that has changed since.
    ...(typeof noCarry === "number" && noCarry > now && noCarry <= now + NO_CARRY_FOR ? { noCarry } : {}),
    ...(opensWithout === true ? { opensWithout } : {}),
    ...(key ? { early: key } : {}),
  };
}

function readEarly(v: unknown): EarlyHint | null {
  if (!v || typeof v !== "object") return null;
  const { id, key, until, refused } = v as Record<string, unknown>;
  if (typeof id !== "string" || !/^[A-Za-z0-9_-]{11}$/.test(id) || typeof key !== "string" || !/^[A-Za-z0-9_-]{43}$/.test(key)) return null;
  const now = Date.now();
  if (typeof until !== "number" || !(until > now && until <= now + EARLY_KEY_MOST)) return null;
  return { id, key, until, ...(typeof refused === "number" && refused > 0 ? { refused } : {}) };
}

function isRegion(v: unknown): v is string {
  return typeof v === "string" && /^[a-z0-9_-]{1,32}$/.test(v);
}

export function relayHint(target: RelayTarget): RelayHint | null {
  return hints.get(hintKey(target)) ?? null;
}

/** What the device kept from before, unless this session knows better already. */
export function rememberRelayHint(target: RelayTarget, kept: unknown): void {
  const hint = readRelayHint(kept);
  if (hint && !hints.has(hintKey(target))) hints.set(hintKey(target), hint);
}

/** Forgets every hint (tests). */
export function forgetRelayHints(): void {
  hints.clear();
  misses.clear();
}

/** Calls `fn` whenever what is known of a relay's way changes, until the function returned is called. */
export function watchRelayHints(fn: (target: RelayTarget) => void): () => void {
  hintWatchers.add(fn);
  return () => void hintWatchers.delete(fn);
}

/** Whether two hints say the same, but for when the relay said it. */
export function sameRelayHint(a: RelayHint | null | undefined, b: RelayHint | null | undefined): boolean {
  const said = (h: RelayHint | null | undefined) => JSON.stringify([h?.region, h?.hello, h?.noCarry, h?.opensWithout, h?.early?.id, h?.early?.key, h?.early?.until, h?.early?.refused]);
  return said(a) === said(b);
}

function hinted(target: RelayTarget, change: { [K in keyof RelayHint]?: RelayHint[K] | undefined }): void {
  const was = relayHint(target);
  const next = readRelayHint({ at: 0, ...was, ...change })!;
  if (was && was.at === next.at && sameRelayHint(was, next)) return;
  hints.set(hintKey(target), next);
  for (const fn of [...hintWatchers]) fn(target);
}

/**
 * The key a hub's welcome gave to say the next hello to; none, and what was kept goes. Only of a line on which the hub
 * proved the very key `target` names (`RelaySocket.provenKey`): anyone else's word of it would have this device seal its
 * hello to them.
 */
export function hubGaveEarlyKey(target: RelayTarget, said: { id: string; key: string; ttl_ms: number } | undefined): void {
  const was = relayHint(target)?.early;
  const now = Date.now();
  const given = said ? readEarly({ ...said, until: now + Math.min(said.ttl_ms, EARLY_KEY_MOST) }) : null;
  if (!given) {
    if (was) hinted(target, { early: undefined });
    return;
  }
  // The same as before: as refused as it was, and not kept anew for a few milliseconds' difference in when it ends.
  if (was?.id === given.id && was.key === given.key) return;
  hinted(target, { early: given });
}

/** What a dial learned; `to`: the key it said something early to. */
function dialNews(target: RelayTarget, what: DialNews, to: string | undefined): void {
  const key = hintKey(target);
  const early = relayHint(target)?.early;
  switch (what) {
    case "carried":
      misses.delete(key);
      hinted(target, { noCarry: undefined, opensWithout: undefined });
      return;
    case "unopened": {
      const n = (misses.get(key) ?? 0) + 1;
      misses.set(key, n);
      if (n < CARRY_MISSES) return;
      misses.delete(key);
      hinted(target, { noCarry: Date.now() + (relayHint(target)?.opensWithout ? NO_CARRY_FOR : NO_CARRY_FIRST) });
      return;
    }
    case "uncarried":
      misses.delete(key);
      hinted(target, { noCarry: Date.now() + NO_CARRY_FOR });
      return;
    case "early_refused":
      hinted(target, { early: undefined });
      return;
    case "early_taken":
    case "early_declined":
      // Of the key it was said to, not of one given since.
      if (early && early.id === to) hinted(target, { early: { ...early, refused: what === "early_taken" ? 0 : (early.refused ?? 0) + 1 } });
  }
}

/**
 * Asks the relay what it can do and where the hub is, as a browser reads neither off a WebSocket. Of the relay the line
 * is already open through, with nothing it does not know; at most once in `RELAY_HINT_FOR`. A failure changes nothing.
 */
async function learnRelay(target: RelayTarget, get: typeof fetch): Promise<void> {
  const known = relayHint(target);
  if (known && Math.abs(Date.now() - known.at) < RELAY_HINT_FOR) return;
  const giveUp = new AbortController();
  const timer = setTimeout(() => giveUp.abort(), 5_000);
  try {
    const at = known?.region ? `?r=${known.region}` : "";
    const url = `${target.relayUrl.trim().replace(/\/+$/, "").replace(/^ws/i, "http")}/v1/hub/${await hubIdFromKey(target.hubKey)}/status${at}`;
    const answer = await get(url, { cache: "no-store", credentials: "omit", referrerPolicy: "no-referrer", redirect: "error", signal: giveUp.signal });
    if (!answer.ok) return;
    const said = (await answer.json()) as { online?: unknown } | null;
    // No region from a relay that finds the hub offline: the line's own, a moment ago, still stands.
    const region = answer.headers.get("x-pill-relay-region");
    const gone = said?.online === true && !isRegion(region);
    hinted(target, { ...(isRegion(region) ? { region } : gone ? { region: undefined } : {}), hello: answer.headers.get("x-pill-relay-hello") === "1", at: Date.now() });
  } catch {
    // Asked again when the next line opens.
  } finally {
    clearTimeout(timer);
  }
}

type Listener = (event: never) => void;

/**
 * A close code and reason from the reason a hub closed a stream with: the
 * hub puts the feed's close code first (`4001 the device is not paired`)
 * when it is not a plain close; anything else is a plain close (1000).
 */
export function closeOf(said: string): { code: number; reason: string } {
  const found = /^([1-4]\d{3})(?: ([\s\S]*))?$/.exec(said);
  if (found) {
    const code = Number(found[1]);
    if (code >= 1001 && code <= 4999 && code !== 1005 && code !== 1006 && code !== 1015) return { code, reason: found[2] ?? "" };
  }
  return { code: 1000, reason: said };
}

/** A socket that says when the hub is heard short of a whole message (`RelaySocket.onactivity`), as `Line` takes it. */
export type Activity = WebSocket & { onactivity: (() => void) | null };

/** Which way a line's tunnel goes: through a relay (`relaySocket`), or straight to the hub's `/e2e` (`e2eSocket`). */
export type TunnelKind = "relay" | "e2e";

/**
 * The console line for a tunnel that failed to open: its way, close code and error's name, and for this package's own
 * `TunnelError` its words with any address (`scheme://…`) and fragment (`#…`, where a link's key and token go) taken
 * out, at most 200 characters. Any other error (a browser's `SyntaxError`, a `DOMException`) is said by name only: its
 * words are not this package's, and may quote an address.
 */
export function tunnelFailureLine(kind: TunnelKind, code: number, e: unknown): string {
  const raw = e instanceof Error ? e.name : typeof e;
  const name = /^[A-Za-z][A-Za-z0-9_]{0,39}$/.test(raw) ? raw : "Error";
  if (!(e instanceof TunnelError)) return `pill.dev: ${kind} tunnel failed: ${code} ${name}`;
  const said = e.message
    .replace(/[a-z][a-z0-9+.-]*:\/\/\S*/gi, "<address>")
    .replace(/#\S*/g, "<fragment>")
    .slice(0, 200);
  return `pill.dev: ${kind} tunnel failed: ${code} ${name}: ${said}`;
}

/**
 * A WebSocket in shape, over an end-to-end stream through a relay: `open`
 * once the hub has proved its key, each message from the hub a binary
 * `message`, and `close` when the stream ends (with the relay's close code
 * when the relay refused it, such as 4004 when the hub is not connected,
 * 1006 when it turned the dial away at the door with HTTP 429 or 503, and
 * the feed's own code, such as 4001, when the hub closed it).
 * The address it is made with is not dialled: the relay and the hub's key
 * are.
 */
class RelaySocket {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSING = 2;
  static readonly CLOSED = 3;
  readonly CONNECTING = 0;
  readonly OPEN = 1;
  readonly CLOSING = 2;
  readonly CLOSED = 3;

  binaryType: BinaryType = "arraybuffer";
  readyState = 0;
  readonly protocol = "";
  readonly extensions = "";
  bufferedAmount = 0;
  onopen: ((event: Event) => void) | null = null;
  private onMessage: ((event: MessageEvent) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  /** Someone listens for messages now, or nobody will: what waited for that goes on (`heard`). */
  private listening: (() => void) | null = null;
  /**
   * Not a WebSocket's: called for each frame from the hub that opened, a piece of a long message as much as a whole
   * one, so whoever holds the line (`Line`) knows the hub is there while a large answer is still coming in, with no
   * `message` until its last piece.
   */
  onactivity: (() => void) | null = null;
  private tunnel: PillLinkTunnel | null = null;
  private closedOnce = false;
  /** The WebSocket the tunnel is being opened on, until it is open: closed with this one. */
  private outer: WebSocket | null = null;

  /**
   * The most data one sealed frame carries, as the hub agreed (`PLK2`): past 16 KiB through a relay only when the
   * relay announced frames that large, which also says it holds 4 MiB a stream (`pace.ts`). 0 before it opens.
   */
  get fragment(): number {
    return this.tunnel?.fragment ?? 0;
  }

  /**
   * What `RelayLine.early` gave, when it went in the end-to-end hello: the first the hub hears on this socket, not to be
   * sent again.
   */
  get saidEarly(): readonly Uint8Array[] | null {
    return this.tunnel?.saidEarly ?? null;
  }

  /** The hub's Ed25519 key, once it proved it on this socket; null before. */
  get provenKey(): string | null {
    return this.tunnel ? this.hubKey : null;
  }

  get onmessage(): ((event: MessageEvent) => void) | null {
    return this.onMessage;
  }
  set onmessage(handler: ((event: MessageEvent) => void) | null) {
    this.onMessage = handler;
    if (handler) this.listening?.();
  }
  private readonly listeners = new Map<string, Set<Listener>>();

  constructor(
    readonly url: string,
    /** Opens the tunnel; `wanted` says whether this socket still is, not closed by its owner meanwhile. */
    connect: (options: TunnelOptions, wanted: () => boolean) => Promise<PillLinkTunnel>,
    private readonly hubKey: string,
    options: TunnelOptions,
    /** Which way it goes, for a failure said on the console: through a relay, or straight to the hub's `/e2e`. */
    private readonly kind: TunnelKind = "relay",
  ) {
    void this.run(() => connect({ ...options, WebSocket: this.outerClass(options.WebSocket), onFragment: both(options.onFragment, () => this.onactivity?.()) }, () => !this.closedOnce && this.readyState < 2));
  }

  /**
   * The WebSocket class the tunnel dials with: `given`, or the global one, each kept so that `close()` ends a handshake
   * under way, which a tunnel does not do itself. Once this one is closed it makes no more: a hub that refused the
   * version 2 hello is not dialled again with version 1 for nobody.
   */
  private outerClass(given: typeof WebSocket | undefined): typeof WebSocket {
    const dial = (url: string | URL, protocols?: string | string[]): WebSocket => {
      if (this.closedOnce || this.readyState >= 2) throw new TunnelError("the line was closed");
      const Outer = given ?? globalThis.WebSocket;
      return (this.outer = protocols === undefined ? new Outer(url) : new Outer(url, protocols));
    };
    // A constructor that returns an object gives that object: the real socket, not a wrapper.
    return function (url: string | URL, protocols?: string | string[]) {
      return dial(url, protocols);
    } as unknown as typeof WebSocket;
  }

  private fire(type: "open" | "message" | "close" | "error", event: object) {
    const handler = this[`on${type}`] as ((event: never) => void) | null;
    handler?.(event as never);
    for (const listener of this.listeners.get(type) ?? []) listener(event as never);
  }

  addEventListener(type: string, listener: Listener) {
    let set = this.listeners.get(type);
    if (!set) this.listeners.set(type, (set = new Set()));
    set.add(listener);
    if (type === "message") this.listening?.();
  }

  removeEventListener(type: string, listener: Listener) {
    this.listeners.get(type)?.delete(listener);
  }

  /**
   * Resolves once someone listens for messages. A hub that was told the hello early answers before whoever dialled has
   * taken the socket on (`MultiLine` races it first), and a welcome told to nobody would be lost.
   */
  private async heard(): Promise<void> {
    if (this.onMessage || this.listeners.get("message")?.size || this.readyState !== 1) return;
    await new Promise<void>((resolve) => (this.listening = resolve));
    this.listening = null;
  }

  private async run(connect: () => Promise<PillLinkTunnel>) {
    let tunnel: PillLinkTunnel;
    try {
      tunnel = await connect();
    } catch (e) {
      // Closed by its owner while it was being opened: no failure to say, and its `close` is said already.
      if (this.closedOnce || this.readyState >= 2) return;
      const error = e instanceof TunnelError ? e : new TunnelError(String(e));
      // Whoever answered is not the hub with the key this side holds: said apart from a way that did not answer.
      const code = e instanceof HubKeyMismatchError ? E2E_KEY_MISMATCH : unsealedCode(error.code);
      // Said where a developer can see it (a WebView's console, `adb logcat`), never with an address, key or token.
      console.warn(tunnelFailureLine(this.kind, code, e));
      this.ended(code, error.message, true);
      return;
    }
    // The tunnel's to close from here on.
    this.outer = null;
    // Closed by its owner while it was being opened.
    if (this.readyState !== 0) {
      tunnel.close();
      return;
    }
    this.tunnel = tunnel;
    this.readyState = 1;
    this.fire("open", { type: "open" });
    for (;;) {
      let message: Uint8Array | null;
      try {
        message = await tunnel.recv();
      } catch (e) {
        const error = e instanceof TunnelError ? e : new TunnelError(String(e));
        this.ended(unsealedCode(error.code), error.message, true);
        return;
      }
      if (tunnel.saidEarly) await this.heard();
      if (this.readyState !== 1) return;
      if (message === null) {
        // The hub ended the stream on purpose. What it said before that
        // (a `bye`, `paired`) came as frames; the feed's own close code, when
        // not a plain close, leads the reason (`4001 …` for a device whose
        // token no longer opens the hub), and is the close's code here, as
        // it would be on a socket.
        const { code, reason } = closeOf(tunnel.closeReason ?? "");
        this.ended(code, reason, false);
        return;
      }
      this.fire("message", { type: "message", data: ownBuffer(message) });
    }
  }

  private ended(code: number, reason: string, failed: boolean) {
    if (this.closedOnce) return;
    this.closedOnce = true;
    this.readyState = 3;
    this.listening?.();
    if (failed) this.fire("error", { type: "error" });
    this.fire("close", { type: "close", code, reason, wasClean: !failed });
  }

  send(data: ArrayBufferLike | ArrayBufferView | string): void {
    if (this.readyState !== 1 || !this.tunnel) throw new Error("the line through the relay is not open");
    const bytes =
      typeof data === "string"
        ? new TextEncoder().encode(data)
        : ArrayBuffer.isView(data)
          ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
          : new Uint8Array(data as ArrayBuffer);
    this.tunnel.send(bytes);
  }

  close(code = 1000, reason = ""): void {
    if (this.readyState >= 2) return;
    this.readyState = 2;
    this.listening?.();
    this.tunnel?.close(reason);
    try {
      this.outer?.close(1000);
    } catch {
      // closed already
    }
    this.outer = null;
    // As a WebSocket does: the close comes after, not inside, the call.
    setTimeout(() => this.ended(code, reason, false), 0);
  }
}

/**
 * A message as the ArrayBuffer a WebSocket gives: its own, as it is, when it is all of it (one put together from several
 * frames: the tunnel keeps no other hold of it), else a copy of its part (one frame's, which begins after its kind byte).
 */
export function ownBuffer(message: Uint8Array): ArrayBuffer {
  const { buffer, byteOffset, byteLength } = message;
  if (byteOffset === 0 && byteLength === buffer.byteLength) return buffer as ArrayBuffer;
  return buffer.slice(byteOffset, byteOffset + byteLength) as ArrayBuffer;
}

/** Both callbacks, the one given with the options first. */
function both(given: (() => void) | undefined, own: () => void): () => void {
  return given
    ? () => {
        given();
        own();
      }
    : own;
}

/**
 * The close code to say for a stream that ended outside the seal: the outer WebSocket's own close (the relay's, or
 * anyone's on the path of a plain `ws://` way), or a failure on this side. Never 4001, the feed's "the device is not
 * paired", which `Line` takes as the device signed out and the engine as a reason to wipe its copy: the hub says that
 * only inside the seal (its `bye`, or the reason it closes the stream with, read by `closeOf`). Nor none: 1006.
 */
function unsealedCode(code: number): number {
  return !code || code === 4001 ? 1006 : code;
}

/** What a line that is dialled again and again asks of `relaySocket`, beside a stream. */
export interface RelayLine {
  /**
   * The line's first frames, encoded, to say in the end-to-end hello of a hub that reads them there, asked for as each
   * dial is made; null for none. Only a hello and reads: the relay can play them to the hub again
   * (`pill_link/tunnel.ts`, `TunnelOptions.early`). A socket they went on says so (`saidEarly`).
   */
  early?: () => readonly Uint8Array[] | null;
  /** Reads the relay's answer about itself (`learnRelay`): `fetch` by default. */
  fetch?: typeof fetch;
}

/**
 * A WebSocket class whose lines go through the relay to the hub with
 * `target.hubKey`, end to end: what `EngineOptions.socket`, `LineOptions.socket`
 * and `pair`'s `socket` take. The address each is made with is not dialled.
 * What is known of the way (`RelayHint`) shortens each dial; with `line`, the
 * relay is asked for it once one is open.
 */
export function relaySocket(target: RelayTarget, options: TunnelOptions = {}, line?: RelayLine): typeof WebSocket {
  const fixed = { relayUrl: target.relayUrl, hubKey: target.hubKey };
  // As large as the feed takes over a socket, unless told otherwise.
  const bounded: TunnelOptions = { maxMessage: RELAY_MAX_MESSAGE, maxQueued: RELAY_MAX_QUEUED, ...options };
  if ((bounded.maxQueued ?? 0) < (bounded.maxMessage ?? 0)) bounded.maxQueued = bounded.maxMessage;
  const dial = async (options: TunnelOptions, wanted: () => boolean): Promise<PillLinkTunnel> => {
    const now = Date.now();
    const hint = relayHint(fixed);
    const held = !!hint?.noCarry && hint.noCarry > now;
    const early = hint?.early && hint.early.until > now && (hint.early.refused ?? 0) < EARLY_REFUSALS ? hint.early : undefined;
    const to: EarlyKey | undefined = early && { id: base64urlDecode(early.id), key: base64urlDecode(early.key) };
    const tunnel = await PillLinkTunnel.connect(fixed.relayUrl, fixed.hubKey, {
      ...(hint?.region ? { region: hint.region } : {}),
      ...(hint?.hello && !held ? { carry: true } : {}),
      ...(to && line?.early ? { early: { to, messages: line.early } } : {}),
      // A dial its owner closed (a race lost, a wake that dials anew) did not fail to open.
      told: (what) => {
        if (what !== "unopened" || wanted()) dialNews(fixed, what, early?.id);
      },
      ...options,
    });
    if (held) hinted(fixed, { opensWithout: true });
    if (line) void learnRelay(fixed, line.fetch ?? globalThis.fetch.bind(globalThis));
    return tunnel;
  };
  class Through extends RelaySocket {
    constructor(url: string | URL) {
      super(String(url), dial, fixed.hubKey, bounded, "relay");
    }
  }
  return Through as unknown as typeof WebSocket;
}

/**
 * The close code of a line whose other end did not prove the hub's key: the
 * end-to-end handshake's signature did not match the key this side holds.
 * Nothing of this side's went down it.
 */
export const E2E_KEY_MISMATCH = 4403;

/**
 * A WebSocket class whose lines go straight to the hub, end to end, with the
 * pill.link handshake on the hub's own port: each is made with the address
 * of the hub's `/e2e` (`e2eUrlOf`) and opens only once the hub there proved
 * `hubKey`, the hub's Ed25519 key. What `MultiLine` dials a way to the local
 * network with, so nothing of the device's crosses it in the clear.
 */
export function e2eSocket(hubKey: string, options: TunnelOptions = {}): typeof WebSocket {
  const bounded: TunnelOptions = { maxMessage: RELAY_MAX_MESSAGE, maxQueued: RELAY_MAX_QUEUED, handshakeTimeoutMs: 10_000, ...options };
  if ((bounded.maxQueued ?? 0) < (bounded.maxMessage ?? 0)) bounded.maxQueued = bounded.maxMessage;
  class Straight extends RelaySocket {
    constructor(url: string | URL) {
      const at = String(url);
      super(at, (options) => PillLinkTunnel.connectUrl(at, hubKey, options), hubKey, bounded, "e2e");
    }
  }
  return Straight as unknown as typeof WebSocket;
}
