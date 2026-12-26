// What this device keeps of its hub under `localStorage["pill.hub"]`, version 2: which hub and which device (as
// version 1 kept them), and every way to the hub the person added (`docs/places.md`, "Many ways in").
//
// Version 1 was `{ url, token, device?, mode?, relayUrl?, hubId?, hubKey? }`: the way the device was paired by and
// its token. The desktop app still writes that shape before a page loads, when nothing is kept yet, without the token,
// which it hands over in memory (`pill/desktop/src/script.rs`). Version 2 keeps every one of those fields where it was, unchanged, so an earlier
// app (a rollback) and the desktop both read it as before, and adds:
// - `v: 2`;
// - `cacheName`: the name of the device's copy (its IndexedDB database), the first `url` it was kept with, never
//   changed by a way added, moved or taken away, so the copy is the same however the device reaches the hub;
// - `routes`: the ways in the person's order, each on or off; the way it was paired by is always one of them, and
//   is never taken away (it is the one way trusted before the hub's key is known);
// - `pinned`: the way the person chose to keep the line on, or null to let the best that answers win;
// - `keys`: the hub's keys as its welcome said them (`hub`: its `hpk_…` key, `e2e`: its Ed25519 key), given back
//   to the sync client at each start so every way is checked against them from the first dial.
//
// Version 1's `hubKey` is the relay's Ed25519 key a pill.link pairing named, and stays that: the welcome's keys go
// under `keys`.

import { directRoute, isE2eKey, isHubKey, kindOfFeed, rankOf, relayRoute, wayOf } from "@pill/sync";
import type { Route, RouteKind } from "@pill/sync";
import type { Config } from "./home/SignIn";

export const HUB_CONFIG_VERSION = 2;

/** One way the person added, as kept. */
export interface SavedRoute {
  id: string;
  kind: RouteKind;
  /** A direct way's feed (`ws(s)://…/`); through a relay, the line's name. */
  url: string;
  /** Through a relay: the relay, the hub's Ed25519 key and the hub's id there. */
  relay?: { relayUrl: string; hubKey: string; hubId?: string };
  /** Off: kept, and never dialled. */
  on: boolean;
  /** The way this device was paired by. */
  paired?: boolean;
  /** Offered by the hub (one click), or typed in. */
  from: "hub" | "manual";
  /**
   * Proved only end to end (`/e2e`, the hub's Ed25519 key): a way typed in that the hub does not list, whose
   * `/pill.json` any host could copy.
   */
  e2e?: boolean;
}

export interface HubConfig extends Config {
  v: number;
  cacheName: string;
  routes: SavedRoute[];
  pinned: string | null;
  keys: { hub?: string; e2e?: string };
}

/** A way's kind in words. */
export const KIND_NAME: Record<RouteKind, string> = { local: "This computer", lan: "Local network", tailscale: "Tailscale", custom: "Your address", relay: "pill.link" };

const KINDS: readonly RouteKind[] = ["local", "lan", "tailscale", "custom", "relay"];
const str = (v: unknown) => (typeof v === "string" ? v : "");

/** The way a version 1 config reaches the hub: at its `url`, or through its relay. */
export function pairedRoute(c: Config): SavedRoute {
  if (c.mode === "relay" && c.relayUrl && c.hubKey) {
    const r = relayRoute(c.relayUrl, c.hubKey, c.hubId);
    return { id: r.id, kind: "relay", url: r.url, relay: { ...r.relay!, ...(c.hubId ? { hubId: c.hubId } : {}) }, on: true, paired: true, from: "hub" };
  }
  let kind: Exclude<RouteKind, "relay"> = "custom";
  try {
    kind = kindOfFeed(c.url) as Exclude<RouteKind, "relay">;
  } catch {
    /* custom */
  }
  try {
    const r = directRoute(kind, c.url);
    return { id: r.id, kind, url: r.url, on: true, paired: true, from: "hub" };
  } catch {
    return { id: `${kind}:${c.url}`, kind, url: c.url, on: true, paired: true, from: "hub" };
  }
}

/** A sync route as kept: on, from where it came. */
export function savedOf(r: Route, from: SavedRoute["from"]): SavedRoute {
  return { id: r.id, kind: r.kind, url: r.url, ...(r.relay ? { relay: { ...r.relay } } : {}), on: true, from, ...(r.e2e === true && r.kind !== "relay" ? { e2e: true } : {}) };
}

/** The sync client's route of a kept way. */
export function routeOf(r: SavedRoute, rank?: number): Route {
  return {
    id: r.id,
    kind: r.kind,
    url: r.url,
    ...(r.relay ? { relay: { relayUrl: r.relay.relayUrl, hubKey: r.relay.hubKey } } : {}),
    ...(rank !== undefined ? { rank } : {}),
    ...(r.e2e === true && !r.paired ? { e2e: true } : {}),
  };
}

/** What tells one kept way from another: the relay's origin and key, or the feed. */
export function wayOfSaved(r: SavedRoute): string {
  return wayOf(routeOf(r));
}

/** One kept way, read back: null when it is not one. */
function routeIn(v: unknown): SavedRoute | null {
  if (!v || typeof v !== "object") return null;
  const r = v as Record<string, unknown>;
  const kind = str(r.kind) as RouteKind;
  if (!KINDS.includes(kind) || !str(r.url) || !str(r.id)) return null;
  let relay: SavedRoute["relay"];
  if (kind === "relay") {
    const x = (r.relay ?? {}) as Record<string, unknown>;
    if (!str(x.relayUrl) || !isE2eKey(x.hubKey)) return null;
    relay = { relayUrl: str(x.relayUrl), hubKey: str(x.hubKey), ...(str(x.hubId) ? { hubId: str(x.hubId) } : {}) };
  }
  return {
    id: str(r.id),
    kind,
    url: str(r.url),
    ...(relay ? { relay } : {}),
    on: r.on !== false,
    ...(r.paired === true ? { paired: true } : {}),
    from: r.from === "manual" ? "manual" : "hub",
    ...(r.e2e === true && kind !== "relay" ? { e2e: true } : {}),
  };
}

/**
 * A kept config, read as version 2: a version 1 config upgraded (its fields as they were, its `url` as the copy's
 * name, its way as the only one), a version 2 one checked (ways that are not ways dropped, the paired way kept,
 * a pin on a way that is off or gone let go, keys that are not keys forgotten). A later version's own fields are
 * kept as they are, but a way of a kind this build does not know is left out: the start never writes a version 2 or
 * later config back (`main.tsx`), so such a way is lost only once this screen writes the config: the person changes
 * the ways here, or trusts the hub's new key, or the welcome says a key not kept yet (`learnKeys`). Null when it is
 * no config at all (no line or no token).
 */
export function migrate(raw: unknown): HubConfig | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const c = raw as Record<string, unknown>;
  if (!str(c.url) || !str(c.token)) return null;
  const base = c as unknown as Config;
  const paired = pairedRoute(base);
  const v = typeof c.v === "number" && c.v > HUB_CONFIG_VERSION ? c.v : HUB_CONFIG_VERSION;
  const routes: SavedRoute[] = [];
  const ways = new Set<string>();
  const ids = new Set<string>();
  const kept = Array.isArray(c.routes) ? c.routes : [];
  for (const one of kept) {
    const r = routeIn(one);
    if (!r) continue;
    const way = wayOfSaved(r);
    // Once each: by where it goes, and by its id (Remove and Pin name a way by its id).
    if (ways.has(way) || ids.has(r.id)) continue;
    ways.add(way);
    ids.add(r.id);
    // Only the way the device was paired by is the paired one, whatever a kept way says; it is always on, and
    // trusted as it was paired.
    if (way === wayOfSaved(paired)) {
      delete r.e2e;
      routes.push({ ...r, paired: true, on: true });
    } else {
      delete r.paired;
      routes.push(r);
    }
  }
  if (!ways.has(wayOfSaved(paired))) routes.unshift(ids.has(paired.id) ? { ...paired, id: `paired:${paired.id}` } : paired);
  const keysIn = (c.keys ?? {}) as Record<string, unknown>;
  const keys: HubConfig["keys"] = {
    ...(isHubKey(keysIn.hub) ? { hub: keysIn.hub } : {}),
    ...(isE2eKey(keysIn.e2e) ? { e2e: keysIn.e2e } : {}),
  };
  const pinned = str(c.pinned);
  return {
    ...(c as object),
    ...base,
    v,
    cacheName: str(c.cacheName) || base.url,
    routes,
    pinned: routes.some((r) => r.id === pinned && r.on) ? pinned : null,
    keys,
  } as HubConfig;
}

/** The ways the sync client races, in the person's order (each its place as `rank`): those on. */
export function routesFor(c: HubConfig): Route[] {
  return c.routes.filter((r) => r.on).map((r, i) => routeOf(r, i));
}

/**
 * Whether the sync client is given the ways at all: more than the paired way is on, one is pinned, or a way on is
 * plain to another machine (a tailnet `http://100.x…` link, say) once the hub's Ed25519 key is kept and
 * this page can do the end-to-end handshake (`canE2e`, WebCrypto). The ways then go through `/e2e`, so the device's
 * token never crosses a plain network if the tailnet is down; only the first dial, which learns the key, is plain.
 * Otherwise the line dials the paired way alone, as it always did (a plain-http browser tab has no WebCrypto).
 */
export function racesWays(c: HubConfig, canE2e: boolean = typeof crypto !== "undefined" && !!crypto.subtle): boolean {
  const on = c.routes.filter((r) => r.on);
  return on.length > 1 || !!c.pinned || (canE2e && !!c.keys.e2e && on.some(plainToAnother));
}

/**
 * Whether a kept way goes end to end (`needsE2e` in `@pill/sync`, read here from what is kept, which never names this
 * machine other than as `local`): the local network, or plain `ws://` / `http://` to another machine. Never a relay's.
 */
function plainToAnother(r: SavedRoute): boolean {
  return r.kind === "lan" || (r.kind !== "local" && r.kind !== "relay" && /^(?:ws|http):/i.test(r.url));
}

/**
 * With a way added where its tier puts it (`ROUTE_ORDER`: this computer, the local network, the tailnet, the
 * owner's address, the relay): before the first kept way of a worse tier, else last. The person moves it from
 * there. Once: a way already kept is turned on instead.
 */
export function addRoute(c: HubConfig, r: SavedRoute): HubConfig {
  const way = wayOfSaved(r);
  const kept = c.routes.find((x) => wayOfSaved(x) === way);
  // Kept and on already: nothing to change (and nothing to write).
  if (kept?.on) return c;
  if (kept) return { ...c, routes: c.routes.map((x) => (x === kept ? { ...x, on: true } : x)) };
  const fresh: SavedRoute = { ...r, on: true };
  delete fresh.paired;
  const at = c.routes.findIndex((x) => rankOf(x.kind) > rankOf(fresh.kind));
  const routes = [...c.routes];
  routes.splice(at < 0 ? routes.length : at, 0, fresh);
  return { ...c, routes };
}

/** With a way taken away: never the paired way, and never the last way. A pin on it is let go. */
export function removeRoute(c: HubConfig, id: string): HubConfig {
  const r = c.routes.find((x) => x.id === id);
  if (!r || r.paired || c.routes.length <= 1) return c;
  return { ...c, routes: c.routes.filter((x) => x.id !== id), pinned: c.pinned === id ? null : c.pinned };
}

/** With a way moved one place up (`-1`) or down (`1`). */
export function moveRoute(c: HubConfig, id: string, by: -1 | 1): HubConfig {
  const at = c.routes.findIndex((x) => x.id === id);
  const to = at + by;
  if (at < 0 || to < 0 || to >= c.routes.length) return c;
  const routes = [...c.routes];
  [routes[at], routes[to]] = [routes[to]!, routes[at]!];
  return { ...c, routes };
}

/** With a way turned on or off: never the paired way off. Off, a pin on it is let go. */
export function setRouteOn(c: HubConfig, id: string, on: boolean): HubConfig {
  const r = c.routes.find((x) => x.id === id);
  if (!r || (r.paired && !on)) return c;
  return { ...c, routes: c.routes.map((x) => (x.id === id ? { ...x, on } : x)), pinned: !on && c.pinned === id ? null : c.pinned };
}

/** With the line kept on this way (`null`: the best that answers). Only a way kept and on. */
export function pinRoute(c: HubConfig, id: string | null): HubConfig {
  if (id !== null && !c.routes.some((x) => x.id === id && x.on)) return c;
  return { ...c, pinned: id };
}

/**
 * With the hub's keys as the sync client says them now (only keys in their shapes; one it does not say is kept). A
 * welcome only fills a key not kept yet: one kept already (another tab may have kept it first) is replaced only when
 * the person trusted the hub's new key (`replace`, `trustHubKey`).
 */
export function learnKeys(c: HubConfig, said: { hubKey?: string | null; e2eKey?: string | null }, replace = false): HubConfig {
  const take = (now: string | undefined, next: string | null | undefined, shaped: boolean) => (shaped && (replace || !now) ? (next as string) : now);
  const hub = take(c.keys.hub, said.hubKey, isHubKey(said.hubKey));
  const e2e = take(c.keys.e2e, said.e2eKey, isE2eKey(said.e2eKey));
  if (hub === c.keys.hub && e2e === c.keys.e2e) return c;
  return { ...c, keys: { ...(hub ? { hub } : {}), ...(e2e ? { e2e } : {}) } };
}

/**
 * The way the line is on, in words, for the health mark: the one the sync client says, else (one way alone) the
 * way the device was paired by; null while the line is not open.
 */
export function viaWords(s: { line?: string; activeRouteKind?: RouteKind | null } | null | undefined, c: HubConfig | null | undefined): string | null {
  if (!s || s.line !== "open") return null;
  const kind = s.activeRouteKind ?? c?.routes.find((r) => r.paired)?.kind ?? null;
  return kind ? KIND_NAME[kind] : null;
}
