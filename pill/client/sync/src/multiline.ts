// Many ways to one hub, one line (`docs/places.md`, "Many ways in").
//
// `MultiLine` keeps the ways a device was given (`routes.ts`) and hands
// `Line` a WebSocket-shaped socket that, each time `Line` dials, races them
// best first (`local > lan > tailscale > custom > relay`), Happy-Eyeballs
// style: the best way is dialled at once, the next a moment later (or at
// once when one before it fails), and the first to open wins; the others are
// closed, and their checks given up. `Line`'s own waits, pings and goodbyes
// work on it unchanged, and when the line drops the next dial races again:
// that is failover. A way that just dropped goes last for a while, longer
// each time it drops again, so a way that comes and goes cannot keep taking
// the line down.
//
// Nothing of the device's goes down a way before the way proves the hub:
// - a way to the local network, a way the person typed in (`e2e`), or any
//   plain `ws://` way to another machine, opens only through the pill.link end-to-end handshake on the hub's own
//   port (`/e2e`), checked against the hub's Ed25519 key pinned from a
//   welcome over a way already trusted (or the relay key the device was
//   paired by). With no such key it is `unverified` and never dialled; a hub
//   that cannot prove the key is `mismatch`. So no token crosses the network
//   in the clear;
// - any other direct way is asked which hub it is first (`/pill.json`): one
//   that says another hub is `mismatch` and never dialled; one that cannot
//   say yet is `unverified`;
// - a way through a relay is checked end to end by the relay's handshake,
//   against the paired relay key or the pinned Ed25519 key.
// The way the device was paired by (`primary`) is trusted as it always was
// while nothing says which hub to expect. Every welcome says the hub's keys:
// learned from the first, they are pinned, and a later welcome with another
// (or a paired way whose `/pill.json` says another) is `hubKeyChanged`,
// never a silent loop: the person re-pairs, or trusts the new key.
//
// The way that answered last (kept on the device, `LastRoute`) goes first in
// the next race, dialled at once: its socket is opened while its `/pill.json`
// is asked, not after, and the way wins only once both are done and the hub
// it names is the one pinned. Nothing of the device's goes down it before
// then (the hello goes only once the race is won), and a way that now reaches
// another hub is a `mismatch`, as any way's. Not won within `fastWait`
// (400 ms), or failed, the other ways are raced as ever. A relay whose round
// trips are slow (a satellite's WiFi) goes first in every race, and is given
// longer alone: ways that cannot be reached from there would only take up the
// link beside it.
//
// A way through a relay dialled first in its race may say the line's hello
// inside the end-to-end one (`early`): sealed to the hub's key, it is read by
// that hub or by nobody, so nothing goes to a way that is not proved. Only the
// first, given a start on the others: a hello said down every way would have
// the hub begin a catch-up on each. A way tried in the background says none.
//
// While the line is up on a way that is not the best, and the page is shown,
// the better ways are tried now and then in the background. One that answers
// several times in a row (once the line has stayed a while where it is, and
// nothing is in flight) takes the line over make-before-break: the new
// connection is open before the old is closed, and the line never goes
// offline. Choosing a way moves the line the same way.

import { authOf, setAuth } from "./deviceAuth.js";
import type { Welcome } from "./frames.js";
import type { Line, LineState } from "./line.js";
import { RELAY_DIAL_MOST, E2E_KEY_MISMATCH, e2eSocket, hubGaveEarlyKey, relayHint, relaySocket, rememberRelayHint, watchRelayHints } from "./relay.js";
import type { Activity, RelayLine, RelayTarget } from "./relay.js";
import { ROUTE_ORDER, SLOW_ROUTE_RTT, e2eUrlOf, feedOf, isE2eKey, isHubKey, kindOfFeed, mixedContentBlocked, needsE2e, pageIsSecure, pillJsonOf, relayRoute, routeRank, sortRoutes, wayOf } from "./routes.js";
import type { LastRoute, Route, RouteKind, RouteState, RouteStatus } from "./routes.js";

export interface MultiLineOptions {
  /** The way the device was paired by: the line's `url` (a feed), or a relay. Always one of the ways, and the only `primary` one. */
  primary: { url: string; relay?: RelayTarget; kind?: RouteKind };
  /** Every other way the person added (`routesOf` offers them); more come with `setRoutes`. */
  routes?: Route[];
  /** Which hub this is (`hpk_…`), kept from a welcome before. Anything else is ignored. */
  hubKey?: string | null;
  /** The hub's Ed25519 key (43 characters of base64url), kept from a welcome before; the paired relay key when left out. */
  e2eKey?: string | null;
  /** The page is a secure context (plain `ws://` ways to other machines are blocked): `isSecureContext` by default. */
  pageSecure?: boolean;
  /** The WebSocket for direct ways: the global one by default. */
  socket?: typeof WebSocket;
  /** The WebSocket for a way through a relay: `relaySocket` by default. */
  relaySocket?: (target: RelayTarget, options?: undefined, line?: RelayLine) => typeof WebSocket;
  /** The line's first frames, for a relay way to say in its end-to-end hello (`RelayLine.early`). */
  early?: () => readonly Uint8Array[] | null;
  /** The WebSocket for an end-to-end way straight to the hub, given its Ed25519 key: `e2eSocket` by default. */
  e2eSocket?: (hubKey: string) => typeof WebSocket;
  /**
   * Settles which device the hello on a way's socket says it is (`LineOptions.authorise`), once the way proved the hub:
   * given the feed the way goes to, or null through a relay.
   */
  authorise?: (ws: WebSocket, url: string | null) => Promise<void> | null;
  /** Reads a JSON document (`/pill.json`), giving up after `ms` or when `signal` aborts: `fetch` by default. */
  fetchJson?: (url: string, ms: number, signal?: AbortSignal) => Promise<unknown>;
  /** How long after one way the next is dialled, unless the one before fails first. */
  stagger?: number;
  /** The way that answered last (`LastRoute`): dialled first, at once. */
  lastRoute?: LastRoute | null;
  /** How long the way that answered last is given alone before the other ways are raced too: 400 ms by default, and up to 3 s for a relay as slow (`headStart`). */
  fastWait?: number;
  /** A way won a race, or took the line over: kept, to be dialled first next time. */
  won?: (route: LastRoute) => void;
  /** How long a direct way may take to open; a way through a relay is given `RELAY_DIAL_MOST`. */
  dialMost?: number;
  /** How long `/pill.json` may take. */
  verifyMost?: number;
  /** How often better ways are tried in the background while the line is up and the page shown (0: never). */
  upgradeEvery?: number;
  /** How soon better ways are tried after something changed (ways added, a choice let go, the page shown, a line taken on). */
  upgradeSoon?: number;
  /** How long the line stays on a way before a better one may take it over. */
  upgradeAfter?: number;
  /** How many tries in a row a better way must answer before it takes the line over. */
  upgradeWins?: number;
  /** How long a way that just dropped goes last, the first time; it doubles each time it drops again soon after, up to five minutes. */
  dropCooldown?: number;
  /** How long a way that said another hub is left out. */
  mismatchHold?: number;
  /**
   * How long a chosen way waits for nothing to be in flight before the line moves to it anyway, by closing and
   * dialling: 5 s by default, well under the hub's 20 s for a new connection's hello (`hello_within`), so the way
   * proved is still open when the line moves onto it.
   */
  selectWait?: number;
  /** Whether nothing is in flight on the line now (no command, read or page waiting): only then is the line moved. */
  idle?: () => boolean;
  /** A key was learned from a welcome and pinned. */
  learned?: (keys: { hubKey: string | null; e2eKey: string | null }) => void;
  /** The paired hub's key is not the one pinned: the person re-pairs, or trusts the new key. */
  keyChanged?: (changed: HubKeyChanged) => void;
  /** The ways or the one in use changed: say so. */
  changed?: () => void;
  now?: () => number;
}

/** A hub that said another key than the one pinned: which key, the one pinned, the one said, and by which way. */
export interface HubKeyChanged {
  key: "hub_key" | "hub_e2e_key";
  pinned: string;
  said: string;
  routeId: string | null;
  /** It came by the way the device was paired by: no other way is tried until the person decides. */
  primary: boolean;
}

/** What `Status` says of the ways. */
export interface RouteSnapshot {
  activeRouteId: string | null;
  activeRouteKind: RouteKind | null;
  pinnedRouteId: string | null;
  hubKey: string | null;
  e2eKey: string | null;
  routes: RouteStatus[];
}

/** A way that opened, with its socket. */
interface Won {
  ws: WebSocket;
  route: Route;
}

/** One race, until a way opens or every one has failed. */
interface Race {
  done: Promise<Won>;
  cancel(): void;
}

/** What a way's check said. */
type Verdict = { ok: true } | { ok: false; state: RouteState; why: string; said?: string };

/** The longest a background try is given, at most. */
const PROBE_MOST = 10_000;
/**
 * A page shown again this soon after it was hidden (an app switch and straight back) tries no better way at once, while
 * the line is open: the way it is on still works, and a move then is work for nothing the person sees.
 */
export const QUICK_RETURN_MS = 15_000;
/** The longest a way that keeps dropping goes last. */
const COOLDOWN_MOST = 5 * 60_000;
/** How long the way that answered last is given alone, and the longest for a relay whose round trips are slow. */
const FAST_WAIT = 400;
const FAST_WAIT_MOST = 3_000;
/** On a slow relay, better ways are tried in the background this many times less often: each try takes some of the link. */
const SLOW_UPGRADE_TIMES = 4;
/** A way that has not dropped for this long starts its count again. */
const DROPS_FORGOTTEN = 5 * 60_000;

/** `fetch` of a JSON document, given up after `ms` or when `signal` aborts; a redirect is never followed. */
async function fetchJsonOf(url: string, ms: number, signal?: AbortSignal): Promise<unknown> {
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), ms);
  const given = () => stop.abort();
  signal?.addEventListener("abort", given);
  try {
    const res = await fetch(url, { cache: "no-store", signal: stop.signal, credentials: "omit", redirect: "error" });
    if (!res.ok && res.status !== 503) throw new Error(`answered ${res.status}`);
    return await res.json();
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener("abort", given);
  }
}

type Listener = (event: never) => void;

/**
 * The socket `Line` dials with: a race over the ways in the shape of a
 * WebSocket. `open` once one way opened; its messages and its close are
 * this one's. Made around a socket already open (`adopt`), it is open at
 * once and fires nothing: `Line.swap` takes it as it is.
 */
class RaceSocket {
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
  onmessage: ((event: MessageEvent) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  /** The way's own `onactivity` (a relay's or an end-to-end socket's: `relay.ts`), passed on. */
  onactivity: (() => void) | null = null;
  /** The way it went, once open. */
  route: Route | null = null;
  private ws: WebSocket | null = null;

  /** The most data one sealed frame carries on the way this line won (`RelaySocket.fragment`); 0 when not sealed. */
  get fragment(): number {
    return (this.ws as { fragment?: number } | null)?.fragment ?? 0;
  }

  /** The hub's Ed25519 key, where the way proved it end to end (`RelaySocket.provenKey`). */
  get provenKey(): string | null {
    return (this.ws as { provenKey?: string | null } | null)?.provenKey ?? null;
  }

  /** The line's first frames went in the way's end-to-end hello (`RelaySocket.saidEarly`). */
  get saidEarly(): readonly Uint8Array[] | null {
    return (this.ws as { saidEarly?: readonly Uint8Array[] | null } | null)?.saidEarly ?? null;
  }
  private race: Race | null = null;
  private ended = false;
  /** Closed by this side (the line restarting or moving): not a way that dropped. */
  private closing = false;
  private readonly listeners = new Map<string, Set<Listener>>();

  constructor(
    readonly url: string,
    private readonly multi: MultiLine,
    adopt?: Won,
  ) {
    if (adopt) {
      // Only a socket still open is taken: one that closed meanwhile is closed here too, and `Line.swap` refuses it.
      if (adopt.ws.readyState !== 1) {
        this.readyState = 3;
        this.ended = true;
        return;
      }
      this.readyState = 1;
      this.take(adopt);
      return;
    }
    this.race = multi.race();
    void this.race.done.then(
      (won) => {
        this.race = null;
        if (this.readyState !== 0) {
          try {
            won.ws.close(1000, "not needed");
          } catch {
            /* already closed */
          }
          return;
        }
        this.readyState = 1;
        this.take(won);
        this.multi.opened(this, won.route);
        this.fire("open", { type: "open" });
        // Closed between opening and being taken: said now.
        if (won.ws.readyState !== 1) this.end(1006, "the way closed as it opened", true);
      },
      (e: unknown) => {
        this.race = null;
        this.end(1006, e instanceof Error ? e.message : String(e), true);
      },
    );
  }

  private take(won: Won) {
    this.ws = won.ws;
    this.route = won.route;
    setAuth(this, authOf(won.ws));
    won.ws.binaryType = "arraybuffer";
    won.ws.onopen = null;
    won.ws.onmessage = (event: MessageEvent) => this.fire("message", event);
    won.ws.onerror = () => this.fire("error", { type: "error" });
    won.ws.onclose = (event: CloseEvent) => this.end(event.code, event.reason, false);
    if ("onactivity" in won.ws) (won.ws as Activity).onactivity = () => this.onactivity?.();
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
  }

  removeEventListener(type: string, listener: Listener) {
    this.listeners.get(type)?.delete(listener);
  }

  private end(code: number, reason: string, failed: boolean) {
    if (this.ended) return;
    this.ended = true;
    this.readyState = 3;
    this.multi.closed(this, !this.closing && this.route !== null);
    if (failed) this.fire("error", { type: "error" });
    this.fire("close", { type: "close", code, reason, wasClean: !failed });
  }

  send(data: ArrayBufferLike | ArrayBufferView | string): void {
    if (this.readyState !== 1 || !this.ws) throw new Error("no way to the hub is open");
    this.ws.send(data as never);
  }

  close(code = 1000, reason = ""): void {
    if (this.readyState >= 2) return;
    this.readyState = 2;
    this.closing = true;
    if (this.ws) {
      try {
        this.ws.close(code, reason);
      } catch {
        /* already closed */
      }
      // The close event follows from the way's socket.
      return;
    }
    this.race?.cancel();
    this.race = null;
    setTimeout(() => this.end(code, reason, false), 0);
  }

  /** Lets go of the way without a word to its owner: it was moved off. */
  release(why: string) {
    const ws = this.ws;
    this.ended = true;
    this.readyState = 3;
    this.multi.closed(this, false);
    if (!ws) return;
    ws.onmessage = null;
    ws.onclose = null;
    ws.onerror = null;
    if ("onactivity" in ws) (ws as Activity).onactivity = null;
    try {
      ws.close(1000, why.slice(0, 120));
    } catch {
      /* already closed */
    }
  }
}

export class MultiLine {
  private readonly opts: MultiLineOptions;
  private primaryRoute: Route;
  private list: Route[] = [];
  private status = new Map<string, RouteStatus>();
  /** Ways that said another hub, and until when they are left out. */
  private heldUntil = new Map<string, number>();
  /** Ways that dropped while the line was on them: how many times lately, and when last. */
  private drops = new Map<string, { count: number; at: number }>();
  private pinned: string | null = null;
  private key: string | null;
  private e2e: string | null;
  /** The paired hub said another key: nothing more is dialled until the person decides. */
  private changedKey: HubKeyChanged | null = null;
  private line: Line | null = null;
  private activeSocket: RaceSocket | null = null;
  private active: Route | null = null;
  private activeSince = 0;
  /** How many background tries in a row each better way answered. */
  private wins = new Map<string, number>();
  private upgradeTimer: ReturnType<typeof setInterval> | null = null;
  private soonTimer: ReturnType<typeof setTimeout> | null = null;
  private upgrading = false;
  private visible = true;
  /** When the page was last hidden. */
  private hiddenAt = Number.NEGATIVE_INFINITY;
  private stopped = false;
  /** Bumped by each choice of a way: a move to an earlier one is dropped. */
  private choice = 0;
  /** The way that answered last, kept (`won`). */
  private last: LastRoute | null;
  /** The next race dials `last` first: the first race after it was read from the device (a start), not every redial. */
  private fastArmed: boolean;
  /** The line is on a slow link through a relay (`setSlow`). */
  private slow = false;
  private readonly unwatchHints: () => void;

  constructor(opts: MultiLineOptions) {
    this.opts = opts;
    this.key = isHubKey(opts.hubKey) ? opts.hubKey : null;
    const relayKey = opts.primary.relay?.hubKey;
    this.e2e = isE2eKey(opts.e2eKey) ? opts.e2eKey : isE2eKey(relayKey) ? relayKey : null;
    this.primaryRoute = this.primaryOf(opts.primary);
    this.last = opts.lastRoute ?? null;
    this.fastArmed = this.last !== null;
    this.setRoutes(opts.routes ?? [], false);
    this.unwatchHints = watchRelayHints((target) => this.sawHint(target));
  }

  /** A hub that proved `proven` on the line gave the key to say the next hello to: good for every relay way to that hub. */
  gaveEarlyKey(proven: string, said: Welcome["relay_early_key"]): void {
    for (const r of this.list) if (r.relay?.hubKey === proven) hubGaveEarlyKey(r.relay, said);
  }

  /** More is known of a relay's way: kept with it, when it is the way that answered last. */
  private sawHint(target: RelayTarget): void {
    const { last, active } = this;
    if (!last || !active?.relay || active.id !== last.id || active.relay.hubKey !== target.hubKey || active.relay.relayUrl !== target.relayUrl) return;
    this.last = this.answered(active);
    this.opts.won?.(this.last);
  }

  /** The way that answered last, read from the device after this was made: the next race dials it first. */
  remember(route: LastRoute | null): void {
    this.last = route;
    this.fastArmed = route !== null;
  }

  /**
   * Of the ways a race may try, the one that answered last, unless it dropped lately: dialled first and at once, its
   * socket opened while it is checked (`attempt`'s `together`). A slow relay goes first in every race, one drop lately
   * or none: a satellite link drops now and then, and nothing better is in reach. Dropping again and again it goes last,
   * as any way does, so it cannot keep the line from one that holds.
   */
  private fastRoute(list: Route[]): Route | null {
    const last = this.last;
    const slow = this.slowLast() !== null;
    if (!last || !(this.fastArmed || slow)) return null;
    this.fastArmed = false;
    const route = list.find((r) => r.id === last.id && r.url === last.url && r.kind === last.kind);
    if (!route) return null;
    if (this.cooldown(route) > 0 && !(slow && (this.drops.get(route.id)?.count ?? 0) <= 1)) return null;
    return route;
  }

  /** The round trip of the way that answered last, when it is a relay whose round trips are slow. */
  private slowLast(): number | null {
    const rtt = this.last?.kind === "relay" ? this.last.rttMs : undefined;
    return typeof rtt === "number" && Number.isFinite(rtt) && rtt > SLOW_ROUTE_RTT ? rtt : null;
  }

  /** How long the way dialled first is given alone: a relay whose round trips are slow, long enough for one of them. */
  private headStart(): number {
    if (this.opts.fastWait !== undefined) return this.opts.fastWait;
    const rtt = this.slowLast();
    return rtt === null ? FAST_WAIT : Math.min(FAST_WAIT_MOST, Math.max(FAST_WAIT, Math.round(rtt * 1.5)));
  }

  /** The round trip on the way in use, as the line measures it: kept with the way (`LastRoute.rttMs`) while it is a slow relay's. */
  sawRtt(ms: number): void {
    const last = this.last;
    if (!last || !this.active || this.active.id !== last.id) return;
    const was = this.slowLast() !== null;
    const { rttMs: _, ...rest } = last;
    const slow = last.kind === "relay" && ms > SLOW_ROUTE_RTT;
    this.last = slow ? { ...rest, rttMs: Math.round(ms) } : rest;
    if (was !== slow) this.opts.won?.(this.last);
  }

  /** Whether the line is on a slow link through a relay: better ways are tried in the background less often then. */
  setSlow(slow: boolean): void {
    if (slow === this.slow) return;
    this.slow = slow;
    if (!this.upgradeTimer) return;
    clearInterval(this.upgradeTimer);
    this.upgradeTimer = null;
    this.startUpgrades();
    // Back on a quick link, a better way may be in reach again: not only at the next try.
    if (!slow) this.soon();
  }

  private now(): number {
    return (this.opts.now ?? Date.now)();
  }

  private primaryOf(p: MultiLineOptions["primary"]): Route {
    if (p.relay) return relayRoute(p.relay.relayUrl, p.relay.hubKey, undefined, true);
    const kind = p.kind ?? kindOfFeed(p.url);
    return { id: `${kind}:${p.url}`, kind: kind === "relay" ? "custom" : kind, url: p.url, primary: true };
  }

  /** The WebSocket `Line` dials with: each dial races the ways. */
  socketClass(): typeof WebSocket {
    const multi = this;
    class Racing extends RaceSocket {
      constructor(url: string | URL) {
        super(String(url), multi);
      }
    }
    return Racing as unknown as typeof WebSocket;
  }

  /** The line it races for: moved make-before-break when a better way answers. */
  attach(line: Line): void {
    this.line = line;
    this.startUpgrades();
  }

  /**
   * The line is open already, on a socket of its own (the ways came after it
   * connected): that socket is taken as the paired way's, so the line is not
   * dropped to race, and better ways are tried soon.
   */
  adopt(): void {
    if (this.stopped || !this.line?.open || this.active) return;
    const paired = this.list.find((r) => r.primary) ?? this.primaryRoute;
    this.active = paired;
    this.activeSocket = null;
    this.activeSince = this.now();
    // Its round trip is kept with it once measured (`sawRtt`).
    this.last = this.answered(paired);
    this.set(paired, "ok");
    this.changed();
    this.soon();
  }

  /**
   * How the line stands. Open on a socket of its own (it was still dialling when the ways came): that socket is
   * taken as the paired way's. Once it is not open, a socket it held of its own is gone: a drop of the paired way,
   * unless the hub is updating or this side closed it on purpose.
   */
  lineState(state: LineState): void {
    if (state === "open") {
      if (this.activeSocket === null && this.active === null) this.adopt();
      return;
    }
    if (this.activeSocket !== null || !this.active) return;
    if (!this.line?.updating && !this.line?.closingOnPurpose) this.dropped(this.active);
    this.active = null;
    this.changed();
  }

  /** The longest one dial may take: every way, staggered, the slowest last. */
  dialMost(): number {
    const ways = Math.max(1, this.list.length);
    const slowest = this.list.some((r) => r.kind === "relay") ? RELAY_DIAL_MOST : this.opts.dialMost ?? 10_000;
    return slowest + (this.opts.verifyMost ?? 3_000) + (this.opts.stagger ?? 250) * ways;
  }

  get hubKey(): string | null {
    return this.key;
  }

  get e2eKey(): string | null {
    return this.e2e;
  }

  /** The paired hub said another key than the one pinned, and the person has not decided yet. */
  get keyChanged(): HubKeyChanged | null {
    return this.changedKey;
  }

  /** The feed the line is on now, when it is a direct way. */
  activeFeed(): string | null {
    return this.active && this.active.kind !== "relay" ? this.active.url : null;
  }

  /**
   * The ways the person added. The paired way stays among them, and is the
   * only `primary` one, whatever a route given says; a way given twice (a
   * relay by its origin and key, any other by its feed) is kept once. A
   * direct way is kept as its feed (`feedOf`: an `http://` address becomes
   * `ws://`, so it is held to the end-to-end handshake as any plain way is);
   * one of another scheme, or of no known kind, is left out. The line on a
   * way no longer given moves; a better way given is tried soon.
   */
  setRoutes(routes: readonly Route[], restart = true): void {
    const seen = new Map<string, Route>();
    const ways = new Set<string>();
    const primaryWay = wayOf(this.primaryRoute);
    const ranked = new Map(this.list.map((r) => [r.id, routeRank(r)]));
    let better = false;
    for (const r of routes) {
      if (!r || typeof r.url !== "string" || !ROUTE_ORDER.includes(r.kind)) continue;
      if (r.kind === "relay" && !isRelayTarget(r.relay)) continue;
      const route: Route = { ...r };
      delete route.primary;
      if (route.kind !== "relay") {
        try {
          route.url = feedOf(route.url);
        } catch {
          continue; // not a hub's address
        }
      }
      if (!route.id) route.id = `${route.kind}:${route.url}`;
      const way = wayOf(route);
      if (way === primaryWay) {
        route.primary = true;
        if (this.primaryRoute.relay) route.relay = this.primaryRoute.relay;
      }
      if (ways.has(way) || seen.has(route.id)) continue;
      ways.add(way);
      seen.set(route.id, route);
    }
    if (!ways.has(primaryWay)) seen.set(this.primaryRoute.id, this.primaryRoute);
    this.list = sortRoutes([...seen.values()]);
    for (const id of [...this.status.keys()]) if (!seen.has(id)) this.status.delete(id);
    for (const r of this.list) {
      const s = this.status.get(r.id);
      if (!s) this.status.set(r.id, this.fresh(r));
      else if (r.primary) s.primary = true;
      else delete s.primary;
    }
    if (this.pinned && !seen.has(this.pinned)) this.pinned = null;
    this.markBlocked();
    if (this.active) {
      const still = this.list.find((r) => wayOf(r) === wayOf(this.active!));
      if (still) this.active = still;
      else if (restart && this.line) {
        this.active = null;
        this.line.restart("the way in use was taken away");
      }
    }
    // A way new, or put higher than it was, now above the one in use: tried soon.
    const inUse = this.active ? routeRank(this.active) : ROUTE_RANK_NONE;
    for (const r of this.list) {
      const was = ranked.get(r.id);
      if (r.id !== this.active?.id && routeRank(r) < inUse && (was === undefined || was !== routeRank(r))) better = true;
    }
    this.changed();
    if (better) this.soon();
  }

  private fresh(r: Route): RouteStatus {
    return { id: r.id, kind: r.kind, url: r.url, state: "idle", ...(r.primary ? { primary: true } : {}) };
  }

  private secure(): boolean {
    return this.opts.pageSecure ?? pageIsSecure();
  }

  private markBlocked() {
    for (const r of this.list) {
      const s = this.status.get(r.id)!;
      if (mixedContentBlocked(r, this.secure())) {
        s.state = "blocked";
        s.why = "a plain ws:// way to another machine is refused by a secure page";
      } else if (s.state === "blocked") {
        s.state = "idle";
        delete s.why;
      }
    }
  }

  /**
   * The page is shown or hidden: hidden, nothing is tried in the background (the line itself stays as it is); shown
   * again, better ways are tried soon. Back within `QUICK_RETURN_MS` (an app switch and straight back) on a line still
   * open, nothing is tried before the usual interval; a line not open is dialled at once all the same.
   */
  setVisible(visible: boolean): void {
    if (visible === this.visible) return;
    this.visible = visible;
    if (!visible) {
      this.hiddenAt = this.now();
      this.stopUpgrades();
      return;
    }
    this.startUpgrades();
    if (this.now() - this.hiddenAt < QUICK_RETURN_MS && this.line?.open) return;
    this.soon();
  }

  /**
   * Use only this way (`null`: every way again, best first). An open line
   * moves to it make-before-break: the chosen way is dialled and proved
   * first, and the line moves once nothing is in flight (or, after
   * `selectWait`, by closing and dialling it). A way that cannot be reached
   * leaves the line where it is, saying why. With `dial` false (the device's copy not yet read) the choice is only kept:
   * the first dial races it.
   */
  select(id: string | null, dial = true): void {
    if (id !== null && !this.list.some((r) => r.id === id)) throw new Error(`no way ${id}`);
    const again = id !== null && this.pinned === id;
    this.pinned = id;
    this.wins.clear();
    const choice = ++this.choice;
    this.changed();
    if (id === null) {
      this.soon();
      return;
    }
    if (this.active?.id === id || !this.line || !dial) return;
    if (!this.line.open) {
      // Not open: the next dial races the chosen way alone, now; one begun a moment ago on other ways is begun again.
      // The same way chosen again (a choice put back) races it already: a dial begun a moment ago is left to finish.
      this.line.nudge(again ? "wake" : "chosen");
      return;
    }
    void this.moveTo(id, choice);
  }

  private async moveTo(id: string, choice: number): Promise<void> {
    const route = this.list.find((r) => r.id === id);
    if (!route || this.stopped) return;
    let ws: WebSocket;
    try {
      ws = await this.attempt(route, new Set(), () => this.stopped || choice !== this.choice, Math.min(PROBE_MOST, this.opts.dialMost ?? PROBE_MOST));
    } catch {
      return; // its state says why; the line stays where it is
    }
    // The way proved is held open, saying nothing, while the line waits for nothing to be in flight; the hub closes
    // a connection that has not said hello in time, or the way may drop: the wait ends the moment it closes.
    let gone = ws.readyState !== 1;
    let wake: (() => void) | null = null;
    ws.onclose = () => {
      gone = true;
      wake?.();
    };
    const wait = this.opts.selectWait ?? 5_000;
    const until = this.now() + wait;
    const current = () => choice === this.choice && !this.stopped;
    while (!gone && !(this.opts.idle?.() ?? true) && this.now() < until && current()) {
      await new Promise<void>((resolve) => {
        const timer = setTimeout(() => {
          wake = null;
          resolve();
        }, Math.min(200, wait));
        wake = () => {
          clearTimeout(timer);
          wake = null;
          resolve();
        };
      });
    }
    ws.onclose = null;
    if (!current() || this.active?.id === id) {
      closeQuietly(ws, "not needed");
      return;
    }
    if (!gone && (this.opts.idle?.() ?? true) && this.takeOver(route, ws)) return;
    // Still busy, the way proved closed, or the line closed meanwhile: dial the chosen way afresh.
    closeQuietly(ws, "not needed");
    this.line?.restart("moving to the chosen way");
  }

  /** Moves the open line onto `ws`, already open on `route`: open first, then the old closed. A socket no longer open is refused. */
  private takeOver(route: Route, ws: WebSocket): boolean {
    if (!this.line?.open || ws.readyState !== 1) return false;
    const old = this.activeSocket;
    const taken = new RaceSocket(route.url, this, { ws, route });
    if (!this.line.swap(taken as unknown as WebSocket)) {
      taken.release("not moved");
      return false;
    }
    this.opened(taken, route);
    old?.release(`moved to a better way (${route.kind})`);
    this.wins.clear();
    return true;
  }

  /** How long a way that dropped lately goes last, from now; zero once it may go first again. */
  private cooldown(route: Route): number {
    const drop = this.drops.get(route.id);
    if (!drop) return 0;
    const now = this.now();
    if (now - drop.at > DROPS_FORGOTTEN) {
      this.drops.delete(route.id);
      return 0;
    }
    const length = Math.min(COOLDOWN_MOST, (this.opts.dropCooldown ?? 30_000) * 2 ** Math.max(0, drop.count - 1));
    return Math.max(0, drop.at + length - now);
  }

  private dropped(route: Route) {
    const drop = this.drops.get(route.id);
    const recent = drop && this.now() - drop.at <= DROPS_FORGOTTEN;
    this.drops.set(route.id, { count: recent ? drop.count + 1 : 1, at: this.now() });
  }

  /** Why a way cannot be tried now, if it cannot: what proves the hub on it is not known yet. */
  private unusable(r: Route): string | null {
    if (r.kind === "relay") {
      if (r.primary) return null;
      if (!this.e2e) return "waiting to learn the hub's key from a welcome";
      return r.relay?.hubKey === this.e2e ? null : "a relay way to another hub's key";
    }
    if (needsE2e(r)) return this.e2e ? null : "waiting to learn the hub's key from a welcome over a way already trusted";
    if (!r.primary && !this.key && !this.e2e) return "waiting to learn which hub this is from its first welcome";
    return null;
  }

  /**
   * The ways a race may try now, best first, a way that dropped lately last:
   * none blocked, left out, or with nothing known yet to prove the hub on it.
   * While the paired hub's key changed undecided, none.
   */
  private candidates(): Route[] {
    if (this.changedKey?.primary) return [];
    const now = this.now();
    const pool = this.pinned ? this.list.filter((r) => r.id === this.pinned) : this.list;
    const usable = pool.filter((r) => {
      if (mixedContentBlocked(r, this.secure())) return false;
      const held = this.heldUntil.get(r.id);
      if (held !== undefined && held > now) return false;
      if (held !== undefined) this.heldUntil.delete(r.id);
      const why = this.unusable(r);
      if (why) {
        this.set(r, "unverified", why);
        return false;
      }
      return true;
    });
    return [...usable.filter((r) => this.cooldown(r) === 0), ...usable.filter((r) => this.cooldown(r) > 0)];
  }

  private set(route: Route, state: RouteState, why?: string, rttMs?: number) {
    const s = this.status.get(route.id);
    if (!s) return;
    if (s.state === state && s.why === why && rttMs === undefined && (state === "trying" || state === "idle" || state === "unverified")) return;
    s.state = state;
    if (why) s.why = why;
    else delete s.why;
    if (rttMs !== undefined) s.rttMs = Math.round(rttMs);
    if (state !== "trying" && state !== "idle") s.checkedAt = this.now();
    this.changed();
  }

  /** Checks a way before anything of the device's goes down it (see the top of this file). */
  private async verify(route: Route, signal?: AbortSignal): Promise<Verdict> {
    const why = this.unusable(route);
    if (why) return { ok: false, state: "unverified", why };
    // A relay's handshake, or the end-to-end handshake straight to the hub, proves the key itself.
    if (route.kind === "relay" || needsE2e(route)) return { ok: true };
    // The paired way, when nothing says which hub to expect: as it always was.
    if (route.primary && !this.key) return { ok: true };
    let said: Record<string, unknown> | null = null;
    try {
      const got = await (this.opts.fetchJson ?? fetchJsonOf)(pillJsonOf(route.url), this.opts.verifyMost ?? 3_000, signal);
      said = got && typeof got === "object" ? (got as Record<string, unknown>) : null;
    } catch (e) {
      if (route.primary) return { ok: true };
      return { ok: false, state: "failed", why: `its /pill.json did not answer: ${e instanceof Error ? e.message : String(e)}` };
    }
    if (said?.restarting === true && !route.primary) return { ok: false, state: "failed", why: "the hub there is restarting" };
    const hubKey = isHubKey(said?.hub_key) ? said.hub_key : null;
    const relayKey = isE2eKey(said?.relay_hub_key) ? said.relay_hub_key : null;
    if (hubKey && this.key) return hubKey === this.key ? { ok: true } : { ok: false, state: "mismatch", why: "it is another hub", said: hubKey };
    if (hubKey && this.e2e && relayKey) return relayKey === this.e2e ? { ok: true } : { ok: false, state: "mismatch", why: "it is another hub" };
    if (route.primary) return { ok: true };
    return { ok: false, state: "unverified", why: "the hub there does not say which hub it is" };
  }

  /** The WebSocket a way is dialled with, and the address it is made with. */
  private socketFor(route: Route, first: boolean): { Socket: typeof WebSocket; url: string } {
    if (route.kind === "relay" && route.relay) {
      const line: RelayLine = first && this.opts.early ? { early: this.opts.early } : {};
      return { Socket: (this.opts.relaySocket ?? relaySocket)(route.relay, undefined, line), url: route.url };
    }
    if (needsE2e(route)) return { Socket: (this.opts.e2eSocket ?? e2eSocket)(this.e2e!), url: e2eUrlOf(route.url) };
    return { Socket: this.opts.socket ?? WebSocket, url: route.url };
  }

  /**
   * Dials one way: checked, then opened; `together`, opened while it is checked (the way that answered last). Either
   * way it resolves only once both are done, with it open, so nothing goes down a way before it proves the hub; a
   * socket opened for a way whose check fails is closed unused. `aborted` stops it between steps. `first`: the first of
   * a race for the line, which may say the line's hello early.
   */
  private async attempt(route: Route, sockets: Set<WebSocket>, aborted: () => boolean, most?: number, signal?: AbortSignal, together = false, first = false): Promise<WebSocket> {
    const t0 = this.now();
    this.set(route, "trying");
    const refuse = (verdict: Verdict & { ok: false }): Error => {
      if (verdict.state === "mismatch") this.mismatched(route, verdict.why, "hub_key", verdict.said);
      else this.set(route, verdict.state, verdict.why);
      return new Error(verdict.why);
    };
    let ws: WebSocket;
    if (together) {
      const opening = this.open(route, sockets, aborted, most, first);
      const checked = this.verify(route, signal).then((verdict) => {
        if (verdict.ok || aborted()) return;
        // Not the hub (or not known to be): the socket, open or opening, is closed with nothing sent down it.
        opening.then(
          (open) => {
            sockets.delete(open);
            closeQuietly(open, "not the hub");
          },
          () => {},
        );
        throw refuse(verdict);
      });
      [, ws] = await Promise.all([checked, opening]);
    } else {
      const verdict = await this.verify(route, signal);
      if (aborted()) throw new Error("not needed");
      if (!verdict.ok) throw refuse(verdict);
      ws = await this.open(route, sockets, aborted, most, first);
    }
    // Only now that the way proved the hub: a proof, or an access token, is the device's word.
    const settling = aborted() ? null : this.opts.authorise?.(ws, route.kind === "relay" ? null : route.url);
    if (settling) {
      try {
        await settling;
      } catch (e) {
        sockets.delete(ws);
        closeQuietly(ws, "the device could not be told");
        throw e;
      }
    }
    if (aborted()) {
      sockets.delete(ws);
      closeQuietly(ws, "not needed");
      throw new Error("not needed");
    }
    this.set(route, "ok", undefined, this.now() - t0);
    return ws;
  }

  /** Opens a way's socket. Resolves with it open; nothing is sent down it here, but what the `first` says early. */
  private open(route: Route, sockets: Set<WebSocket>, aborted: () => boolean, most?: number, first = false): Promise<WebSocket> {
    const { Socket, url } = this.socketFor(route, first);
    const within = most ?? (route.kind === "relay" ? RELAY_DIAL_MOST : this.opts.dialMost ?? 10_000);
    return new Promise<WebSocket>((resolve, reject) => {
      let ws: WebSocket;
      try {
        ws = new Socket(url);
      } catch (e) {
        reject(new Error(`it could not be dialled: ${(e as Error).message}`));
        return;
      }
      ws.binaryType = "arraybuffer";
      sockets.add(ws);
      let settled = false;
      const fail = (why: string, code?: number) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        sockets.delete(ws);
        const error = new Error(why) as Error & { code?: number };
        if (code !== undefined) error.code = code;
        reject(error);
      };
      const timer = setTimeout(() => {
        fail("it did not answer in time");
        closeQuietly(ws, "too slow");
      }, within);
      ws.onopen = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        resolve(ws);
      };
      ws.onerror = () => {
        /* the close follows */
      };
      ws.onclose = (event: CloseEvent) => fail(event.reason || `closed (${event.code})`, event.code);
    }).catch((e: Error & { code?: number }) => {
      // The end-to-end handshake was answered by something that is not the hub with the pinned key.
      if (e.code === E2E_KEY_MISMATCH && !aborted()) {
        this.mismatched(route, "it could not prove the hub's key", "hub_e2e_key");
        throw new Error("it could not prove the hub's key");
      }
      throw e;
    });
  }

  /** A way proved to be another hub: left out a while; the paired way's says the hub's key changed. */
  private mismatched(route: Route, why: string, key: HubKeyChanged["key"], said?: string) {
    this.heldUntil.set(route.id, this.now() + (this.opts.mismatchHold ?? 5 * 60_000));
    this.set(route, "mismatch", why);
    const pinned = key === "hub_key" ? this.key : this.e2e;
    if (route.primary && pinned && said) this.keyChange({ key, pinned, said, routeId: route.id, primary: true });
  }

  private keyChange(changed: HubKeyChanged) {
    if (this.changedKey) return;
    this.changedKey = changed;
    this.opts.keyChanged?.(changed);
    this.changed();
  }

  /** Races the ways best first, each `stagger` after the one before or at once when one fails; the first open wins. */
  race(): Race {
    const list = this.candidates();
    // What the device kept of the relay the line was last on.
    const kept = this.last?.relay && list.find((r) => r.id === this.last!.id)?.relay;
    if (kept) rememberRelayHint(kept, this.last!.relay);
    // The way that answered last goes first, alone for `fastWait`, opened while it is checked.
    const fast = this.fastRoute(list);
    if (fast) {
      list.splice(list.indexOf(fast), 1);
      list.unshift(fast);
    }
    const sockets = new Set<WebSocket>();
    const checks = new AbortController();
    const tried: Route[] = [];
    let finished = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let next = 0;
    let running = 0;
    const failures: string[] = [];
    let settle!: { resolve: (won: Won) => void; reject: (e: Error) => void };
    const done = new Promise<Won>((resolve, reject) => (settle = { resolve, reject }));
    const finish = (won: Won | Error) => {
      if (finished) return;
      finished = true;
      if (timer) clearTimeout(timer);
      timer = null;
      checks.abort();
      for (const ws of sockets) if (won instanceof Error || ws !== won.ws) closeQuietly(ws, "another way answered first");
      sockets.clear();
      // Ways still being checked or dialled: not tried to the end, so not left `trying`.
      const why = won instanceof Error ? "the dial was given up" : "another way answered first";
      for (const r of tried) if (this.status.get(r.id)?.state === "trying") this.set(r, "idle", why);
      if (won instanceof Error) settle.reject(won);
      else settle.resolve(won);
    };
    const launch = () => {
      if (timer) clearTimeout(timer);
      timer = null;
      if (finished) return;
      if (next >= list.length) {
        if (running === 0) finish(new Error(this.noWay(failures)));
        return;
      }
      const route = list[next++]!;
      tried.push(route);
      running++;
      const isFast = fast === route;
      this.attempt(route, sockets, () => finished, undefined, checks.signal, isFast, tried.length === 1).then(
        (ws) => {
          running--;
          if (finished) {
            closeQuietly(ws, "another way answered first");
            return;
          }
          finish({ ws, route });
        },
        (e: unknown) => {
          running--;
          if (finished) return;
          const why = e instanceof Error ? e.message : String(e);
          failures.push(`${route.kind}: ${why}`);
          if (this.status.get(route.id)?.state === "trying") this.set(route, "failed", why);
          // One failed: the next goes now rather than after its wait.
          launch();
        },
      );
      if (next < list.length) timer = setTimeout(launch, isFast ? this.headStart() : (this.opts.stagger ?? 250));
    };
    if (list.length === 0) queueMicrotask(() => finish(new Error(this.noWay(failures))));
    else launch();
    return { done, cancel: () => finish(new Error("the dial was given up")) };
  }

  private noWay(failures: string[]): string {
    if (this.changedKey?.primary) return "the hub this device was paired with now says another key: pair again, or trust the new key";
    if (failures.length) return `no way reached the hub (${failures.join("; ")})`;
    // Every way left out: say why each is.
    const held = this.list.map((r) => `${r.kind}: ${this.status.get(r.id)?.why ?? "left out"}`);
    const why = held.length ? ` (${held.join("; ")})` : "";
    if (this.pinned) return `the chosen way cannot be used now${why}`;
    return `no way to the hub can be used now${why}`;
  }

  /** A race won (or a move made): the line is on `route` now. */
  opened(socket: RaceSocket, route: Route): void {
    this.activeSocket = socket;
    this.active = route;
    this.activeSince = this.now();
    this.wins.delete(route.id);
    this.last = this.answered(route);
    this.opts.won?.(this.last);
    this.changed();
  }

  /** `route` as the way that answered last. The same way as before is as slow as it was until measured again. */
  private answered(route: Route): LastRoute {
    const rtt = this.last?.id === route.id && this.last.url === route.url ? this.last.rttMs : undefined;
    const hint = route.relay ? relayHint(route.relay) : null;
    return { id: route.id, kind: route.kind, url: route.url, hubKey: this.key, at: Date.now(), ...(rtt !== undefined ? { rttMs: rtt } : {}), ...(hint ? { relay: hint } : {}) };
  }

  /** A socket of the line's closed: `dropped` when its way went away, not when the line closed or left it, nor when the hub is updating. */
  closed(socket: RaceSocket, dropped: boolean): void {
    if (socket !== this.activeSocket) return;
    if (dropped && this.active && !this.line?.updating) this.dropped(this.active);
    this.activeSocket = null;
    this.active = null;
    this.changed();
  }

  /**
   * The hub's keys as a welcome said them. Either not known yet is learned
   * and pinned (a malformed one is ignored). One that differs from the one
   * pinned is refused: the reason to close the line, the way it came by left
   * out a while; on the paired way it is `keyChanged`, and no way is tried
   * again until the person decides (`trust`).
   */
  welcome(hubKey: string | undefined | null, e2eKey?: string | undefined | null): string | null {
    const said = { hub_key: isHubKey(hubKey) ? hubKey : null, hub_e2e_key: isE2eKey(e2eKey) ? e2eKey : null };
    const pinned = { hub_key: this.key, hub_e2e_key: this.e2e };
    for (const key of ["hub_key", "hub_e2e_key"] as const) {
      const now = said[key];
      const was = pinned[key];
      if (!now || !was || now === was) continue;
      const route = this.active;
      if (route) {
        this.heldUntil.set(route.id, this.now() + (this.opts.mismatchHold ?? 5 * 60_000));
        this.set(route, "mismatch", "its welcome named another hub");
      }
      if (!route || route.primary) this.keyChange({ key, pinned: was, said: now, routeId: route?.id ?? null, primary: true });
      return `the hub at ${route?.kind ?? "this way"} is another hub than the one this device was paired with`;
    }
    const learned = (!this.key && said.hub_key) || (!this.e2e && said.hub_e2e_key);
    if (!this.key && said.hub_key) this.key = said.hub_key;
    if (!this.e2e && said.hub_e2e_key) this.e2e = said.hub_e2e_key;
    // The way in use answered before the hub's key was known: kept again with it, now its welcome said it.
    if (learned && this.key && this.active && this.last?.id === this.active.id && this.last.hubKey === null) {
      this.last = { ...this.last, hubKey: this.key };
      this.opts.won?.(this.last);
    }
    if (learned) {
      this.opts.learned?.({ hubKey: this.key, e2eKey: this.e2e });
      this.changed();
      this.soon();
    }
    return null;
  }

  /**
   * The person trusts the key the hub says now: it is pinned in place of the old one, and every way may be tried
   * again. `given`: a change caught before this was made (on the line alone), trusted when this caught none itself.
   */
  trust(given?: HubKeyChanged | null): HubKeyChanged | null {
    const changed = this.changedKey ?? given ?? null;
    if (!changed) return null;
    if (changed.key === "hub_key") this.key = changed.said;
    else this.e2e = changed.said;
    this.changedKey = null;
    this.heldUntil.clear();
    for (const r of this.list) if (this.status.get(r.id)?.state === "mismatch") this.set(r, "idle");
    this.opts.learned?.({ hubKey: this.key, e2eKey: this.e2e });
    this.changed();
    return changed;
  }

  // ------------------------------------------------------------- upgrading

  private startUpgrades() {
    const every = (this.opts.upgradeEvery ?? 30_000) * (this.slow ? SLOW_UPGRADE_TIMES : 1);
    if (this.upgradeTimer || every <= 0 || this.stopped || !this.visible) return;
    this.upgradeTimer = setInterval(() => void this.upgrade(), every);
  }

  private stopUpgrades() {
    if (this.upgradeTimer) clearInterval(this.upgradeTimer);
    this.upgradeTimer = null;
    if (this.soonTimer) clearTimeout(this.soonTimer);
    this.soonTimer = null;
  }

  /** Tries better ways soon, as many times in a row as a move needs, while there is one to try and the page is shown. */
  private soon(left = this.opts.upgradeWins ?? 2) {
    if (this.stopped || !this.visible || this.soonTimer || left <= 0) return;
    this.soonTimer = setTimeout(() => {
      this.soonTimer = null;
      void this.upgrade().then((moved) => {
        if (!moved && this.better().length) this.soon(left - 1);
      });
    }, this.opts.upgradeSoon ?? 1_000);
  }

  /** The better ways than the one in use, best first: none while a way is chosen, and none that dropped lately. */
  private better(): Route[] {
    if (!this.active || this.pinned) return [];
    const rank = routeRank(this.active);
    return this.candidates().filter((r) => r.id !== this.active!.id && routeRank(r) < rank && this.cooldown(r) === 0);
  }

  /**
   * Tries the best better way that answers. Answering `upgradeWins` times
   * in a row, with the line a while where it is and nothing in flight, it
   * takes the line over: open first, then the old closed.
   */
  async upgrade(): Promise<boolean> {
    if (this.upgrading || this.stopped || !this.visible || !this.line?.open || !this.active) return false;
    const better = this.better();
    if (!better.length) return false;
    this.upgrading = true;
    try {
      for (const route of better) {
        let ws: WebSocket;
        try {
          ws = await this.attempt(route, new Set(), () => this.stopped || !this.active, Math.min(PROBE_MOST, this.opts.dialMost ?? PROBE_MOST));
        } catch {
          this.wins.delete(route.id);
          continue;
        }
        // Only the best that answered counts: a worse one starts again.
        for (const id of [...this.wins.keys()]) if (id !== route.id) this.wins.delete(id);
        const wins = (this.wins.get(route.id) ?? 0) + 1;
        this.wins.set(route.id, wins);
        const settled = this.now() - this.activeSince >= (this.opts.upgradeAfter ?? 15_000);
        const quiet = this.opts.idle?.() ?? true;
        if (wins >= (this.opts.upgradeWins ?? 2) && settled && quiet && !this.pinned && this.active && routeRank(route) < routeRank(this.active) && this.takeOver(route, ws)) return true;
        closeQuietly(ws, "tried");
        return false;
      }
      return false;
    } finally {
      this.upgrading = false;
    }
  }

  /** Tries every way not in use now (each checked, opened and closed) and then whether the line should move. Nothing once stopped. */
  async probe(): Promise<RouteSnapshot> {
    if (this.stopped) return this.snapshot();
    const now = this.now();
    const tries = this.list
      .filter((r) => r.id !== this.active?.id && !mixedContentBlocked(r, this.secure()))
      .filter((r) => !((this.heldUntil.get(r.id) ?? 0) > now))
      .map(async (r) => {
        try {
          const ws = await this.attempt(r, new Set(), () => this.stopped, Math.min(PROBE_MOST, this.opts.dialMost ?? PROBE_MOST));
          closeQuietly(ws, "tried");
        } catch {
          /* its state says why */
        }
      });
    await Promise.all(tries);
    await this.upgrade();
    return this.snapshot();
  }

  snapshot(): RouteSnapshot {
    return {
      activeRouteId: this.active?.id ?? null,
      activeRouteKind: this.active?.kind ?? null,
      pinnedRouteId: this.pinned,
      hubKey: this.key,
      e2eKey: this.e2e,
      routes: this.list.map((r) => ({ ...this.status.get(r.id)! })),
    };
  }

  private changed() {
    if (!this.stopped) this.opts.changed?.();
  }

  /** Nothing more is tried: the client stopped, or the device was signed out. */
  stop(): void {
    this.stopped = true;
    this.stopUpgrades();
    this.unwatchHints();
  }
}

/**
 * Whether a relay way given names a relay and a hub as one must: the relay's `http(s)` or `ws(s)` address, and the
 * hub's Ed25519 key (43 characters of base64url). Anything else is left out, never dialled, and never throws.
 */
function isRelayTarget(relay: unknown): relay is RelayTarget {
  if (!relay || typeof relay !== "object") return false;
  const { relayUrl, hubKey } = relay as Record<string, unknown>;
  if (typeof relayUrl !== "string" || !isE2eKey(hubKey)) return false;
  try {
    return ["https:", "http:", "wss:", "ws:"].includes(new URL(relayUrl).protocol);
  } catch {
    return false;
  }
}

/** Below every way's rank: nothing is better than no way at all. */
const ROUTE_RANK_NONE = Number.POSITIVE_INFINITY;

function closeQuietly(ws: WebSocket, why: string) {
  try {
    ws.close(1000, why);
  } catch {
    /* already closed */
  }
}
