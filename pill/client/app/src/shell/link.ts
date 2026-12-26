// The hub line's state in a word, for the health mark: what the sync client's line says, never a guess from
// whether a health row is held (the device keeps its last one while the line is down).

import { desktopWorkspace } from "./workspace";
import type { DesktopWorkspace, HubEntry } from "./workspace";

/** The parts of the sync client's status the word is read from. */
export interface LineSeen {
  line: "offline" | "dialling" | "open" | "stopped";
  signedOut?: string;
  /** The copy is at the hub's revision as of the last catch-up; `false` while one runs. */
  caughtUp?: boolean;
  /** What a first screen draws is whole (the catch-up's `first` part came, or it caught up). */
  first?: boolean;
}

export type LinkWord = "Connected" | "Syncing" | "Connecting" | "Reconnecting" | "Offline" | "Signed out";

/**
 * `Signed out` once the hub said the device is not paired (signed out, or never paired): the hub answered, so it is
 * not offline. While the line is open: `Syncing` until the catch-up is done (`caughtUp` false), then `Connected`.
 * While it dials: `Connecting` before this screen ever had the hub's copy (`caughtUp` and `first` both false, and the
 * line never `opened`), `Reconnecting` after. `Offline` once it has been down a while (`long`), the browser has no
 * network, or it stopped dialling.
 */
export function linkWord(s: LineSeen | null | undefined, long: boolean, online: boolean, opened = false): LinkWord {
  if (s?.signedOut) return "Signed out";
  if (s?.line === "stopped") return "Offline";
  if (s?.line === "open") return s.caughtUp === false ? "Syncing" : "Connected";
  if (!online || long) return "Offline";
  if (!opened && s?.caughtUp === false && s?.first === false) return "Connecting";
  return "Reconnecting";
}

/**
 * The health mark's words for the line alone: the fault beside the mark for a line that is down (`Signed out`,
 * `Hub offline`), nothing while it connects or reconnects (`""`, still well: the health row held is not now), and
 * `null` while the line is open (connected or syncing), where the hub's health row says.
 */
export function lineFault(word: LinkWord): "Signed out" | "Hub offline" | "" | null {
  if (word === "Signed out") return "Signed out";
  if (word === "Offline") return "Hub offline";
  if (word === "Reconnecting" || word === "Connecting") return "";
  return null;
}

/**
 * The calm words beside the health mark while the line is not yet settled, never a fault: `Connecting`,
 * `Reconnecting`, `Syncing` (with how far, when the hub said how much there is). Null when there is nothing to say.
 */
export function lineNote(word: LinkWord, progress?: SyncProgress | null): string | null {
  if (word === "Connecting" || word === "Reconnecting") return word;
  if (word !== "Syncing") return null;
  const pct = progress ? syncPercent(progress) : null;
  return pct === null ? "Syncing" : `Syncing ${pct}%`;
}

// ---------------------------------------------------------------------------------------------------------- syncing

/**
 * Where the line and its catch-up are, as the sync client says (`Status.sync`): dialling the first time or again, the
 * catch-up's parts (`core`, then `first`, what a first screen draws, then `history`, the rest), caught up (`ready`),
 * or not reachable (`offline`).
 */
export type SyncPhase = "connecting" | "reconnecting" | "core" | "first" | "history" | "ready" | "offline";

/** How far the catch-up is: `Status.sync` from the sync client, the same shape (`@pill/sync`'s `SyncProgress`). */
export interface SyncProgress {
  phase: SyncPhase;
  /** The device's copy was empty when it started (a newly paired device), until its first whole catch-up is done. */
  initial: boolean;
  rows: number;
  totalRows: number | null;
  partRows: number;
  partTotalRows: number | null;
  partsDone: number;
  partsTotal: number;
  wireBytes: number;
  startedAt: number | null;
  viaRelay: boolean;
}

/** The parts of a status the progress is read from: the sync client's own `sync` when it gives one. */
export interface SyncSeen extends Partial<LineSeen> {
  ready?: boolean;
  rev?: number;
  activeRouteKind?: string | null;
  sync?: SyncProgress | null;
}

const PHASES: ReadonlySet<string> = new Set(["connecting", "reconnecting", "core", "first", "history", "ready", "offline"]);
const count = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.floor(v) : 0);
const total = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.floor(v) : null);

/**
 * The catch-up's progress from a status: the sync client's own (`status.sync`) when it says it, else made from what
 * every client says (`line`, `first`, `caughtUp`, `rev`, the route), with no counts. `opened`: the line was open
 * before on this screen (so a line down is reconnecting); `relay`: this device was paired through pill.link.
 */
export function syncProgressOf(s: SyncSeen | null | undefined, seen: { opened?: boolean; relay?: boolean } = {}): SyncProgress {
  // The way the line is on now, when the client says it; else how the device was paired.
  const relay = s?.activeRouteKind ? s.activeRouteKind === "relay" : !!seen.relay;
  const given = s?.sync;
  if (given && typeof given === "object" && PHASES.has(given.phase)) {
    return {
      phase: s?.signedOut ? "offline" : given.phase,
      initial: given.initial === true,
      rows: count(given.rows),
      totalRows: total(given.totalRows),
      partRows: count(given.partRows),
      partTotalRows: total(given.partTotalRows),
      partsDone: count(given.partsDone),
      partsTotal: count(given.partsTotal),
      wireBytes: count(given.wireBytes),
      startedAt: typeof given.startedAt === "number" ? given.startedAt : null,
      viaRelay: given.viaRelay === true || (!s?.activeRouteKind && relay),
    };
  }
  const caught = s?.caughtUp === true;
  const first = caught || s?.first === true;
  // An empty copy, read from the device and still at no revision: the device has never caught up.
  const initial = !!s && !caught && s.ready !== false && (s.rev ?? 0) === 0;
  const phase: SyncPhase =
    !s ? "connecting"
    : s.signedOut || s.line === "stopped" ? "offline"
    : s.line !== "open" ? (first || seen.opened ? "reconnecting" : "connecting")
    : !first ? "core"
    : !caught ? "history"
    : "ready";
  return {
    phase,
    initial,
    rows: 0,
    totalRows: null,
    partRows: 0,
    partTotalRows: null,
    partsDone: caught ? 4 : first ? 2 : 0,
    partsTotal: 4,
    wireBytes: 0,
    startedAt: null,
    viaRelay: relay,
  };
}

/** How far the catch-up is, a whole percent (0-99 until it is done), or null while the hub has not said how much. */
export function syncPercent(p: SyncProgress): number | null {
  if (p.phase === "ready") return 100;
  if (!p.totalRows || p.totalRows <= 0) return null;
  return Math.max(0, Math.min(99, Math.floor((p.rows / p.totalRows) * 100)));
}

const n = (v: number) => v.toLocaleString("en-US");

/** The rows come so far, in words: `1,420 of 10,175 synced`, `1,420 synced` with no total, or nothing before the first. */
export function syncCount(p: SyncProgress): string {
  if (p.rows <= 0) return "";
  return p.totalRows ? `${n(Math.min(p.rows, p.totalRows))} of ${n(p.totalRows)} synced` : `${n(p.rows)} synced`;
}

/** The rows come so far, short, for a narrow strip: `64%` when the hub said how many there are, else `4,200`, or nothing. */
export function syncShort(p: SyncProgress): string {
  const pct = syncPercent(p);
  if (pct !== null) return `${pct}%`;
  return p.rows > 0 ? n(p.rows) : "";
}

/** The first sync's screen, its heading: what it waits on now (`updating`: the hub said it is updating; `other`: the computer it is on, where that is another and has a name). */
export function syncStage(p: SyncProgress, down: boolean, updating = false, other = ""): string {
  // The hub swaps its binary: it is away on purpose and comes back by itself, never "can't reach".
  if (updating) return "Updating Pill";
  if (down || p.phase === "offline") return `Can't reach ${other || "your Pill"}`;
  if (p.phase === "connecting" || p.phase === "reconnecting") return "Connecting";
  if (p.phase === "first") return "Syncing threads";
  return "Syncing workspace";
}

/** The first sync's line under its heading: why it waits (`slow`), how far it is, or which way it goes. */
export function syncDetail(p: SyncProgress, slow: boolean): string {
  const dialling = p.phase === "connecting" || p.phase === "reconnecting";
  if (dialling && slow) return "Taking longer than usual";
  const got = syncCount(p);
  if (got) return got;
  return dialling && p.viaRelay ? "Via pill.link" : "";
}

/** The Hub row's lines while the line is not settled: how far the sync is, and the way it goes through pill.link. */
export function hubLines(word: LinkWord, p: SyncProgress | null | undefined): string[] {
  if (!p || (word !== "Syncing" && word !== "Connecting" && word !== "Reconnecting")) return [];
  return [word === "Syncing" ? syncCount(p) : "", p.viaRelay ? "Via pill.link" : ""].filter(Boolean);
}

/**
 * What this screen has seen of the sync since it started, each decided once and never taken back: whether the
 * device's copy was empty when it started (`startedEmpty`, null until a status read from the device says), whether
 * what a first screen draws has come once (`firstSeen`), and whether a whole catch-up has ended once
 * (`caughtUpOnce`). A reconnect's catch-up says `first` and `caughtUp` false again, and a collection sent whole puts
 * its revision back to 0: neither makes a device that held a copy, or saw its first screen, new again.
 */
export interface SyncLatches {
  startedEmpty: boolean | null;
  /**
   * The device held a whole copy when this screen started (a revision past 0), null until a status read from the
   * device says. Apart from `startedEmpty`: a reload mid-way through a first sync holds part of a copy (the sync
   * client says it is not a first sync), which is no first sync's screen, and no workspace known either.
   */
  hadWholeCopy: boolean | null;
  firstSeen: boolean;
  caughtUpOnce: boolean;
}

export const NO_LATCHES: SyncLatches = { startedEmpty: null, hadWholeCopy: null, firstSeen: false, caughtUpOnce: false };

/** The latches after one more status (the same object when nothing changed). */
export function nextLatches(prev: SyncLatches, s: (SyncSeen & { ready?: boolean }) | null | undefined): SyncLatches {
  if (!s) return prev;
  let { startedEmpty, hadWholeCopy } = prev;
  // Decided on the first status read from the device: its revision is the copy it held when the screen started.
  if (startedEmpty === null && s.ready !== false) {
    startedEmpty = (s.rev ?? 0) === 0 && s.caughtUp !== true && s.first !== true && (s.sync ? s.sync.initial === true : true);
    hadWholeCopy = (s.rev ?? 0) > 0;
  }
  const firstSeen = prev.firstSeen || s.first === true || s.caughtUp === true;
  const caughtUpOnce = prev.caughtUpOnce || s.caughtUp === true;
  if (startedEmpty === prev.startedEmpty && hadWholeCopy === prev.hadWholeCopy && firstSeen === prev.firstSeen && caughtUpOnce === prev.caughtUpOnce) return prev;
  return { startedEmpty, hadWholeCopy, firstSeen, caughtUpOnce };
}

/** A device's first sync, still going: its copy was empty when this screen started, and no catch-up has ended yet. */
export function firstSyncRuns(l: SyncLatches): boolean {
  return l.startedEmpty === true && !l.caughtUpOnce;
}

/** What the status says beside the progress, for whether a sync screen or strip shows. */
export interface SyncGateSeen {
  signedOut?: string;
  hubKeyChanged?: unknown;
  first?: boolean;
  caughtUp?: boolean;
  updating?: unknown;
}

/**
 * Whether the first sync's screen covers the app: only on a device whose copy was empty when this screen started,
 * until what a first screen draws has come once. Never again after that, whatever a reconnect says; never for a
 * device that held a copy, a signed-out one, or one whose hub's key changed (each has its own words).
 */
export function showsFirstSync(p: SyncProgress, s: SyncGateSeen | null | undefined, l: SyncLatches): boolean {
  if (l.startedEmpty !== true || l.firstSeen) return false;
  if (s?.signedOut || s?.hubKeyChanged || s?.first === true || s?.caughtUp === true) return false;
  return p.phase !== "history" && p.phase !== "ready";
}

/**
 * Whether the rest of a sync goes on behind the app: a first sync once its first screen came, until it is done, or a
 * device's catch-up again (`catching`, said once it takes a while). Never while the hub is out of reach (`down`) or
 * updating, where the health mark and "Updating the hub" say what is so.
 */
export function showsBackgroundSync(
  p: SyncProgress,
  s: (SyncGateSeen & { line?: string }) | null | undefined,
  l: SyncLatches,
  more: { down: boolean; catching: boolean },
): boolean {
  if (more.down || s?.signedOut || s?.updating || s?.caughtUp === true) return false;
  if (p.phase === "ready" || p.phase === "offline") return false;
  if (firstSyncRuns(l)) return l.firstSeen;
  return more.catching && s?.line === "open" && s.caughtUp === false;
}

/**
 * Whether what a new workspace's Home says (Getting started, the welcome) may be decided yet: on a device that held
 * a whole copy, at once (the copy says); on any other, only once a whole catch-up has ended (before it, the copy may
 * hold no thread of a workspace that has many).
 */
export function workspaceKnown(l: SyncLatches): boolean {
  return l.hadWholeCopy === true || l.caughtUpOnce;
}

/** Where the app keeps which hub and which device (`main.tsx`'s `config()`). */
export const HUB_KEY = "pill.hub";

/** The `pill.hub` this screen read or wrote, word for word: the device it may forget. */
let kept: string | null = null;

/**
 * The device token of the kept `pill.hub` where something else keeps it: on the phone the vault (`sealHub`, `openHub`),
 * on the desktop the system's key store (`deskToken`). Every write of `pill.hub` leaves it out (`holdHub`), and every
 * read puts it back, in memory only (`unsealed`). Null on the web, before the vault holds it, and once the hub is
 * forgotten.
 */
let sealedToken: string | null = null;

/** Remembers the `pill.hub` this screen read or wrote, so it forgets only that device's. Nothing kept: nothing sealed. */
export function keepHub(raw: string | null): void {
  kept = raw;
  if (raw === null) sealedToken = null;
}

/** The token kept elsewhere for the kept hub (the phone's vault, the desktop's key store), or null (the web, or not sealed yet). */
export function sealedHubToken(): string | null {
  return sealedToken;
}

/**
 * A kept config as read, with its device token: as stored, or (on a phone whose vault holds it, the config stored
 * without one) the vault's token put back, in memory only. Anything else as it is.
 */
export function unsealed<T>(v: T): T {
  if (!sealedToken || !v || typeof v !== "object" || Array.isArray(v)) return v;
  const t = (v as { token?: unknown }).token;
  return typeof t === "string" && t ? v : ({ ...(v as object), token: sealedToken } as unknown as T);
}

/** What the desktop app's window has of its shell (`pill/desktop/src/script.rs`): hands over this computer's token, once. */
type DeskWindow = { __pillTakeDeviceToken?: () => unknown };

/**
 * In the desktop app's window, this computer's device token as its shell handed it over: null when it has none now (a
 * locked key store), undefined anywhere else. The shell keeps it in the system's key store, and hands over the one
 * there is with each page, so it is never in `localStorage`, a file any program of the same user can read.
 */
function deskToken(w: DeskWindow = globalThis as DeskWindow): string | null | undefined {
  if (typeof w.__pillTakeDeviceToken !== "function") return undefined;
  const token = w.__pillTakeDeviceToken();
  return typeof token === "string" && token ? token : null;
}

/** Whether this is the desktop app's window, by a shell that hands the token over. */
const onDesk = (): boolean => typeof (globalThis as DeskWindow).__pillTakeDeviceToken === "function";

/**
 * The kept `pill.hub` with the token the desktop's shell handed over (`token`), whatever device it was kept for: one
 * the owner has since reset is replaced. The token is for the hub that serves this page, so a config that names
 * another (a pairing link once opened here) is started afresh. While this computer is connected to another device it is
 * for that one, as the shell names it (`entry`): the same one keeps the ways added to it since and the one it was pinned
 * to, and its device, which signing out needs with the line down. Null with no token: the sign-in page, or choosing.
 */
function openDesk(raw: string | null, token: string | null, origin: string, ws: DesktopWorkspace | null): string | null {
  sealedToken = token;
  if (!token || ws?.mode === "choosing") return null;
  if (ws?.mode === "connected" && ws.entry) {
    const { token: _was, ...kept } = (configOf(raw) ?? {}) as Record<string, unknown>;
    return JSON.stringify({ ...(sameHub(kept, ws.entry) ? { ...kept, device: ws.entry.device ?? kept.device } : ws.entry), token });
  }
  const url = `${origin.replace(/^http/, "ws")}/`;
  const { token: _earlier, device: _its, ...cfg } = (configOf(raw) ?? {}) as Record<string, unknown>;
  return JSON.stringify({ ...(cfg.url === url && !cfg.mode ? cfg : { url }), token });
}

/** Whether a kept config is of the hub an entry names: through a relay, its key and that relay; else its address. */
function sameHub(kept: Record<string, unknown>, entry: HubEntry): boolean {
  if (entry.mode === "relay") return kept.mode === "relay" && !!entry.hubKey && kept.hubKey === entry.hubKey && kept.relayUrl === entry.relayUrl;
  return kept.mode !== "relay" && kept.url === entry.url;
}

/** What `pill.hub` is written as: without the device token while something else keeps that very token, else as given. */
function storedForm(got: object): object {
  if (!sealedToken || (got as { token?: unknown }).token !== sealedToken) return got;
  const { token: _vaulted, ...rest } = got as Record<string, unknown>;
  return rest;
}

/** The `pill.hub` kept on this device (`config()`'s read), remembered as this screen's. */
export function heldHub(store?: Pick<Storage, "getItem">): string | null {
  const raw = (store ?? globalThis.localStorage).getItem(HUB_KEY);
  keepHub(raw);
  return raw;
}

/** The same where nothing is opened from it: what `forgetHub` and a sign-out then let go of. A store that cannot be read holds nothing. */
export function noteKeptHub(store?: Pick<Storage, "getItem">): void {
  try {
    heldHub(store);
  } catch {
    // Private modes, blocked site data.
  }
}

/**
 * Keeps `got` as this device's hub (a sign-in, the hub the page was served by, a config upgraded or edited),
 * remembered as this screen's: the one writer of `pill.hub`. On a phone whose vault holds the token, written without
 * it (`storedForm`), so no write puts it back in `localStorage`. Nor on the desktop, whichever token it is: one from a
 * pairing link opened there is good until the page is loaded again.
 */
export function holdHub(got: object, store?: Pick<Storage, "setItem">): void {
  const token = (got as { token?: unknown }).token;
  if (onDesk() && typeof token === "string" && token) sealedToken = token;
  const raw = JSON.stringify(storedForm(got));
  (store ?? globalThis.localStorage).setItem(HUB_KEY, raw);
  keepHub(raw);
}

/** The device token a `pill.hub` holds (on a sealed phone, the vault's: `unsealed`), or null when it is not a config with one. */
function tokenOf(raw: string | null): string | null {
  return plainToken(raw, true);
}

/** The device token a `pill.hub` holds as written (`vault`: or the vault's, on a sealed phone), or null. */
function plainToken(raw: string | null, vault = false): string | null {
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    const v: unknown = vault ? unsealed(parsed) : parsed;
    const t = v && typeof v === "object" ? (v as { token?: unknown }).token : undefined;
    return typeof t === "string" && t ? t : null;
  } catch {
    return null;
  }
}

/**
 * Forgets the hub this screen kept, so the next load opens the sign-in page: true once it is gone. It is this
 * screen's while it names the same device (its token), however else it was written since; a `pill.hub` for another
 * device (another tab signed in since) is left for this screen to load, and a storage the page may not touch (private
 * modes, blocked site data) forgets nothing.
 */
export function forgetHub(store?: Pick<Storage, "getItem" | "removeItem">, seen: string | null = kept): boolean {
  try {
    const s = store ?? globalThis.localStorage;
    const stored = s.getItem(HUB_KEY);
    const [now, then] = [tokenOf(stored), tokenOf(seen)];
    if (now && then ? now !== then : stored !== seen) return false;
    s.removeItem(HUB_KEY);
    sealedToken = null;
    return true;
  } catch {
    return false;
  }
}

// ------------------------------------------------------------------------------------------------ the phone's vault

/**
 * The vault entry a paired phone keeps its device token in: the Keychain (this device only, never in a backup) or the
 * Keystore, never left in the web view's `localStorage`, which a backup carries.
 */
export const HUB_TOKEN = "hub.token";

/** The parts of this device's bridge (`platform`) the pairing keeps and lets go of: its vault, and its push key. */
export interface DeviceKeys {
  readonly connectOnly: boolean;
  vault: {
    get(key: string): Promise<string | null>;
    set(key: string, value: string): Promise<boolean>;
    delete(key: string): Promise<boolean>;
  };
  push: { unregister(): Promise<boolean> };
  /** What the Home Screen widgets show, wiped with the pairing (`releaseDevice`); absent where there are none. */
  widgets?: { clear(): Promise<boolean> };
}

type HubStore = Pick<Storage, "getItem" | "setItem">;

/** The `pill.hub` the last seal wrote (`sealHub`): `openHub` takes its token as read back, not asking the vault again. */
let justSealed: string | null = null;

/**
 * The copy (`copyNameOf`) of the kept config `openHub` could not open this start (the vault gave no token), in memory
 * only: a vault that failed for a moment answers as an empty one does, so nothing is marked for it; a pairing made
 * after it on this screen gives that config up, and its copy is marked then (`wipeUnopened`).
 */
let unopenedCopy: string | null = null;

/** Forgets what this module keeps in memory of the hub (kept, sealed, unopened): one test from the next. */
export function resetHubForTest(): void {
  kept = sealedToken = justSealed = unopenedCopy = null;
}

/**
 * The kept config `openHub` gave, as `config()` starts from it: null when it is not a JSON object naming a hub (`url`),
 * so a `pill.hub` written corrupt (cut short, edited by hand) opens the sign-in page, or a pairing link, rather than
 * throw before anything is drawn. Nothing kept is deleted here: a pairing made after it writes `pill.hub` afresh.
 */
export function keptConfig(raw: string | null): ({ url: string } & Record<string, unknown>) | null {
  const c = configOf(raw);
  return c && typeof c.url === "string" && c.url ? (c as { url: string } & Record<string, unknown>) : null;
}

/** A kept config, parsed: null when it is not a JSON object. */
function configOf(raw: string | null): Record<string, unknown> | null {
  if (!raw) return null;
  try {
    const v: unknown = JSON.parse(raw);
    return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/**
 * On the phone, moves the device token out of the kept `pill.hub` into the vault: once the vault holds it (read back
 * the same), `pill.hub` is written again without it. A vault that refuses, or a `pill.hub` changed meanwhile, leaves
 * `pill.hub` as it was, so a pairing is never lost here. Anywhere else (the web, the desktop), nothing moves. What
 * `pill.hub` holds after, word for word.
 */
export async function sealHub(device: DeviceKeys | null | undefined, store?: HubStore): Promise<string | null> {
  let s: HubStore;
  let raw: string | null;
  try {
    s = store ?? globalThis.localStorage;
    raw = s.getItem(HUB_KEY);
  } catch {
    return null;
  }
  const token = plainToken(raw);
  const cfg = configOf(raw);
  if (!device?.connectOnly || !token || !cfg) return raw;
  try {
    // Each vault call capped (`RELEASE_MS`): a sign-in waits on this before its line starts, and a call that never
    // answers leaves the token where it was.
    if ((await settleWithin(device.vault.set(HUB_TOKEN, token), RELEASE_MS)) !== true) return raw;
    if ((await settleWithin(device.vault.get(HUB_TOKEN), RELEASE_MS)) !== token) return raw;
    const now = s.getItem(HUB_KEY);
    if (now !== raw) return now;
    sealedToken = token;
    const sealed = JSON.stringify(storedForm(cfg));
    s.setItem(HUB_KEY, sealed);
    justSealed = sealed;
    if (kept === raw) keepHub(sealed);
    return sealed;
  } catch {
    return raw;
  }
}

/**
 * The kept `pill.hub` as `config()` reads it at start, with its device token: on the phone, from the vault (a config
 * kept before the vault, its token still in it, moved there first: `sealHub`); in the desktop app, from its shell
 * (`openDesk`); anywhere else, `heldHub` as it is. A
 * phone whose vault gives no token (a backup restored onto another phone, or a vault failing for a moment) reads as
 * not paired: null, its copy kept until a pairing gives it up (`wipeUnopened`).
 */
export async function openHub(device: DeviceKeys | null | undefined, store?: HubStore): Promise<string | null> {
  unopenedCopy = null;
  const desk = deskToken();
  const raw = heldHub(store);
  if (desk !== undefined) return openDesk(raw, desk, globalThis.location.origin, desktopWorkspace());
  if (!raw || !device?.connectOnly) return raw;
  const now = await sealHub(device, store);
  if (!now || plainToken(now)) return now;
  const cfg = configOf(now);
  if (!cfg) return now;
  // Sealed just now: the vault's token is the one it was just read back as, so it is not asked again.
  let token: string | null | undefined = now !== raw && now === justSealed ? sealedToken : null;
  if (!token) {
    try {
      token = await settleWithin(device.vault.get(HUB_TOKEN), RELEASE_MS);
    } catch {
      token = undefined;
    }
  }
  if (!token) {
    // No token (a backup restored onto another phone, a vault emptied, or a Keychain / Keystore that failed for a
    // moment, which reads as none too): nothing is marked, so a relaunch that reads it keeps its copy and outbox. Only
    // a pairing made after it gives this config up, and marks its copy then (`wipeUnopened`).
    unopenedCopy = copyNameOf(cfg) || null;
    return null;
  }
  // From here every write of `pill.hub` leaves the token out, and every read puts it back (`holdHub`, `unsealed`).
  sealedToken = token;
  return JSON.stringify({ ...cfg, token });
}

/** How long letting go of the device's keys may take before the page moves on without them (a native call that hangs). */
export const RELEASE_MS = 3_000;

const settleWithin = <T>(p: Promise<T>, ms: number): Promise<T | undefined> =>
  new Promise((resolve) => {
    const t = setTimeout(() => resolve(undefined), ms);
    p.then(
      (v) => (clearTimeout(t), resolve(v)),
      () => (clearTimeout(t), resolve(undefined)),
    );
  });

/**
 * Lets go of what this device keeps for its pairing, each best effort and never throwing: its push registration (the
 * push key and the provider's token, `push.unregister`), the device token in the vault, and what the Home Screen
 * widgets show (`widgets.clear`).
 */
export async function releaseDevice(device: DeviceKeys, ms = RELEASE_MS): Promise<void> {
  const quietly = <T>(f: () => Promise<T>): Promise<T | undefined> => {
    try {
      return settleWithin(f(), ms);
    } catch {
      return Promise.resolve(undefined);
    }
  };
  await Promise.all([quietly(() => device.push.unregister()), quietly(() => device.vault.delete(HUB_TOKEN)), quietly(() => device.widgets?.clear() ?? Promise.resolve(true))]);
}

/**
 * `forgetHub`, and, when it forgot this screen's hub, the device's keys too (`releaseDevice`): its push registration
 * and the vault's device token. A `pill.hub` left for another device (`forgetHub` false) keeps its keys.
 */
export async function forgetDevice(device: DeviceKeys | null | undefined, store?: Pick<Storage, "getItem" | "removeItem">, seen: string | null = kept): Promise<boolean> {
  const gone = forgetHub(store, seen);
  if (gone && device) await releaseDevice(device);
  return gone;
}

/**
 * "Sign in again": forgets this screen's hub when it is still the kept one, and loads the page again either way. With
 * the device's bridge, its keys go too (`forgetDevice`) before the page loads again. Once forgotten, its copy is
 * marked (`WIPE_KEY`) and deleted at the next start, so the pairing after it never reuses it; a stale tab, whose
 * `pill.hub` another tab rewrote for another device, forgets nothing and marks nothing.
 */
export function signInAgain(reload: () => void = () => location.reload(), store?: MarkStore, device?: DeviceKeys | null): void | Promise<void> {
  const copy = copyNameOf(configOf(kept));
  const marked = (gone: boolean) => {
    if (gone) markWipe(store, copy);
  };
  if (!device) {
    marked(forgetHub(store));
    return reload();
  }
  return forgetDevice(device, store).then(
    (gone) => (marked(gone), reload()),
    () => reload(),
  );
}

// --------------------------------------------------------------------------------------------- the device's copy

/**
 * The copies a sign-out or Sign in again could not delete at once (their engine still had them open), or that a
 * pairing gave up (a restored backup's, `wipeUnopened`), by name, one to a line: deleted at the next start, before any engine opens one (`wipePending`), and
 * before a pairing's line starts.
 */
export const WIPE_KEY = "pill.wipe";

/** The parts of `indexedDB` a copy is deleted with. */
export interface CopyStore {
  deleteDatabase(name: string): { onsuccess: unknown; onerror: unknown; onblocked: unknown };
}

const idbOf = (): CopyStore | null => {
  try {
    return (globalThis as { indexedDB?: CopyStore }).indexedDB ?? null;
  } catch {
    return null;
  }
};

/** The name of the copy a kept config's engine opens (`pill-sync:<name>`): its `cacheName`, else its line, as `sync.ts`. */
function copyNameOf(cfg: Record<string, unknown> | null): string {
  const s = (v: unknown) => (typeof v === "string" ? v : "");
  return s(cfg?.cacheName) || s(cfg?.url);
}

/** The copy of the config kept on this device, whether or not an engine was ever started on it. */
export const keptCopyName = (): string => copyNameOf(configOf(kept));

type MarkStore = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/** The copies marked to delete (`WIPE_KEY`): none where the store cannot be read. */
function wipeMarks(store?: Pick<Storage, "getItem">): string[] {
  try {
    return ((store ?? globalThis.localStorage).getItem(WIPE_KEY) ?? "").split("\n").filter(Boolean);
  } catch {
    return [];
  }
}

/** Writes the marks left, or takes `WIPE_KEY` away once none is. */
function writeMarks(marks: string[], store?: Pick<Storage, "setItem" | "removeItem">): void {
  try {
    const s = store ?? globalThis.localStorage;
    if (marks.length) s.setItem(WIPE_KEY, marks.join("\n"));
    else s.removeItem(WIPE_KEY);
  } catch {
    // A store the page may not write: deleted now or not at all.
  }
}

/** Marks the copy `name` to delete (`WIPE_KEY`), beside any marked already. */
function markWipe(store: Pick<Storage, "getItem" | "setItem"> | undefined, name: string): void {
  if (!name) return;
  const marks = wipeMarks(store);
  if (marks.includes(name)) return;
  try {
    (store ?? globalThis.localStorage).setItem(WIPE_KEY, [...marks, name].join("\n"));
  } catch {
    // A store the page may not write: deleted now or not at all.
  }
}

/**
 * A pairing made on this screen: the copy of the kept config `openHub` could not open (`unopenedCopy`), given up now,
 * is marked to delete before the pairing's line starts (`wipePending`). Nothing marked when every config opened.
 */
export function wipeUnopened(store?: Pick<Storage, "getItem" | "setItem">): void {
  const name = unopenedCopy;
  unopenedCopy = null;
  if (name) markWipe(store, name);
}

/** Takes the mark of the copy `name` away, once it is gone: the others stay. */
function unmarkWipe(store: MarkStore | undefined, name: string): void {
  const marks = wipeMarks(store);
  if (marks.includes(name)) writeMarks(marks.filter((m) => m !== name), store);
}

/**
 * Deletes an IndexedDB database by its whole name: true once it is gone, false when it could not be (blocked by a
 * connection still open, refused, or past `ms`). `late`: the delete finished after all (unblocked, or past `ms`).
 */
function dropDatabase(full: string, idb: CopyStore | null, ms: number, late?: () => void): Promise<boolean> {
  if (!idb) return Promise.resolve(false);
  return new Promise<boolean>((resolve) => {
    let done = false;
    const end = (ok: boolean) => {
      if (done) return;
      done = true;
      clearTimeout(t);
      resolve(ok);
    };
    const t = setTimeout(() => end(false), ms);
    try {
      const r = idb.deleteDatabase(full);
      r.onsuccess = () => {
        if (done) late?.();
        end(true);
      };
      r.onerror = () => end(false);
      // Blocked: the request stays queued and finishes once the last connection closes (`late`, while the page lives).
      r.onblocked = () => end(false);
    } catch {
      end(false);
    }
  });
}

/**
 * Deletes the device's copy of a hub (`pill-sync:<name>`, its rows and its unsent outbox): true once it is gone,
 * false when it could not be (blocked by an engine that still has it open, refused, or past `ms`). `late`: it was
 * deleted after all, after `ms` or once unblocked, while the page lives.
 */
export function dropCopy(name: string, idb: CopyStore | null = idbOf(), ms = RELEASE_MS, late?: () => void): Promise<boolean> {
  if (!name) return Promise.resolve(true);
  return dropDatabase(`pill-sync:${name}`, idb, ms, late);
}

/**
 * The copies a sign-out or a restored backup left marked (`WIPE_KEY`) deleted, and each mark taken away once its copy
 * is gone, even late (a large copy deleted past `ms`), while the page lives. At start, before any engine; and before a
 * pairing's line starts, so a pairing to the same hub never reuses a copy still marked.
 */
export async function wipePending(store?: MarkStore, idb: CopyStore | null = idbOf(), ms = RELEASE_MS): Promise<void> {
  const marks = wipeMarks(store);
  await Promise.all(
    marks.map(async (name) => {
      const gone = () => unmarkWipe(store, name);
      if (await dropCopy(name, idb, ms, gone)) gone();
    }),
  );
}

/** What else a device keeps of the member it signed out: View bundles (`sidebar-pages/cache.ts`). */
export const SIGN_OUT_DATABASES: readonly string[] = ["pill-sidebar-pages"];

/** What `signOutHere`'s `copy` gives: the copy's name, or the name and when its engine said it stopped (`stopForSignOut`). */
export type SignOutCopy = string | { name: string; stopped?: Promise<unknown> };

/**
 * "Disconnect & sign out this device": the hub told to revoke this device (`revoke`, best effort: an answer that never
 * comes, the line down, or a refusal still signs it out here), then its hub and keys forgotten (`forgetDevice`), its
 * engine stopped with its disk closed and its copy deleted with the outbox (`copy`, which stops the engine and names
 * the copy, and `dropCopy` once it stopped; marked for the next start, `WIPE_KEY`, until it is gone), what else it
 * keeps of the member thrown away (its drafts, `clearDrafts`; its pictures, `clearCaches`; the palette's Recent,
 * `clearFrecency`; their Appearance choices, `clearLook`; its View bundles, `SIGN_OUT_DATABASES`), and the page loaded again onto the sign-in page. A pairing after it, to the same hub or
 * another, starts from nothing: no rows of the member before, no command of theirs sent again.
 *
 * A screen whose `pill.hub` another tab has since rewritten for another device (it signed in again) only forgets its
 * own: that pairing's copy, drafts and pictures stay. An empty `pill.hub` (signed out elsewhere already) still wipes.
 * `reload` is told whether another pairing is kept as it is called (`another`), however late that one came: it is that
 * tab's, never to be written over.
 */
export async function signOutHere(opts: {
  revoke: (() => Promise<unknown>) | null;
  device: DeviceKeys | null | undefined;
  copy?: (() => SignOutCopy) | null;
  clearDrafts?: (() => void) | null;
  clearCaches?: (() => void) | null;
  clearFrecency?: (() => void) | null;
  clearLook?: (() => void) | null;
  reload?: (another: boolean) => void;
  store?: MarkStore;
  idb?: CopyStore | null;
  ms?: number;
}): Promise<void> {
  const ms = opts.ms ?? RELEASE_MS;
  if (opts.revoke) {
    try {
      await settleWithin(opts.revoke(), ms);
    } catch {
      // Refused before it was sent: still signed out here.
    }
  }
  try {
    const gone = await forgetDevice(opts.device, opts.store);
    if (!gone && anotherDevice(opts.store)) return;
    const idb = opts.idb === undefined ? idbOf() : opts.idb;
    let name = "";
    let stopped: Promise<unknown> | undefined;
    try {
      const got = opts.copy?.() ?? "";
      if (typeof got === "string") name = got;
      else ({ name, stopped } = got);
    } catch {
      name = "";
    }
    if (name) {
      // Marked first: a page closed before the delete is done deletes it at the next start.
      markWipe(opts.store, name);
      // The engine's disk closed first (capped), so nothing it saves late opens the copy again after the delete.
      if (stopped) await settleWithin(stopped, ms);
      const unmark = () => unmarkWipe(opts.store, name);
      if (await dropCopy(name, idb, ms, unmark)) unmark();
    }
    for (const clear of [opts.clearDrafts, opts.clearCaches, opts.clearFrecency, opts.clearLook]) {
      try {
        clear?.();
      } catch {
        // What could not be cleared stays; nothing else depends on it.
      }
    }
    // Best effort, never marked: a cache of what the hub serves again.
    await Promise.all(SIGN_OUT_DATABASES.map((db) => dropDatabase(db, idb, ms)));
  } finally {
    (opts.reload ?? (() => location.reload()))(anotherDevice(opts.store));
  }
}

/** Whether `pill.hub` holds a pairing now (another tab's, once `forgetHub` left it): a store that cannot be read, none. */
function anotherDevice(store?: Pick<Storage, "getItem">): boolean {
  try {
    return (store ?? globalThis.localStorage).getItem(HUB_KEY) !== null;
  } catch {
    return false;
  }
}

/**
 * In the desktop app's window: its page is the hub's on loopback (`http://127.0.0.1:<port>`, the only address the
 * window loads), where the desktop writes its own `pill.hub` back before each load, so forgetting it signs nothing
 * out. A Tauri webview's own mark counts too.
 */
export function inDesktop(origin: string, w: object = {}): boolean {
  if ("__TAURI_INTERNALS__" in w || "__TAURI__" in w) return true;
  try {
    const u = new URL(origin);
    return u.protocol === "http:" && u.hostname === "127.0.0.1";
  } catch {
    return false;
  }
}

/**
 * Whether the hub this screen shows is on this very computer. In the desktop app: while Pill runs here, not while it is
 * connected to another device. With no shell, a browser on loopback (`inDesktop`), until it was moved to another
 * device's Pill (`kept`, its `pill.hub`, no longer names this page's own address).
 */
export function hubIsThisComputer(origin: string = globalThis.location?.origin ?? "", w: object = globalThis, kept: unknown = keptHere()): boolean {
  return inDesktop(origin, w) && !movedAway(origin, w, kept);
}

/**
 * Whether this page stands on the computer its hub runs on, so an address or a command of that computer's own works from
 * here: as `hubIsThisComputer`, and a plain browser too, by any name of its own computer (`localhost`, `[::1]`).
 */
export function onHubsComputer(origin: string = globalThis.location?.origin ?? "", w: object = globalThis, kept: unknown = keptHere()): boolean {
  try {
    if (!/^(localhost|\[::1\]|127(\.\d{1,3}){3})$/.test(new URL(origin).hostname)) return false;
  } catch {
    return false;
  }
  return !movedAway(origin, w, kept);
}

/** Whether a page served on this computer shows another device's Pill: as the shell says, else by where its kept hub is. */
function movedAway(origin: string, w: object, kept: unknown): boolean {
  const ws = desktopWorkspace(w);
  if (ws) return ws.mode !== "local";
  const c = kept as { url?: unknown; mode?: unknown } | null;
  if (!c || typeof c.url !== "string") return false;
  try {
    return c.mode === "relay" || byNumber(new URL(c.url).host) !== byNumber(new URL(origin).host);
  } catch {
    return false;
  }
}
const byNumber = (host: string): string => host.replace(/^(localhost|\[::1\])(?=:|$)/, "127.0.0.1");
function keptHere(): unknown {
  try {
    return configOf(globalThis.localStorage.getItem(HUB_KEY));
  } catch {
    return null;
  }
}

/**
 * Whether this device offers "Disconnect & sign out this device" (`SignOutHere`, and Settings' search for it): the
 * phone always, the web and the PWA. Never where the Pill is this computer's own: the desktop app's window signs itself
 * in to it again before each load. Connected to another device, the desktop app offers it on this device's own page
 * alone (`own`): General has the Connected to row for it.
 */
export function offersSignOutHere(connectOnly: boolean, origin: string, w: object = {}, own = false): boolean {
  if (connectOnly || !inDesktop(origin, w)) return true;
  return desktopWorkspace(w) ? own && !hubIsThisComputer(origin, w) : !hubIsThisComputer(origin, w);
}

/**
 * Whether the Hub row offers "Sign in again": signed out, and not where the Pill is this computer's own (`own`), where
 * the desktop app would sign itself in again.
 */
export function showSignInAgain(word: LinkWord, own: boolean): boolean {
  return word === "Signed out" && !own;
}
