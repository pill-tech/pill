// What a screen calls. The page holds a mirror of what it subscribed to,
// sent by the worker whenever it changes, so reading anything on screen is
// synchronous; everything else lives in the worker and costs the page
// nothing.
//
//   const pill = await Pill.start({ url, token, worker: new Worker(...) });
//   const stop = pill.watchRow("thread", id, (row) => draw(row));
//   const keys = pill.list(LISTS.discussions(project));   // undefined until watched
//   const { answer } = pill.send("thread.rename", { thread: id, title });

import { DICTATION_PCM_RATE } from "./dictation.js";
import { RELAY_DIAL_MOST, relayLineUrl, relaySocket } from "./relay.js";
import type { HubConnection, RelayPairLink, RelayTarget, TunnelOptions } from "./relay.js";
import type { DeviceAuth } from "./browserKeys.js";
import { CUA_TAKEOVER, HEALTH_KEY, MIN_VERSION, TERMINAL_CLIPBOARD, VERSION } from "./frames.js";
import type { ChangesGot, ChannelSentGot, Expect, HarnessSignInAction, HarnessUpdatesAction, PageAuthBundle, PageAuthScope, PageAuthStatus, Json, NodeHarnessSignIn, NodeHarnessUpdate, Provider, Row, UsageChange, UsageTickFrame, WeekDay, CuaHumanInput, CuaPipFrame, LiveScreenHeld, IntegrationPipFrameEvent, IntegrationSessionLiveUrlEvent, NotifyFrame, NotifyDismissFrame, RegisterPushFrame } from "./frames.js";
import type { OauthCaptureSaid, TerminalEventFrame, TerminalEventKind, TerminalNodeNote, TerminalSessionInfo, VerificationRequiredFrame } from "./frames.js";
import { Grace } from "./grace.js";
import type { GraceBounds } from "./grace.js";
import { rowId, ulid } from "./ids.js";
import { decode, encode } from "./wire.js";
import { specKey } from "./lists.js";
import type { ListSpec } from "./lists.js";
import type { Answer, FilesAsk, ItemsPageQuery, LowBandwidth, NoticesPageQuery, PageAuthAsk, PageAuthChange, PageResult, ViewContractChange, ThreadsPageQuery, Picks, SidebarPageStoreChange, Status, ToPage, ToWorker, UsageAsk, Value, Want, Window } from "./protocol.js";
import { foldPicks, isPicksDelta } from "./protocol.js";
import type { RouteSnapshot } from "./multiline.js";
import type { PlainWay } from "./plainWay.js";
import type { Route } from "./routes.js";
import type { UsageView } from "./usage.js";
import type { MemberUiPrefsPatch, ThreadsSearchArgs, ThreadsSearchResult } from "./uiPrefs.js";

/** A worker, or one end of a channel to an engine. */
export interface Port {
  postMessage(message: unknown): void;
  addEventListener(type: "message", listener: (event: MessageEvent) => void): void;
  removeEventListener?(type: "message", listener: (event: MessageEvent) => void): void;
  start?(): void;
  /** A worker's: ends it. `Pill.start` ends a worker that could not start. */
  terminate?(): void;
}

/** How long `Pill.start` waits for the worker's engine to be ready before it fails (`StartOptions.startTimeoutMs`). */
export const START_TIMEOUT_MS = 12_000;

/** A worker's events beside its messages: it would not load, threw, or sent what cannot be read. */
interface StartEvents {
  addEventListener?(type: "error" | "messageerror", listener: (event: Event) => void): void;
  removeEventListener?(type: "error" | "messageerror", listener: (event: Event) => void): void;
}

/** Words for a worker's `error` event: its message when it threw, else that it would not load or run. */
function workerFault(event: Event): string {
  const message = (event as ErrorEvent).message;
  return typeof message === "string" && message ? message : "the worker would not load or run";
}

export interface StartOptions {
  url: string;
  token: string;
  /** How this browser says which device it is, in place of `token` (`deviceAuth.ts`). */
  auth?: DeviceAuth;
  /** The worker running `worker.js`, or a port to an engine. */
  worker: Port;
  /** The name of the device's database for this hub. The address by default. */
  name?: string;
  /** Start from the device alone, without dialling. */
  offline?: boolean;
  /** Settings passed to the worker's engine. */
  saveEvery?: number;
  /** The project on screen from the start: the hello names it, so its discussions come first. */
  project?: string | null;
  /** The app version this bundle was built as, if baked in: the baseline an update is told against. */
  appVersion?: string;
  /** Reach the hub through this relay, end to end, rather than at `url` (which then only names the line). */
  relay?: RelayTarget;
  /** Every way to the hub known (`routesOf` of the workspace's connection), raced best first beside `url`. */
  routes?: Route[];
  /** Which hub this is (`hpk_…`), as kept from `status.hubKey` before: pinned from the start. */
  hubKey?: string;
  /** The hub's Ed25519 key, as kept from `status.e2eKey` before: what a way to the local network is checked against. */
  e2eKey?: string;
  /**
   * Hold a bounded working set rather than every row (`working_set`): the threads that matter now, their `seen` rows
   * and the latest notices. The rest is read a page at a time (`threadsPage`, `noticesPage`) or by id (`fetchThreads`);
   * a thread watched that the copy does not hold is asked for by itself. Off by default. A copy the device kept in the
   * other mode is let go at the start; `workingSetActive` says whether the hub holds one.
   */
  workingSet?: boolean;
  /**
   * Whether the page is a secure context, where plain `ws://` / `http://` to another machine is refused as mixed
   * content (`EngineOptions.pageSecure`): the worker's own reading by default. The app says it where the worker cannot
   * tell: in the Android app, whose page is `https://localhost`, it is false.
   */
  pageSecure?: boolean;
  /** Whether the line is taken as on a slow link from the start (`setLowBandwidth`): `auto`, as measured, by default. The app keeps the choice. */
  lowBandwidth?: LowBandwidth;
  /** The Android app's bridge to a hub over plain `http` and `ws` (`plainWay.ts`), for the worker's own requests. */
  plainWay?: PlainWay;
  /**
   * How long to wait for the engine to be ready (`START_TIMEOUT_MS` by default). Past it, or once the worker fails to
   * load, throws, or says its engine could not start, `start` fails (and the worker is ended) rather than wait for good.
   */
  startTimeoutMs?: number;
}

/** `cut`: a thread row watched whole (`keepThreadWhole`) the copy still holds cut, its whole row on its way. */
type Listener<T> = (value: T, pending: boolean, cut: boolean) => void;

interface Watched {
  sub: number;
  key: string;
  value: unknown;
  has: boolean;
  pending: boolean;
  /** A thread row watched whole that the copy still holds cut (`Value.cut`). */
  cut: boolean;
  listeners: Set<Listener<never>>;
  /** Of a thread: how many pieces its subscription asked for. */
  limit?: number;
  /** The worker was sent the subscription: only then is it told to let go of it. */
  sent: boolean;
  /** Of a thread: its view was moved (older pages, a jump) or its reader is up, so it is not as one just opened is. */
  moved?: boolean;
  /** Of a thread: how often its view was put back as it was left (`rest`). A window from before the last is not taken. */
  gen?: number;
  /** Of a thread: the watches that show it, each by a token of its own. With none, those left only keep it: it rests. */
  shows?: Set<object>;
  /**
   * Of a thread: the watches whose view it is, shown now or only out of sight, each by its token: those that showed it or
   * moved it, until they are let go of. One that only reads it ahead is none: with no other left, its view is put back.
   */
  views?: Set<object>;
  /** Of a thread: the worker was last told that it rests (`rest`), not that it is shown (`wake`). */
  resting?: boolean;
  /** Of a thread: how many `wake`s the worker has not answered (`woken`): until it has, `value` may be one from its rest. */
  waking?: number;
  /** Of a thread: told whether `value` is as fresh as the worker's (`isFresh`), as that changes. */
  fresh?: Set<(fresh: boolean) => void>;
}

/** Whether a thread's window is what the worker holds now, not one sent once in a while as it rested. */
const isFresh = (w: Watched): boolean => !w.resting && !w.waking;

/**
 * What is kept of a watch nothing listens to any more, by kind. Its subscription goes on meanwhile, so what is kept is
 * as fresh as when it was on screen, and watched again (a thread switched back to) it is drawn at once.
 */
export interface Retention {
  /** Threads' windows. */
  threads: GraceBounds;
  /** Lists and their snapshots. */
  lists: GraceBounds;
  /** Rows: held apart, so the hundreds a screen lets go of at once never push out its few lists. */
  rows: GraceBounds;
}

export const THREAD_GRACE_MS = 60_000;
export const THREAD_CACHE_MAX = 32;
export const LIST_GRACE_MS = 15_000;
export const LIST_CACHE_MAX = 64;
/** How many threads' windows are kept once the line drops: each is opened again on the next, before it is caught up. */
export const THREAD_CACHE_OFFLINE = 8;

export const RETENTION: Retention = {
  threads: { ms: THREAD_GRACE_MS, most: THREAD_CACHE_MAX },
  lists: { ms: LIST_GRACE_MS, most: LIST_CACHE_MAX },
  rows: { ms: LIST_GRACE_MS, most: LIST_CACHE_MAX },
};

export interface ThreadWatch {
  /** The window as it is now. */
  readonly value: Window | undefined;
  /** Shows `count` older pieces too, asking the hub for them if they are not held. */
  more(count?: number): void;
  /**
   * Where the reader is: the earliest seq of the turn at the top of what is drawn while scrolled up, `null` back at the
   * live end. Pieces from there on are never let go of as the live tail grows (the front cut keeps them).
   */
  reading(seq: number | null): void;
  /**
   * Puts piece `seq` on screen: read on to if it is near what is held, else one window around it (`limit` stored
   * pieces) away from the live tail. The window says `jumping`, then `jumped`.
   */
  jumpTo(seq: number, limit?: number): void;
  /** Of a window jumped to: newer pieces after it; read on to the live tail, it is live again. */
  moreNewer(): void;
  /** Back to the live tail, with every piece that came meanwhile. */
  jumpToLatest(): void;
  /**
   * Whether this watch only keeps the thread for now (a pane out of sight), or shows it. While every watch of a thread
   * only keeps it, it rests: its window comes once in a while, and the hub is not left to take it as watched (its screen
   * captured and sent). The view stays where it is, its reader's place with it, and is as it was once shown.
   */
  rest(resting: boolean): void;
  stop(): void;
}

/** The longest a verification nothing listens for yet is held, whatever a hub's clock says: as long as the hub holds one. */
const VERIFICATION_HELD_MS = 15 * 60_000;
/** Of how many threads at most, the last said kept: as many as the page keeps of threads and reads ahead, and more. */
const VERIFICATIONS_HELD_MOST = 64;

/** What the hub says of an account an open thread's person must verify. Its address is a one-time sign-in: kept in memory alone. */
export type VerificationRequiredGiven = Omit<VerificationRequiredFrame, "t">;

/** A sign-in address for an account, as the hub sent it. */
export interface SignInLinkGiven {
  account: string;
  link: string;
  code?: string;
}

/** What one of the board's reads answered (`board.read`, `board.tasks`, `board.leases`...), whole. */
export interface BoardGot {
  rev: number;
  name: string;
  result: Row;
}

/** What `board.read` is asked: a channel or subtree (`dev/hub`, `dev/`, `*`), one thread by any seq in it, or `all`, with filters. */
export interface BoardReadAsk {
  project: string;
  channel?: string;
  thread?: number;
  all?: boolean;
  by?: string[];
  labels?: string[];
  text?: string;
  mentions?: string;
  after?: number;
  before?: number;
  limit?: number;
  notices?: boolean;
}

/** Something happened on the board on screen. */
export type BoardEvent =
  /**
   * These channels were made or posted in; with `schedules`, a schedule was set, fired or ended; with `tasks`, a task
   * or lease moved in a channel outside the scope watched.
   */
  | { kind: "changed"; project: string; rev: number; channels: string[]; schedules?: boolean; tasks?: boolean }
  /** These messages are new or moved (labels, task, acks, replies), in the scope watched. */
  | { kind: "frame"; project: string; rev: number; from: number; to: number; msgs: Row[] }
  /**
   * More changed than frames carry: read `from`..`to` (`to` the head at `rev`). `from` is one past the
   * newest seq sent; past `to` to read the board afresh, the newest page in place of all that is held: only older
   * messages changed, or what is held is of a record since rolled back, and may be gone.
   */
  | { kind: "gap"; project: string; rev: number; from: number; to: number };

/** Deliverables or agents' pages changed in one place: what to read again, never what it now is. */
export interface DeliverablesEvent {
  rev: number;
  /** The project; null outside projects. */
  project: string | null;
  /** Those that changed, themselves or in a revision or a note. With none and no `pages`, anything watched may have. */
  deliverables: string[];
  /** Agents' pages changed there. */
  pages?: boolean;
}

/** Where a board is watched from: its scope, the newest seq held, and the revision of the read that holds it. */
export interface BoardAt {
  scope?: string;
  after?: number;
  rev?: number;
}

/** The board's change: kept for callers that only want to know which channels moved. */
export type BoardChange = Extract<BoardEvent, { kind: "changed" }>;

export interface Sent {
  /** The command's id, made here. */
  id: string;
  /** The hub's answer: done, or refused with its reason. What was drawn ahead is taken back on a refusal. */
  answer: Promise<Answer>;
}

/** What a dictation gave. */
export interface DictationResult {
  ok: boolean; text?: string; raw_text?: string; cleaned_text?: string; used_cleanup?: boolean; cleanup_warning?: string;
  provider?: string; model?: string; duration_ms?: number; error?: string; needs_setup?: boolean;
}

/** A price's context tier as `usage_settings` shows it: rates per 1M tokens above `aboveTokens` prompt tokens. */
export interface ContextTierView {
  aboveTokens: number;
  usdIn: number;
  usdOut: number;
  usdCacheRead: number | null;
  usdWriteShort: number | null;
  usdWriteLong: number | null;
}
/** A price's peak window as `usage_settings` shows it: a `multiplier`, or rates of its own (`null`: not given). */
export interface PeakWindowView {
  label?: string | null;
  days: WeekDay[];
  startMinute: number;
  endMinute: number;
  tz: string;
  multiplier: number | null;
  usdIn: number | null;
  usdOut: number | null;
  usdCacheRead: number | null;
  usdWriteShort: number | null;
  usdWriteLong: number | null;
}
/** A model's rules today: its context tiers and peak windows (each `[]` when none). */
export interface PriceRulesView {
  contextTiers: ContextTierView[];
  peakWindows: PeakWindowView[];
}
/** The member's own price, as `usage_settings` shows it (rates USD per 1M tokens). */
export interface PriceView {
  model: string;
  tier: number;
  from: string;
  tierOver: number | null;
  usdIn: number;
  usdOut: number;
  usdCacheRead: number | null;
  usdWriteShort: number | null;
  usdWriteLong: number | null;
  contextTiers: ContextTierView[];
  peakWindows: PeakWindowView[];
}
/** Today's standard rates per 1M tokens: `[input, output, cacheRead, cacheWrite5m, cacheWrite1h]`, every one filled in. */
export type ModelRates = [number, number, number, number, number];

/** What `usage_settings` answers. Plans never change a cost or a token total. */
export interface UsageSettings {
  tz: string;
  zone: string;
  machineTz: string;
  /** The book's version: the bundled version and the own prices' revision. */
  priceBook: string;
  /** A hash of every price in full (rates, tiers, windows): any edit changes it. */
  priceHash: string;
  pricesAsOf: string;
  prices: PriceView[];
  plans: Array<{ id: number; name: string; provider: string | null; usdMonth: number }>;
  unpriced: string[];
  /** `[id, name, provider, rates, rules]`: rates `null` for a model with no price. */
  models: Array<[string, string, string, ModelRates | null, PriceRulesView]>;
}

/** A note on a page (`note.add`), as the hub keeps it: `anchor` is the place as written (an `attach` anchor's JSON). */
export interface PageNote {
  id: string;
  page: string;
  version: number;
  anchor: string;
  kind: "text" | "highlight" | "draw" | "voice";
  body: string;
  state: "open" | "addressed" | "dismissed";
  by?: Json;
  at?: number;
  project?: string;
  thread?: string;
  /** How it was addressed or dismissed, once it is. */
  addressed?: { by: Json; at: number; version: number; how?: string };
  rev?: number;
  created_rev?: number;
}

/** A page as `page()` reads it. */
export interface PageText {
  rev: number;
  page: Row;
  version: number;
  content: string;
  notes: PageNote[];
  open_notes: number;
}

export { DICTATION_CHUNKED_AUDIO, DICTATION_CHUNK_MOST, DICTATION_PCM_RATE } from "./dictation.js";

/** How long a second `dictationWarm` for the same place is passed over: one mic press warms once. */
export const DICTATION_WARM_DEBOUNCE_MS = 1_500;

/**
 * How long after the app comes back to the front a quick redial and catch-up are kept from the page's listeners: the
 * copy it holds stays drawn as it was, and no "Reconnecting" or "Syncing" flickers for an app switch. Past it, the
 * line's state is said as it is. Long enough for a phone's redial through pill.link: the radio waking, the relay's and
 * the hub's answers, and what was missed.
 */
export const RESUME_QUIET_MS = 4_000;

/**
 * How long before the page hears it is back the line's drop may have been told already, and still be the return's own:
 * the worker thaws first, finds its line dead and says so, before a phone's web view (or the app) says it came back.
 */
export const WAKE_RACE_MS = 2_000;

/**
 * How long after the app comes back a line that looked well may still be found dead by the return's own ping (6 s for
 * its answer through a relay or with several ways, `Line`), and a little over for the word of it to reach the page.
 */
export const RETURN_CHECK_MS = 7_000;

/**
 * Window events the native shells (iOS and Android) fire on the page: `pillsyncwake`, the OS woke the app in the back
 * to fetch (a background refresh, a silent push, a periodic worker), so the line is checked and caught up while the
 * page stays hidden; `pillbackgroundexpiring`, the grace the OS gave the app in the back is about to end, so the copy
 * is saved now.
 */
export const SYNC_WAKE_EVENT = "pillsyncwake";
export const BACKGROUND_EXPIRING_EVENT = "pillbackgroundexpiring";

/** A status the page can draw from as it is: the copy read, the line open and caught up. */
function settled(s: Status | null): boolean {
  return !!s && s.ready && s.line === "open" && s.caughtUp;
}

/**
 * A status that only says the line is finding its way back, nothing the page must hear at once. A copy sent again from
 * nothing (`resent`) is: its lists come short of what is drawn, and must not be read as caught up.
 */
function quietable(s: Status): boolean {
  return s.ready && !s.resent && s.signedOut === undefined && !s.hubKeyChanged && !s.updating && s.line !== "stopped";
}

/** A thread's window the hub refused to open. */
function refused(w: Watched): boolean {
  return w.key.startsWith("t:") && (w.value as Window | undefined)?.failed !== undefined;
}

export class Pill {
  private port: Port;
  /** The last `dictationWarm` sent: where from, and when. */
  private lastWarm: { key: string; at: number } | null = null;
  private nextSub = 1;
  private nextReq = 1;
  private watched = new Map<string, Watched>();
  private bySub = new Map<number, Watched>();
  /** Watches nothing listens to, kept a while (`Retention`), by key. Each is in `watched` still, and live. */
  private readonly kept: { threads: Grace; lists: Grace; rows: Grace };
  private stopped = false;
  private answers = new Map<string, (answer: Answer) => void>();
  private replies = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void }>();
  private statusListeners = new Set<(status: Status) => void>();
  /** `until`'s waiters: told every status as it comes, never held for a resume. */
  private statusWaiters = new Set<(status: Status) => void>();
  /** Told each time the line opens again, as it comes (`onLineOpen`), never held for a resume. */
  private lineOpenListeners = new Set<() => void>();
  /** Told each time the copy is caught up again, as it comes (`onCaughtUp`), never held for a resume. */
  private caughtUpListeners = new Set<() => void>();
  /** Told the copy's revision each time the rows of it are told (`onRows`). */
  private rowsListeners = new Set<(rev: number) => void>();
  private refusalListeners = new Set<(answer: Answer & { ok: false }) => void>();
  private signInListeners = new Set<(link: SignInLinkGiven) => void>();
  private captureListeners = new Set<(said: OauthCaptureSaid) => void>();
  private verificationListeners = new Set<(required: VerificationRequiredGiven) => void>();
  private verificationClearedListeners = new Set<(thread: string) => void>();
  /** Those said before anything listened, each thread's last, until it runs out (`holdUnheard`). */
  private unheard = new Map<string, { frame: VerificationRequiredGiven; until: number; timer: ReturnType<typeof setTimeout> }>();
  private storeListeners = new Set<(change: SidebarPageStoreChange) => void>();
  private authListeners = new Set<(change: PageAuthChange) => void>();
  private contractListeners = new Set<(change: ViewContractChange) => void>();
  /** How many open items each project has in no outcome, as the worker last said (`other_item_counts`); null: the hub does not say. */
  private otherCounts: Record<string, number> | null = null;
  private otherCountListeners = new Set<(counts: Readonly<Record<string, number>> | null) => void>();
  private usageListeners = new Set<(tick: Omit<UsageTickFrame, "t">) => void>();
  private cuaListeners = new Set<(frame: Omit<CuaPipFrame, "t">) => void>();
  private cuaSeq = 0;
  private terminalListeners = new Set<(event: TerminalEvent) => void>();
  /**
   * The terminals this client watches (`terminalSubscribe`), by node and id, with the last output `seq` it was sent:
   * subscribed again from there when the line opens again or the terminal's node comes back, and from the start of the
   * node's window (its listeners told `lagged` first, to reset their screens) when output could not be sent whole.
   */
  private terminalsWatched = new Map<string, TerminalWatched>();
  private liveScreenListeners = new Set<(thread: string) => void>();
  /** The live screens the worker last said of each thread on screen (`liveScreen`). */
  private liveScreens = new Map<string, { allowed: boolean; held: LiveScreenHeld[] }>();
  private integrationPipListeners = new Set<(frame: IntegrationPipFrameEvent) => void>();
  private integrationLiveUrlListeners = new Set<(frame: IntegrationSessionLiveUrlEvent) => void>();
  private notifyListeners = new Set<(frame: Omit<NotifyFrame, "t">) => void>();
  private notifyDismissListeners = new Set<(frame: Omit<NotifyDismissFrame, "t">) => void>();
  private boardListeners = new Map<string, Set<(event: BoardEvent) => void>>();
  /** Who hears of deliverables that changed, each with the project it watches (null: the whole workspace's). */
  private deliverablesWatches = new Set<{ project: string | null; fn: (event: DeliverablesEvent) => void }>();
  /** What the engine was last told to watch: a project's, the whole workspace's (null), or nothing. */
  private deliverablesSaid: string | null | undefined = undefined;
  /** What each board is watched with, moved on by each frame and gap delivered: put on screen again, it resumes from there. */
  private boardScope = new Map<string, BoardAt>();
  /** The state of the line and the copy. */
  status: Status = { line: "offline", rttMs: null, slowLink: false, lowBandwidth: "auto", ready: false, whole: false, caughtUp: false, first: false, core: false, writer: false, rev: 0, member: null, waiting: 0, updateAvailable: null, updating: null };
  /** Values the page was sent, and messages that carried them; messages the page posted, and subscriptions in them. */
  readonly counts = { values: 0, messages: 0, woken: 0, busy: 0, posted: 0, subs: 0 };
  /** Subscriptions made and let go since the last post: they go together, in one message. */
  private subsOwed = new Map<number, Want>();
  private unsubsOwed: number[] = [];
  private owedSoon = false;
  /** What `watchPage` listens to, let go on `stop`. */
  private unwatchPage: Array<() => void> = [];
  /** When the page last told the worker it was shown: a burst of wakes is told once. */
  private shownAt = -Infinity;
  /** The page was said put away and not said shown since: a `focus` now is it coming back. */
  private wasHidden = false;
  /** Shown again before the engine was ready: said once it is. */
  private shownOwed = false;
  /** Until when, after the app came back, a line finding its way back is not said to the page (`RESUME_QUIET_MS`). */
  private quietUntil = -Infinity;
  /**
   * Until when a drop of a line that looked well as the app came back is that return's own (`RETURN_CHECK_MS`): the
   * first one begins a quiet of its own, once a return. Never set by a return that found the line down already.
   */
  private checkUntil = -Infinity;
  /** What the page's listeners were last told; while quiet, the status held back is `this.status`. */
  private told: Status | null = null;
  /** The last settled status the listeners were told, until a status that is no mere redial, or a quiet that ran out. */
  private lastSettled: Status | null = null;
  /** When they were first told it was settled no more. */
  private dippedAt = -Infinity;
  private quietTimer: ReturnType<typeof setTimeout> | null = null;

  /** Who waits for the hub's word on this browser's key (`addDeviceKey`). */
  private keyKept: ((kept: { key?: string; hub_key?: string } | null) => void) | null = null;

  /** What the constructor listens to the port with: let go when `start` fails. */
  private readonly onMessage = (event: MessageEvent) => this.receive(event.data as ToPage);
  /** While `start` waits: the worker said its engine could not start (`boot_error`). */
  private bootError: ((message: string) => void) | null = null;

  constructor(port: Port, retention: Partial<Retention> = {}) {
    this.port = port;
    const grace = (kind: keyof Retention) => new Grace(retention[kind] ?? RETENTION[kind], (key) => this.release(key));
    this.kept = { threads: grace("threads"), lists: grace("lists"), rows: grace("rows") };
    port.addEventListener("message", this.onMessage);
    port.start?.();
  }

  /** Starts the worker on a hub, and resolves once the copy can be drawn from. */
  static async start(opts: StartOptions): Promise<Pill> {
    // Before anything else: the wait for the engine (`START_TIMEOUT_MS`) is counted from here, the worker's load included.
    // By the wall clock, which the worker reads too. Not `performance.timeOrigin + performance.now()`: Chromium fixes
    // `timeOrigin` as each context starts, so the clock set, or the device asleep, since the page loaded parts the two.
    const startedAt = Date.now();
    const pill = new Pill(opts.worker);
    opts.worker.postMessage({
      op: "init",
      url: opts.url,
      token: opts.token,
      ...(opts.auth ? { auth: opts.auth } : {}),
      name: opts.name ?? opts.url,
      offline: opts.offline ?? false,
      startedAt,
      ...(opts.saveEvery !== undefined ? { saveEvery: opts.saveEvery } : {}),
      ...(opts.project ? { project: opts.project } : {}),
      ...(opts.appVersion ? { appVersion: opts.appVersion } : {}),
      ...(opts.relay ? { relay: { relayUrl: opts.relay.relayUrl, hubKey: opts.relay.hubKey } } : {}),
      ...(opts.routes ? { routes: opts.routes } : {}),
      ...(opts.hubKey ? { hubKey: opts.hubKey } : {}),
      ...(opts.e2eKey ? { e2eKey: opts.e2eKey } : {}),
      ...(opts.workingSet ? { workingSet: true } : {}),
      ...(typeof opts.pageSecure === "boolean" ? { pageSecure: opts.pageSecure } : {}),
      ...(opts.lowBandwidth ? { lowBandwidth: opts.lowBandwidth } : {}),
      ...(opts.plainWay ? { plainWay: opts.plainWay } : {}),
    });
    pill.watchPage();
    try {
      await pill.readyOrFailed(opts.startTimeoutMs ?? START_TIMEOUT_MS);
    } catch (e) {
      pill.abandon();
      throw e;
    }
    return pill;
  }

  /**
   * Resolves once the status says `ready`. Fails once the worker fails to load or throws (`error`), sends what cannot be
   * read (`messageerror`), says its engine could not start (`boot_error`), or `ms` pass first. Whatever it listened
   * with is let go as it settles.
   */
  private readyOrFailed(ms: number): Promise<void> {
    if (this.status.ready) return Promise.resolve();
    const port = this.port as unknown as StartEvents;
    return new Promise<void>((resolve, reject) => {
      let timer: ReturnType<typeof setTimeout> | null = null;
      const settle = (fn: () => void) => {
        this.statusWaiters.delete(onStatus);
        port.removeEventListener?.("error", onError);
        port.removeEventListener?.("messageerror", onMessageError);
        this.bootError = null;
        if (timer !== null) clearTimeout(timer);
        timer = null;
        fn();
      };
      const fail = (why: string) => settle(() => reject(new Error(`Pill's sync worker could not start: ${why}`)));
      const onStatus = (status: Status) => {
        if (status.ready) settle(resolve);
      };
      const onError = (event: Event) => fail(workerFault(event));
      const onMessageError = () => fail("it sent a message the page could not read");
      this.statusWaiters.add(onStatus);
      port.addEventListener?.("error", onError);
      port.addEventListener?.("messageerror", onMessageError);
      this.bootError = (message) => fail(message);
      if (ms > 0 && Number.isFinite(ms)) timer = setTimeout(() => fail(`not ready within ${ms} ms`), ms);
    });
  }

  /** A start that failed: nothing it listened to is held, and the worker is ended, so the page can say so and reload. */
  private abandon(): void {
    for (const unwatch of this.unwatchPage.splice(0)) unwatch();
    if (this.quietTimer) clearTimeout(this.quietTimer);
    this.quietTimer = null;
    this.forgetKept();
    this.port.removeEventListener?.("message", this.onMessage);
    try {
      this.port.terminate?.();
    } catch {
      /* ended already */
    }
  }

  private post(message: ToWorker) {
    // What was subscribed before this message reaches the worker before it.
    this.flushSubs();
    this.counts.posted++;
    this.port.postMessage(message);
  }

  /** Subscriptions owed to the worker, sent as one message. */
  private flushSubs() {
    this.owedSoon = false;
    if (this.subsOwed.size === 0 && this.unsubsOwed.length === 0) return;
    const subs = Array.from(this.subsOwed, ([sub, what]) => ({ sub, what }));
    const unsubs = this.unsubsOwed;
    this.subsOwed.clear();
    this.unsubsOwed = [];
    this.counts.posted++;
    this.counts.subs += subs.length;
    for (const { sub } of subs) {
      const w = this.bySub.get(sub);
      if (w) w.sent = true;
    }
    if (subs.length === 1 && unsubs.length === 0) this.port.postMessage({ op: "sub", sub: subs[0]!.sub, what: subs[0]!.what } satisfies ToWorker);
    else if (subs.length === 0 && unsubs.length === 1) this.port.postMessage({ op: "unsub", sub: unsubs[0]! } satisfies ToWorker);
    else this.port.postMessage({ op: "subs", subs, unsubs } satisfies ToWorker);
  }

  /** Owed once a subscription, however often it is asked again before it goes: as it was last asked. */
  private subLater(sub: number, what: Want) {
    this.subsOwed.set(sub, what);
    this.soon();
  }

  private unsubLater(w: Watched) {
    // What is owed of it never goes. The worker is told only of one it was sent: made and let go before, neither goes.
    this.subsOwed.delete(w.sub);
    if (w.sent) this.unsubsOwed.push(w.sub);
    this.soon();
  }

  private soon() {
    if (this.owedSoon) return;
    this.owedSoon = true;
    queueMicrotask(() => this.flushSubs());
  }

  /**
   * Tells the worker when the page is shown or put away, and when the device is back online: a line left half-open
   * while away is checked at once. iOS Safari and a home-screen app, brought back from the back-forward cache or the
   * app switcher, may say so only with `pageshow` (a restore: `persisted`) or `focus`, never with `visibilitychange`.
   * A wake is said only once the engine has read the device's copy (`status.ready`): it dials by itself then, and a
   * wake before would dial without the copy, with nothing held. A `focus` counts only after the page was put away (a
   * window switched back to while shown is no wake), and a burst of wakes is said once.
   */
  private watchPage() {
    type Target = { addEventListener?(type: string, fn: (event?: Event) => void): void; removeEventListener?(type: string, fn: (event?: Event) => void): void };
    const g = globalThis as unknown as Target & { document?: Document };
    const doc = g.document;
    const on = (target: Target, type: string, fn: (event?: Event) => void) => {
      if (!target.addEventListener) return;
      target.addEventListener(type, fn);
      this.unwatchPage.push(() => target.removeEventListener?.(type, fn));
    };
    const shown = () => {
      if (doc?.visibilityState === "hidden") return;
      this.sayShown();
    };
    const away = () => this.sayAway();
    if (doc) on(doc as unknown as Target, "visibilitychange", () => (doc.visibilityState === "visible" ? shown() : away()));
    on(g, "online", () => {
      if (this.status.ready) this.post({ op: "online" });
    });
    on(g, "pagehide", away);
    on(g, "pageshow", (event) => {
      if ((event as { persisted?: boolean } | undefined)?.persisted === true) shown();
    });
    on(g, "focus", () => {
      if (this.wasHidden) shown();
    });
    // The native shells' own word: the OS woke the app in the back (the page stays hidden, so it is no show), or the
    // time it gives the app there is running out.
    on(g, SYNC_WAKE_EVENT, () => {
      if (this.status.ready) this.post({ op: "online", back: true });
    });
    on(g, BACKGROUND_EXPIRING_EVENT, away);
  }

  /**
   * The app came back to the front, as the native shell says (`platform.onResume`): the line is checked at once, even
   * when the web view has not said `visibilitychange` (iOS and Android web views may say it late, or not at all, after
   * an app switch). A wake told by the page a moment ago is not told twice. `fromBackground` false: something lay over
   * the app a moment (Notification Center, Control Center, Android's shade) and it was never put away, so nothing is
   * shown again: the line is only asked, and a redial it finds needed is kept as quiet as a return's. A page that was
   * itself said hidden meanwhile is back all the same.
   */
  resumed(opts: { fromBackground?: boolean } = {}): void {
    if (opts.fromBackground === false && !this.wasHidden) {
      this.glanced();
      return;
    }
    this.wasHidden = true;
    this.sayShown();
  }

  /**
   * The page is shown again, as the app says before any of its screens hears it: the worker checks the line before it is
   * handed what they then ask. Told once with the page's own events, which may come after it.
   */
  shown(): void {
    this.sayShown();
  }

  /**
   * The app was put away, as the native shell says (`platform.onBackground`): told as the page's own `visibilitychange` or
   * `pagehide` is, for a web view that says it late, or not at all (one still hidden from before the app came back).
   * Nothing more is told once either said it.
   */
  backgrounded(): void {
    if (this.wasHidden && !this.shownOwed) return;
    this.sayAway();
  }

  /** Tells the worker the page is put away: a show owed is not, and the next show is told however soon it comes. */
  private sayAway() {
    this.wasHidden = true;
    this.shownOwed = false;
    this.shownAt = -Infinity;
    this.post({ op: "shown", visible: false });
  }

  /** Back from under something that lay over the app (`resumed`). An outage said already is not made quiet by it. */
  private glanced() {
    if (!this.status.ready) return;
    const now = Date.now();
    if (settled(this.status)) {
      this.quietUntil = Math.max(this.quietUntil, now + RESUME_QUIET_MS);
      this.checkUntil = now + RETURN_CHECK_MS;
    }
    // Shown a moment ago: the line is being checked already.
    if (now - this.shownAt < 250) return;
    this.post({ op: "nudge", mode: "gentle" });
  }

  /**
   * Tells the worker the page is shown, once for a burst. Before the engine is `ready`, it is owed instead, if the
   * page was said put away meanwhile, and told once it is: the engine has dialled by then.
   */
  private sayShown() {
    if (!this.status.ready) {
      if (this.wasHidden) this.shownOwed = true;
      return;
    }
    const back = this.wasHidden;
    this.wasHidden = false;
    this.shownOwed = false;
    const now = Date.now();
    // Back from the background: the copy on screen stays as it is while the line finds its way back.
    if (back) {
      this.quietUntil = now + RESUME_QUIET_MS;
      this.checkUntil = settled(this.status) ? now + RETURN_CHECK_MS : -Infinity;
      this.holdReturn(now);
    }
    if (now - this.shownAt < 250) return;
    this.shownAt = now;
    this.post({ op: "shown", visible: true });
  }

  /**
   * The app is back and the line is finding its way again already: what was held while away is held for the quiet from
   * now, and a drop told just before the page heard it was back (`WAKE_RACE_MS`) is taken back, the page told the
   * settled status it had.
   */
  private holdReturn(now: number) {
    if (settled(this.status) || !quietable(this.status)) return;
    if (!settled(this.told)) {
      const was = this.lastSettled;
      if (!was || now - this.dippedAt > WAKE_RACE_MS) return;
      this.told = was;
      for (const fn of [...this.statusListeners]) fn(was);
    }
    this.tellStatus();
  }

  private receive(message: ToPage) {
    const t0 = performance.now();
    try {
      this.dispatch(message);
    } finally {
      this.counts.busy += performance.now() - t0;
    }
  }

  private dispatch(message: ToPage) {
    switch (message.op) {
      case "values":
        this.counts.messages++;
        for (const v of message.values) this.take(v);
        // A test's stand-in for the worker may say none: nothing is known of how far the rows are.
        if (typeof message.rev === "number") for (const fn of [...this.rowsListeners]) fn(message.rev);
        break;
      case "woken": {
        const w = this.bySub.get(message.sub);
        if (!w?.waking) break;
        w.waking--;
        this.tellFresh(w);
        break;
      }
      case "answer": {
        const answer = message.answer;
        this.answers.get(answer.id)?.(answer);
        this.answers.delete(answer.id);
        if (!answer.ok) for (const fn of this.refusalListeners) fn(answer);
        break;
      }
      case "status": {
        const was = this.status;
        this.status = message.status;
        // Typed for the hub paired with: not kept for the one the person may trust in its place.
        if (message.status.hubKeyChanged) for (const watched of this.terminalsWatched.values()) this.refuseHeldInput(watched, TERMINAL_INPUT_ANOTHER_HUB);
        if (this.shownOwed && message.status.ready) this.sayShown();
        for (const fn of [...this.statusWaiters]) fn(message.status);
        // The line's own edges, as they come: what was asked of a line that went is asked again of the new one even
        // when the page is not told it went (`RESUME_QUIET_MS`).
        if (message.status.line === "open" && was.line !== "open") {
          this.sayLineOpen();
          if (this.terminalsWatched.size > 0) this.resubscribeTerminals();
        }
        if (message.status.caughtUp && !was.caughtUp) this.sayCaughtUp();
        // The windows kept stay subscribed, so the next line catches them up as it does those on screen; only the last
        // few, so a phone coming back does not open every thread it went through before the one it shows.
        if (message.status.line !== "open" && was.line === "open") this.kept.threads.trim(THREAD_CACHE_OFFLINE);
        // Signed out: nothing of what was held is kept.
        if (message.status.signedOut !== undefined && was.signedOut === undefined) {
          for (const kept of Object.values(this.kept)) kept.flush();
          for (const thread of [...this.unheard.keys()]) this.dropUnheard(thread);
        }
        this.tellStatus();
        break;
      }
      case "caught_up":
        this.sayCaughtUp();
        break;
      case "board":
        for (const fn of this.boardListeners.get(message.project) ?? []) fn({ kind: "changed", project: message.project, rev: message.rev, channels: message.channels, ...(message.schedules ? { schedules: true } : {}), ...(message.tasks ? { tasks: true } : {}) });
        break;
      case "board_frame":
        this.boardMoved(message.project, message.to, message.rev);
        for (const fn of this.boardListeners.get(message.project) ?? []) fn({ kind: "frame", project: message.project, rev: message.rev, from: message.from, to: message.to, msgs: message.msgs });
        break;
      case "board_gap":
        this.boardMoved(message.project, message.to, message.rev);
        for (const fn of this.boardListeners.get(message.project) ?? []) fn({ kind: "gap", project: message.project, rev: message.rev, from: message.from, to: message.to });
        break;
      case "other_item_counts":
        this.otherCounts = message.counts;
        for (const fn of [...this.otherCountListeners]) fn(message.counts);
        break;
      case "deliverables": {
        const event: DeliverablesEvent = { rev: message.rev, project: message.project, deliverables: message.deliverables, ...(message.pages ? { pages: true } : {}) };
        // One that names nothing, of no project, may speak for the whole workspace: everyone hears it.
        const any = message.project === null && !message.deliverables.length && !message.pages;
        for (const watch of [...this.deliverablesWatches]) if (any || watch.project === null || watch.project === message.project) watch.fn(event);
        break;
      }
      case "usage_tick":
        for (const fn of this.usageListeners) fn(message.tick);
        break;
      case "cua_pip":
        for (const fn of this.cuaListeners) fn(message.frame);
        break;
      case "live_screen":
        if (message.allowed || message.held.length) this.liveScreens.set(message.thread, { allowed: message.allowed, held: message.held });
        else this.liveScreens.delete(message.thread);
        for (const fn of [...this.liveScreenListeners]) fn(message.thread);
        break;
      case "terminal_event":
        this.terminalEvent(message.frame);
        break;
      case "integration_pip":
        for (const fn of this.integrationPipListeners) fn(message.frame);
        break;
      case "integration_live_url":
        for (const fn of this.integrationLiveUrlListeners) fn(message.frame);
        break;
      case "notify":
        for (const fn of this.notifyListeners) fn(message.frame);
        break;
      case "notify_dismiss":
        for (const fn of this.notifyDismissListeners) fn(message.frame);
        break;
      case "sign_in_link":
        for (const fn of this.signInListeners) fn({ account: message.account, link: message.link, ...(message.code ? { code: message.code } : {}) });
        break;
      case "verification_required":
        if (!this.verificationListeners.size && this.status.signedOut === undefined) this.holdUnheard(message.frame);
        for (const fn of this.verificationListeners) fn({ ...message.frame });
        break;
      case "verification_cleared":
        this.dropUnheard(message.thread);
        for (const fn of this.verificationClearedListeners) fn(message.thread);
        break;
      case "thread_closed":
        // The hub says no more of the thread's verification, that it is over either, and says it again if it is opened.
        this.dropUnheard(message.thread);
        break;
      case "device_key_kept":
        this.keyKept?.(message.kept);
        break;
      case "oauth_capture":
        for (const fn of this.captureListeners) fn({ ...message.said });
        break;
      case "sidebar_page_store_changed":
        for (const fn of this.storeListeners) fn({ ...message.change });
        break;
      case "sidebar_page_auth_changed":
        for (const fn of this.authListeners) fn({ ...message.change, status: { ...message.change.status } });
        break;
      case "view_contract_changed":
        for (const fn of this.contractListeners) fn({ ...message.change });
        break;
      case "reply": {
        const waiting = this.replies.get(message.req);
        this.replies.delete(message.req);
        if (message.failed !== undefined) waiting?.reject(new Error(message.failed));
        else waiting?.resolve(message.value);
        break;
      }
      case "boot_error":
        // Heard only while `start` waits: after, the engine that started is the one the page has.
        this.bootError?.(message.message);
        break;
    }
  }

  private take(v: Value) {
    this.counts.values++;
    const w = this.bySub.get(v.sub);
    if (!w) return;
    // Sent before the worker heard its view was put back (`leave`): where the thread was left, not where it is.
    if (w.gen !== undefined && v.gen !== w.gen) return;
    // A snapshot sent again as what changed: folded into the one held.
    w.value = isPicksDelta(v.value) ? foldPicks(w.value as Picks | undefined, v.value) : v.value;
    w.has = true;
    w.pending = v.pending ?? false;
    w.cut = v.cut === true;
    // A thread kept that the hub no longer has open: let go of, so opened again it is asked for afresh.
    if (w.listeners.size === 0 && this.poolOf(w.key)?.has(w.key) && refused(w)) {
      this.poolOf(w.key)!.take(w.key);
      this.release(w.key);
      return;
    }
    for (const fn of w.listeners) {
      this.counts.woken++;
      (fn as Listener<unknown>)(w.value, w.pending, w.cut);
    }
  }

  /** `shows`: of a thread, this watch's token where it shows the thread rather than only keeps it (`Watched.shows`). */
  private watch<T>(key: string, what: Want, fn: Listener<T>, shows?: object): () => void {
    const was = this.watched.get(key);
    const held: Watched = was ?? { sub: this.nextSub++, key, value: undefined, has: false, pending: false, cut: false, sent: false, listeners: new Set() };
    if (!was) {
      this.watched.set(key, held);
      this.bySub.set(held.sub, held);
      if ("thread" in what) held.limit = what.limit ?? 200;
      this.subLater(held.sub, what);
    } else {
      this.poolOf(key)?.take(key);
      // Held for fewer pieces than are asked for now, kept or read ahead: the same subscription, asked again for as many.
      if ("thread" in what && (what.limit ?? 200) > (held.limit ?? 200)) {
        held.limit = what.limit ?? 200;
        this.subLater(held.sub, what);
      }
    }
    held.listeners.add(fn as Listener<never>);
    if ("thread" in what) this.showing(held, shows);
    // Each stop lets go once: a stale one called again, after the key was let go and watched anew, must not take
    // the newer watch (`watched` holds the new entry under the same key) with it.
    let stopped = false;
    const stop = () => {
      if (stopped) return;
      stopped = true;
      held.listeners.delete(fn as Listener<never>);
      if (shows) held.shows?.delete(shows), held.views?.delete(shows);
      if (this.watched.get(held.key) !== held) return;
      if (held.listeners.size === 0) this.leave(held);
      // A thread those left may only keep. A pane's among them, it rests with its view as it is; read ahead alone, it is
      // no one's view any more, and is put back as if nothing were left.
      else if (held.moved && !held.views?.size) this.putBack(held);
      else if (held.shows) this.showing(held);
    };
    if (held.has) {
      try {
        fn(held.value as T, held.pending, held.cut);
      } catch (e) {
        // The caller gets nothing to stop it with: nothing of it stays.
        stop();
        throw e;
      }
    }
    return stop;
  }

  /**
   * Tells the worker a thread is shown (`wake`) or at rest (`rest`), once, as the first watch that shows it comes or the
   * last goes. Never with `gen`: a watch at rest still holds its view, which stays where its reader left it.
   */
  private showing(w: Watched, shows?: object) {
    if (shows) (w.shows ??= new Set()).add(shows), (w.views ??= new Set()).add(shows);
    const resting = !w.shows?.size;
    if (resting === (w.resting ?? false)) return;
    w.resting = resting;
    if (!resting) w.waking = (w.waking ?? 0) + 1;
    this.post({ op: resting ? "rest" : "wake", sub: w.sub });
    this.tellFresh(w);
  }

  private tellFresh(w: Watched) {
    for (const fn of w.fresh ?? []) fn(isFresh(w));
  }

  /** Where a watch nothing listens to is kept, by its key; nowhere for one that asks more of the hub (`keepThreadWhole`). */
  private poolOf(key: string): Grace | null {
    if (key.startsWith("t:")) return this.kept.threads;
    if (key.startsWith("l:") || key.startsWith("p:")) return this.kept.lists;
    if (key.startsWith("r:")) return this.kept.rows;
    return null;
  }

  /**
   * Nothing listens to a watch any more: kept a while (`Retention`), or let go of at once where there is nothing to keep
   * (no value came yet, or the hub refused the thread, to be asked again when it is next opened).
   */
  private leave(w: Watched) {
    const pool = this.poolOf(w.key);
    if (!pool || this.stopped || !w.has || refused(w)) {
      this.release(w.key);
      return;
    }
    if (w.moved) this.putBack(w);
    else if (pool === this.kept.threads) this.showing(w);
    pool.hold(w.key);
  }

  /**
   * No one's view of a thread is left (`Watched.views`), and the last one moved it. Opened again, a thread is at its live
   * tail with the pieces a watch asks for, never where it was left: the worker puts its view back so. A window away from
   * the tail, or one saying where it jumped, is not shown again meanwhile, nor is one still on its way from before (`gen`).
   */
  private putBack(w: Watched) {
    w.moved = false;
    w.gen = (w.gen ?? 0) + 1;
    w.resting = true;
    this.post({ op: "rest", sub: w.sub, gen: w.gen });
    const value = w.value as Window | undefined;
    if (value && (value.detached || value.jumping !== undefined || value.jumped !== undefined || value.jumpFailed !== undefined)) {
      w.has = false;
      w.value = undefined;
    }
    this.tellFresh(w);
  }

  /** A watch is let go of, in the worker too. */
  private release(key: string) {
    const w = this.watched.get(key);
    if (!w || w.listeners.size > 0) return;
    this.watched.delete(key);
    this.bySub.delete(w.sub);
    this.unsubLater(w);
  }

  /** The engine is stopping: what is kept goes with it, and the worker need not be told. */
  private forgetKept() {
    this.stopped = true;
    for (const kept of Object.values(this.kept)) {
      for (const key of kept.clear()) {
        const w = this.watched.get(key);
        this.watched.delete(key);
        if (w) this.bySub.delete(w.sub);
      }
    }
  }

  // ------------------------------------------------------------------ reads

  /** A row, if something on screen watches it: `null` when there is none, `undefined` when not watched or not come yet. */
  row(kind: string, key: string): Row | null | undefined {
    return this.watched.get(`r:${kind}:${key}`)?.value as Row | null | undefined;
  }

  /** Whether a watched row is drawn ahead of a command's answer. */
  pending(kind: string, key: string): boolean {
    return this.watched.get(`r:${kind}:${key}`)?.pending ?? false;
  }

  /** The health mark and its three parts (`recall`, `harnesses`, `places`), if watched and come. */
  health(): Row | null | undefined {
    return this.row("health", HEALTH_KEY);
  }

  /** Wakes with each health row the hub sends. */
  watchHealth(fn: Listener<Row | null>): () => void {
    return this.watchRow("health", HEALTH_KEY, fn);
  }

  watchRow(kind: string, key: string, fn: Listener<Row | null>): () => void {
    return this.watch(`r:${kind}:${key}`, { row: { kind, key } }, fn);
  }

  /**
   * Holds a thread's row whole while watched (`Want.whole`): a copy that holds it cut (`SLIM_THREAD`, what a list
   * draws) asks the hub for the rest, as for a thread opened. `fn`, if given, and every watch of the row (`watchRow`,
   * the app's `useRow`) then get it whole; `row("thread", key)` has a value only while such a plain watch holds it,
   * as ever. For a screen that draws more of a thread than a list does without opening it (where a task's worker
   * runs). `fn` wakes as `watchRow`'s does, told too whether the row is still held cut (`cut`): what a screen reads
   * off the rest of the row waits until it is false, rather than reading the cut row's missing fields as unset.
   */
  keepThreadWhole(key: string, fn: Listener<Row | null> = () => {}): () => void {
    return this.watch(`w:thread:${key}`, { row: { kind: "thread", key }, whole: true }, fn);
  }

  /** Whether a thread row held whole (`keepThreadWhole`) is in whole: `undefined` while not held so, or not come yet. */
  threadWhole(key: string): boolean | undefined {
    const w = this.watched.get(`w:thread:${key}`);
    return w?.has ? !w.cut : undefined;
  }

  /**
   * Many rows watched at once: one message to the worker and one back with
   * every value, however many there are. `fn` is told which row changed.
   * Rows already watched elsewhere are shared, as with `watchRow`.
   */
  subMany(rows: Array<{ kind: string; key: string }>, fn: (kind: string, key: string, row: Row | null, pending: boolean) => void): () => void {
    const stops = rows.map(({ kind, key }) => this.watchRow(kind, key, (row, pending) => fn(kind, key, row, pending)));
    return () => {
      for (const stop of stops) stop();
    };
  }

  /** A list snapshot, if something on screen watches it. */
  picks(spec: ListSpec, fields: string[]): Picks | undefined {
    return this.watched.get(`p:${specKey(spec)}:${JSON.stringify(fields)}`)?.value as Picks | undefined;
  }

  /**
   * A list's keys with a few fields of each member: what a long list is
   * grouped or filtered by without watching every row. Wakes when the list
   * moves or one of these fields changes on a member.
   */
  watchPicks(spec: ListSpec, fields: string[], fn: Listener<Picks>): () => void {
    return this.watch(`p:${specKey(spec)}:${JSON.stringify(fields)}`, { picks: spec, fields }, fn);
  }

  /** A list's keys, if something on screen watches it. */
  list(spec: ListSpec): string[] | undefined {
    return this.watched.get(`l:${specKey(spec)}`)?.value as string[] | undefined;
  }

  /** Wakes when the list's membership or order changes; a member row's own changes do not wake it. */
  watchList(spec: ListSpec, fn: Listener<string[]>): () => void {
    return this.watch(`l:${specKey(spec)}`, { list: spec }, fn);
  }

  /** A thread's window, if it is on screen, or was a moment ago (`Retention`): as fresh as if it still were. */
  thread(thread: string): Window | undefined {
    return this.watched.get(`t:${thread}`)?.value as Window | undefined;
  }

  /**
   * Puts a thread on screen: the hub sends what it lacks and then each
   * piece as it arrives. `limit`: how many of its last joined pieces to show.
   * Every watch of a thread in this tab shares one engine sub (`t:${thread}`): a `reading` from any of them is that
   * sub's one `readSeq`, the last told winning. The engine tells readers apart only across subs (`reading`'s
   * `othersUp`), and `splitPane.ts` never shows one thread in both panes today; two panes on the same thread would
   * need a `readSeq` kept per pane here and in `useThread` (or a sub each) rather than one overwriting the other's.
   * `resting`: it only keeps the thread, ahead of being opened or while its pane is out of sight (`ThreadWatch.rest`).
   */
  watchThread(
    thread: string,
    fn: Listener<Window>,
    limit = 200,
    { resting = false, fresh }: { resting?: boolean; fresh?: (fresh: boolean) => void } = {},
  ): ThreadWatch {
    const key = `t:${thread}`;
    const token = {};
    const letGo = this.watch(key, { thread, limit }, fn, resting ? undefined : token);
    const held = this.watched.get(key);
    if (held && fresh) {
      (held.fresh ??= new Set()).add(fresh);
      fresh(isFresh(held));
    }
    let stopped = false;
    const self = this;
    // Only until it is let go of: it never moves the view kept of the thread then, nor one another watch has since.
    const shown = () => {
      const w = self.watched.get(key);
      return w && !stopped && w === held ? w : undefined;
    };
    /** The view is moved, so it is this watch's to hold, whether or not it showed the thread before. */
    const moves = (w: Watched) => {
      w.moved = true;
      (w.views ??= new Set()).add(token);
    };
    return {
      get value() {
        return self.thread(thread);
      },
      more(count = 200) {
        const w = shown();
        if (!w) return;
        moves(w);
        self.post({ op: "more", sub: w.sub, count });
      },
      reading(seq: number | null) {
        // The reader gone is said even of a thread only kept: its view must not be held for nobody.
        const w = seq === null ? self.watched.get(key) : shown();
        if (!w) return;
        if (seq !== null) moves(w);
        self.post({ op: "reading", sub: w.sub, seq });
      },
      jumpTo(seq: number, limit?: number) {
        const w = shown();
        if (!w) return;
        moves(w);
        self.post(limit !== undefined ? { op: "jump", thread, seq, limit } : { op: "jump", thread, seq });
      },
      moreNewer() {
        if (shown()) self.post({ op: "newer", thread });
      },
      jumpToLatest() {
        if (shown()) self.post({ op: "latest", thread });
      },
      rest(resting: boolean) {
        // One let go of says nothing more, of the thread watched anew either.
        if (stopped || !held || self.watched.get(key) !== held) return;
        if (resting) held.shows?.delete(token);
        self.showing(held, resting ? undefined : token);
      },
      stop() {
        stopped = true;
        held?.shows?.delete(token);
        held?.views?.delete(token);
        if (fresh) held?.fresh?.delete(fresh);
        letGo();
      },
    };
  }

  /**
   * The page is put away now: said so, and still not on screen. A page on screen whose return was never said (no event
   * came) is not taken as away, so a line down is never kept from it for good.
   */
  private away(): boolean {
    return this.wasHidden && (typeof document === "undefined" || document.visibilityState === "hidden");
  }

  /**
   * Tells the page's listeners the status. Just after the app came back (`RESUME_QUIET_MS`), a page drawn from a line
   * that was open and caught up is not told the line is finding its way back (a half-open socket dialled again, a short
   * catch-up): what it holds stays drawn, and it is told the status as it is once the line settles or the quiet ends.
   * A line that looked well then and is found dead by the return's own ping, seconds later, has the quiet from its drop.
   * While the page is put away it is held with no end: nobody sees it, and the return begins its own quiet. Signed
   * out, a key changed, the hub updating or the line stopped are told at once.
   */
  private tellStatus() {
    const s = this.status;
    if (!settled(s) && settled(this.told) && quietable(s)) {
      if (this.away()) return;
      const now = Date.now();
      if (now <= this.checkUntil) {
        this.checkUntil = -Infinity;
        this.quietUntil = Math.max(this.quietUntil, now + RESUME_QUIET_MS);
      }
      const left = this.quietUntil - now;
      if (left > 0) {
        // A return since moves the quiet's end on: the timer then waits for what is left.
        this.quietTimer ??= setTimeout(() => {
          this.quietTimer = null;
          // The quiet ran out: a slow line, not a drop the next return is to take back.
          if (Date.now() >= this.quietUntil && !this.away()) this.lastSettled = null;
          this.tellStatus();
        }, left);
        return;
      }
      this.dippedAt = now;
    }
    if (this.quietTimer) clearTimeout(this.quietTimer);
    this.quietTimer = null;
    if (settled(s)) this.lastSettled = s;
    else if (!quietable(s)) this.lastSettled = null;
    this.told = s;
    for (const fn of [...this.statusListeners]) fn(s);
  }

  /** Waits until the status says so (as it comes: never held back for a resume). */
  until(test: (status: Status) => boolean): Promise<Status> {
    if (test(this.status)) return Promise.resolve(this.status);
    return new Promise((resolve) => {
      const fn = (status: Status) => {
        if (!test(status)) return;
        this.statusWaiters.delete(fn);
        resolve(status);
      };
      this.statusWaiters.add(fn);
    });
  }

  /**
   * Whether the hub said it can do `name` (a feature of the welcome both sides have), as of the last welcome. False
   * before the first one, and for a hub from before features.
   */
  hasFeature(name: string): boolean {
    return (this.status.features ?? []).includes(name);
  }

  /**
   * Each time the line opens again (`offline` or `dialling` to `open`), as it happens: never held back for a resume as
   * `onStatus` is, so what a screen asked of the line that went is asked again of the new one.
   */
  onLineOpen(fn: () => void): () => void {
    this.lineOpenListeners.add(fn);
    return () => this.lineOpenListeners.delete(fn);
  }

  /**
   * Every `onLineOpen` told the line opened again, as when it does: the engine's own edge, and the tests' and the
   * screenshots' stand-in for a reconnect (`__pill.line.open`). How many were told.
   */
  sayLineOpen(): number {
    const told = [...this.lineOpenListeners];
    for (const fn of told) fn();
    return told.length;
  }

  /** Each time the copy is caught up again after it was not, as it happens (never held back for a resume). */
  onCaughtUp(fn: () => void): () => void {
    this.caughtUpListeners.add(fn);
    return () => this.caughtUpListeners.delete(fn);
  }

  /**
   * The revision the rows this page watches are at, each time some were told and each told already: what a command
   * answered at that revision or before changed is on the page. `Status.rev` may be ahead of them.
   */
  onRows(fn: (rev: number) => void): () => void {
    this.rowsListeners.add(fn);
    return () => this.rowsListeners.delete(fn);
  }

  /**
   * Every `onCaughtUp` told the copy caught up again, as when it is: the engine's own edge, and the tests' stand-in for
   * a reconnect's catch-up (`__pill.line.caughtUp`). How many were told.
   */
  sayCaughtUp(): number {
    const told = [...this.caughtUpListeners];
    for (const fn of told) fn();
    return told.length;
  }

  onStatus(fn: (status: Status) => void): () => void {
    this.statusListeners.add(fn);
    return () => this.statusListeners.delete(fn);
  }

  /** Live usage ticks, after a `usageDashboard` asked with `live`. */
  onUsageTick(fn: (tick: Omit<UsageTickFrame, "t">) => void): () => void {
    this.usageListeners.add(fn);
    return () => this.usageListeners.delete(fn);
  }

  /** Live computer-use frames of the threads this client has open (`CuaPipFrameEvent`), as they come: never kept. */
  onCuaPip(fn: (frame: Omit<CuaPipFrame, "t">) => void): () => void {
    this.cuaListeners.add(fn);
    return () => this.cuaListeners.delete(fn);
  }

  /**
   * What the person does on the desktop `thread` drives, which this screen took over (`thread.cua_takeover`): passed on
   * in the order sent, numbered by this screen, and kept nowhere. Never sent again: a press that comes late is not wanted.
   */
  cuaInput(thread: string, event: CuaHumanInput, node?: string): Promise<void> {
    if (!this.hasFeature(CUA_TAKEOVER)) return Promise.reject(new Error("This hub takes no input for a computer"));
    // By the clock, so that two pages on one line never number theirs alike.
    this.cuaSeq = Math.max(this.cuaSeq + 1, Date.now() * 8);
    const ask = { what: "cua_input" as const, thread, ...(node ? { node } : {}), seq: this.cuaSeq, event };
    return (this.request({ op: "get", req: this.nextReq++, ask }) as Promise<void>).then(() => undefined);
  }

  /**
   * Whether live pictures of the screens threads drive are held back while the line is on a slow link
   * (`status.liveScreensDeferred`), on a hub that can: off until said. A page says so only if it draws what is held back
   * (`liveScreen`) and a way to ask for it (`allowLiveScreen`). Kept for the session, not beyond it.
   */
  setDeferLiveScreens(defer: boolean): void {
    this.post({ op: "defer_live_screens", defer });
  }

  /**
   * Asks for a thread's live pictures while others are held back, or lets them be held back again. The hub sends the
   * newest at once. Only of a thread this client has open, and until it closes it: a thread opened again is held back
   * again.
   */
  allowLiveScreen(thread: string, allow: boolean): void {
    this.post({ op: "live_screen", thread, allow });
  }

  /**
   * How a thread's live screens stand: `deferred`, its pictures are held back now; `allowed`, they were asked for;
   * `held`, what each screen shows in words (the app, the step, the page), until its picture comes. One with no
   * `session_id` is the desktop the thread drives, any other a metered session's.
   */
  liveScreen(thread: string): { deferred: boolean; allowed: boolean; held: readonly LiveScreenHeld[] } {
    const said = this.liveScreens.get(thread);
    return { deferred: this.status.liveScreensDeferred === true && !said?.allowed, allowed: said?.allowed === true, held: said?.held ?? [] };
  }

  /** Says a thread whose `liveScreen` changed. `deferred` also goes by the status (`status.liveScreensDeferred`). */
  onLiveScreen(fn: (thread: string) => void): () => void {
    this.liveScreenListeners.add(fn);
    return () => this.liveScreenListeners.delete(fn);
  }

  // ------------------------------------------------------------------ terminals
  //
  // Standalone terminals (`pill_proto::terminal`): real login shells on the
  // member's machines and cloud sandboxes, kept running by their node
  // whoever watches. The owner's alone. Output comes as `terminal_event`s to
  // the lines that subscribed, each `seq` once; nothing of it is kept here.

  /** The terminals of one machine, or of every machine and sandbox connected (`notes`: those that could not say). */
  terminalList(node?: string): Promise<{ sessions: TerminalSessionInfo[]; notes: TerminalNodeNote[] }> {
    return this.request({ op: "get", req: this.nextReq++, ask: node ? { what: "terminal_list", node } : { what: "terminal_list" } }) as Promise<{
      sessions: TerminalSessionInfo[];
      notes: TerminalNodeNote[];
    }>;
  }

  /** A login shell on `node` in `cwd` (its home when none; `/workspace` in a sandbox), `cols` × `rows`. Not watched yet. */
  terminalOpen(req: { node: string; cwd?: string; cols: number; rows: number; shell?: string }): Promise<TerminalSessionInfo> {
    const ask = { what: "terminal_open" as const, node: req.node, cols: req.cols, rows: req.rows, ...(req.cwd ? { cwd: req.cwd } : {}), ...(req.shell ? { shell: req.shell } : {}) };
    return this.request({ op: "get", req: this.nextReq++, ask }) as Promise<TerminalSessionInfo>;
  }

  /**
   * Watch a terminal from now on: its output after `afterSeq` (all its node holds, up to 1 MiB, when none) comes first
   * as events, then each live event, to `onTerminalEvent`. Resolves with the terminal once what it lacked was sent.
   * Watched again by this client on its own after the line or the node comes back: its listeners are told
   * `resubscribed` once it is, `reconnecting` each time it is refused for now, or `gone` (and it is watched no longer)
   * when it can't be (closed, not the owner's, its node too old). Input typed meanwhile waits and goes once it is
   * watched again (`terminalInput`).
   */
  terminalSubscribe(req: { node: string; terminalId: string; afterSeq?: number }): Promise<TerminalSessionInfo> {
    const key = terminalKey(req.node, req.terminalId);
    const was = this.terminalsWatched.get(key);
    if (was?.timer !== undefined) clearTimeout(was.timer);
    const watched: TerminalWatched = {
      node: req.node,
      terminalId: req.terminalId,
      ...(req.afterSeq !== undefined ? { lastSeq: req.afterSeq } : {}),
      resetting: false,
      fresh: false,
      subscribing: false,
      attempt: 0,
      retryMs: TERMINAL_LAG_RETRY_FIRST_MS,
      healthyAt: 0,
      // Input that waited on the one it takes over goes on waiting, in order.
      held: was?.held ?? [],
      heldBytes: was?.heldBytes ?? 0,
    };
    this.terminalsWatched.set(key, watched);
    return this.subscribeWatched(watched, req.afterSeq, false);
  }

  private terminalAsk(node: string, terminalId: string, afterSeq?: number): Promise<TerminalSessionInfo> {
    const ask = { what: "terminal_subscribe" as const, node, terminal_id: terminalId, ...(afterSeq !== undefined ? { after_seq: afterSeq } : {}) };
    return this.request({ op: "get", req: this.nextReq++, ask }) as Promise<TerminalSessionInfo>;
  }

  /**
   * Subscribes a watched terminal (`again`: on its own, after the line, the node or a lag), from `afterSeq`. Once it
   * is, its waiting input goes; one that can't be any more is let go (`gone`).
   */
  private subscribeWatched(watched: TerminalWatched, afterSeq: number | undefined, again: boolean): Promise<TerminalSessionInfo> {
    const attempt = ++watched.attempt;
    watched.subscribing = true;
    if (afterSeq === undefined && watched.resetting) watched.fresh = true;
    const current = () => this.terminalsWatched.get(terminalKey(watched.node, watched.terminalId)) === watched && watched.attempt === attempt;
    const asked = this.terminalAsk(watched.node, watched.terminalId, afterSeq);
    asked.then(
      (session) => {
        if (!current()) return;
        watched.subscribing = false;
        // A whole window from the start: what it says is tracked from here on.
        if (afterSeq === undefined) {
          watched.resetting = false;
          watched.fresh = false;
        }
        watched.healthyAt = Date.now();
        if (again) this.tellTerminal(watched, { kind: "resubscribed", session });
        this.flushTerminalInput(watched);
      },
      (err: unknown) => {
        if (!current()) return;
        watched.subscribing = false;
        const reason = errorText(err);
        if (TERMINAL_GONE.some((gone) => reason.includes(gone))) {
          this.letTerminalGo(watched, reason);
          this.tellTerminal(watched, { kind: "gone", reason });
          return;
        }
        // The hub tells `node_state` only to a line that watches the terminal, and one refused while its node is away
        // never came to: what was watched before is said to be away from here.
        if (again) this.tellTerminal(watched, { kind: "reconnecting", reason });
        // Passing: asked again a little later, an offline node's too. With the line itself down, the line opening again
        // asks (`resubscribeTerminals`).
        if (this.status.line === "open" || !TERMINAL_WAITS_FOR_NODE.some((wait) => reason.includes(wait))) this.resubscribe(watched, this.nextRetry(watched));
      },
    );
    return asked;
  }

  /** Stop watching a terminal; its shell keeps running on its node. Input still waiting for it is let go. */
  terminalUnsubscribe(req: { node: string; terminalId: string }): Promise<void> {
    const watched = this.terminalsWatched.get(terminalKey(req.node, req.terminalId));
    if (watched) this.letTerminalGo(watched, "This terminal is no longer watched");
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "terminal_unsubscribe", node: req.node, terminal_id: req.terminalId } }) as Promise<void>;
  }

  /**
   * Input typed into a terminal this client watches: `dataB64` its bytes in base64 (64 KiB at most), numbered `seq`
   * from 1 by `viewerId` (one per screen, for as long as it types into this terminal; a screen that numbers again from
   * 1 takes a new `viewerId`), so sending it again never writes it twice. Taken in the order sent. While the terminal
   * is being watched again (the line or its node came back) it waits, `TERMINAL_INPUT_HELD_MOST` inputs and
   * `TERMINAL_INPUT_HELD_BYTES` at most, and goes in order, under its own numbers, once it is: it resolves then. None
   * waits past a change of the hub's key (`status.hubKeyChanged`): it is refused, and never typed to another hub. Input
   * its node does not write is said as an `input_refused` event.
   */
  terminalInput(req: { node: string; terminalId: string; viewerId: string; seq: number; dataB64: string }): Promise<void> {
    if (this.status.hubKeyChanged) return Promise.reject(new Error(TERMINAL_INPUT_ANOTHER_HUB));
    const watched = this.terminalsWatched.get(terminalKey(req.node, req.terminalId));
    const input = { viewerId: req.viewerId, seq: req.seq, dataB64: req.dataB64 };
    if (watched && (watched.subscribing || watched.held.length > 0)) return this.holdTerminalInput(watched, input);
    return this.sendTerminalInput(req.node, req.terminalId, input);
  }

  private sendTerminalInput(node: string, terminalId: string, input: { viewerId: string; seq: number; dataB64: string }): Promise<void> {
    const ask = { what: "terminal_input" as const, node, terminal_id: terminalId, viewer_id: input.viewerId, seq: input.seq, data_b64: input.dataB64 };
    return (this.request({ op: "get", req: this.nextReq++, ask }) as Promise<void>).then(
      () => undefined,
      (err: unknown) => {
        // Lost with the line, or the hub no longer has this line watching it (a reconnect not yet watched again):
        // sent again, under the same number, once it is.
        const watched = this.terminalsWatched.get(terminalKey(node, terminalId));
        if (watched && TERMINAL_INPUT_RESENT.some((passing) => errorText(err).includes(passing))) {
          const held = this.holdTerminalInput(watched, input);
          if (!watched.subscribing && this.status.line === "open") this.resubscribe(watched, 0);
          return held;
        }
        throw err;
      },
    );
  }

  /** Input that waits for its terminal to be watched again, in order of its viewer's numbers. */
  private holdTerminalInput(watched: TerminalWatched, input: { viewerId: string; seq: number; dataB64: string }): Promise<void> {
    // What was on its way when the key changed fails after the page is told of it, so clearing what is held is not enough.
    if (this.status.hubKeyChanged) return Promise.reject(new Error(TERMINAL_INPUT_ANOTHER_HUB));
    if (watched.held.length >= TERMINAL_INPUT_HELD_MOST || watched.heldBytes + input.dataB64.length > TERMINAL_INPUT_HELD_BYTES) {
      return Promise.reject(new Error(TERMINAL_INPUT_HELD_FULL));
    }
    return new Promise((resolve, reject) => {
      const held = { ...input, resolve, reject };
      const at = watched.held.findIndex((other) => other.viewerId === input.viewerId && other.seq > input.seq);
      if (at < 0) watched.held.push(held);
      else watched.held.splice(at, 0, held);
      watched.heldBytes += input.dataB64.length;
    });
  }

  /** A watched terminal is watched again: the input that waited goes, in order. */
  private flushTerminalInput(watched: TerminalWatched) {
    const held = watched.held.splice(0);
    watched.heldBytes = 0;
    for (const input of held) this.sendTerminalInput(watched.node, watched.terminalId, input).then(input.resolve, input.reject);
  }

  /** A terminal is watched no longer: its retry stops, and the input that waited for it is refused with `reason`. */
  private letTerminalGo(watched: TerminalWatched, reason: string) {
    const key = terminalKey(watched.node, watched.terminalId);
    if (this.terminalsWatched.get(key) === watched) this.terminalsWatched.delete(key);
    if (watched.timer !== undefined) clearTimeout(watched.timer);
    delete watched.timer;
    watched.attempt++;
    this.refuseHeldInput(watched, reason);
  }

  /** The input that waits for a terminal is refused with `reason`, and goes nowhere. */
  private refuseHeldInput(watched: TerminalWatched, reason: string) {
    const held = watched.held.splice(0);
    watched.heldBytes = 0;
    for (const input of held) input.reject(new Error(reason));
  }

  /** A terminal this client watches resized (columns 2–500, rows 1–200). */
  terminalResize(req: { node: string; terminalId: string; cols: number; rows: number }): Promise<void> {
    const ask = { what: "terminal_resize" as const, node: req.node, terminal_id: req.terminalId, cols: req.cols, rows: req.rows };
    return this.request({ op: "get", req: this.nextReq++, ask }) as Promise<void>;
  }

  /** End a terminal's shell and let go of its output. */
  terminalClose(req: { node: string; terminalId: string }): Promise<void> {
    const watched = this.terminalsWatched.get(terminalKey(req.node, req.terminalId));
    if (watched) this.letTerminalGo(watched, "This terminal was closed");
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "terminal_close", node: req.node, terminal_id: req.terminalId } }) as Promise<void>;
  }

  /**
   * The text on a machine's clipboard, because the owner pressed for it: never because of anything a terminal printed.
   * Refused where its remote commands are off, where it has none to read, with none or more than 1 MiB on it. Asked only
   * where `terminalClipboardOffered` says so.
   */
  terminalClipboardRead(req: { node: string }): Promise<string> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "terminal_clipboard_read", node: req.node } }) as Promise<string>;
  }

  /** Whether the hub, and `session`'s node, read a machine's clipboard. */
  terminalClipboardOffered(session: Pick<TerminalSessionInfo, "node" | "clipboard_read">): boolean {
    return session.clipboard_read === true && this.hasFeature(TERMINAL_CLIPBOARD);
  }

  /** A watched terminal whose machine was away, asked for again now rather than at its next try. */
  terminalRetry(req: { node: string; terminalId: string }): void {
    const watched = this.terminalsWatched.get(terminalKey(req.node, req.terminalId));
    if (watched && this.status.line === "open") this.resubscribe(watched, 0);
  }

  /** How a terminal stands: `busy` when closing it would end a program running in it. */
  terminalStatus(req: { node: string; terminalId: string }): Promise<TerminalSessionInfo> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "terminal_status", node: req.node, terminal_id: req.terminalId } }) as Promise<TerminalSessionInfo>;
  }

  /**
   * The events of the terminals this client watches, as they come: never kept. On `lagged` a listener resets its
   * screen at once (the terminal's output is sent again from the start of its node's window a little after, the wait
   * growing while it keeps lagging); output that was still on its way from before is not passed on. Besides the hub's
   * events, this client says `resubscribing` as it asks to watch one again on its own (output from then until it is
   * watched is what was missed, not what is said now), `reconnecting` each time that is refused for now (its machine
   * offline while the line was down, say: asked again later), `resubscribed` once it is watched, and `gone` (it can't
   * be: watched no longer).
   * An event of a kind this client does not know is `unknown`.
   */
  onTerminalEvent(fn: (event: TerminalEvent) => void): () => void {
    this.terminalListeners.add(fn);
    return () => this.terminalListeners.delete(fn);
  }

  private terminalEvent(frame: Omit<TerminalEventFrame, "t">) {
    // A kind from a newer hub (or one only this client says) is no kind it knows.
    const event: TerminalEvent = TERMINAL_EVENT_KINDS.has((frame.event as { kind?: unknown })?.kind as string) ? frame : { ...frame, event: { kind: "unknown" } };
    const key = terminalKey(event.node, event.terminal_id);
    const watched = this.terminalsWatched.get(key);
    const e = event.event;
    if (watched && (e.kind === "data" || e.kind === "exit")) {
      // Lagged: output still on its way from before is not shown on the screen its listeners reset; the whole window
      // asked for again (`fresh`) is.
      if (watched.resetting && !watched.fresh) return;
      watched.lastSeq = Math.max(watched.lastSeq ?? 0, e.seq);
    }
    for (const fn of [...this.terminalListeners]) fn(event);
    if (!watched) return;
    if (e.kind === "lagged") {
      // Its screen was reset by its listeners: the node's whole window, from the start, a little later each time it
      // lags again soon after.
      delete watched.lastSeq;
      watched.resetting = true;
      watched.fresh = false;
      watched.attempt++;
      watched.subscribing = true;
      this.resubscribe(watched, this.nextRetry(watched));
    } else if (e.kind === "node_state" && e.online) {
      this.resubscribe(watched, 0);
    }
  }

  /** How long to wait before a lagged (or failed) terminal is asked for again: doubling, with jitter, up to 5 s, and from the start once it was well for a while. */
  private nextRetry(watched: TerminalWatched): number {
    if (watched.healthyAt > 0 && Date.now() - watched.healthyAt > TERMINAL_LAG_CALM_MS) watched.retryMs = TERMINAL_LAG_RETRY_FIRST_MS;
    // Well no longer, until it is subscribed again: left as it was, every later wait would start from the first.
    watched.healthyAt = 0;
    const wait = Math.min(TERMINAL_LAG_RETRY_MOST_MS, watched.retryMs * (0.75 + Math.random() * 0.5));
    watched.retryMs = Math.min(TERMINAL_LAG_RETRY_MOST_MS, watched.retryMs * 2);
    return Math.round(wait);
  }

  /**
   * Watches a terminal again from the last `seq` it was sent (from the start while it resets), `after` ms from now. Not
   * while the hub's key changed: the line that opens once it is trusted asks for them all (`resubscribeTerminals`).
   */
  private resubscribe(watched: TerminalWatched, after: number) {
    if (watched.timer !== undefined) clearTimeout(watched.timer);
    delete watched.timer;
    if (this.status.hubKeyChanged) return;
    const again = () => {
      delete watched.timer;
      if (this.terminalsWatched.get(terminalKey(watched.node, watched.terminalId)) !== watched) return;
      // Ahead of the ask: what it lacks comes before the answer.
      this.tellTerminal(watched, { kind: "resubscribing" });
      this.subscribeWatched(watched, watched.resetting ? undefined : watched.lastSeq, true).catch(() => {});
    };
    if (after > 0) {
      // Input waits until it is watched again.
      watched.subscribing = true;
      watched.timer = setTimeout(again, after);
    } else again();
  }

  /** The line opened again: every terminal watched is watched again from where it was. */
  private resubscribeTerminals() {
    for (const watched of this.terminalsWatched.values()) this.resubscribe(watched, 0);
  }

  /** Says one of this client's own events of a watched terminal to its listeners. */
  private tellTerminal(watched: TerminalWatched, event: TerminalLocalEvent) {
    const said: TerminalEvent = { node: watched.node, terminal_id: watched.terminalId, event };
    for (const fn of [...this.terminalListeners]) fn(said);
  }

  /** Live frames of the metered integration sessions of the threads this client has open (`IntegrationPipFrameEvent`): never kept. */
  onIntegrationPip(fn: (frame: IntegrationPipFrameEvent) => void): () => void {
    this.integrationPipListeners.add(fn);
    return () => this.integrationPipListeners.delete(fn);
  }

  /** A cloud browser's whole live view as it arrives or rotates (`IntegrationSessionLiveUrlEvent`): a bearer address, held in memory alone, never kept. */
  onIntegrationLiveUrl(fn: (frame: IntegrationSessionLiveUrlEvent) => void): () => void {
    this.integrationLiveUrlListeners.add(fn);
    return () => this.integrationLiveUrlListeners.delete(fn);
  }

  /** Notifications for this member as the hub sends them (`notifications_v1`): never kept. */
  onNotify(fn: (frame: Omit<NotifyFrame, "t">) => void): () => void {
    this.notifyListeners.add(fn);
    return () => this.notifyListeners.delete(fn);
  }

  /** Notifications that leave the screen (read or answered elsewhere), and what still waits. */
  onNotifyDismiss(fn: (frame: Omit<NotifyDismissFrame, "t">) => void): () => void {
    this.notifyDismissListeners.add(fn);
    return () => this.notifyDismissListeners.delete(fn);
  }

  /**
   * Says whether this device is in use now: kept by the worker and said again on every welcome, to a hub that speaks
   * `notifications_v1` (another hub is told nothing).
   */
  sendFocus(focused: boolean, surface?: string): void {
    this.post({ op: "focus", focused, ...(surface ? { surface } : {}) });
  }

  /** Registers this device for pushes: kept for the session and said again on every welcome until `unregisterPush`. */
  registerPush(reg: Omit<RegisterPushFrame, "t">): void {
    this.post({ op: "register_push", reg });
  }

  /** This device takes no more pushes. */
  unregisterPush(): void {
    this.post({ op: "unregister_push" });
  }

  /**
   * Has the hub keep the public half of this browser's own key: what it calls it, and the hub's key each proof is made
   * for. It takes one with the device's own `token` alone, however the line was let in. Null where it did not (not
   * reached, or a hub that keeps none). One at a time.
   */
  addDeviceKey(publicKey: string, token: string, ms = 10_000): Promise<{ name: string; hub: string } | null> {
    return new Promise((resolve) => {
      const end = (kept: { key?: string; hub_key?: string } | null) => {
        clearTimeout(timer);
        this.keyKept = null;
        resolve(kept?.key && kept.hub_key ? { name: kept.key, hub: kept.hub_key } : null);
      };
      const timer = setTimeout(() => end(null), ms);
      this.keyKept?.(null);
      this.keyKept = end;
      this.post({ op: "device_key_add", public_key: publicKey, token });
    });
  }

  /** From the next line on, this browser says which device it is this way (`deviceAuth.ts`). */
  setAuth(auth: DeviceAuth): void {
    this.post({ op: "auth", auth });
  }

  /** The usage dashboard for a window (`usage.ts` reads and follows it). */
  usageDashboard(ask: Omit<Extract<UsageAsk, { what: "usage_dashboard" }>, "what">): Promise<UsageView> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "usage_dashboard", ...ask } }) as Promise<UsageView>;
  }

  /** The usage settings: time zone, prices of the member's own, plans; after `change` when given. */
  usageSettings(change?: UsageChange): Promise<UsageSettings> {
    return this.request({ op: "get", req: this.nextReq++, ask: change ? { what: "usage_settings", change } : { what: "usage_settings" } }) as Promise<UsageSettings>;
  }

  /**
   * Each sign-in address the hub sends this member's devices: the page to
   * open for an account, and the code to check there. It is kept nowhere;
   * the account's `sign_in` row says how the sign-in stands.
   */
  onSignInLink(fn: (link: SignInLinkGiven) => void): () => void {
    this.signInListeners.add(fn);
    return () => this.signInListeners.delete(fn);
  }

  /**
   * Each account an open thread's person must verify, as the hub says it: when its turn fails, and again as the thread
   * is opened while it stands. Not kept here once heard: a thread read ahead of being opened is open to the hub before
   * the screen that listens is there, and the hub says it once, so the first to listen is told what came before it.
   */
  onVerificationRequired(fn: (required: VerificationRequiredGiven) => void): () => void {
    this.verificationListeners.add(fn);
    for (const [thread, { frame, until }] of [...this.unheard]) {
      this.dropUnheard(thread);
      // By the clock: a timer of a page put away runs late.
      if (Date.now() < until) fn({ ...frame });
    }
    return () => this.verificationListeners.delete(fn);
  }

  /** Holds a verification nothing listens for yet, in memory alone, and no longer than its address is good for. */
  private holdUnheard(frame: VerificationRequiredGiven): void {
    this.dropUnheard(frame.thread);
    const left = Math.min(frame.expires_at - Date.now(), VERIFICATION_HELD_MS);
    if (!(left > 0)) return;
    this.unheard.set(frame.thread, { frame, until: Date.now() + left, timer: setTimeout(() => this.unheard.delete(frame.thread), left) });
    for (const oldest of this.unheard.keys()) {
      if (this.unheard.size <= VERIFICATIONS_HELD_MOST) break;
      this.dropUnheard(oldest);
    }
  }

  private dropUnheard(thread: string): void {
    clearTimeout(this.unheard.get(thread)?.timer);
    this.unheard.delete(thread);
  }

  /** Each open thread whose verification is over. */
  onVerificationCleared(fn: (thread: string) => void): () => void {
    this.verificationClearedListeners.add(fn);
    return () => this.verificationClearedListeners.delete(fn);
  }

  /**
   * How the catchers of a sign-in's return stand, each time the hub says it: of an account's sign-in or of an
   * integration's flow. Kept nowhere; the return itself never comes here.
   */
  onOauthCapture(fn: (said: OauthCaptureSaid) => void): () => void {
    this.captureListeners.add(fn);
    return () => this.captureListeners.delete(fn);
  }

  /**
   * Each change of a View's store the hub sends this member's devices: a key
   * of the member's own store (his alone, `window.localStorage` included) or
   * of a View's shared store. Kept nowhere; a View's host passes them on.
   */
  onSidebarPageStoreChanged(fn: (change: SidebarPageStoreChange) => void): () => void {
    this.storeListeners.add(fn);
    return () => this.storeListeners.delete(fn);
  }

  /**
   * Each change of the member's own sign-ins for Views (connected, renewed by an action, let go), from any of their
   * devices: metadata alone, never a value. Kept nowhere; a View's host passes it on to the Views that may use it.
   */
  onSidebarPageAuthChanged(fn: (change: PageAuthChange) => void): () => void {
    this.authListeners.add(fn);
    return () => this.authListeners.delete(fn);
  }

  /**
   * Each change of a View's Data Contract slot the hub tells this member's devices (Foundations F2): read it again, its
   * binding moved on, or it can no longer be read. Never a row or a source. Kept nowhere; a View's host passes it on.
   */
  onViewContractChanged(fn: (change: ViewContractChange) => void): () => void {
    this.contractListeners.add(fn);
    return () => this.contractListeners.delete(fn);
  }

  /** Every refusal, with its reason, for the screen to show. */
  onRefused(fn: (answer: Answer & { ok: false }) => void): () => void {
    this.refusalListeners.add(fn);
    return () => this.refusalListeners.delete(fn);
  }

  // ---------------------------------------------------------------- writes

  /** Sends a command: drawn at once, kept on the device, sent now or when the line is back. */
  send(name: string, args: Json, opts: { id?: string; expect?: Expect[] } = {}): Sent {
    const id = opts.id ?? ulid();
    const answer = new Promise<Answer>((resolve) => this.answers.set(id, resolve));
    this.post({ op: "cmd", id, name, args, ...(opts.expect ? { expect: opts.expect } : {}) });
    for (const fn of [...this.sentListeners]) fn(name, args, answer);
    return { id, answer };
  }

  private sentListeners = new Set<(name: string, args: Json, answer: Promise<Answer>) => void>();

  /** `fn` is told each command this page sends, as it does, with its answer to come. */
  onSent(fn: (name: string, args: Json, answer: Promise<Answer>) => void): () => void {
    this.sentListeners.add(fn);
    return () => void this.sentListeners.delete(fn);
  }

  /** A new row id, for a command that creates a row: `newId("thr_")`. */
  newId(prefix: string): string {
    return rowId(prefix);
  }

  /** Which project is on screen: the hub keeps its threads warm first. */
  view(project: string | null): void {
    this.post({ op: "view", project });
  }

  private request(message: ToWorker & { req: number }): Promise<unknown> {
    return new Promise((resolve, reject) => {
      this.replies.set(message.req, { resolve, reject });
      this.post(message);
    });
  }

  /** What an action was given and what it returned. */
  detail(thread: string, seq: number): Promise<Row | null> {
    return this.request({ op: "detail", req: this.nextReq++, thread, seq }) as Promise<Row | null>;
  }

  /** Whether the copy is a bounded working set: asked for (`workingSet`), and the hub said `working_set`. */
  get workingSetActive(): boolean {
    return this.status.workingSetActive === true;
  }

  /**
   * Whether the hub narrows a page of threads by its filters (`ThreadsPageQuery` `query`, `hiddenHub`, `contact`,
   * `channel`, `routine`, `originThread`): its welcome said `threads_page_filters`. False until welcomed with it.
   */
  get threadsPageFilters(): boolean {
    return this.status.threadsPageFilters === true;
  }

  /**
   * Whether the hub narrows a page of threads by its scopes too (`ThreadsPageQuery` `outcome`, `searchKind`): its
   * welcome said `threads_page_scopes`. False until welcomed with it.
   */
  get threadsPageScopes(): boolean {
    return this.status.threadsPageScopes === true;
  }

  /**
   * Whether the hub narrows a page of items to those in no outcome (`ItemsPageQuery` `noOutcome`): its welcome said
   * `items_page_no_outcome`. False until welcomed with it.
   */
  get itemsPageNoOutcome(): boolean {
    return this.status.itemsPageNoOutcome === true;
  }

  /**
   * How many open items (those put off for later too) `project` has in no outcome, as the hub counts them, whether or
   * not this device holds them, with what its waiting commands change. Null when the hub does not say (one from before
   * `other_item_counts`, or before its first catch-up): count what the device holds.
   */
  otherItemCount(project: string): number | null {
    const counts = this.otherCounts;
    return counts ? (Object.hasOwn(counts, project) ? counts[project]! : 0) : null;
  }

  /** Every project's `otherItemCount`, one left out has none; null, as there. */
  get otherItemCounts(): Readonly<Record<string, number>> | null {
    return this.otherCounts;
  }

  /** Each time any project's `otherItemCount` changes: every project's, one left out has none; null, as there. */
  watchOtherItemCounts(fn: (counts: Readonly<Record<string, number>> | null) => void): () => void {
    this.otherCountListeners.add(fn);
    return () => void this.otherCountListeners.delete(fn);
  }

  /**
   * A page of threads the working set does not hold (`threads_page`): a project's (Home's alone with `homeOnly`; every
   * place when neither), of `bucket` (`settled`: archived discussions; `agent`: workers, check-ins, routine runs;
   * `listed`: discussions not archived, as a list orders them; `all`), after a page's `nextCursor`. Its rows (thread rows
   * cut, with the member's `seen` rows of them) are taken into the copy, so lists and watches draw them too. Its filters
   * (`query`, `hiddenHub`, `contact`, `channel`, `routine`, `originThread`) narrow it on a hub that said
   * `threads_page_filters` (`threadsPageFilters`); another answers the whole bucket. Its scopes (`outcome`, `searchKind`)
   * narrow it on a hub that said `threads_page_scopes` (`threadsPageScopes`) alone.
   */
  threadsPage(query: ThreadsPageQuery = {}): Promise<PageResult> {
    return this.request({ op: "threads_page", req: this.nextReq++, query }) as Promise<PageResult>;
  }

  /**
   * A page of notices, newest first (`notices_page`), with the rows of the threads they are filed by (who posted each,
   * else the one it is about), taken into the copy.
   */
  noticesPage(query: NoticesPageQuery = {}): Promise<PageResult> {
    return this.request({ op: "notices_page", req: this.nextReq++, query }) as Promise<PageResult>;
  }

  /**
   * A page of open items the working set does not hold (`items_page`): a project's (Home's alone with `homeOnly`; every
   * project's when neither), of `outcome` when named or in none with `noOutcome` (`itemsPageNoOutcome`), in their order
   * (`rank`, then the oldest made), each with its links to things, taken into the copy.
   */
  itemsPage(query: ItemsPageQuery = {}): Promise<PageResult> {
    return this.request({ op: "items_page", req: this.nextReq++, query }) as Promise<PageResult>;
  }

  /** Open items by id (200 at most), with their links to things (`items`): taken into the copy, and given back. One not held open is left out. */
  async fetchItems(ids: string[]): Promise<Array<{ kind: string; row: Row }>> {
    if (ids.length === 0) return [];
    const got = (await this.request({ op: "fetch_items", req: this.nextReq++, items: [...ids] })) as { rows: Array<{ kind: string; row: Row }> };
    return got.rows ?? [];
  }

  /** Thread rows by id, whole (`threads`): taken into the copy, and given back. A thread the hub does not hold is left out. */
  async fetchThreads(ids: string[]): Promise<Row[]> {
    if (ids.length === 0) return [];
    const got = (await this.request({ op: "fetch_threads", req: this.nextReq++, threads: [...ids] })) as { rows: Array<{ kind: string; row: Row }> };
    return (got.rows ?? []).filter((r) => r.kind === "thread").map((r) => r.row);
  }

  /** A project's items that are no longer owed. */
  closedItems(project: string): Promise<{ rev: number; rows: Array<{ kind: string; row: Row }> }> {
    return this.request({ op: "closed_items", req: this.nextReq++, project }) as Promise<{
      rev: number;
      rows: Array<{ kind: string; row: Row }>;
    }>;
  }

  /**
   * A folder's page or a file's piece on a place, read by its node. Fails with the hub's reason. A piece of bytes on a
   * line that said `binary_bytes` holds them as `piece.bytes` (a `Uint8Array`, `FilesGot`), never `piece.base64`; from
   * an older hub, `piece.base64`.
   */
  files(ask: FilesAsk): Promise<{ page: Row | null; piece: Row | null }> {
    return this.request({ op: "files", req: this.nextReq++, ask }) as Promise<{ page: Row | null; piece: Row | null }>;
  }

  /**
   * A page and the content of one version (the latest when none is named), which the hub keeps; with every note on
   * the page (any version, oldest first) and how many are open. An older hub sends no notes.
   */
  page(page: string, version?: number): Promise<PageText> {
    return this.request({ op: "get", req: this.nextReq++, ask: version === undefined ? { what: "page", page } : { what: "page", page, version } }) as Promise<PageText>;
  }

  /** Every setting as the record lists them: name, scope, and the commands that change it with their schemas. */
  settings(): Promise<{ settings: Row[]; not_commands: Row[] }> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "settings" } }) as Promise<{ settings: Row[]; not_commands: Row[] }>;
  }

  /** A picture an icon names, by where the hub keeps it: its media type and its bytes in base64. */
  picture(at: string): Promise<{ at: string; media_type: string; data: string }> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "picture", at } }) as Promise<{ at: string; media_type: string; data: string }>;
  }

  /** A thread's changed files, each with its git status, counts and unified patch (for @pierre/diffs and @pierre/trees). */
  changes(thread: string, scope?: "turn" | "branch" | "working"): Promise<Omit<ChangesGot, "t" | "req">> {
    return this.request({ op: "get", req: this.nextReq++, ask: scope ? { what: "changes", thread, scope } : { what: "changes", thread } }) as Promise<Omit<ChangesGot, "t" | "req">>;
  }

  /** A few plain lines on what moved in a project since the member's seen mark. */
  sinceSeen(project: string): Promise<{ project: string; lines: string[]; since: number }> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "since_seen", project } }) as Promise<{ project: string; lines: string[]; since: number }>;
  }

  /** What a thread sent on a channel (`channel.send`), oldest first, as the record wrote it (`channel.sent`). */
  channelSent(thread: string): Promise<Omit<ChannelSentGot, "t" | "req">> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "channel_sent", thread } }) as Promise<Omit<ChannelSentGot, "t" | "req">>;
  }

  /**
   * A metered session's newest frames (`limit`, 40 at most), oldest first; while active, its whole live view (memory
   * alone). `refresh_live_url`: the live view held stopped answering (a Run Cloud viewer's token ran out), so the hub
   * asks its provider for a fresh one first (paced by the hub).
   */
  integrationSessionFrames(session_id: string, limit?: number, opts: { refresh_live_url?: boolean } = {}): Promise<{ session_id: string; frames: IntegrationPipFrameEvent[]; live_url?: string; live_url_seq?: number }> {
    const ask = {
      what: "integration_session_frames" as const,
      session_id,
      ...(limit === undefined ? {} : { limit: Math.max(1, Math.min(40, Math.floor(limit))) }),
      ...(opts.refresh_live_url ? { refresh_live_url: true } : {}),
    };
    return this.request({ op: "get", req: this.nextReq++, ask }) as Promise<{ session_id: string; frames: IntegrationPipFrameEvent[]; live_url?: string; live_url_seq?: number }>;
  }

  /** The subscription providers the hub signs in and reaches: what may be added. Public fields only. */
  async providers(): Promise<Provider[]> {
    const got = (await this.request({ op: "get", req: this.nextReq++, ask: { what: "providers" } })) as { providers: Provider[] };
    return got.providers;
  }

  /**
   * One of the hub's reads by its name, as the member (`pill-hub get reads`
   * lists them): `sandboxes.list`, `hub.move_preflight`, `places.list`...
   * What its tool of the same name answers.
   */
  read<T = Json>(name: string, args: Json = {}): Promise<T> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "read", name, args } }) as Promise<T>;
  }

  /**
   * `threads.search`: words found in what was said in the threads the member may see, newest first, a page at a
   * time (`next_cursor` as the next `cursor`). Optional arguments left out or null are not sent.
   */
  searchThreads(ask: ThreadsSearchArgs): Promise<ThreadsSearchResult> {
    const clean: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(ask)) if (value !== undefined && value !== null) clean[key] = value;
    return this.read<ThreadsSearchResult>("threads.search", clean as unknown as Json);
  }

  /**
   * Changes the member's own UI preferences (`member.set_ui_prefs`), for every device of his: a patch, a field left
   * out kept as it was. Read them back from the member row's `ui_prefs` (`resolveMemberUiPrefs`).
   */
  setMemberUiPrefs(patch: MemberUiPrefsPatch): Sent {
    return this.send("member.set_ui_prefs", patch as unknown as Json);
  }

  /**
   * Speech written down by the hub's dictation (its transcription model,
   * then its cleanup model unless `skipCleanup`), from base64 audio.
   * `needs_setup` when no transcription model is chosen yet. `project` and
   * `thread` say where it is spoken from: the hub adds the names of the
   * projects seen from there to the vocabulary, for this recording alone.
   */
  dictate(audioBase64: string, mimeType: string, opts: { filename?: string; skipCleanup?: boolean; project?: string; thread?: string } = {}): Promise<DictationResult> {
    return this.request({
      op: "get",
      req: this.nextReq++,
      ask: {
        what: "dictation_transcribe",
        ...(opts.project ? { project: opts.project } : {}),
        ...(opts.thread ? { thread: opts.thread } : {}),
        audio_base64: audioBase64,
        mime_type: mimeType,
        ...(opts.filename ? { filename: opts.filename } : {}),
        ...(opts.skipCleanup ? { skip_cleanup: true } : {}),
      },
    }) as Promise<DictationResult>;
  }

  /**
   * The member began to dictate from `project`/`thread`: the hub readies what the recording's transcription and
   * cleanup need while they speak. Fire and forget: it never rejects, and an older hub's refusal, a closed line or an
   * error is passed over. Several for the same place within `DICTATION_WARM_DEBOUNCE_MS` send one.
   */
  dictationWarm(opts: { project?: string; thread?: string } = {}): Promise<void> {
    const key = `${opts.project ?? ""}|${opts.thread ?? ""}`;
    const now = Date.now();
    if (this.lastWarm && this.lastWarm.key === key && now - this.lastWarm.at < DICTATION_WARM_DEBOUNCE_MS) return Promise.resolve();
    this.lastWarm = { key, at: now };
    try {
      return this.request({
        op: "get",
        req: this.nextReq++,
        ask: { what: "dictation_warm", ...(opts.project ? { project: opts.project } : {}), ...(opts.thread ? { thread: opts.thread } : {}) },
      }).then(
        () => undefined,
        () => undefined,
      );
    } catch {
      return Promise.resolve();
    }
  }

  /**
   * A recording streamed while the member speaks begins: 16 kHz 16-bit mono PCM follows in `dictationChunk`s, and
   * `dictationEnd` has it written down. `id` names it on this line alone (1 to 64 letters, digits, `-` or `_`): a line
   * that drops takes it with it, and the hub forgets one left idle for 90 seconds. Only where the hub's
   * `dictationStatus` says `streaming_pcm`. Rejects with the hub's reason, or when the line drops.
   *
   * With `mimeType`, the pieces are the recording's own bytes as the browser recorded it, named `filename`: only where
   * the hub said `DICTATION_CHUNKED_AUDIO` (`hasFeature`).
   */
  dictationBegin(id: string, opts: { project?: string; thread?: string; skipCleanup?: boolean; mimeType?: string; filename?: string } = {}): Promise<void> {
    return this.request({
      op: "get",
      req: this.nextReq++,
      ask: {
        what: "dictation_begin",
        id,
        rate: DICTATION_PCM_RATE,
        ...(opts.project ? { project: opts.project } : {}),
        ...(opts.thread ? { thread: opts.thread } : {}),
        ...(opts.skipCleanup ? { skip_cleanup: true } : {}),
        ...(opts.mimeType ? { mime_type: opts.mimeType } : {}),
        ...(opts.mimeType && opts.filename ? { filename: opts.filename } : {}),
      },
    }).then(() => undefined);
  }

  /**
   * The next piece of a streamed recording: `seq` from 0 with no gap, `pcmBase64` base64 of an even number of bytes (any
   * number, for one begun with its `mimeType`; at most `DICTATION_CHUNK_MOST` decoded). Send the next only once this one is answered: reads of one line are answered
   * in no set order. A piece refused drops the recording on the hub.
   */
  dictationChunk(id: string, seq: number, pcmBase64: string): Promise<void> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "dictation_chunk", id, seq, pcm_b64: pcmBase64 } }).then(() => undefined);
  }

  /** A streamed recording is over: written down as `dictate` writes a WAV down. */
  dictationEnd(id: string): Promise<DictationResult> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "dictation_end", id } }) as Promise<DictationResult>;
  }

  /** A streamed recording is called off: fire and forget, it never rejects. */
  dictationAbort(id: string): Promise<void> {
    try {
      return this.request({ op: "get", req: this.nextReq++, ask: { what: "dictation_abort", id } }).then(
        () => undefined,
        () => undefined,
      );
    } catch {
      return Promise.resolve();
    }
  }

  /** How dictation stands: settings, the verified local models and how each download goes. */
  dictationStatus<T = Json>(): Promise<T> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "dictation_status" } }) as Promise<T>;
  }

  /**
   * A harness's own account on the member's machines (Muse Code), kept in its home inside each node's folder.
   * `status` reads every paired machine, or `node` alone; `start`, `cancel` and `logout` need `node`. One row per
   * machine asked, by name.
   */
  harnessSignIn(harness: string, action: HarnessSignInAction = "status", node?: string): Promise<{ harness: string; nodes: NodeHarnessSignIn[] }> {
    return this.request({ op: "get", req: this.nextReq++, ask: node ? { what: "harness_sign_in", node, harness, action } : { what: "harness_sign_in", harness, action } }) as Promise<{
      harness: string;
      nodes: NodeHarnessSignIn[];
    }>;
  }

  /**
   * How the member's own sign-in for `provider` stands for a View (`opts.page`, needed for the View's own; `scope`
   * `"workspace"` for every View's): metadata alone, never a value (`sidebar_page_auth` `status`).
   */
  pageAuthStatus(provider: string, opts: { page?: string; scope?: PageAuthScope } = {}): Promise<PageAuthStatus> {
    return this.pageAuth({ what: "sidebar_page_auth", ...pageAuthAt(opts), provider, action: { op: "status" } }).then((got) => got.status ?? { connected: false, provider, scope: opts.scope ?? "page", expired: false });
  }

  /** Every sign-in of the member's a View may use: its own, then every View's (a View in a sealed project: its own alone). */
  pageAuthList(page: string): Promise<PageAuthStatus[]> {
    return this.pageAuth({ what: "sidebar_page_auth", page, provider: "", action: { op: "list" } }).then((got) => got.items ?? []);
  }

  /**
   * Keeps a sign-in sealed on the hub (a newer version of any kept before): sent once, kept nowhere on the device, never
   * shown to a View. Answered with how it stands now.
   */
  pageAuthConnect(provider: string, bundle: PageAuthBundle, opts: { page?: string; scope?: PageAuthScope } = {}): Promise<PageAuthStatus> {
    return this.pageAuth({ what: "sidebar_page_auth", ...pageAuthAt(opts), provider, action: { op: "connect", bundle } }).then((got) => got.status as PageAuthStatus);
  }

  /** Lets the member's sign-in for `provider` go: the hub forgets it. Answered with how it stands now (not connected). */
  pageAuthDisconnect(provider: string, opts: { page?: string; scope?: PageAuthScope } = {}): Promise<PageAuthStatus> {
    return this.pageAuth({ what: "sidebar_page_auth", ...pageAuthAt(opts), provider, action: { op: "disconnect" } }).then((got) => got.status as PageAuthStatus);
  }

  private pageAuth(ask: PageAuthAsk): Promise<{ status?: PageAuthStatus; items?: PageAuthStatus[] }> {
    return this.request({ op: "get", req: this.nextReq++, ask }) as Promise<{ status?: PageAuthStatus; items?: PageAuthStatus[] }>;
  }

  /**
   * An installed harness's CLI on the member's machines: how it stands against its newest release (`status`, as last
   * checked; `check`, looked up now), on every paired machine unless `node` names one; or an update applied (`apply`) or
   * called off (`cancel`) on the machine `node` names. One row per machine asked, by name. An `apply` or a `cancel` is the
   * workspace owner's alone. An `apply` answers within seconds: one that waits says `updating` with its `wait_reason`, and
   * goes on; ask `status` to follow it. This side sets no limit of its own.
   */
  harnessUpdates(harness: string, action: HarnessUpdatesAction = "status", node?: string): Promise<{ harness: string; nodes: NodeHarnessUpdate[] }> {
    return this.request({ op: "get", req: this.nextReq++, ask: node ? { what: "harness_updates", node, harness, action } : { what: "harness_updates", harness, action } }) as Promise<{
      harness: string;
      nodes: NodeHarnessUpdate[];
    }>;
  }

  // ------------------------------------------------------------------ board
  //
  // A project's agent board is in no collection the device holds. It is
  // read when asked, through the board's own reads, and while one is on
  // screen the hub pushes the messages that change in its scope, in frames
  // of at most 256. The member never posts: agents do. The member seeds
  // and settles tasks, makes and archives channels, and keeps their own
  // read cursor, pins and mutes.

  /** A project's board channels, as rows. */
  async boardChannels(project: string): Promise<{ rev: number; channels: Row[] }> {
    const got = (await this.request({ op: "get", req: this.nextReq++, ask: { what: "board_channels", project } })) as { rev: number; rows: Array<{ kind: string; row: Row }> };
    return { rev: got.rev, channels: got.rows.filter((r) => r.kind === "board_channel").map((r) => r.row) };
  }

  /** One of the board's reads, as the member: `board.read`, `board.list_channels`, `board.tasks`, `board.leases`, `board.schedules`, `board.watches`, `board.search`, `board.stats`. */
  boardGet(name: string, args: Record<string, unknown>): Promise<BoardGot> {
    return this.request({ op: "get", req: this.nextReq++, ask: { what: "board_read", name, args } }) as Promise<BoardGot>;
  }

  /** `board.read`: thread summaries of a channel, a subtree or the whole board message by message, or one thread. */
  async boardRead(ask: BoardReadAsk): Promise<Row> {
    return (await this.boardReadAt(ask)).result;
  }

  /** `board.read` with the revision it was read at: what `watchBoard` is given as `rev`, so nothing between the two is lost. */
  boardReadAt(ask: BoardReadAsk): Promise<BoardGot> {
    const clean: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(ask)) if (value !== undefined && value !== null) clean[key] = value;
    return this.boardGet("board.read", clean);
  }

  /** Makes a channel on a project's board (`dev/billing`). */
  boardCreateChannel(project: string, path: string, topic = ""): Sent & { row: string } {
    const row = rowId("bch_");
    return { ...this.send("board.create_channel", { id: row, project, path, topic } as Json), row };
  }

  /** Archives or restores a channel, or sets its topic. */
  boardChannelUpdate(project: string, path: string, change: { topic?: string; archived?: boolean }): Sent {
    return this.send("board.channel_update", { project, path, ...change } as Json);
  }

  /** Seeds a task: shown as the member's, claimed by an agent. */
  boardTaskCreate(project: string, channel: string, text: string, more: { labels?: Record<string, string>; for?: string; for_thread?: string; needs?: number[]; lease?: number } = {}): Sent {
    return this.send("board.task_create", { project, channel, text, ...more } as Json);
  }

  /** Settles a task held for a member (`unblock`, `cancel`, `reopen`), or frees a stuck lease (`release`). */
  boardTask(verb: "unblock" | "cancel" | "reopen" | "release", project: string, seq: number, reason?: string): Sent {
    return this.send(`board.task_${verb}`, { project, seq, ...(reason ? { reason } : {}) } as Json);
  }

  /** Sets and unsets labels on a message. */
  boardLabel(project: string, seq: number, set: Record<string, string>, unset: string[] = []): Sent {
    return this.send("board.label", { project, seq, set, unset } as Json);
  }

  /** Cancels a schedule. */
  boardScheduleCancel(schedule: string): Sent {
    return this.send("board.schedule_cancel", { schedule } as Json);
  }

  /** Moves the member's read cursor on a channel (or the whole board) to `seq`. Send it debounced. */
  boardMarkRead(project: string, seq: number, channel?: string): Sent {
    return this.send("board.mark_read", { project, seq, ...(channel ? { channel } : {}) } as Json);
  }

  /** Pins or mutes a channel, for this member alone. */
  boardChannelPref(project: string, channel: string, pref: { pinned?: boolean; muted?: boolean }): Sent {
    return this.send("board.channel_pref", { project, channel, ...pref } as Json);
  }

  /**
   * Puts a project's board on screen: `fn` hears each frame of messages that
   * change in `scope` (`*`, `dev/`, `dev/hub`), each gap, and which channels
   * changed. With `after`, it resumes after that seq; with `rev` too (the
   * revision of the read the screen holds), it is pushed every message
   * changed after that revision as well, edits to older ones included. Watch
   * after the read, with its `rev` and newest seq. One board is watched at a
   * time; the last one asked for.
   */
  watchBoard(project: string, fn: (event: BoardEvent) => void, at: BoardAt = {}): () => void {
    let set = this.boardListeners.get(project);
    if (!set) {
      set = new Set();
      this.boardListeners.set(project, set);
    }
    // Each watch is its own entry, so the same function watched again and the earlier watch
    // let go leaves the board watched.
    const one = (event: BoardEvent) => fn(event);
    set.add(one);
    this.boardScope.set(project, { ...at });
    this.post({ op: "board", project, ...at });
    let done = false;
    return () => {
      if (done) return;
      done = true;
      const held = this.boardListeners.get(project);
      held?.delete(one);
      if (held && held.size === 0) {
        this.boardListeners.delete(project);
        this.boardScope.delete(project);
        const other = [...this.boardListeners.keys()].pop();
        this.post({ op: "board", project: other ?? null, ...(other ? this.boardScope.get(other) : {}) });
      }
    };
  }

  /**
   * Puts a list of deliverables on screen: `fn` hears which changed in `project` (null: anywhere, projects and outside
   * them), and whether agents' pages did, until the function returned is called. Nothing is said of what changed before,
   * or while the line was down: read the list after this, and again as the line comes back. A hub that did not say
   * `deliverables_watch` tells nothing, so a list is read again now and then too. The hub watches one scope for this
   * line: lists of different ones share the whole workspace's, each still told only of its own.
   */
  watchDeliverables(project: string | null, fn: (event: DeliverablesEvent) => void): () => void {
    const watch = { project, fn };
    this.deliverablesWatches.add(watch);
    this.sayDeliverablesWatch();
    return () => {
      if (this.deliverablesWatches.delete(watch)) this.sayDeliverablesWatch();
    };
  }

  /** Tells the engine what is watched now, when that is another scope than it was told. */
  private sayDeliverablesWatch(): void {
    const scopes = new Set([...this.deliverablesWatches].map((watch) => watch.project));
    const scope = scopes.size === 0 ? undefined : scopes.size === 1 ? [...scopes][0]! : null;
    if (scope === this.deliverablesSaid) return;
    this.deliverablesSaid = scope;
    this.post({ op: "deliverables", watch: scope !== undefined, project: scope ?? null });
  }

  /** A frame or gap delivered: the board resumes past it. */
  private boardMoved(project: string, to: number, rev: number): void {
    const at = this.boardScope.get(project);
    if (!at) return;
    if (to > (at.after ?? 0)) at.after = to;
    if (rev > (at.rev ?? 0)) at.rev = rev;
  }

  /**
   * The ways to the hub the person added (`routesOf` offers them): raced best first, and moved to when better. Only
   * ways the person chose: a device dials nothing it was not asked to.
   */
  setRoutes(routes: Route[]): void {
    this.post({ op: "routes", routes });
  }

  /** Use only this way, by its id (`null`: every way again, best first). */
  selectRoute(id: string | null): void {
    this.post({ op: "select_route", id });
  }

  /**
   * Whether the line is taken as on a slow link (`status.slowLink`): as measured (`auto`), or always or never. Kept for
   * the session: the app keeps the choice, and gives it back at the next start (`StartOptions.lowBandwidth`).
   */
  setLowBandwidth(mode: LowBandwidth): void {
    this.post({ op: "low_bandwidth", mode });
  }

  /** Trusts the key the paired hub says now (`status.hubKeyChanged`): it is pinned in place of the old, and the line dials again. */
  trustHubKey(): void {
    this.post({ op: "trust_hub_key" });
  }

  /** Tries every way now; resolves with how each stands, and the one in use. */
  probeRoutes(): Promise<RouteSnapshot> {
    return this.request({ op: "probe_routes", req: this.nextReq++ }) as Promise<RouteSnapshot>;
  }

  /** What the worker holds and has done. */
  stats(): Promise<unknown> {
    return this.request({ op: "stats", req: this.nextReq++ });
  }

  /** The digest of the copy's rows and its revision (`digest.ts`), for tests and measurements. */
  digest(): Promise<{ rev: number; catching: boolean; rows: number; digest: string; slim: string[] }> {
    return this.request({ op: "digest", req: this.nextReq++ }) as Promise<{ rev: number; catching: boolean; rows: number; digest: string; slim: string[] }>;
  }

  /**
   * Stops the engine. `forget`: this device signed out here and its copy is about to be deleted (`IdbDisk`): nothing
   * more is saved, the disk is closed, and the promise settles once the worker says so.
   */
  stop(opts: { forget?: boolean } = {}): Promise<void> {
    for (const unwatch of this.unwatchPage.splice(0)) unwatch();
    if (this.quietTimer) clearTimeout(this.quietTimer);
    this.quietTimer = null;
    this.forgetKept();
    for (const thread of [...this.unheard.keys()]) this.dropUnheard(thread);
    if (!opts.forget) {
      this.post({ op: "stop" });
      return Promise.resolve();
    }
    return this.request({ op: "stop", req: this.nextReq++, forget: true }).then(() => undefined);
  }
}

/** The device a pairing link made: its id, its own token (kept, shown this once) and the hub's key. */
export interface PairedDevice {
  device: string;
  member: string;
  token: string;
  hub_key: string;
  /** The hub takes a browser without its token (`web_token_hardening`): it is never to be written down plain. */
  hardens?: true;
}

/**
 * Why `pair` did not pair. `refused`: the hub said no (the link expired, was used, names another hub, or the member
 * denied it or did not answer in time), with its words in `message`. Otherwise the hub was not reached, or the line
 * broke before it answered: the same link may be tried again. `aborted`: this side gave it up (`PairAbout.signal`),
 * which is neither.
 */
export class PairError extends Error {
  constructor(
    message: string,
    readonly refused: boolean,
    readonly aborted = false,
  ) {
    super(message);
    this.name = "PairError";
  }
}

/** What this screen says of itself when it pairs, shown to the member who approves it. */
export interface PairAbout {
  os?: string;
  client?: string;
  /** The hub took the link and asks a signed-in member to approve this screen, until `expiresAt` (ms since 1970). */
  onWaiting?: (waiting: { request: string; expiresAt: number }) => void;
  /**
   * Gives the pairing up: its line closes at once (the hub then ends the request and its link), and nothing the hub
   * says after counts, an approval already on its way least of all.
   */
  signal?: AbortSignal;
  /**
   * An approval that had come as the pairing was given up: the hub made this device, and nobody is it. Told so it can be
   * signed out there ({@link signOutDevice}), never to be used.
   */
  onDropped?: (paired: PairedDevice) => void;
}

/**
 * Pairs this screen with a pairing link's token, on a line of its own to the hub's feed at `url`. The hub checks the
 * link, says `pair_waiting` while a signed-in member is asked to approve the screen, then answers with the device it
 * made and that device's token, and closes. Rejected with a {@link PairError}: `refused` with the hub's words when the
 * link expired, was used, names another hub's key (`hubKey`), or was denied; not `refused` when the hub was not reached.
 * `within` bounds the wait for the hub's first answer; once it waits for an approval, until the request expires.
 * Given up through `about.signal`, it is rejected as `aborted`; given up before it began, no line is opened.
 * `socketClass` is the WebSocket to dial with: the global one, or a line through the relay (`relaySocket`).
 */
export function pair(url: string, token: string, name: string, hubKey?: string, within = 15_000, about: PairAbout = {}, socketClass?: typeof WebSocket): Promise<PairedDevice> {
  return new Promise((resolve, reject) => {
    const { signal } = about;
    const cancelled = () => new PairError("pairing cancelled", false, true);
    if (signal?.aborted) {
      reject(cancelled());
      return;
    }
    let done = false;
    let socket: WebSocket;
    let closing: ReturnType<typeof setTimeout> | undefined;
    // Once, whichever comes first: an answer, a failure or a cancel. From then on nothing of this line is heard: a
    // frame still being read when it ends finds `done`.
    const end = (fn: () => void) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      clearTimeout(closing);
      signal?.removeEventListener("abort", onAbort);
      socket.onopen = socket.onmessage = socket.onerror = socket.onclose = null;
      fn();
      try {
        socket.close();
      } catch {
        // closed already
      }
    };
    const onAbort = () => end(() => reject(cancelled()));
    const unreached = (why: string) => end(() => reject(new PairError(why, false)));
    let timer = setTimeout(() => unreached("no answer from the hub"), within);
    try {
      socket = new (socketClass ?? WebSocket)(url);
    } catch (e) {
      clearTimeout(timer);
      reject(new PairError(e instanceof Error ? e.message : String(e), false));
      return;
    }
    // Given up while the line was being made (by a `socketClass` of the caller's): closed, with nothing heard on it.
    if (signal?.aborted) {
      end(() => reject(cancelled()));
      return;
    }
    signal?.addEventListener("abort", onAbort, { once: true });
    socket.binaryType = "arraybuffer";
    const ask = { t: "pair" as const, token, name, ...(hubKey ? { hub_key: hubKey } : {}), ...(about.os ? { os: about.os } : {}), ...(about.client ? { client: about.client } : {}) };
    socket.onopen = () => {
      if (!done) socket.send(encode(ask));
    };
    socket.onmessage = (event) => {
      if (done) return;
      void decode(event.data as ArrayBuffer).then(
        ({ frame }) => {
          if (done) {
            if (signal?.aborted && frame.t === "paired") about.onDropped?.({ device: frame.device, member: frame.member, token: frame.token, hub_key: frame.hub_key });
            return;
          }
          if (frame.t === "paired") end(() => resolve({ device: frame.device, member: frame.member, token: frame.token, hub_key: frame.hub_key, ...(frame.hardens ? { hardens: true as const } : {}) }));
          else if (frame.t === "bye") end(() => reject(new PairError(frame.reason || "not paired", true)));
          else if (frame.t === "pair_waiting") {
            // Waiting on a member: as long as the request lasts, and a little more for the hub's answer.
            clearTimeout(timer);
            timer = setTimeout(() => unreached("no answer from the hub"), Math.max(within, frame.expires_at - Date.now() + 10_000));
            about.onWaiting?.({ request: frame.request, expiresAt: frame.expires_at });
          }
        },
        (err: unknown) => unreached(err instanceof Error ? err.message : String(err)),
      );
    };
    socket.onerror = () => unreached("no answer from the hub");
    // A little later: what the hub said just before it closed may still be being read.
    socket.onclose = () => {
      if (!done) closing = setTimeout(() => unreached("the hub closed the line before it paired"), 50);
    };
  });
}

/** A device paired through a relay, with how it reaches the hub from then on. */
export interface RelayPairedDevice extends PairedDevice {
  connection: Extract<HubConnection, { mode: "relay" }>;
}

/**
 * Pairs this screen through the relay a link names (`parsePairLink`): the same pairing, over an end-to-end stream
 * whose hub proved the key the link names. Resolves with the device and its token, and the connection
 * (`{ mode: "relay", relayUrl, hubId, hubKey }`) to keep beside the token and start with (`StartOptions.relay`).
 * `within` defaults to `RELAY_DIAL_MOST`: the relay answers, then the hub, before the first frame. `about.signal`
 * gives it up as `pair`'s does. While the stream is still being opened, the connection to the relay closes at once and
 * no other is tried: the hub may have had the handshake's hello by then, never the link's token.
 */
export async function pairRelay(link: RelayPairLink, name: string, within = RELAY_DIAL_MOST, about: PairAbout = {}, options: TunnelOptions = {}): Promise<RelayPairedDevice> {
  const paired = await pair(relayLineUrl(link), link.token, name, link.hubKey, within, about, relaySocket(link, options));
  return { ...paired, connection: { mode: "relay", relayUrl: link.relayUrl, hubId: link.hubId, hubKey: link.hubKey } };
}

/**
 * Signs a device out with its own token, on a line of its own to the hub's feed at `url`: for one this screen was given
 * and never became. True once the hub said so; false when it did not in `within`. Never throws, and nothing is kept.
 * `socketClass` as `pair`'s.
 */
export function signOutDevice(url: string, device: { device: string; token: string }, within = 5_000, socketClass?: typeof WebSocket): Promise<boolean> {
  return new Promise((resolve) => {
    let socket: WebSocket | null = null;
    const end = (ok: boolean) => {
      clearTimeout(timer);
      if (socket) socket.onopen = socket.onmessage = socket.onerror = socket.onclose = null;
      resolve(ok);
      try {
        socket?.close();
      } catch {
        // closed already
      }
    };
    const timer = setTimeout(() => end(false), within);
    try {
      socket = new (socketClass ?? WebSocket)(url);
    } catch {
      return end(false);
    }
    socket.binaryType = "arraybuffer";
    const id = ulid();
    socket.onopen = () => {
      socket!.send(encode({ t: "hello", token: device.token, parts: true, version: VERSION, min_version: MIN_VERSION, max_version: VERSION, features: [] }));
      socket!.send(encode({ t: "cmd", id, name: "device.revoke", args: { device: device.device } }));
    };
    socket.onmessage = (event) => {
      void decode(event.data as ArrayBuffer).then(
        ({ frame }) => {
          if (frame.t === "done" && frame.id === id) end(true);
          else if (frame.t === "refused" && frame.id === id) end(false);
          // Not paired any more: it is signed out, by this or another.
          else if (frame.t === "bye") end(frame.why === "token");
        },
        () => end(false),
      );
    };
    socket.onerror = () => end(false);
    // A little later: what the hub said just before it closed may still be being read.
    socket.onclose = () => void setTimeout(() => end(false), 50);
  });
}

/** Where a sign-in ask points: the View (`page`) and the scope, each only when given. */
function pageAuthAt(opts: { page?: string; scope?: PageAuthScope }): { page?: string; scope?: PageAuthScope } {
  return { ...(opts.page ? { page: opts.page } : {}), ...(opts.scope ? { scope: opts.scope } : {}) };
}

/**
 * What this client itself says of a terminal it watches: asked for again on its own after the line, its node or a lag
 * (`resubscribing`: output until the next word of it was said before), refused for now when asked for again
 * (`reconnecting`: its node still away, say; asked for again later, input waiting meanwhile), watched again
 * (`resubscribed`, with how it stands), or not any more because it can't be (`gone`: closed, not the owner's, its node
 * too old; input still waiting for it is refused).
 */
export type TerminalLocalEvent = { kind: "resubscribing" } | { kind: "reconnecting"; reason: string } | { kind: "resubscribed"; session: TerminalSessionInfo } | { kind: "gone"; reason: string };

/** One event of a terminal this client watches (`terminal_event`, or this client's own), as `onTerminalEvent` is told it. */
export type TerminalEvent = { node: string; terminal_id: string; event: TerminalEventKind | TerminalLocalEvent };

/** The most inputs, and base64 characters of them, that wait for one terminal while it is watched again. */
export const TERMINAL_INPUT_HELD_MOST = 64;
export const TERMINAL_INPUT_HELD_BYTES = 64 * 1024;
/** Why input was refused here: more was typed while its terminal was watched again than waits. */
export const TERMINAL_INPUT_HELD_FULL = "Too much was typed while this terminal reconnects";
/** Why input was refused here: the hub's key changed before it went, so it was typed for another hub. */
export const TERMINAL_INPUT_ANOTHER_HUB = "The hub that answered is not the one this was typed for, so it was not sent";
/** The wait before a lagged terminal is asked for again: doubling from the first to the most. */
const TERMINAL_LAG_RETRY_FIRST_MS = 250;
const TERMINAL_LAG_RETRY_MOST_MS = 5_000;
/** How long a terminal is well (subscribed, no lag) before its wait starts from the first again. */
const TERMINAL_LAG_CALM_MS = 30_000;
/** What a failed subscribe says when the terminal can never be watched again here (`pill_proto::terminal`). */
const TERMINAL_GONE = ["Terminal not found", "Only the workspace's owner", "Update this machine's Pill Node"];
/** What a failed subscribe says that is no use asking again after while the line is down: once it opens, it is. */
const TERMINAL_WAITS_FOR_NODE = ["This machine is offline", "offline", "the line dropped"];
/** What failed input says when it is sent again, under its own number, once its terminal is watched again. */
const TERMINAL_INPUT_RESENT = ["the line dropped", "offline", "Subscribe to this terminal first"];
/** The kinds of terminal event this client reads from a hub. */
const TERMINAL_EVENT_KINDS: ReadonlySet<string> = new Set(["data", "exit", "status", "lagged", "node_state", "input_refused"]);

/** A terminal this client watches. */
interface TerminalWatched {
  node: string;
  terminalId: string;
  /** The last output `seq` its listeners were given. */
  lastSeq?: number;
  /** Told `lagged`: its listeners reset, and output from before is not passed on until it is asked for afresh. */
  resetting: boolean;
  /** While resetting: its whole window has been asked for, so output that comes is that window's. */
  fresh: boolean;
  /** Being watched (again): input waits. */
  subscribing: boolean;
  /** Counts its subscribes: the answer to one taken over by a later one does nothing. */
  attempt: number;
  /** The wait before it is asked for again after its next lag. */
  retryMs: number;
  /** When it was last subscribed well. */
  healthyAt: number;
  timer?: ReturnType<typeof setTimeout>;
  /** Input that waits for it to be watched again, in order, and the base64 characters of it. */
  held: { viewerId: string; seq: number; dataB64: string; resolve: () => void; reject: (err: Error) => void }[];
  heldBytes: number;
}

function errorText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function terminalKey(node: string, terminalId: string): string {
  return `${node}\u0000${terminalId}`;
}
