// What the hub says of itself, kept current for the screens that act on it: the line in a word (the health mark),
// and whether a Home thread can run yet (`hub.status`'s `setup`), read again when the line comes back and when a
// harness or an account comes or goes.

import { createEffect, createMemo, createRoot, createSignal, onCleanup, runWithOwner, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import { isForeground, onForegroundEvent } from "../platform/foreground";
import { link, pairedRelay, status, the, useRows } from "../sync";
import { useSharedRows } from "../thread/sharedRows";
import { NO_LATCHES, cutOff, firstSyncRuns, linkWord, nextLatches, showsBackgroundSync, showsFirstSync, syncProgressOf, workspaceKnown } from "./link";
import type { LinkWord, SyncLatches, SyncPhase, SyncProgress } from "./link";

/** How long the line may be down before it is said to be offline rather than reconnecting. */
const LONG_DOWN_MS = 20_000;
/** How long the first connect may take before the first sync's screen says it takes longer than usual. */
const SLOW_MS = 6_000;
/** How long a device holding a copy connects or catches up before it is said: a quick one never flickers. */
const QUIET_MS = 800;

/** A state put up by hand, for the tests, the layout lint and visual checks (`__pill.showSync`). */
export interface SyncPreview extends Partial<Omit<SyncProgress, "phase">> {
  phase: SyncPhase;
  /** The first connect is taking longer than usual. */
  slow?: boolean;
  /** The hub said it is updating. */
  updating?: boolean;
  /** Drawn as a web page would draw it, not the desktop app's window ("Sign in again" offered). */
  web?: boolean;
}

const [preview, setPreview] = createSignal<SyncPreview | null>(null, { ownedWrite: true });

/** Puts a sync state up by hand (null takes it down), as `showUpdating` does the hub's update. Tests and dev only. */
export function showSyncState(p: SyncPreview | null): void {
  setPreview(p ? { ...p } : null);
}

/** Counts "Try again": each starts the wait for the line over, so it says connecting again, not offline. */
const [tries, setTries] = createSignal(0, { ownedWrite: true });

/**
 * "Try again" for a line that does not come: the wait starts over and the line dials now (the sync client's own
 * `online()` when it has one, else the page's `online` event, which it already dials on). A line that stopped
 * dialling for good (not signed out) loads the page again.
 */
export function retryLine(): void {
  setTries((n) => n + 1);
  const s = untrack(status);
  if (s?.line === "stopped" && !s.signedOut && !s.hubKeyChanged) return void location.reload();
  try {
    const p = the() as unknown as { online?: () => void };
    if (typeof p.online === "function") return void p.online();
  } catch {
    // Not started: the event below is all there is.
  }
  window.dispatchEvent(new Event("online"));
}

/** The line and its catch-up, kept current: what every sync word on screen is read from. */
export interface SyncState {
  word: LinkWord;
  progress: SyncProgress;
  /** The first sync's screen covers the app. */
  gate: boolean;
  /** The rest of a sync goes on behind the app: the hairline (and the words in the chrome, `shell/InitialSync.tsx`). */
  background: boolean;
  /** The first connect is taking longer than usual. */
  slow: boolean;
  /** The line has been down a while, or the network its hub needs is gone (`cutOff`). */
  down: boolean;
  /** The hub said it is updating: away on purpose, back by itself. */
  updating: boolean;
  /** Connecting, reconnecting or syncing on a newly paired device, or for a while on one holding a copy: said. */
  lingering: boolean;
  /** What this screen has seen of the sync since it started (`nextLatches`). */
  latches: SyncLatches;
  /** Put up by hand (`showSyncState`). */
  preview: boolean;
  /** Put up by hand as a web page would draw it, whatever window it is in. */
  asWeb: boolean;
}

const PREVIEW_WORD: Record<SyncPhase, LinkWord> = {
  connecting: "Connecting",
  reconnecting: "Reconnecting",
  core: "Syncing",
  first: "Syncing",
  history: "Syncing",
  ready: "Connected",
  offline: "Offline",
};

function fromPreview(p: SyncPreview): SyncState {
  const initial = p.initial ?? (p.phase !== "ready" && p.phase !== "reconnecting");
  const { slow, updating, web, ...given } = p;
  const progress: SyncProgress = {
    rows: 0,
    totalRows: null,
    partRows: 0,
    partTotalRows: null,
    partsDone: 0,
    partsTotal: 4,
    wireBytes: 0,
    startedAt: null,
    viaRelay: false,
    ...given,
    initial,
  };
  const first = p.phase === "history" || p.phase === "ready";
  const latches: SyncLatches = { startedEmpty: initial, hadWholeCopy: !initial, firstSeen: first, caughtUpOnce: p.phase === "ready" || !initial };
  const down = p.phase === "offline";
  const s = { first, caughtUp: p.phase === "ready", line: down ? "offline" : "open", updating: updating ? {} : undefined };
  return {
    word: updating ? "Reconnecting" : PREVIEW_WORD[p.phase],
    progress,
    gate: showsFirstSync(progress, { ...s, updating: undefined }, latches),
    background: showsBackgroundSync(progress, s, latches, { down, catching: !initial && p.phase !== "ready" }),
    slow: !!slow,
    down: down && !updating,
    updating: !!updating,
    lingering: true,
    latches,
    preview: true,
    asWeb: !!web,
  };
}

/**
 * The one sync store this screen keeps: its signals, its timers and its listeners made once (`useSync`), in a root
 * of their own, so every place that says the sync reads the same state.
 */
function makeSync(): Accessor<SyncState> {
  const [long, setLong] = createSignal(false, { ownedWrite: true });
  const [online, setOnline] = createSignal(!cutOff(), { ownedWrite: true });
  const [slow, setSlow] = createSignal(false, { ownedWrite: true });
  const [said, setSaid] = createSignal(false, { ownedWrite: true });
  // Nobody waits on a page put away: a line down there is timed from when the page is shown again and dials, so coming
  // back never opens on "Offline" for a line that went while it was away.
  // On screen: a window behind others is, a tab or an app put away is not.
  const [shown, setShown] = createSignal(isForeground(), { ownedWrite: true });
  // Never the event's own word: a hub on this computer needs no network (`cutOff`).
  const network = () => setOnline(!cutOff());
  window.addEventListener("online", network);
  window.addEventListener("offline", network);
  onCleanup(onForegroundEvent((e) => setShown(e.kind !== "background")));
  // Taken off with the store's root (`resetSync`).
  onCleanup(() => (window.removeEventListener("online", network), window.removeEventListener("offline", network)));
  // Whether the line was open on this screen before: down since, it is reconnecting rather than connecting.
  let everOpened = false;
  // What this screen has seen of the sync, decided as each status comes and never taken back.
  let latched: SyncLatches = NO_LATCHES;
  const latches = createMemo(() => (latched = nextLatches(latched, status())));
  // The wait for the line: from when it went down, started over by "Try again" and by the page shown again, and not
  // counted while the page is put away, nor while the hub says it is updating (it comes back by itself; a migration may
  // keep it away a while).
  // A memo of a string, so a status that changes nothing here (a count, a route) neither restarts nor clears the wait:
  // an effect's apply runs on every run of its source (Solid 2.0 effects never compare), a memo's only when it moves.
  const lineKey = createMemo(() => `${status()?.line === "open"}:${!!status()?.updating}:${tries()}:${shown()}`);
  createEffect(
    lineKey,
    (key) => {
      const [open, updating, , onScreen] = key.split(":");
      setLong(false);
      if (open === "true") {
        everOpened = true;
        return;
      }
      if (updating === "true" || onScreen === "false") return;
      const t = setTimeout(() => setLong(true), LONG_DOWN_MS);
      return () => clearTimeout(t);
    },
  );
  const progress = createMemo((): SyncProgress => {
    const p = syncProgressOf(status(), { opened: everOpened && status()?.line !== "open", relay: pairedRelay() });
    // Whether this is a first sync is this screen's to say (`startedEmpty`), never a revision read again mid-way.
    return { ...p, initial: firstSyncRuns(latches()) };
  });
  // The first connect, timed: past SLOW_MS it says so. Each "Try again" times it anew.
  const connectKey = createMemo(() => `${progress().phase === "connecting" || progress().phase === "reconnecting"}:${tries()}`);
  createEffect(
    connectKey,
    (key) => {
      setSlow(false);
      if (!key.startsWith("true")) return;
      const t = setTimeout(() => setSlow(true), SLOW_MS);
      return () => clearTimeout(t);
    },
  );
  const word = createMemo(() => (status()?.updating && status()?.line !== "open" ? "Reconnecting" : linkWord(status(), long(), online(), everOpened)));
  // Not settled (connecting, reconnecting, syncing) a while: a returning device's quick reconnect and catch-up never
  // flicker the screen; past QUIET_MS on screen they are said.
  const unsettledNow = createMemo(() => shown() && (word() === "Connecting" || word() === "Reconnecting" || word() === "Syncing"));
  createEffect(
    unsettledNow,
    (unsettled) => {
      setSaid(false);
      if (!unsettled) return;
      const t = setTimeout(() => setSaid(true), QUIET_MS);
      return () => clearTimeout(t);
    },
  );
  return createMemo((): SyncState => {
    const p = preview();
    if (p) return fromPreview(p);
    const s = status();
    const l = latches();
    const progress0 = progress();
    const w = word();
    const down = w === "Offline";
    const updating = !!s?.updating;
    const first = firstSyncRuns(l);
    return {
      word: w,
      progress: down && progress0.phase !== "offline" ? { ...progress0, phase: "offline" } : progress0,
      gate: showsFirstSync(progress0, s, l),
      background: showsBackgroundSync(progress0, s, l, { down, catching: said() }),
      slow: slow(),
      down,
      updating,
      lingering: first || said(),
      latches: l,
      preview: false,
      asWeb: false,
    };
  });
}

let store: { state: Accessor<SyncState>; dispose: () => void } | null = null;

/** The line and its catch-up, kept current (or as put up by hand): one store for the whole screen. */
export function useSync(): Accessor<SyncState> {
  // Owned by no one: the first caller is a screen's computation, and a root made inside it would be that computation's
  // child, disposed when it next runs, the line's state then frozen (Solid 2.0). Detached, it lives for the app.
  if (!store) store = runWithOwner(null, () => createRoot((dispose) => ({ state: makeSync(), dispose })))!;
  return store.state;
}

/** Takes the store down, so the next `useSync` makes it anew (the tests). */
export function resetSync(): void {
  store?.dispose();
  store = null;
}

/**
 * Whether what a new workspace's Home says (Getting started, the welcome) may be decided yet (`workspaceKnown`): at
 * once on a device that held a copy, only once its first whole catch-up ended on one that started empty.
 */
export function syncSettled(): boolean {
  const p = preview();
  if (p) return p.phase === "ready" || p.initial === false;
  return workspaceKnown(useSync()().latches);
}

/**
 * How long what says the workspace is new must hold before it is said: the lists are read from the worker apart from
 * the sync's status, so the status that says a catch-up ended can come a moment before the lists it filled.
 */
export const STEADY_MS = 600;

/**
 * Whether `test` has held for `STEADY_MS`: false again the moment it does not. With `syncSettled`, the app's one
 * first-sync guard for what a new workspace's Home says (Home's setup card, the setup guide opening by itself).
 */
export function useSteady(test: () => boolean): () => boolean {
  const [steady, setSteady] = createSignal(false, { ownedWrite: true });
  // An effect runs on all its compute reads, equal or not, and the line's status is new on every round trip to the hub:
  // the same answer again is no new start, or what is drawn by it goes for a moment each time.
  const holds = createMemo(test);
  createEffect(holds, (now) => {
    setSteady(false);
    if (!now) return;
    const t = setTimeout(() => setSteady(true), STEADY_MS);
    return () => clearTimeout(t);
  });
  return () => steady() && holds();
}

/** What is left to set up before a Home thread can run: `ready` true or false as the hub said, `undefined` until it has. */
export interface HubSetup {
  ready: boolean | undefined;
  needs: string[];
}

/**
 * `hub.status`'s `setup`, kept current: read when the line opens, and again when what it is worked out from changes
 * (the setup a banner opened, done): a harness added or taken out, an account added or removed, pill-router connected,
 * moved, switched on or off, a harness put on it or taken off, the default model. Never on pill-router's health
 * (`pill_router.status`), which a look changes every minute. `ready` is `undefined` while unread or unreachable.
 */
export function useHubSetup(): { setup: Accessor<HubSetup>; refresh: () => void } {
  const [setup, setSetup] = createSignal<HubSetup>({ ready: undefined, needs: [] }, { ownedWrite: true });
  const harnesses = useSharedRows("harness").rows;
  const accounts = useSharedRows("account").rows;
  const workspace = useRows("workspace", () => ({ kind: "workspace" }));
  // What the hub's `setup_needs` reads, and nothing else, as one value: unchanged, nothing is asked again.
  const reads = createMemo(() => {
    const added = harnesses()
      .filter((h) => h.state !== "available")
      .map((h) => String(h.name))
      .sort();
    const ws = workspace()[0] as { pill_router?: { url?: unknown; enabled?: unknown } | null; routing?: { harnesses?: unknown }; default_model?: unknown } | undefined;
    const pr = ws?.pill_router;
    return JSON.stringify([added, accounts().length, pr ? [pr.url, pr.enabled !== false] : null, ws?.routing?.harnesses ?? null, ws?.default_model ?? null]);
  });
  let asked = 0;
  const refresh = () => {
    const n = ++asked;
    type Got = { setup?: { ready?: unknown; needs?: unknown } };
    let read: Promise<Got>;
    try {
      read = the().read<Got>("hub.status", {});
    } catch {
      return;
    }
    read
      .then((got) => {
        if (n !== asked) return;
        const s = got?.setup;
        setSetup({ ready: typeof s?.ready === "boolean" ? s.ready : undefined, needs: Array.isArray(s?.needs) ? s.needs.map(String) : [] });
      })
      .catch(() => {
        if (n === asked) setSetup((was) => ({ ...was, ready: undefined }));
      });
  };
  createEffect(
    () => [link(), reads()] as const,
    () => refresh(),
  );
  return { setup, refresh };
}
