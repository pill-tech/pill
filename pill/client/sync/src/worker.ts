// The worker's entry: `new Worker(new URL("./worker.js", import.meta.url), { type: "module" })`.
// Its first message says which hub and which device; everything after is
// the page's (`protocol.ts`).

import { IdbDisk, LOAD_FIRST_MOST_MS, NoDisk } from "./disk.js";
import type { Disk } from "./disk.js";
import { Engine } from "./engine.js";
import type { ToPage, ToWorker } from "./protocol.js";
import type { Route } from "./routes.js";

interface Init {
  op: "init";
  url: string;
  token: string;
  name: string;
  offline?: boolean;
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
 * The device's database for this hub; where the browser gives none at all (`indexedDB` missing), a disk that keeps
 * nothing, so the app still starts from the hub alone rather than fail to start.
 *
 * The page's wait for the engine (`START_TIMEOUT_MS`) began before this worker had loaded: what that took (a worker's
 * `performance.now()` counts from its creation) comes off what the launch's read may take, so the time left after the
 * read to start in is the same on a slow device.
 */
function diskFor(name: string): Disk {
  try {
    const spent = typeof performance !== "undefined" ? performance.now() : 0;
    return new IdbDisk(name, indexedDB, { loadFirstMostMs: Math.max(0, LOAD_FIRST_MOST_MS - spent) });
  } catch {
    return new NoDisk();
  }
}

function init(message: Init) {
  engine = new Engine({
    url: message.url,
    token: message.token,
    disk: diskFor(message.name),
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
