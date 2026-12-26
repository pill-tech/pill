// The screens read the device's copy through these: each is a signal fed by
// a subscription to the worker, so a changed row repaints what shows it and
// nothing else. Nothing here waits on the network.

import { Pill, ROOT_DEPTH, carryPlain } from "@pill/sync";
import type { Expect, ListSpec, Picks, PlainWay, Row, Status, Window } from "@pill/sync";
import { createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import { lineageWalk } from "./thread/lineage";
import { createWarmer } from "./hive/warm";
import { NO_PARENTS, parentIdOf, reachSignature } from "./settings/threadReach";
import { resetWriteLanes, sessionWatch } from "./settings/writeLane";
import type { ReachParents } from "./settings/threadReach";
import { FIND_LIMIT, RECENT_LIMIT, filesTrouble, homeOnly, isJumpQuery, latestOnly, olderMachineTrouble, typedJump } from "./files/explorer";
import type { FilesSurface, FilesTrouble, FindAnswer, ReadFailure, RecentAnswer, Volume, VolumesAnswer } from "./files/explorer";
import { IDLE, createHydrator, createPaging, loadMoreLabel, offersMore } from "./paging";
import type { PageKind, PageQuery, PageState } from "./paging";
import { isThreadId, isTypedId } from "./ids";
import { learnKeys, migrate, racesWays, routesFor } from "./hubConfig";
import type { HubConfig } from "./hubConfig";
import { sentByHand } from "./asks/byHand";
import { HUB_KEY, holdHub, keepHub, unsealed } from "./shell/link";

let pill: Pill | null = null;

/** The app version this bundle was built as (`vite.config.ts`), or empty. */
declare const __PILL_APP_VERSION__: string;
const builtAs = typeof __PILL_APP_VERSION__ === "string" ? __PILL_APP_VERSION__ : "";

/**
 * This device signed out here: the engine stopped with nothing more saved, and its disk closed so nothing late opens
 * the copy again (`stop({ forget })`). The name of its copy (the IndexedDB database `pill-sync:<name>`, the kept
 * config's `cacheName`, else its line) for `signOutHere` to delete, and when the worker said it stopped.
 */
export function stopForSignOut(): { name: string; stopped: Promise<unknown> } {
  const c = hub();
  const name = c?.cacheName || c?.url || "";
  let stopped: Promise<unknown> = Promise.resolve();
  try {
    if (pill) stopped = pill.stop({ forget: true });
  } catch {
    // Stopped already, or never started.
  }
  return { name, stopped };
}

export function the(): Pill {
  if (!pill) throw new Error("not started");
  return pill;
}

const [status, setStatus] = createSignal<Status | null>(null, { ownedWrite: true });
export { status };

/** Counts the hub's lines: one more each time a line opens, to this hub or another. What was asked of the last one is asked again. */
const [link, setLink] = createSignal(0, { ownedWrite: true });
export { link };

/**
 * Counts the copy's catch-ups: one more each time it is caught up again after it was not (`onCaughtUp`, as it happens,
 * never held back for a resume). Once per line, after its welcome and catch-up: a read keyed on it goes out once the
 * line is ready, never as the socket opens before the welcome (when `link` counts it) and again once caught up.
 */
const [caughtUps, setCaughtUps] = createSignal(0, { ownedWrite: true });
export { caughtUps };

/** The hub this device keeps (`hubConfig.ts`), as this screen last read or wrote it: null before `start`. */
const [hub, setHub] = createSignal<HubConfig | null>(null, { ownedWrite: true });
export { hub as hubConfig };

/** The token the screen started with: a kept config for another device (another tab signed in since) is not this screen's. */
let ownToken = "";

/** Whether this device was paired through a pill.link relay: the line may go back to it whenever another way drops. */
let pairedByRelay = false;

/**
 * Whether this page refuses plain `ws://` / `http://` to another machine (mixed content), as `main.tsx` gives it
 * (`readPageSecureWith`): the platform's reading, since the iOS and Android apps refuse none of it, their own transport
 * rules letting this machine, the local network and the tailnet through. Read here, not from the platform layer or the
 * sync package, so this module pulls in neither. Unread, the engine's worker reads its own context.
 */
let pageSecureNow: () => boolean | undefined = () => undefined;
export function readPageSecureWith(read: () => boolean): void {
  pageSecureNow = read;
}
/** The Android app's bridge to a hub over plain `http` and `ws`, as `main.tsx` was given it; none anywhere else. */
let plainWay: PlainWay | null = null;
/** Every request from now on, this page's and the engine's worker's, takes a plain address through the app's bridge. */
export function askPlainThrough(way: PlainWay): void {
  plainWay = way;
  carryPlain(globalThis, way);
}
/** The reading `main.tsx` gave, else the browser's: a secure context not loaded over plain http. */
export const pageSecure = (): boolean => pageSecureNow() ?? (globalThis.isSecureContext === true && globalThis.location?.protocol !== "http:");

/** Whether this device was paired through a pill.link relay (its line goes through one when it has no other way). */
export function pairedRelay(): boolean {
  return pairedByRelay;
}

/**
 * Whether what goes up may cross a pill.link relay, for a device `paired` through one or not and with the ways
 * `status` says: paired through one, or one is among its ways (the line on it now, or one it may move to mid-upload).
 */
export function crossesRelay(
  paired: boolean,
  status: { activeRouteKind?: string | null; routes?: ReadonlyArray<{ kind: string }> } | null | undefined,
): boolean {
  return paired || status?.activeRouteKind === "relay" || (status?.routes ?? []).some((r) => r.kind === "relay");
}

/**
 * Whether what goes up now may cross a pill.link relay (`crossesRelay`, for this device and its line now). What goes
 * up then goes in smaller pieces (`attach/transfer`), asked again before each piece.
 */
export function mayCrossRelay(): boolean {
  return crossesRelay(pairedByRelay, untrack(status));
}

/**
 * Whether the line now carries a file's bytes as they are (its welcome said `binary_bytes`): pieces go up, and kept
 * files come back, with no base64 (`attach/transfer`). Asked again before each piece.
 */
export function lineTakesBytes(): boolean {
  return untrack(status)?.features?.includes("binary_bytes") === true;
}

/**
 * Whether the hub takes a recording of any length in pieces, as PCM or as the browser recorded it (its welcome said
 * `dictation_chunked_audio`). Known since the line opened: a mic pressed never waits to ask.
 */
export function hubTakesRecordings(): boolean {
  return untrack(status)?.features?.includes("dictation_chunked_audio") === true;
}

/**
 * Whether the hub takes the code an integration's sign-in page shows and offers the ways in that need one: its welcome
 * said both `integration_owner_step_input` (it knows the command) and `feat:integration_code_sign_in` (it offers the
 * part; `features.ts`, which reads this file, so the word is written out here). False before the first welcome, on an
 * older hub, and on one that does not offer it.
 */
export function hubTakesSignInCodes(): boolean {
  const features = status()?.features;
  return features?.includes("integration_owner_step_input") === true && features.includes("feat:integration_code_sign_in");
}

/** Whether the hub has said what it can do (its welcome came): until then a feature it has not said is not yet one it lacks. */
export function hubSaidFeatures(): boolean {
  return Array.isArray(status()?.features);
}

/**
 * Whether a machine's file piece comes as its bytes too (its welcome said `binary_files` beside `binary_bytes`): the
 * hub sends a piece of a file read for a thread or in Files (`Wanted::File`) after its frame, never as base64. A hub
 * from before it sends base64 still, so a piece's size is asked by this, not by `lineTakesBytes`.
 */
export function lineTakesFileBytes(): boolean {
  const features = untrack(status)?.features;
  return features?.includes("binary_bytes") === true && features.includes("binary_files");
}

/**
 * Whether the hub searches the deliverables list, pages it to its end and lists agents' pages in it (its welcome said
 * `deliverables_paged`). Tracked: a hub updated under an open screen is asked for the rest. One from before passes over
 * what it does not know and answers its newest again, so nothing of it is asked there. The screen shows it only where the
 * hub also offers it (`hasFeature("deliverables_full_list")`).
 */
export function deliverablesPaged(): boolean {
  return status()?.features?.includes("deliverables_paged") === true;
}

/**
 * Whether the hub reads a new browser's checklist on a machine named outright (its welcome said `extension_pair_node`).
 * One from before leaves the name unread and answers for its connection's machine, so it is never sent one
 * (`settings/integrations/SetupSheet`).
 */
export function linePairsByNode(): boolean {
  return untrack(status)?.features?.includes("extension_pair_node") === true;
}

/**
 * The kept config, read afresh: `ours` while it names this screen's device; `gone` when nothing is kept (another tab
 * signed out); `other` when it names another device (another tab signed in again); `unreadable` when the page may not
 * touch its storage (private modes, blocked site data).
 */
type Kept = { at: "ours"; c: HubConfig } | { at: "gone" } | { at: "other" } | { at: "unreadable" };
function keptNow(): Kept {
  let raw: string | null;
  try {
    raw = localStorage.getItem(HUB_KEY);
  } catch {
    return { at: "unreadable" };
  }
  if (!raw) return { at: "gone" };
  try {
    // On a sealed phone and the desktop the kept config has no token of its own: it is put back, in memory only.
    const c = migrate(unsealed(JSON.parse(raw) as unknown));
    if (!c) return { at: "gone" };
    return c.token === ownToken ? { at: "ours", c } : { at: "other" };
  } catch {
    return { at: "gone" };
  }
}

/** A config in one string, its fields in one order however they were written: two that keep the same are the same. */
function configText(c: HubConfig | null): string {
  const canon = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(canon);
    if (v && typeof v === "object") {
      const out: Record<string, unknown> = Object.create(null);
      for (const k of Object.keys(v).sort()) out[k] = canon((v as Record<string, unknown>)[k]);
      return out;
    }
    return v;
  };
  return JSON.stringify(canon(c));
}

/** The ways as the engine is given them, in one string: two configs that give it the same are the same. */
const waysOf = (c: HubConfig | null) => (c && racesWays(c) ? JSON.stringify(routesFor(c)) : "");

/**
 * Hands the ways and the pin to the engine when they changed: the ways only once more than the paired way is on or
 * one is pinned, and only when what the engine is given is different (a change to anything else, such as the keys,
 * tells it nothing, and sends it nothing).
 */
function applyWays(c: HubConfig, was: HubConfig | null) {
  if (!pill) return;
  if (waysOf(c) !== waysOf(was)) pill.setRoutes(routesFor(c));
  if ((was?.pinned ?? null) !== c.pinned) pill.selectRoute(c.pinned);
}

/** What a change to the kept ways came to: the config now, or why nothing was changed, in plain words. */
export type HubEdit = { c: HubConfig } | { why: string };

/**
 * Changes what this device keeps of its hub: read afresh (another tab may have changed it since), changed, written
 * back and handed to the engine. Refused, with nothing written, when nothing is kept any more (another tab signed
 * out) or what is kept is another device's (another tab signed in again): this screen is no longer the one kept.
 * Where the page may not touch its storage, the change holds for this screen alone, and nothing is written.
 */
export function editHub(change: (c: HubConfig) => HubConfig): HubEdit {
  const kept = keptNow();
  if (kept.at === "gone") return { why: "Not saved. This device was signed out in another tab. Reload the page to sign in again." };
  if (kept.at === "other") return { why: "Not saved. Another tab signed in again. Reload the page." };
  const was = kept.at === "ours" ? kept.c : hub();
  if (!was) return { why: "Not saved. Reload the page and try again." };
  const next = change(was);
  const before = hub();
  if (next === was) {
    // Nothing to write; another tab's change this screen had not taken yet is taken now.
    if (kept.at === "ours" && configText(was) !== configText(before)) {
      setHub(was);
      applyWays(was, before);
    }
    return { c: was };
  }
  if (kept.at === "ours") {
    try {
      holdHub(next);
    } catch {
      /* full, or taken away meanwhile: the change holds for this screen alone */
    }
  }
  setHub(next);
  applyWays(next, before);
  return { c: next };
}

/** `editHub`, for a caller with nothing to say when it is refused: the config now, or null. */
export function changeHub(change: (c: HubConfig) => HubConfig): HubConfig | null {
  const out = editHub(change);
  return "c" in out ? out.c : null;
}

/**
 * Whether this screen told its engine to trust the hub's new key since the keys were last kept: the key it then says
 * replaces the one kept. A welcome alone only fills a key not kept yet (`learnKeys`).
 */
let trusting = false;

/** Trusts the key the hub says now, in place of the one kept (the person chose it, or another tab kept it already). */
export function trustHubKey(): void {
  trusting = true;
  pill?.trustHubKey();
}

/** Uses this way now, for as long as the screen is open (kept nowhere): `null`, the best that answers again. */
export function useRouteNow(id: string | null): void {
  pill?.selectRoute(id);
}

/** The keys this device keeps of its hub now: as kept (another tab may have trusted one since), else as this screen has them. */
function keysNow(): HubConfig["keys"] {
  const kept = keptNow();
  return kept.at === "ours" ? kept.c.keys : (hub()?.keys ?? {});
}

/** Whether the key the hub says now is one this device keeps already (trusted in another tab, or before). */
export function keptKeySaid(changed: { key: string; said: string } | null | undefined, keys: HubConfig["keys"]): boolean {
  if (!changed?.said) return false;
  return changed.key === "hub_key" ? changed.said === keys.hub : changed.said === keys.e2e;
}

/** A version 1 shape, for a caller that starts with one way: at `url`, or through `relay`. */
function configOf(url: string, token: string, relay?: { relayUrl: string; hubKey: string } | null): HubConfig {
  return { url, token, ...(relay ? { mode: "relay" as const, relayUrl: relay.relayUrl, hubKey: relay.hubKey } : {}), v: 2, cacheName: url, routes: [], pinned: null, keys: {} };
}

/**
 * Starts the engine on the hub this device keeps: at its line, or through its pill.link relay (end to end to the
 * hub's key, when `url` only names the line), with every way the person added. The older form (`url`, `token`,
 * `project`, `relay`) starts it on that one way.
 */
export async function start(c: HubConfig, project: string | null): Promise<Pill>;
export async function start(url: string, token: string, project: string | null, relay?: { relayUrl: string; hubKey: string }): Promise<Pill>;
export async function start(a: HubConfig | string, b: string | null, p?: string | null, r?: { relayUrl: string; hubKey: string }): Promise<Pill> {
  const c = typeof a === "string" ? configOf(a, b ?? "", r) : a;
  const project = typeof a === "string" ? (p ?? null) : b;
  const relay = c.mode === "relay" && c.relayUrl && c.hubKey ? { relayUrl: c.relayUrl, hubKey: c.hubKey } : null;
  // Paired through a relay: what goes up may cross it, even with one way alone (no ways in `status`).
  pairedByRelay = !!relay;
  trusting = false;
  ownToken = c.token;
  setHub(c);
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  // A settings write's lane marks are one hub's, one copy's (settings/writeLane.ts, #23132 N3): a line started (to this
  // hub or another) starts them again, as does a status that says another hub, a sign-out, or the copy gone back.
  // What one screen read of the last hub (Inbox History's filters, its past notices and requests) goes on the same
  // edges: `resetWriteLanes` clears it too (`shell/hubSwitch.ts`).
  resetWriteLanes();
  const fresh = sessionWatch();
  // Another engine starts: the line it replaces is not ready for this one (its `watchReady` ends with it).
  setLineReady(false);
  // A bounded working set on every client, phone and desktop alike (Wave S3b): the threads that matter now, their
  // `seen` rows and the latest notices; the rest a page at a time (`usePage`) or by id (`useRow`). A hub from before it
  // holds every row as ever (`workingSetActive` false), and every page here asks nothing.
  const races = racesWays(c);
  pill = await Pill.start({
    url: c.url,
    token: c.token,
    worker,
    // The copy's name, the same whichever way the line is on.
    name: c.cacheName || c.url,
    project,
    workingSet: true,
    // The worker cannot tell by itself in the Android app (its page is `https://localhost`): told, when `main.tsx` said.
    ...(typeof pageSecureNow() === "boolean" ? { pageSecure: pageSecureNow() as boolean } : {}),
    ...(plainWay ? { plainWay } : {}),
    ...(relay ? { relay } : {}),
    ...(races ? { routes: routesFor(c) } : {}),
    ...(c.keys.hub ? { hubKey: c.keys.hub } : {}),
    ...(c.keys.e2e ? { e2eKey: c.keys.e2e } : {}),
    ...(builtAs ? { appVersion: builtAs } : {}),
  });
  fresh(pill.status);
  if (c.pinned && races) pill.selectRoute(c.pinned);
  // The keys the engine was given, then the ones it last said: what it learns or is told to trust is kept when it
  // says something new, never because the kept config changed under it (another tab), and never while the hub's key
  // changed undecided.
  let said = { hub: c.keys.hub ?? null, e2e: c.keys.e2e ?? null };
  // The changed key this screen trusted by itself (kept already): trusted once, never again in a loop.
  let trustedKept = "";
  setStatus(pill.status);
  lines++;
  setLink((n) => n + 1);
  // Each line that opens again, as it opens: the status the page draws may hold a quick reconnect back after a resume
  // (`RESUME_QUIET_MS`), but what was asked of the line that went is asked again of this one all the same.
  pill.onLineOpen(() => {
    lines++;
    setLink((n) => n + 1);
    paging.relink();
  });
  pill.onCaughtUp(() => setCaughtUps((n) => n + 1));
  pill.onStatus((s) => {
    if (fresh(s)) resetWriteLanes();
    setStatus(() => s);
    if (s.hubKeyChanged) {
      // Said late, after another tab trusted that very key (or this device kept it before): trusted here too, once.
      const changed = s.hubKeyChanged;
      if (changed.said !== trustedKept && keptKeySaid(changed, keysNow())) {
        trustedKept = changed.said;
        queueMicrotask(() => trustHubKey());
      }
      return;
    }
    // The hub's keys as its welcome said them (or as the person trusted), kept beside the token.
    const learned = {
      hubKey: s.hubKey && s.hubKey !== said.hub ? s.hubKey : null,
      e2eKey: s.e2eKey && s.e2eKey !== said.e2e ? s.e2eKey : null,
    };
    if (!learned.hubKey && !learned.e2eKey) return;
    said = { hub: s.hubKey ?? said.hub, e2e: s.e2eKey ?? said.e2e };
    const replace = trusting;
    trusting = false;
    changeHub((h) => learnKeys(h, learned, replace));
  });
  watchReady(pill);
  // Another tab changed the ways, or trusted the hub's new key: this screen takes them too.
  globalThis.addEventListener?.("storage", (e: StorageEvent) => {
    if (e.key !== HUB_KEY || e.storageArea !== localStorage) return;
    const kept = keptNow();
    const was = hub();
    if (kept.at !== "ours" || !was) return;
    const next = kept.c;
    keepHub(e.newValue);
    // The same config written again (the same keys learned in two tabs): nothing to draw, nothing to hand the engine.
    if (configText(next) !== configText(was)) {
      setHub(next);
      applyWays(next, was);
    }
    // The key this screen's engine waits on a decision for is the one another tab trusted: trusted here too.
    const changed = pill?.status.hubKeyChanged ?? status()?.hubKeyChanged;
    if (changed && changed.said !== trustedKept && keptKeySaid(changed, next.keys)) {
      trustedKept = changed.said;
      trustHubKey();
    }
  });
  return pill;
}

/**
 * Whether the line is ready for reads by page or by id, as the engine says it now (never the page's quieted `status`,
 * which holds a resume's redial back): welcomed, no catch-up going (a `behind` one included), caught up, and the copy a
 * working set. Before that the copy cannot take a page or a row by id.
 */
export function rawReady(s: Status | null | undefined): boolean {
  return s?.sync?.phase === "ready" && s.workingSetActive === true;
}

/**
 * Each ready edge of `p`'s line, as the engine says it (`until`, never held back for a resume): the lists and rows asked
 * while it was not ready are read then. Ends when another engine starts.
 */
function watchReady(p: Pill): void {
  void (async () => {
    while (pill === p) {
      await p.until(rawReady);
      if (pill !== p) return;
      setLineReady(true);
      paging.ready();
      hydrator.ready();
      await p.until((s) => !rawReady(s));
      if (pill === p) setLineReady(false);
    }
  })();
}

/** Whether the line is ready for reads by page or by id (`rawReady`), as its edges come: never held back for a resume. */
const [lineReady, setLineReady] = createSignal(false, { ownedWrite: true });
export { lineReady };

/** Whether the copy is a bounded working set (`workingSetActive`): false on an older hub, and before the welcome. */
export function workingSetActive(): boolean {
  return status()?.workingSetActive === true;
}

// The engine's own status (`pill.status`), never the page's quieted signal: reads wait for the line to be ready.
const wsNow = () => pill?.status.workingSetActive === true;
const readyNow = () => !!pill && rawReady(pill.status);
/** Lines opened, as `link` counts them, read with no reactive scope (the pages' and rows' epoch). */
let lines = 0;
const epochNow = () => lines;

/** Every list's pages on this device (`paging.ts`). */
export const paging = createPaging({
  active: wsNow,
  ready: readyNow,
  epoch: epochNow,
  page: (kind, query) => {
    const p = the();
    return kind === "threads" ? p.threadsPage(query) : kind === "notices" ? p.noticesPage(query) : p.itemsPage(query);
  },
  later: (fn, ms) => void setTimeout(fn, ms),
});

/** Rows a screen watches that the working set does not hold, asked for by id in batches (`paging.ts`). */
export const hydrator = createHydrator({
  active: wsNow,
  ready: readyNow,
  epoch: epochNow,
  // The ids the hub gave back, whether the copy took them or not (`held` says which it took).
  fetch: async (kind, ids) =>
    kind === "item"
      ? (await the().fetchItems(ids)).filter((r) => r.kind === "item").map((r) => String(r.row.id))
      : (await the().fetchThreads(ids)).map((r) => String(r.id)),
  held: (kind, id) => !!rowNow(kind, id),
});

/** One list's pages for a screen: where they stand, and "Load more". */
export interface PageHandle {
  state: Accessor<PageState>;
  /** The copy is a working set: the screen pages it. */
  active: Accessor<boolean>;
  /** "Load more" is offered (`offersMore`, past what the screen shows). */
  hasMore: Accessor<boolean>;
  /** "Load more" and how many a press can add, past what the screen shows (`loadMoreLabel`); "Loading" while a page is read. */
  label: Accessor<string>;
  /** The list's first page, unless it is read already on this line: what a screen that comes to show the list asks. */
  first(): void;
  more(): void;
}

/**
 * A list read a page at a time while the copy is a working set (`threadsPage`, `noticesPage`, `itemsPage`): its first
 * page once per line as the screen shows it (`pages` more on their own, while the hub has more), then a page at each
 * "Load more". `eager: false` reads nothing until the first "Load more". `held`: how many of the list's rows the screen
 * shows already (a working set holds some before any page): the count says what a press adds, a press reads past them,
 * and "Load more" goes once the screen shows them all. Its rows go into the copy, so the screen's own lists draw them;
 * on an older hub nothing is asked and nothing is offered.
 */
export function usePage(kind: PageKind, query: () => PageQuery | null | undefined, opts: { pages?: number; eager?: boolean; held?: () => number } = {}): PageHandle {
  // Through a memo, so a query built from busier rows that asks the same list does not ask again.
  const asked = createMemo(() => query() ?? null, { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) });
  const on = createMemo(workingSetActive);
  const [state, setState] = createSignal<PageState>(IDLE, { ownedWrite: true });
  createEffect(
    () => {
      const q = asked();
      return q && on() ? { q, line: link() } : null;
    },
    (got) => {
      const q = got?.q;
      if (!q) {
        setState(IDLE);
        return;
      }
      setState(() => paging.state(kind, q));
      const stop = paging.subscribe(kind, q, (s) => setState(() => s));
      if (opts.eager !== false) void paging.ensure(kind, q, opts.pages ? { pages: opts.pages } : {});
      return stop;
    },
  );
  return {
    state,
    active: on,
    hasMore: () => offersMore(on(), state(), opts.held?.() ?? 0),
    label: () => (state().loading ? "Loading" : loadMoreLabel(state(), opts.held?.() ?? 0)),
    first: () => {
      const q = untrack(asked);
      if (q) void paging.ensure(kind, q);
    },
    more: () => {
      const q = untrack(asked);
      if (q) void paging.more(kind, q, { atLeast: untrack(() => opts.held?.() ?? 0) + 1 });
    },
  };
}

/** The row the device's copy holds now: `undefined` with no key, before the engine has started, or if it cannot say. */
function rowNow(kind: string, key: string | null): Row | null | undefined {
  if (!key || !pill) return undefined;
  try {
    return pill.row(kind, key);
  } catch {
    return undefined;
  }
}

/**
 * A row, kept current. `undefined` until the worker has answered, `null` when there is none.
 * Keyed through a memo: an effect runs again whenever what its compute reads writes, even when the key it gives is the
 * same, so a key read off a busier row would let go of the row and watch it again.
 */
export function useRow(kind: string, key: () => string | null | undefined): Accessor<Row | null | undefined> {
  const k = createMemo(() => key() || null);
  // Read at once from the device's copy where another screen still watches the row, so a view drawn beside it never
  // sees it missing for a moment while the effect below has not run yet. A row nobody watches (a thread opened again
  // after another) is still `undefined` until the worker answers: callers that must not act on that beat say so
  // themselves (`pendingFor` keeps every steer while the row's state reads "").
  const first = untrack(k);
  const [value, setValue] = createSignal<Row | null | undefined>(untrack(() => rowNow(kind, first)), { ownedWrite: true });
  // The key drawn from that first read, until the effect has watched one.
  let drawn = first;
  createEffect(
    () => k(),
    (k) => {
      const kept = k !== null && k === drawn;
      drawn = null;
      if (!k) {
        setValue(undefined);
        return;
      }
      const p = the();
      const now = p.row(kind, k);
      // What else watched the row may have let go of it since it was drawn, in the same change (a thread that leaves
      // one list as it comes into another): it stays as drawn until the worker answers, never blank in between.
      if (now !== undefined || !kept) setValue(() => now);
      return p.watchRow(kind, k, (row) => setValue(() => row));
    },
  );
  // A task or a thread the working set does not hold (another project's, one closed long ago): asked for by id once the
  // line is ready, in a batch with the others missing (`hydrator`): one the hub says is gone is never asked again on the
  // line, one it gave back that the copy did not take is asked again at the next ready edge, a few times at most.
  if (kind === "item" || kind === "thread") {
    // Through a memo: an effect runs again on every run of its compute, even for the same key (status moves often).
    const missing = createMemo(() => {
      const key = k();
      // An id the hub cannot read is never asked for: it would only fail there, on every new line.
      const readable = kind === "item" ? isTypedId("itm", key) : isThreadId(key);
      return key && readable && value() === null && workingSetActive() ? `${link()}\u0000${key}` : "";
    });
    createEffect(
      missing,
      (want) => {
        if (want) hydrator.want(kind, want.slice(want.indexOf("\u0000") + 1));
      },
    );
  }
  return value;
}

/**
 * What a list spec asks for, as one string: the same for specs that ask for the same list however their fields are
 * written in order, and apart for any that differ (`undefined` in a field is not `null`, nor no field at all).
 */
function specText(spec: ListSpec): string {
  const canon = (v: unknown): unknown => {
    if (v === undefined) return { "\u0000": "undefined" };
    if (Array.isArray(v)) return v.map(canon);
    if (v && typeof v === "object") {
      // No prototype: an own `__proto__` key is kept as a key, never set as the object's prototype.
      const out: Record<string, unknown> = Object.create(null);
      for (const k of Object.keys(v).sort()) out[k] = canon((v as Record<string, unknown>)[k]);
      return out;
    }
    return v;
  };
  return JSON.stringify(canon([spec.kind, spec.where ?? null, spec.order ?? null, spec.limit ?? null]));
}

/** Whether two specs ask for the same list; `null` and `undefined` both ask for none. */
export function sameListSpec(a: ListSpec | null | undefined, b: ListSpec | null | undefined): boolean {
  if (a === b || (a == null && b == null)) return true;
  if (a == null || b == null) return false;
  return specText(a) === specText(b);
}

/**
 * A spec that changes only when the list it asks for does. A screen builds one from rows that change far more often
 * (a thread's title, its turn): a new object asking for the same list must not let go of the subscription and ask
 * again, which shows the list empty until the worker answers.
 */
function useSpec(spec: () => ListSpec | null | undefined): Accessor<ListSpec | null> {
  return createMemo(() => spec() ?? null, { equals: sameListSpec });
}

/** A list's keys, kept current; membership and order only. */
export function useList(spec: () => ListSpec | null): Accessor<string[]> {
  const asked = useSpec(spec);
  const [value, setValue] = createSignal<string[]>([], { ownedWrite: true });
  createEffect(
    () => asked(),
    (s) => {
      if (!s) {
        setValue([]);
        return;
      }
      const p = the();
      setValue(() => p.list(s) ?? []);
      return p.watchList(s, (keys) => setValue(() => keys));
    },
  );
  return value;
}

/** A list's keys like `useList`, but `undefined` until the worker has first answered: for "is it empty" decisions. */
export function useListLoaded(spec: () => ListSpec | null): Accessor<string[] | undefined> {
  const asked = useSpec(spec);
  const [value, setValue] = createSignal<string[] | undefined>(undefined, { ownedWrite: true });
  createEffect(
    () => asked(),
    (s) => {
      if (!s) {
        setValue(undefined);
        return;
      }
      const p = the();
      setValue(() => p.list(s));
      return p.watchList(s, (keys) => setValue(() => keys));
    },
  );
  return value;
}

/**
 * A list snapshot: its keys and a few fields of each member, kept current.
 * What a long list is grouped or filtered by, without a subscription per row.
 */
export function usePicks(spec: () => ListSpec | null, fields: string[]): Accessor<Picks> {
  const empty: Picks = { keys: [], picked: {} };
  const asked = useSpec(spec);
  const [value, setValue] = createSignal<Picks>(empty, { ownedWrite: true });
  createEffect(
    () => asked(),
    (s) => {
      if (!s) {
        setValue(empty);
        return;
      }
      const p = the();
      setValue(() => p.picks(s, fields) ?? empty);
      return p.watchPicks(s, fields, (v) => setValue(() => v));
    },
  );
  return value;
}

/**
 * A few fields of every row a list holds (`id` among them), in its order, and whether the list has loaded: the copy has
 * caught up with the hub and the worker has answered. `useRowsLoaded` for a long list read for its names alone, with no
 * subscription per row.
 */
export function usePicksLoaded(spec: () => ListSpec | null, fields: string[]): { rows: Accessor<Row[]>; loaded: Accessor<boolean> } {
  const asked = useSpec(spec);
  const [value, setValue] = createSignal<Picks | undefined>(undefined, { ownedWrite: true });
  createEffect(
    () => asked(),
    (s) => {
      if (!s) {
        setValue(undefined);
        return;
      }
      const p = the();
      setValue(() => p.picks(s, fields));
      return p.watchPicks(s, fields, (v) => setValue(() => v));
    },
  );
  const rows = createMemo(() => (value()?.keys ?? []).map((id) => ({ ...value()!.picked[id], id }) as Row));
  return { rows, loaded: () => !!status()?.caughtUp && value() !== undefined };
}

/** Every row a list holds, each kept current: for lists a screen shows whole (asks, outcomes). */
export function useRows(kind: string, spec: () => ListSpec | null): Accessor<Row[]> {
  return useRowsOf(kind, useList(spec));
}

/**
 * Every row a list holds like `useRows`, and whether the list has loaded: the copy has caught up with the hub, the
 * worker has answered and every member's row is in. Before that a missing member is not yet known to be gone (a page
 * opened at it before the hub's first snapshot, or a row added that has not come in yet).
 */
export function useRowsLoaded(kind: string, spec: () => ListSpec | null): { rows: Accessor<Row[]>; loaded: Accessor<boolean> } {
  const keys = useListLoaded(spec);
  const rows = useRowsOf(kind, () => keys() ?? []);
  const loaded = () => {
    const k = keys();
    return !!status()?.caughtUp && k !== undefined && rows().length >= k.length;
  };
  return { rows, loaded };
}

/**
 * Holds a thread's row whole while the caller is on screen (`Pill.keepThreadWhole`): a thread never opened and never
 * filled while idle (a worker at rest) is otherwise held cut to what a list draws, with no `target` or `node`, so a
 * screen that says where it runs (a task's Working on it, its row's badge) would say nothing, or the wrong place.
 * Keyed through a memo as `useRow` is: a key read off a busier row would otherwise let go of the hold and take it again
 * on every write to that row. Whether the row is in whole: false from the moment an id is held until the worker says
 * the copy holds it whole (`cut` false), and again while a catch-up holds it cut anew; true with no id to hold. One
 * drawn whole from another screen's hold stays so until the worker answers this one, as `useRow` keeps its row. What a
 * screen reads off the rest of the row waits on it (`ExecWhere`'s `whole`), never on which fields the row has.
 */
export function useWholeThread(key: () => string | null | undefined): Accessor<boolean> {
  const k = createMemo(() => key() || null);
  const first = untrack(k);
  const [whole, setWhole] = createSignal<boolean>(wholeNow(first), { ownedWrite: true });
  // The id drawn from that first read, until the effect has held one (`useRow`).
  let drawn = first;
  createEffect(k, (id) => {
    const kept = id !== null && id === drawn;
    drawn = null;
    if (!id || !isThreadId(id)) {
      setWhole(true);
      return;
    }
    const p = the();
    const now = p.threadWhole(id);
    // The other hold may have let go since this was drawn, in the same change: it stays as drawn, never cut in between.
    if (now !== undefined || !kept) setWhole(now ?? false);
    return p.keepThreadWhole(id, (_row, _pending, cut) => setWhole(!cut));
  });
  return whole;
}

/** Whether a thread row is held whole now, read at once from a hold another screen keeps (`useWholeThread`). */
function wholeNow(key: string | null): boolean {
  if (!key || !isThreadId(key)) return true;
  if (!pill) return false;
  try {
    return pill.threadWhole(key) ?? false;
  } catch {
    return false;
  }
}

/**
 * `useRowsOf`, and whether the device's copy has said how every one of these keys stands: its row, or that it holds none
 * (deleted, or never sent here). One gone that this device's own command took away, unanswered yet, is not said.
 */
export function useRowsSettled(kind: string, keys: Accessor<string[]>): { rows: Accessor<Row[]>; settled: Accessor<boolean> } {
  const [said, setSaid] = createSignal<ReadonlySet<string>>(new Set<string>(), { ownedWrite: true, equals: (a, b) => a.size === b.size && [...a].every((k) => b.has(k)) });
  const rows = useRowsOf(kind, keys, (now) => setSaid(() => now));
  return {
    rows,
    settled: () => {
      const has = said();
      return keys().every((k) => has.has(k));
    },
  };
}

/** The rows of these keys, each kept current, in the keys' order. `onSaid`: the keys the copy has answered for, as they are told. */
export function useRowsOf(kind: string, keys: Accessor<string[]>, onSaid?: (keys: ReadonlySet<string>) => void): Accessor<Row[]> {
  const [rows, setRows] = createSignal<Row[]>([], { ownedWrite: true });
  const held = new Map<string, { row: Row | null; said: boolean; stop: () => void }>();
  let order: string[] = [];
  let queued = false;
  const publish = () => {
    if (queued) return;
    queued = true;
    queueMicrotask(() => {
      queued = false;
      const out: Row[] = [];
      for (const k of order) {
        const r = held.get(k)?.row;
        if (r) out.push(r);
      }
      setRows(() => out);
      onSaid?.(new Set(order.filter((k) => held.get(k)?.said)));
    });
  };
  createEffect(
    () => keys(),
    (ks) => {
      const p = the();
      order = ks;
      const want = new Set(ks);
      for (const [k, h] of held) {
        if (!want.has(k)) {
          h.stop();
          held.delete(k);
        }
      }
      for (const k of ks) {
        if (held.has(k)) continue;
        const h: { row: Row | null; said: boolean; stop: () => void } = { row: p.row(kind, k) ?? null, said: false, stop: () => {} };
        held.set(k, h);
        h.stop = p.watchRow(kind, k, (row, pending) => {
          h.row = row;
          h.said = !!row || !pending;
          publish();
        });
      }
      publish();
    },
  );
  createEffect(
    () => 0,
    () => () => {
      for (const h of held.values()) h.stop();
      held.clear();
    },
  );
  return rows;
}

/** One step up a thread's lineage: the thread its parent link names, and that thread's role. */
export type Ancestor = { id: string; thread: Row; role: Row | null };

/** Deepest a lineage is walked; a parent link that loops back is cut where it does. */
export const LINEAGE_MAX = 16;

/**
 * A thread's ancestors, from its parent (or the thread an agent opened it from, in the same project) up to the first
 * thread that has neither (or that the copy does not hold yet), each kept current: the nearest first. `within`: the
 * project the first step must be in, when that step is the thread's origin rather than its parent.
 */
export function useLineage(parent: () => string | null | undefined, self?: () => string | null | undefined, within?: () => string | null | undefined): Accessor<Ancestor[]> {
  const [chain, setChain] = createSignal<Ancestor[]>([], { ownedWrite: true });
  // What a crumb shows and opens: a row that changes in anything else leaves the chain as it was, so nothing redraws.
  const shown = (out: Ancestor[]) =>
    JSON.stringify(out.map((a) => [a.id, a.thread.title ?? null, a.role?.name ?? null, a.thread.project ?? null]));
  let last = shown([]);
  const put = (out: Ancestor[]) => {
    const next = shown(out);
    if (next === last) return;
    last = next;
    setChain(() => out);
  };
  // One string, through a memo, so a row that changes but keeps its parent does not walk again from scratch.
  const k = createMemo(() => {
    const w = within?.();
    return `${parent() ?? ""}\u0000${self?.() ?? ""}\u0000${w === undefined ? "\u0001" : (w ?? "")}`;
  });
  createEffect(
    () => k(),
    (key) => {
      const [start, own, w] = key.split("\u0000") as [string, string, string];
      const startProject = w === "\u0001" ? undefined : w;
      if (!start) {
        put([]);
        return;
      }
      const p = the();
      const held = new Map<string, { row: Row | null; stop: () => void }>();
      let queued = false;
      let live = true;
      const hold = (kind: string, key: string): Row | null => {
        const k = `${kind}:${key}`;
        let h = held.get(k);
        if (!h) {
          const fresh: { row: Row | null; stop: () => void } = { row: p.row(kind, key) ?? null, stop: () => {} };
          held.set(k, fresh);
          fresh.stop = p.watchRow(kind, key, (row) => {
            fresh.row = row;
            again();
          });
          h = fresh;
        }
        return h.row;
      };
      const walk = () => {
        const out: Ancestor[] = [];
        const used = new Set<string>();
        // Each step its parent, else the thread an agent opened it from (`origin.thread`) in the same project; a link
        // back into the chain stops it.
        const steps = lineageWalk(start, own, (id) => {
          used.add(`thread:${id}`);
          return hold("thread", id);
        }, LINEAGE_MAX, startProject);
        for (const { id, row: thread } of steps) {
          const roleId = typeof thread.role === "string" && thread.role ? thread.role : null;
          if (roleId) used.add(`role:${roleId}`);
          out.push({ id, thread, role: roleId ? hold("role", roleId) : null });
        }
        // A link that changed leaves rows no longer on the way up: stop watching them.
        for (const [k, h] of held) {
          if (!used.has(k)) {
            h.stop();
            held.delete(k);
          }
        }
        put(out);
      };
      const again = () => {
        if (queued) return;
        queued = true;
        queueMicrotask(() => {
          queued = false;
          if (live) walk();
        });
      };
      walk();
      return () => {
        live = false;
        for (const h of held.values()) h.stop();
        held.clear();
      };
    },
  );
  return chain;
}

/**
 * A thread's parents as its reach reads them (`parent.thread`, up to `ROOT_DEPTH`, past the lineage's
 * `LINEAGE_MAX`), each watched so a parent that comes later, or comes back, reads at once. A parent not come yet is
 * told from one the copy settled as none (removed, or never synced): that one stays watched, so a late answer heals
 * it. Nothing is watched for a thread with no parent. A parent that changes in nothing its reach reads (its last
 * line, its seq) leaves the answer as it was (`reachSignature`).
 */
export function useReachParents(thread: () => Row | null | undefined): Accessor<ReachParents> {
  const [got, setGot] = createSignal<ReachParents>(NO_PARENTS, { ownedWrite: true });
  let last = "";
  const put = (next: ReachParents) => {
    const sig = `${next.of ?? ""}\u0000${reachSignature(next.rows, next.pending, next.missing)}`;
    if (sig === last) return;
    last = sig;
    setGot(() => next);
  };
  // The thread and its parent, as one string: a row that streams and keeps its parent walks nothing again.
  const k = createMemo(() => {
    const t = thread();
    const up = parentIdOf(t);
    return t && up ? `${String(t.id)}\u0000${up}` : "";
  });
  createEffect(
    () => k(),
    (key) => {
      if (!key) {
        put(NO_PARENTS);
        return;
      }
      const [self, first] = key.split("\u0000") as [string, string];
      const p = the();
      const held = new Map<string, { settled: boolean; row: Row | null; stop: () => void }>();
      let queued = false;
      let live = true;
      let walking = false;
      const hold = (id: string) => {
        let h = held.get(id);
        if (!h) {
          const entry: { settled: boolean; row: Row | null; stop: () => void } = { settled: false, row: null, stop: () => {} };
          held.set(id, entry);
          // A row the copy already holds is told at once, inside `watchRow`: the walk under way reads it.
          entry.stop = p.watchRow("thread", id, (row) => {
            entry.settled = true;
            entry.row = row ?? null;
            if (!walking) again();
          });
          h = entry;
        }
        return h;
      };
      const walk = () => {
        const rows = new Map<string, Row>();
        const seen = new Set<string>([self]);
        const used = new Set<string>();
        let pending = false;
        let missing = false;
        let id: string | null = first;
        let steps = 0;
        walking = true;
        try {
          while (id && !seen.has(id)) {
            // Past `ROOT_DEPTH` the root is not known: read as `reachingOf` reads it, and nothing more is watched.
            if (steps >= ROOT_DEPTH) {
              missing = true;
              break;
            }
            steps++;
            used.add(id);
            const h = hold(id);
            if (!h.settled) {
              pending = true;
              break;
            }
            if (!h.row) {
              missing = true;
              break;
            }
            rows.set(id, h.row);
            seen.add(id);
            id = parentIdOf(h.row);
          }
        } finally {
          walking = false;
        }
        // A link that changed leaves rows no longer on the way up: stop watching them.
        for (const [k, h] of held) {
          if (!used.has(k)) {
            h.stop();
            held.delete(k);
          }
        }
        put({ of: self, rows, pending, missing });
      };
      const again = () => {
        if (queued) return;
        queued = true;
        queueMicrotask(() => {
          queued = false;
          if (live) walk();
        });
      };
      walk();
      return () => {
        live = false;
        for (const h of held.values()) h.stop();
        held.clear();
      };
    },
  );
  return got;
}

/** What `useThread` gives: the window, and the ways to move it (older pages, a jump away from the live tail and back). */
export interface ThreadWindow {
  window: Accessor<Window | undefined>;
  more(): void;
  /** Puts piece `seq` on screen: read on to when near what is held, else a window around it away from the live tail. */
  jumpTo(seq: number, limit?: number): void;
  /** Of a window jumped to: the newer pieces after it, joining the live tail once it is reached. */
  moreNewer(): void;
  /** Back to the live tail, with every piece that came meanwhile. */
  jumpToLatest(): void;
  /**
   * Where the reader is: the earliest seq of the turn at the top of what is drawn while scrolled up, `null` at the live
   * end. Pieces from there on are never let go of as live pieces come (the window's front cut keeps them).
   */
  reading(seq: number | null): void;
}

/** A thread's window: its last pieces, then each as it comes. */
export function useThread(id: () => string | null | undefined, limit = 200): ThreadWindow {
  const [value, setValue] = createSignal<Window | undefined>(undefined, { ownedWrite: true });
  let watch: ReturnType<Pill["watchThread"]> | null = null;
  // The watch this pane last told it is read up (`reading` with a piece): told the reader is gone again as the pane
  // lets go of it, since the watch may live on for another screen (shared by its key), which never says where it reads.
  let up: ReturnType<Pill["watchThread"]> | null = null;
  // Through a memo, so an id read off a busier row does not put the thread off screen and on again.
  const t = createMemo(() => id() || null);
  createEffect(
    () => t(),
    (t) => {
      if (!t) {
        setValue(undefined);
        return;
      }
      const p = the();
      setValue(() => p.thread(t));
      const w = p.watchThread(t, (win) => setValue(() => win), limit);
      watch = w;
      return () => {
        if (up === w) {
          w.reading(null);
          up = null;
        }
        w.stop();
        if (watch === w) watch = null;
      };
    },
  );
  return {
    window: value,
    more: () => watch?.more(200),
    jumpTo: (seq, n) => watch?.jumpTo(seq, n),
    moreNewer: () => watch?.moreNewer(),
    jumpToLatest: () => watch?.jumpToLatest(),
    reading: (seq) => {
      const w = watch;
      if (!w) return;
      w.reading(seq);
      up = seq === null ? null : w;
    },
  };
}

export function useHealth(): Accessor<Row | null | undefined> {
  return useRow("health", () => "workspace");
}

/**
 * Threads the pointer rests on or the keyboard reaches are put on the worker's screen a moment early, so opening one
 * draws what is already here (`hive/warm.ts`): at most six held, each for 20 seconds after it was last warmed. A
 * pointer passing over waits 65ms (`warmIntent`) before it warms, so a sweep across the list opens nothing; focus and a
 * press warm at once (`warm`).
 */
const warmer = createWarmer({
  watch: (thread) => {
    const p = pill;
    return p ? p.watchThread(thread, () => {}, 200) : null;
  },
});
export function warm(thread: string): void {
  warmer.warm(thread);
}
export function warmIntent(thread: string, delayMs?: number): void {
  warmer.warmIntent(thread, delayMs);
}
export function cancelWarmIntent(thread: string): void {
  warmer.cancelWarmIntent(thread);
}

export function send(name: string, args: Record<string, unknown>, opts?: { expect?: Expect[] }) {
  const sent = the().send(name, args as never, opts);
  // An ask that leaves the Inbox now is known to be the member's doing (`asks/cleared.ts`).
  sentByHand(name, args, sent?.answer);
  return sent;
}

/** A read of the hub's (`places.list`, `sandboxes.list`, `hub.move_preflight`): its JSON answer, or a rejection with the hub's reason. */
export function read<T = unknown>(name: string, args: Record<string, unknown> = {}): Promise<T> {
  return the().read<T>(name, args as never);
}

/** The engine's own refusals of a read, never the hub's: no line was open (`offline`), or it went before the answer. */
const LINE_DOWN = new Set(["offline", "the line dropped"]);

/**
 * Whether a read failed because the hub's line is down a moment (a rejection of `read`, or a refusal's reason), not
 * because the hub refused it: not worth saying, the app says it is offline, and the next line can ask again.
 */
export function lineDown(e: unknown): boolean {
  return LINE_DOWN.has(e instanceof Error ? e.message : typeof e === "string" ? e : "");
}

/**
 * What a command that mints something answered (`node.join_token`, `device.pair_link`, `workspace.move_hub` to a
 * new machine): the record's `Applied.output`, tagged `kind` (`{ kind: "enrollment", enrollment, expires_at, ... }`).
 * Throws with the hub's reason when it refused.
 */
export async function asked<T = Record<string, unknown>>(name: string, args: Record<string, unknown> = {}): Promise<T> {
  const a = await send(name, args).answer;
  if (!a.ok) throw new Error(String((a as { reason?: unknown }).reason ?? "") || "Refused");
  return (a.output ?? {}) as T;
}

// ------------------------------------------------------------------ Files: volumes, Go to file and recent files

/** A typed read of Files: its answer, or what went wrong in the app's words (`filesTrouble`), never the hub's text. */
export type FilesRead<T> = { ok: true; answer: T } | { ok: false; trouble: FilesTrouble };

/** What the Files reads ask the hub through: the named reads and the shipped folder and file reads. */
export interface FilesWire {
  read<T>(name: string, args: Record<string, unknown>): Promise<T>;
  files(ask: Record<string, unknown>): Promise<{ page: Record<string, unknown> | null; piece: Record<string, unknown> | null }>;
  /** Counts the hub's lines: a new line may reach a newer hub, so what was learned of the last one is learned again. */
  line(): number;
  /** A message for a client bug, never shown. */
  log?(message: string): void;
}

const said = (err: unknown) => String((err as Error)?.message ?? err ?? "");
const text = (v: unknown) => (typeof v === "string" ? v : "");

/** A folder or file read's failure fields, flattened beside `error` (`ReadFailure`): absent from an older node. */
export function readFailureOf(row: Record<string, unknown> | null | undefined): ReadFailure | null {
  if (!row || typeof row.status !== "string") return null;
  return {
    status: row.status,
    permission_kind: text(row.permission_kind) || null,
    permission_subject: text(row.permission_subject) || null,
    volume_id: text(row.volume_id) || null,
    hint: text(row.hint) || null,
  };
}

/**
 * The three reads of the Files contract (`files.volumes`, `files.find`, `files.recent`), typed, with the soft fallback:
 * a hub without them gives Home alone (a folder read of `~`), no "Recent", and Go to file a typed path only (a folder
 * read, then a file read). A machine from before them is learned once and not asked again on its line, until "Check
 * again" (`fresh`) asks. `machine` names the machine in the app's words. Each machine's last volumes list is kept, so
 * a read that names a drive that is gone only by its id can still name it.
 */
export function filesReads(wire: FilesWire) {
  /** The line on which the hub said it has no such reads; none while it may. */
  let olderHub: number | null = null;
  /** Each machine from before the reads, by the line it was learned on. */
  const olderMachine = new Map<string, number>();
  const kept = new Map<string, VolumesAnswer>();
  const finds = latestOnly();

  const older = (node: string) => olderHub === wire.line() || olderMachine.get(node) === wire.line();
  const refused = (err: unknown, node: string, machine: string, where: FilesSurface): FilesTrouble => {
    const reason = said(err);
    const trouble = filesTrouble(reason, machine, where);
    if (trouble.kind === "older_hub") olderHub = wire.line();
    if (trouble.kind === "older_machine") olderMachine.set(node, wire.line());
    if (trouble.log) wire.log?.(`files: ${reason}`);
    return trouble;
  };
  /** A fallback read's failure in the app's words; one answered with the failure line is logged. */
  const fallbackTrouble = (reason: string, machine: string, where: FilesSurface): FilesTrouble => {
    const trouble = filesTrouble(reason, machine, where);
    if (trouble.log) wire.log?.(`files: ${reason}`);
    return trouble;
  };

  /** Home alone, from a folder read of `~`: where the node resolves it. */
  async function homeFallback(node: string, machine: string): Promise<FilesRead<VolumesAnswer>> {
    try {
      const page = (await wire.files({ what: "folder", node, path: "~", limit: 1 })).page ?? {};
      if (text(page.error)) return { ok: false, trouble: fallbackTrouble(text(page.error), machine, "root") };
      return { ok: true, answer: homeOnly(node, text(page.path) || "~") };
    } catch (err) {
      return { ok: false, trouble: fallbackTrouble(said(err), machine, "root") };
    }
  }

  return {
    /** The locations of `node`: `fresh` looks again now ("Check again"), and asks a machine learned as older again too. */
    async volumes(node: string, machine: string, opts: { fresh?: boolean } = {}): Promise<FilesRead<VolumesAnswer> & { trouble?: FilesTrouble }> {
      if (older(node) && !(opts.fresh && olderHub !== wire.line())) {
        const home = await homeFallback(node, machine);
        // An older hub falls back without a word; an older machine says again that it needs an update.
        return home.ok && olderHub !== wire.line() ? { ...home, trouble: olderMachineTrouble(machine, "root") } : home;
      }
      try {
        const answer = await wire.read<VolumesAnswer>("files.volumes", { node, ...(opts.fresh ? { fresh: true } : {}) });
        olderMachine.delete(node);
        const typed: VolumesAnswer = { ...answer, volumes: (answer.volumes ?? []) as Volume[] };
        kept.set(node, typed);
        return { ok: true, answer: typed };
      } catch (err) {
        const trouble = refused(err, node, machine, "root");
        if (!trouble.fallback) return { ok: false, trouble };
        const home = await homeFallback(node, machine);
        // An older hub falls back without a word; an older machine says it needs an update beside its Home.
        return home.ok ? { ...home, ...(trouble.kind === "older_machine" ? { trouble } : {}) } : home;
      }
    },

    /** The last volumes list `node` answered, for naming a drive a read names by id alone. */
    kept(node: string): VolumesAnswer | undefined {
      return kept.get(node);
    },

    /**
     * Go to file: `files.find`, numbered, so only the latest request's answer comes back (an older one resolves to
     * `null`, to be dropped). On a hub or machine without it, a typed path only. An empty query warms the index.
     */
    async find(node: string, machine: string, ask: { query: string; volume?: string | null; hidden?: boolean; fresh?: boolean; home?: string }): Promise<FilesRead<FindAnswer> | null> {
      const n = finds.next();
      const query = ask.query.trim();
      const late = <T>(v: T): T | null => (finds.isLatest(n) ? v : null);
      const typed = async (): Promise<FilesRead<FindAnswer>> => {
        if (!isJumpQuery(query)) return { ok: true, answer: typedJump(query, ask.home ?? "", {}) };
        const path = query;
        let folder: Record<string, unknown> | null = null;
        let file: Record<string, unknown> | null = null;
        // A refusal of the read itself (not a node's answer that the path is not there) is logged when it gets the
        // failure line; this device or the machine being away is said as such, never "Nothing at that path".
        const away: { trouble: FilesTrouble | null } = { trouble: null };
        const refuse = (err: unknown) => {
          const trouble = fallbackTrouble(said(err), machine, "goto");
          if (trouble.kind === "offline") away.trouble = trouble;
          return { error: said(err) };
        };
        try {
          folder = (await wire.files({ what: "folder", node, path, limit: 1 })).page;
        } catch (err) {
          folder = refuse(err);
        }
        if (away.trouble) return { ok: false, trouble: away.trouble };
        if (!folder || text(folder.error)) {
          try {
            file = (await wire.files({ what: "file", node, path, offset: 0, length: 1 })).piece;
          } catch (err) {
            file = refuse(err);
          }
        }
        if (away.trouble) return { ok: false, trouble: away.trouble };
        const gone = text(file?.error) && !readFailureOf(file) && !readFailureOf(folder) ? filesTrouble(text(file?.error), machine, "goto") : null;
        if (gone && gone.kind === "offline") return { ok: false, trouble: gone };
        return {
          ok: true,
          answer: typedJump(query, ask.home ?? "", {
            folder: folder ? { path: text(folder.path), error: text(folder.error) || null, failure: readFailureOf(folder) } : null,
            file: file ? { path: text(file.path), size: Number(file.size) || 0, error: text(file.error) || null, failure: readFailureOf(file) } : null,
          }),
        };
      };
      // As with the volumes: Try again asks an older machine again, never a hub already known to lack the read.
      if (older(node) && !(ask.fresh && olderHub !== wire.line())) return late(await typed());
      try {
        const answer = await wire.read<FindAnswer>("files.find", {
          node,
          query,
          ...(ask.volume ? { volume: ask.volume } : {}),
          ...(ask.hidden ? { include_hidden: true } : {}),
          ...(ask.fresh ? { fresh: true } : {}),
          limit: FIND_LIMIT,
        });
        olderMachine.delete(node);
        return late({ ok: true, answer: { ...answer, hits: answer.hits ?? [], volumes_indexed: answer.volumes_indexed ?? [], path_jump: answer.path_jump ?? null } });
      } catch (err) {
        const trouble = refused(err, node, machine, "goto");
        if (!trouble.fallback) return late({ ok: false, trouble });
        return late(await typed());
      }
    },

    /** The root's "Recent" and Go to file's empty field. `null` where the hub or machine has none: "Recent" is left out. */
    async recent(node: string, machine: string): Promise<FilesRead<RecentAnswer> | null> {
      if (older(node)) return null;
      try {
        const answer = await wire.read<RecentAnswer>("files.recent", { node, scope: "all", limit: RECENT_LIMIT });
        return { ok: true, answer: { node: answer.node ?? node, threads: answer.threads ?? [], files: answer.files ?? [] } };
      } catch (err) {
        const trouble = refused(err, node, machine, "recent");
        return trouble.fallback ? null : { ok: false, trouble };
      }
    },
  };
}

/** The Files reads over this device's line to the hub. */
export const filesOnNode = filesReads({
  read: <T,>(name: string, args: Record<string, unknown>) => read<T>(name, args),
  files: (ask) => the().files(ask as never) as Promise<{ page: Record<string, unknown> | null; piece: Record<string, unknown> | null }>,
  line: () => untrack(link),
  log: (message) => console.warn(message),
});

// ------------------------------------------------------------------ The lineage read and computer use's live frames

/** One page at most of `threads.index`, and how many pages a lineage read follows before it stops. */
const UNDER_PAGE = 200;
const UNDER_PAGES = 20;

/**
 * Every thread under `thread`, at any depth (`threads.index` with `descendant_of`), following `next_cursor` page after
 * page (T7): what the lineage's deep counts and "N more inside" are read from. The entries as the hub gave them.
 */
export async function threadsUnder(thread: string): Promise<unknown[]> {
  return threadsIndexed({ descendant_of: thread });
}

/** Most direct children a sub-agent card reads by `threads.index` (`threadsStartedBy`), and so asks for by id. */
export const STARTED_BY_MOST = 64;

/**
 * The threads `thread` started itself (`threads.index` with `parent_thread`): one page, `STARTED_BY_MOST` at most, never
 * every depth. What a sub-agent card asks for by id when the working set holds none of them (`SubagentCard`).
 */
export async function threadsStartedBy(thread: string, most = STARTED_BY_MOST): Promise<unknown[]> {
  const a = await read<{ threads?: unknown[] }>("threads.index", { parent_thread: thread, limit: most });
  return a?.threads ?? [];
}

/** Every thread a thread descends from (`threads.index` with `ancestor_of`): when each was started, for "Started by". */
export async function threadsAbove(thread: string): Promise<unknown[]> {
  return threadsIndexed({ ancestor_of: thread });
}

/** `threads.index` with one lineage filter, following `next_cursor` page after page. */
async function threadsIndexed(filter: Record<string, string>): Promise<unknown[]> {
  const out: unknown[] = [];
  let cursor: string | undefined;
  for (let page = 0; page < UNDER_PAGES; page++) {
    const a = await read<{ threads?: unknown[]; next_cursor?: string | null }>("threads.index", { ...filter, limit: UNDER_PAGE, ...(cursor ? { cursor } : {}) });
    out.push(...(a?.threads ?? []));
    if (!a?.next_cursor || a.next_cursor === cursor) break;
    cursor = a.next_cursor;
  }
  return out;
}

/** The live frames of the screens the threads open here drive (`CuaPipFrameEvent`): never kept. */
export function onCuaPip(fn: (frame: Omit<import("@pill/sync").CuaPipFrame, "t">) => void): () => void {
  return the().onCuaPip(fn);
}

// ------------------------------------------------------------------ Metered integration sessions (NI-P4)

/** The live frames of the metered integration sessions of the threads open here (`IntegrationPipFrameEvent`): never kept. */
export function onIntegrationPip(fn: (frame: import("@pill/sync").IntegrationPipFrameEvent) => void): () => void {
  return the().onIntegrationPip(fn);
}

/** A cloud browser's whole live view as it arrives or rotates (`IntegrationSessionLiveUrlEvent`): a bearer address, held in memory alone. */
export function onIntegrationLiveUrl(fn: (frame: import("@pill/sync").IntegrationSessionLiveUrlEvent) => void): () => void {
  return the().onIntegrationLiveUrl(fn);
}

/**
 * A metered session's newest frames (40 at most), oldest first, and (while active) its whole live view: never kept.
 * `refreshLiveUrl`: the live view held stopped answering (a Run Cloud viewer's token ran out): the hub asks for a fresh
 * one first, paced on its side.
 */
export async function readIntegrationSession(session_id: string, limit?: number, opts: { refreshLiveUrl?: boolean } = {}): Promise<{ frames: import("@pill/sync").IntegrationPipFrameEvent[]; live_url?: string; live_url_seq?: number }> {
  const got = await the().integrationSessionFrames(session_id, limit, opts.refreshLiveUrl ? { refresh_live_url: true } : {});
  const frames = Array.isArray(got?.frames) ? got.frames : [];
  return typeof got?.live_url === "string" && got.live_url ? { frames, live_url: got.live_url, live_url_seq: Number(got.live_url_seq) || 0 } : { frames };
}

/** A metered session's newest frames (40 at most), oldest first: for its screenshot strip. */
export async function readIntegrationSessionFrames(session_id: string, limit?: number): Promise<import("@pill/sync").IntegrationPipFrameEvent[]> {
  return (await readIntegrationSession(session_id, limit)).frames;
}

/** Stops a metered session, or locks a vault, now (`integration.session_stop`): sent from memory only, never kept. */
export function stopIntegrationSession(session_id: string) {
  return send("integration.session_stop", { session_id });
}
