// The Android app's way to a hub over plain `http` and `ws`. Its web view sends nothing in the clear but to the phone
// itself, so a hub on the local network or the tailnet is asked through the app's own bridge on `127.0.0.1`
// (`LoopbackHubBridge.kt`), which goes only where plain traffic may. The bridge is asked in place of the hub as a
// request is made, and nowhere else: every address the app keeps, compares and shows stays the hub's own.

/** Where the bridge listens and what it answers to, for the app's life. */
export interface PlainWay {
  port: number;
  token: string;
}

/** The bridge as the app says it (`PillNative.hubBridgeInfo`), checked; null for anything else. */
export function plainWayOf(v: unknown): PlainWay | null {
  const { port, token } = (v ?? {}) as Record<string, unknown>;
  if (typeof port !== "number" || !Number.isInteger(port) || port < 1 || port > 65535) return null;
  return typeof token === "string" && /^[0-9a-f]{64}$/.test(token) ? { port, token } : null;
}

/** The phone itself, reached with no bridge. */
const HERE = new Set(["127.0.0.1", "localhost"]);

/**
 * The address to ask for `url`: the bridge's for a plain one off this phone, else null (it is asked as it is). Whether
 * plain traffic may go there is the bridge's to say, not this one's: one refused gets no answer the page can read.
 */
export function throughPlainWay(url: string | URL, way: PlainWay): string | null {
  let u: URL;
  try {
    u = new URL(url, (globalThis as { location?: { href?: string } }).location?.href);
  } catch {
    return null;
  }
  if ((u.protocol !== "http:" && u.protocol !== "ws:") || HERE.has(u.hostname)) return null;
  // A user or password would be lost on the way: refused as the web view refuses it.
  if (u.username || u.password) return null;
  return `${u.protocol}//127.0.0.1:${way.port}/h/${way.token}/${u.hostname}:${u.port || "80"}${u.pathname}${u.search}`;
}

/** The globals a request is made with, in a page or a worker. */
export interface Asks {
  fetch: typeof fetch;
  WebSocket: typeof WebSocket;
}

const carried = new WeakSet<object>();

/**
 * From now on every `fetch` and `WebSocket` of `scope` (a page's or a worker's globals; each has its own) takes a plain
 * address through `way`. Once a scope: a second call changes nothing.
 */
export function carryPlain(scope: Asks, way: PlainWay): void {
  if (carried.has(scope)) return;
  carried.add(scope);
  const ask = scope.fetch.bind(scope);
  scope.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
    const request = typeof input === "object" && "url" in input ? input : null;
    const to = throughPlainWay(request ? request.url : (input as string | URL), way);
    if (!to) return ask(input, init);
    return ask(request ? new Request(to, request) : to, init);
  };
  const Socket = scope.WebSocket;
  scope.WebSocket = class extends Socket {
    constructor(url: string | URL, protocols?: string | string[]) {
      const to = throughPlainWay(url, way);
      if (protocols === undefined) super(to ?? url);
      else super(to ?? url, protocols);
      // The hub's address, as asked for: the bridge's token is in no address read back.
      if (to) Object.defineProperty(this, "url", { value: String(url) });
    }
  };
}
