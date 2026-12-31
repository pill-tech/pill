// The ways a device reaches its hub (`docs/places.md`, "Many ways in"): this
// machine, the local network, the tailnet, the owner's own address, and the
// relay. A device may know several at once; `multiline.ts` races them best
// first and keeps the line on the best that answers.
//
// Every way is checked before the device's token goes down it:
// - a way to the local network, a way the person typed in (`e2e`), or any
//   plain `ws://` way to another machine,
//   goes only through the pill.link end-to-end handshake on the hub's own
//   port (`/e2e`), checked against the hub's Ed25519 key the device pinned
//   from a welcome over a way it already trusted: nothing of the device's
//   crosses the network in the clear, and a host posing as the hub cannot
//   answer;
// - any other direct way (https, or this machine) is asked which hub it is
//   first (`/pill.json`'s `hub_key`), and a way that says another hub is
//   never used;
// - a way through a relay is checked end to end by the relay's handshake.

import type { Row } from "./frames.js";
import { relayLineUrl } from "./relay.js";
import type { RelayHint, RelayTarget } from "./relay.js";
import { IPV4, isTailscaleIp } from "./tailnet.js";

export { pageIsSecure } from "./page.js";
export { isTailnetHost, isTailscaleIp } from "./tailnet.js";

/** What kind of way a route is, best first in `ROUTE_ORDER`. */
export type RouteKind = "local" | "lan" | "tailscale" | "custom" | "relay";

/** The tiers, best first: this machine, the local network, the tailnet, the owner's address, the relay. */
export const ROUTE_ORDER: readonly RouteKind[] = ["local", "lan", "tailscale", "custom", "relay"];

/** One way to the hub. */
export interface Route {
  /** Stable while the way is the same: `<kind>:<url>` unless named. */
  id: string;
  kind: RouteKind;
  /** A direct way's feed (`ws://…/`, `wss://…/`); through a relay, the line's name (`relayLineUrl`). */
  url: string;
  /** Through a relay: the relay and the hub's Ed25519 key, checked end to end. */
  relay?: RelayTarget;
  /**
   * The way this device was paired by: trusted as it always was when nothing says which hub to expect. Set only by
   * `MultiLine` itself, from the way it was made with; a route given with it set is not trusted for it.
   */
  primary?: boolean;
  /**
   * Where the person put this way among the others (lower goes first), in place of its kind's tier
   * (`ROUTE_ORDER`). Left out, the tier says; a device that orders its ways gives every way one.
   */
  rank?: number;
  /**
   * Proved end to end on this way, whatever its scheme: dialled only through `/e2e`, against the hub's pinned
   * Ed25519 key, never by its `/pill.json` alone (whose `hub_key` any host can copy). A way the person typed in,
   * rather than one the hub lists, carries it.
   */
  e2e?: boolean;
}

/**
 * The way to a hub that last answered, kept on the device (`IdbDisk`, its `meta`): dialled first, at once, on the next
 * start, its socket opened while its `/pill.json` is asked (`MultiLine`), never used before it proves the hub.
 */
export interface LastRoute {
  id: string;
  kind: RouteKind;
  url: string;
  /** The hub's key pinned when it answered, if one was: what it last proved. */
  hubKey: string | null;
  /** When it answered (milliseconds since 1970). */
  at: number;
  /** A way through a relay whose round trips were slow (`SLOW_ROUTE_RTT`): how long one took, in milliseconds. Left out of any other. */
  rttMs?: number;
  /** A way through a relay: what is known of it, so the next start's first dial is as short as the last one's. Left out of any other. */
  relay?: RelayHint;
}

/** The round trip past which a way through a relay is slow, in milliseconds: it is given longer alone in the next race (`multiline.ts`). */
export const SLOW_ROUTE_RTT = 300;

/** Whether a value read from the device is a `LastRoute`. */
export function isLastRoute(v: unknown): v is LastRoute {
  if (!v || typeof v !== "object") return false;
  const r = v as Record<string, unknown>;
  return typeof r.id === "string" && typeof r.url === "string" && ROUTE_ORDER.includes(r.kind as RouteKind) && (r.hubKey === null || typeof r.hubKey === "string");
}

/**
 * How a way stands, as last tried:
 * - `idle`: not tried yet;
 * - `trying`: being tried now;
 * - `ok`: it answered (and said it is this hub);
 * - `failed`: it did not answer, or answered as no hub;
 * - `blocked`: a plain `ws://` way to another machine from an `https` page, which the browser refuses (mixed content): not tried;
 * - `mismatch`: it said it is another hub: not used, and the device's token never sent down it;
 * - `unverified`: nothing yet says which hub to expect, or the hub there does not say which it is: not used until it does.
 */
export type RouteState = "idle" | "trying" | "ok" | "failed" | "blocked" | "mismatch" | "unverified";

/** A way and how it stands, for `Status.routes`. */
export interface RouteStatus {
  id: string;
  kind: RouteKind;
  url: string;
  state: RouteState;
  primary?: boolean;
  /** How long the last try took to open, in milliseconds. */
  rttMs?: number;
  /** Why it is not used, in a few words. */
  why?: string;
  /** When it was last tried (milliseconds since 1970). */
  checkedAt?: number;
}

/** Where a kind sits in `ROUTE_ORDER`: lower is better. */
export function rankOf(kind: RouteKind): number {
  const at = ROUTE_ORDER.indexOf(kind);
  return at < 0 ? ROUTE_ORDER.length : at;
}

/** Where a way goes first: the place the person gave it (`rank`), else its kind's tier. Lower is better. */
export function routeRank(route: Pick<Route, "kind" | "rank">): number {
  return typeof route.rank === "number" && Number.isFinite(route.rank) ? route.rank : rankOf(route.kind);
}

/** Routes best first (`routeRank`); ways of one rank keep the order given. */
export function sortRoutes(routes: readonly Route[]): Route[] {
  return routes
    .map((route, i) => ({ route, i }))
    .sort((a, b) => routeRank(a.route) - routeRank(b.route) || a.i - b.i)
    .map(({ route }) => route);
}

/**
 * Whether `host` (a URL's `hostname`) is this machine, as the hub reads one (`proto/src/api.rs` `loopback`):
 * exactly `localhost`, `127.0.0.0/8` or `::1`. Nothing else, not `*.localhost` nor `localhost.`: whether those
 * stay on this machine is the resolver's to say (WebKit, Node and a phone's runtime may send them elsewhere).
 */
export function isLoopbackHost(host: string): boolean {
  const h = host.toLowerCase().replace(/^\[|\]$/g, "");
  return h === "localhost" || h === "::1" || /^127\.(25[0-5]|2[0-4]\d|1?\d?\d)\.(25[0-5]|2[0-4]\d|1?\d?\d)\.(25[0-5]|2[0-4]\d|1?\d?\d)$/.test(h);
}

/** The schemes a direct way may be given in: a hub's `http(s)` address, or its feed. */
const DIRECT_SCHEMES = new Set(["http:", "https:", "ws:", "wss:"]);

/** Whether a direct way's address is plain (`ws:`, or `http:`, which a WebSocket dials as `ws:`) to another machine. */
function plainToAnother(url: string): boolean {
  try {
    const u = new URL(url);
    return (u.protocol === "ws:" || u.protocol === "http:") && !isLoopbackHost(u.hostname);
  } catch {
    return false;
  }
}

/** Whether `host` is an address of a private network (`10/8`, `172.16/12`, `192.168/16`, `fd00::/8`), as the hub reads one. */
export function isLanHost(host: string): boolean {
  const h = host.toLowerCase().replace(/^\[|\]$/g, "");
  // `IPV4`: no leading-zero octet (`010.0.0.1` is octal to a URL), so such a host is not one.
  const v4 = IPV4.exec(h);
  if (v4) {
    const [a, b] = [Number(v4[1]), Number(v4[2])];
    return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
  }
  return /^fd[0-9a-f]{2}:/.test(h);
}

/**
 * An address as a person types it, with a scheme: as given when it has one; else plain `http` for this machine, the
 * local network and a Tailscale address (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`, which WireGuard carries encrypted),
 * and `https` for any other. A bare IPv6 address (no `[…]`, no port) is bracketed.
 */
export function withScheme(text: string): string {
  const typed = text.trim();
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(typed)) return typed;
  let host: string;
  let rest = typed;
  if (typed.startsWith("[")) {
    const end = typed.indexOf("]");
    host = end > 0 ? typed.slice(1, end) : typed.slice(1);
  } else {
    const head = typed.split(/[/?#]/)[0] ?? "";
    if ((head.match(/:/g) ?? []).length >= 2 && /^[0-9a-f:.]+$/i.test(head)) {
      host = head;
      rest = `[${head}]${typed.slice(head.length)}`;
    } else {
      host = head.split(":")[0] ?? "";
    }
  }
  const plain = isLoopbackHost(host) || isTailscaleIp(host) || isLanHost(host);
  return `${plain ? "http" : "https"}://${rest}`;
}

/** The feed of a hub address (`http(s)://host[:port][/path]`, or a feed already): `ws(s)://host[:port][/path]/`. Any other scheme throws. */
export function feedOf(base: string): string {
  const u = new URL(base);
  if (!DIRECT_SCHEMES.has(u.protocol)) throw new Error(`not a hub address: ${u.protocol}`);
  u.protocol = u.protocol === "https:" || u.protocol === "wss:" ? "wss:" : "ws:";
  u.hash = "";
  u.search = "";
  if (!u.pathname.endsWith("/")) u.pathname += "/";
  return u.href;
}

/** A feed's `/pill.json` (beside the feed: under its path, if it has one), as plain `http(s)`. */
export function pillJsonOf(feed: string): string {
  const u = new URL(feed);
  u.protocol = u.protocol === "wss:" ? "https:" : u.protocol === "ws:" ? "http:" : u.protocol;
  return new URL("pill.json", u.href.endsWith("/") ? u.href : `${u.href}/`).href;
}

/** The kind a feed's address reads as, when nothing names it: this machine, a private network, the tailnet, or the owner's own. */
export function kindOfFeed(feed: string): RouteKind {
  let host = "";
  try {
    host = new URL(feed).hostname;
  } catch {
    return "custom";
  }
  if (isLoopbackHost(host)) return "local";
  // Before the local network: Tailscale's IPv6 range sits inside `fd00::/8`.
  if (isTailscaleIp(host) || /\.ts\.net\.?$/i.test(host)) return "tailscale";
  if (isLanHost(host)) return "lan";
  return "custom";
}

/**
 * Whether a page loaded over `https` is kept from a way by the browser: a
 * plain `ws://` (or `http://`) line to another machine is mixed content,
 * refused before it is dialled. This machine is a secure context in every browser, so a
 * `ws://` line to it is not.
 */
export function mixedContentBlocked(route: Route, pageSecure: boolean): boolean {
  if (!pageSecure || route.kind === "relay") return false;
  return plainToAnother(route.url);
}

/** Whether `key` is a hub's `hpk_` key as `/pill.json` and a welcome say it: `hpk_` and 20 hex digits. */
export function isHubKey(key: unknown): key is string {
  return typeof key === "string" && /^hpk_[0-9a-f]{20}$/.test(key);
}

/** Whether `key` is a hub's Ed25519 key as a welcome or a relay link names it: 43 characters of unpadded base64url. */
export function isE2eKey(key: unknown): key is string {
  return typeof key === "string" && /^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$/.test(key);
}

/**
 * Whether a way goes only through the end-to-end handshake on the hub's own port (`/e2e`): a way to the local
 * network, one marked `e2e` (typed in by the person), and any plain `ws://` (or `http://`) way to another machine.
 * Never a relay's, and never this machine's.
 */
export function needsE2e(route: Route): boolean {
  if (route.kind === "relay") return false;
  if (route.kind === "lan") return true;
  if (route.e2e === true) {
    try {
      return !isLoopbackHost(new URL(route.url).hostname);
    } catch {
      return true;
    }
  }
  return plainToAnother(route.url);
}

/** Where a feed's end-to-end stream is opened: `/e2e` beside the feed, same scheme. */
export function e2eUrlOf(feed: string): string {
  const u = new URL(feed);
  return new URL("e2e", u.href.endsWith("/") ? u.href : `${u.href}/`).href.replace(/[?#].*$/, "");
}

/** What tells one way from another: a relay's origin and the hub's key for a relay way, the feed for any other. */
export function wayOf(route: Route): string {
  if (route.kind === "relay" && route.relay) {
    let origin = route.relay.relayUrl;
    try {
      origin = new URL(route.relay.relayUrl).origin;
    } catch {
      /* kept as given */
    }
    return `relay|${origin.toLowerCase()}|${route.relay.hubKey}`;
  }
  try {
    return feedOf(route.url);
  } catch {
    return route.url;
  }
}

/** A route of a kind to an address (a hub's `http(s)` base or a feed). */
export function directRoute(kind: Exclude<RouteKind, "relay">, base: string, primary = false): Route {
  const url = feedOf(base);
  return { id: `${kind}:${url}`, kind, url, ...(primary ? { primary: true } : {}) };
}

/** A route through a relay to the hub with this Ed25519 key. */
export function relayRoute(relayUrl: string, hubKey: string, hubId?: string, primary = false): Route {
  const relay = { relayUrl: relayUrl.replace(/\/+$/, ""), hubKey };
  const url = relayLineUrl({ ...relay, ...(hubId ? { hubId } : {}) });
  return { id: `relay:${url}`, kind: "relay", url, relay, ...(primary ? { primary: true } : {}) };
}

/**
 * The ways in the workspace's `connection` (what the hub keeps of how
 * screens reach it) a device may add, best first: the local network's while
 * found and on, the tailnet's while found and on, the owner's own, and the
 * relay while it is on and the hub has said its key; this machine's address
 * only with `local` (the device is the hub's own machine). These are
 * suggestions to offer: nothing is dialled until the person adds one and the
 * page hands it on (`Pill.setRoutes`), so a device sends nothing it was not
 * asked to.
 */
export function routesOf(connection: Row | null | undefined, opts: { local?: boolean } = {}): Route[] {
  const c = (connection ?? {}) as Row;
  const str = (v: unknown) => (typeof v === "string" && v.trim() ? v.trim() : null);
  const on = (part: unknown) => (part as Row | undefined)?.on !== false;
  const out: Route[] = [];
  const add = (kind: Exclude<RouteKind, "relay">, base: string | null) => {
    if (!base) return;
    try {
      out.push(directRoute(kind, base));
    } catch {
      /* not an address: left out */
    }
  };
  if (opts.local) add("local", str(c.local));
  const lan = c.lan as Row | undefined;
  if (on(lan)) add("lan", str(lan?.found));
  const tail = c.tailscale as Row | undefined;
  if (on(tail)) add("tailscale", str(tail?.found));
  add("custom", str(c.custom));
  const relay = c.relay as Row | undefined;
  const hubId = str(relay?.hub_id);
  const hubKey = str(relay?.hub_key);
  if (relay?.on === true && relay?.available !== false && hubId && hubKey) {
    out.push(relayRoute(str(relay.url) ?? "https://pill.link", hubKey, hubId));
  }
  return sortRoutes(out);
}
