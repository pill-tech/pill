// The worker's entry: `new Worker(new URL("./worker.js", import.meta.url), { type: "module" })`.
// Its first message says which hub and which device; everything after is
// the page's (`protocol.ts`).

import { IdbDisk, LOAD_FIRST_MIN_MS, LOAD_FIRST_MOST_MS, NoDisk } from "./disk.js";
import type { Disk } from "./disk.js";
import { Engine } from "./engine.js";
import { carryPlain } from "./plainWay.js";
import type { Asks, PlainWay } from "./plainWay.js";
import type { ToPage, ToWorker } from "./protocol.js";
import type { Route } from "./routes.js";

interface Init {
  op: "init";
  url: string;
  token: string;
  name: string;
  offline?: boolean;
  /** When the page began to wait for the engine (`Pill.start`), as `Date.now()` there. */
  startedAt?: number;
  saveEvery?: number;
  project?: string | null;
  appVersion?: string;
  relay?: { relayUrl: string; hubKey: string };
  /** Every way to the hub known now, beside `url` (`routesOf`). */
  routes?: Route[];
  /** Which hub this is (`hpk_…`), as the page kept it from `Status.hubKey`. */
  hubKey?: string;
  /** The hub's Ed25519 key, as the page kept it from `Status.e2eKey`. */
  e2eKey?: string;
  /** Hold a bounded working set rather than every row (`EngineOptions.workingSet`). */
  workingSet?: boolean;
  /** Whether the page is a secure context, as the page reads it (`EngineOptions.pageSecure`). */
  pageSecure?: boolean;
  /** The Android app's bridge to a hub over plain `http` and `ws` (`plainWay.ts`): this worker's own requests take it. */
  plainWay?: PlainWay;
}

const scope = self as unknown as {
  postMessage(message: ToPage): void;
  addEventListener(type: string, fn: (event: MessageEvent) => void): void;
};

let engine: Engine | null = null;
const early: ToWorker[] = [];

/** Words for what went wrong, as the page shows and logs them. */
function words(e: unknown): string {
  if (e instanceof Error) return e.message || e.name;
  return typeof e === "string" ? e : "the engine could not start";
}

/** The engine could not start: the page is told (`Pill.start` fails), never left waiting on a `ready` that never comes. */
function bootFailed(e: unknown) {
  try {
    scope.postMessage({ op: "boot_error", message: words(e) });
  } catch {
    /* the page is gone */
  }
}

scope.addEventListener("message", (event: MessageEvent) => {
  const message = event.data as ToWorker | Init;
  if (message.op === "init") {
    if (engine) return;
    try {
      init(message);
    } catch (e) {
      engine = null;
      bootFailed(e);
    }
    return;
  }
  if (engine) engine.handle(message);
  else early.push(message);
});

/**
 * How much of the page's wait for the engine (`START_TIMEOUT_MS`) is spent, in ms. Counted from when the page says it
 * began (`Init.startedAt`), by the wall clock (`Date.now()`), which both read: this worker's own `performance.now()`
 * leaves out, in Chromium, the time its main script took to fetch (WebKit and Firefox count it), and `timeOrigin`, fixed
 * as each context starts, parts from the page's when the clock is set, or the device sleeps, between the two starts.
 * Never less than this worker's age, should the wall clock be set back meanwhile; that age alone for a page that does
 * not say.
 */
function spentOf(startedAt: number | undefined): number {
  const age = typeof performance !== "undefined" ? performance.now() : 0;
  if (typeof startedAt !== "number" || !Number.isFinite(startedAt)) return age;
  return Math.max(age, Date.now() - startedAt);
}

/**
 * The device's database for this hub; where the browser gives none at all (`indexedDB` missing), a disk that keeps
 * nothing, so the app still starts from the hub alone rather than fail to start.
 *
 * The page's wait for the engine began before this worker had loaded: what that took (`spentOf`) comes off what the
 * launch's read may take, so the time left after the read to start in is the same on a slow device. However much it
 * took, the read is given `LOAD_FIRST_MIN_MS`: a healthy copy is read in less, and is all there is to draw offline.
 */
function diskFor(name: string, startedAt: number | undefined): Disk {
  try {
    return new IdbDisk(name, indexedDB, { loadFirstMostMs: Math.max(LOAD_FIRST_MIN_MS, LOAD_FIRST_MOST_MS - spentOf(startedAt)) });
  } catch {
    return new NoDisk();
  }
}

function init(message: Init) {
  // Before anything is asked: the engine and all it dials with read these globals as they ask.
  if (message.plainWay) carryPlain(self as unknown as Asks, message.plainWay);
  engine = new Engine({
    url: message.url,
    token: message.token,
    disk: diskFor(message.name, message.startedAt),
    post: (m) => scope.postMessage(m),
    ...(message.offline ? { offline: true } : {}),
    ...(message.saveEvery !== undefined ? { saveEvery: message.saveEvery } : {}),
    ...(message.project ? { project: message.project } : {}),
    ...(message.appVersion ? { appVersion: message.appVersion } : {}),
    ...(message.relay ? { relay: message.relay } : {}),
    ...(message.routes ? { routes: message.routes } : {}),
    ...(message.hubKey ? { hubKey: message.hubKey } : {}),
    ...(message.e2eKey ? { e2eKey: message.e2eKey } : {}),
    ...(message.workingSet ? { workingSet: true } : {}),
    ...(typeof message.pageSecure === "boolean" ? { pageSecure: message.pageSecure } : {}),
  });
  const started = engine;
  for (const m of early.splice(0)) started.handle(m);
  // A start that fails before the copy is ready says so; one that fails after (its second read) is the engine's own.
  started.start().catch((e: unknown) => {
    if (started.ready) throw e;
    bootFailed(e);
  });
}

scope.addEventListener("online", () => engine?.handle({ op: "online" }));
