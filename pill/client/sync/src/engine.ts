// The client's half of the feed, all of it but the page's face. It runs in a
// worker: it holds the line, the copy, the threads and the commands waiting
// for their answers, saves them to the device, and sends the page what it
// subscribed to whenever that changes.

import { MAX_EARLY } from "./pill_link/tunnel.js";
import { RELAY_DIAL_MOST, hubGaveEarlyKey, relaySocket, rememberRelayHint, sameRelayHint } from "./relay.js";
import type { RelayTarget } from "./relay.js";
import { Copy, fresh, placeOf, splitPlace } from "./copy.js";
import type { Applied, Place } from "./copy.js";
import type { Delta, Disk, Waiting } from "./disk.js";
import { FIRST, NoDisk, deltaMost, keptOffDevice, onlyNow } from "./disk.js";
import { digest } from "./digest.js";
import { hubKeysOf } from "./disk.js";
import type { HubKeys } from "./disk.js";
import { Grace } from "./grace.js";
import type { GraceBounds } from "./grace.js";
import { WEB_TOKEN_HARDENING } from "./browserKeys.js";
import type { DeviceAuth } from "./browserKeys.js";
import { Credentials, authOf } from "./deviceAuth.js";
import type { HelloAuth } from "./deviceAuth.js";
import { BINARY_BYTES, COLLECTIONS, CUA_FRAME_DEFERRAL, DELIVERABLES_WATCH, FEATURES, HEALTH_KEY, ITEMS_PAGE_NO_OUTCOME, KINDS, LIVE_SCREENS_RECEIVED_MOST, LIVE_SCREEN_THREADS_MOST, MIN_VERSION, OTHER_ITEM_COUNTS, PAGE_WINDOW, SLOW_LINK_TUNING, THREADS_PAGE_FILTERS, THREADS_PAGE_SCOPES, VERSION, WORKING_SET_FEATURE, WORKING_SET_JOBS_FEATURE, collectionOf, firstOf, heldKind, keyOf } from "./frames.js";
import type { Hello, AnyRow, CaughtUp, ClientFrame, Cmd, Collection, Get, HubFrame, Json, LiveScreenHeld, LiveScreenReceived, Pace, Page, Piece, Pieces, RegisterPushFrame, Rejected, Row, Rows } from "./frames.js";
import { ID_PREFIX, isItemId, isProjectId, isThreadId, isTypedId } from "./ids.js";
import { Line } from "./line.js";
import { NARROW_FRAGMENT, Pacer, RECEIPT_FROM, TOO_LARGE_FOR_RELAY, relayCost } from "./pace.js";
import { bytesOf, cmdWaitsForWelcome, encode, readWaitsForWelcome } from "./wire.js";
import type { LineState } from "./line.js";
import { MultiLine } from "./multiline.js";
import type { HubKeyChanged, MultiLineOptions } from "./multiline.js";
import { isE2eKey, isHubKey, isLoopbackHost, isTailscaleIp, kindOfFeed, needsE2e, pageIsSecure } from "./routes.js";
import type { LastRoute, Route } from "./routes.js";
import { List, pick, specKey } from "./lists.js";
import { PREDICT } from "./predict.js";
import type { Edit } from "./predict.js";
import type { Answer, LowBandwidth, Picks, PicksDelta, Status, SyncPhase, SyncProgress, ThreadsPageQuery, ToPage, ToWorker, Value, Want, Window } from "./protocol.js";
import { BOUNDS, Threads, liveLast } from "./threads.js";
import type { Bounds, Run } from "./threads.js";

/**
 * The feature a hub offers a project's redesigned Overview with. Its working set also holds every open task stuck or on a
 * member, whatever place is on screen: that page counts them from the rows held. A copy kept from before lacks some.
 */
export const OVERVIEW2_FEATURE = "feat:project_overview_v2";

/**
 * The browser's lock manager (`navigator.locks`), or one like it. Every tab
 * opens the same device database; the tab holding the lock writes it.
 */
export interface Locks {
  request(name: string, options: { ifAvailable?: boolean }, fn: (lock: unknown) => unknown): Promise<unknown>;
}

export interface EngineOptions {
  /** The hub's feed, `ws://` or `wss://`. */
  url: string;
  /** What the device was given when it was paired. */
  token: string;
  /** How this browser says which device it is, in place of `token` (`deviceAuth.ts`). */
  auth?: DeviceAuth;
  /** Where the copy is kept. Nothing by default. */
  disk?: Disk;
  /** How the page is told things. */
  post(message: ToPage): void;
  socket?: typeof WebSocket;
  /** Reach the hub through this relay, end to end (`relay.ts`), rather than at `url`, which then only names the line. */
  relay?: RelayTarget;
  /** At most one save in this many milliseconds while the copy changes. */
  saveEvery?: number;
  /** A catch-up still streaming this long after one of its parts ended is saved as far as it got (`CHECKPOINT_AFTER`). */
  checkpointAfter?: number;
  /** A failed save is tried again after 1, 3 and 9 times this many milliseconds (1,000 by default). */
  saveRetryEvery?: number;
  bounds?: Bounds;
  /** How long a copy grown past its bound waits for a line before its rest is read from the device (`OWED_GRACE`). For tests. */
  owedGrace?: number;
  /** Line timings, for tests. */
  waitFirst?: number;
  waitMost?: number;
  /** A dial not open by then is given up and dialled again. */
  dialMost?: number;
  /** Don't dial: work from the device alone until `online`. */
  offline?: boolean;
  /** The writer's lock: `navigator.locks` by default; `null` writes without one. */
  locks?: Locks | null;
  /** Thread rows held cut are asked for whole this often while the device is idle, this many at a time. */
  fillEvery?: number;
  fillBatch?: number;
  /** How long a thread waits for its run on the device before its window says that it loads (`SLOW_READ`). For tests. */
  slowRead?: number;
  /** How long a thread let go of stays open on the hub, and how many (`WORKER_CLOSE_GRACE_MS`). At 0 it is closed at once. */
  closeGrace?: GraceBounds;
  /** How long a list nothing watches is kept in order, and how many (`WORKER_LIST_GRACE_MS`). At 0 it goes at once. */
  listGrace?: GraceBounds;
  /** How long after a long thread's newest pieces the rest of its first window goes (`HYDRATE_AFTER`). At 0 it goes whole. */
  hydrateAfter?: number;
  /** How often at most the window of a thread the page shows nowhere is sent (`REST_EVERY`). */
  restEvery?: number;
  /** Threads' runs read from the device ahead of being opened: how many, how many at a time, how far apart (`PRELOAD`). */
  preload?: Preload;
  /** The project on screen from the start (`view` later). */
  project?: string | null;
  /** Take a catch-up whole, as one part, with thread rows whole (`parts` in the hello). For tests. */
  whole?: boolean;
  /**
   * Hold a bounded working set (`working_set` in the hello) rather than every row: the threads that matter now, their
   * `seen` rows and the latest notices; the rest is read a page at a time (`threads_page`, `notices_page`) or by id.
   * A copy the device kept in the other mode is not built on: it is let go before the line is dialled.
   */
  workingSet?: boolean;
  /**
   * The app version this bundle was built as (`PILL_APP_VERSION` when it was
   * built), if it was baked in. Then a first welcome that says another one
   * offers a reload at once: a cached bundle older than the hub's app.
   * Without it, the first welcome's version is the session's.
   */
  appVersion?: string;
  /**
   * The hub's `/healthz`, asked while the hub swaps its binary: the line dials the moment it answers healthy, and a
   * schema migration that moves on keeps the wait going. `fetch` of the feed's own origin by default; `null` asks
   * nothing (the quick redial alone). A plain yes or no is read as `{ ok }`.
   */
  healthz?: ((url: string) => Promise<boolean | HubHealth>) | null;
  /** How often `/healthz` is asked while the hub swaps, and the longest wait between dials meanwhile. */
  probeEvery?: number;
  waitUpdating?: number;
  /** A hub that said it updates and is not back by then is taken as gone, as any hub not reached is. */
  updatingMost?: number;
  /**
   * The ways to the hub the person added, beside `url` (`routesOf` offers them): given, each dial races them best
   * first and the line moves to a better one when it answers (`multiline.ts`). More come with `routes`.
   */
  routes?: Route[];
  /** Which hub this is (`hpk_…`), as kept from `status.hubKey` before: pinned from the start. Anything else is ignored. */
  hubKey?: string;
  /** The hub's Ed25519 key, as kept from `status.e2eKey` before: what a way to the local network is checked against. */
  e2eKey?: string;
  /**
   * Whether the page is a secure context, where plain `ws://` / `http://` to another machine is refused as mixed
   * content: `pageIsSecure()` by default. The app says so itself where its worker cannot tell (the Android app's page is
   * `https://localhost`, yet its web view lets plain ways to this machine, the local network and the tailnet through).
   */
  pageSecure?: boolean;
  /** Whether the line is taken as on a slow link (`Engine.setLowBandwidth`): `auto`, as measured, by default. */
  lowBandwidth?: LowBandwidth;
  /** How the ways are raced and moved between, for tests: `MultiLineOptions` past the ways and the keys. */
  multi?: Omit<MultiLineOptions, "primary" | "routes" | "hubKey" | "e2eKey" | "idle" | "learned" | "keyChanged" | "changed" | "lastRoute" | "won">;
}

/**
 * What `/healthz` says. While the hub swaps or migrates, its watchdog holds the port and answers 503 with how far
 * it is: `phase` (`migrating_schema` while the record's schema moves on), `step` of `total`.
 */
export interface HubHealth {
  ok: boolean;
  phase?: string;
  step?: number;
  total?: number;
  holding?: boolean;
}

/** The longest a `/healthz` ask waits for its answer. */
const HEALTHZ_MOST = 3_000;

/** `/healthz` of the hub whose feed is `url`: 200 and `{ ok: true }` is healthy; anything else, or nothing, is not. */
async function healthy(url: string): Promise<HubHealth> {
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), HEALTHZ_MOST);
  try {
    const res = await fetch(url, { cache: "no-store", signal: stop.signal });
    const body = (await res.json().catch(() => null)) as Record<string, unknown> | null;
    const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
    return {
      ok: res.status === 200 && body?.ok === true,
      ...(typeof body?.phase === "string" ? { phase: body.phase } : {}),
      ...(num(body?.step) !== undefined ? { step: num(body?.step) } : {}),
      ...(num(body?.total) !== undefined ? { total: num(body?.total) } : {}),
      ...(body?.holding === true ? { holding: true } : {}),
    };
  } catch {
    return { ok: false };
  } finally {
    clearTimeout(timer);
  }
}

/** The project whose tasks in no outcome a row is one of (the sidebar's "Other"): an open item, or one put off for later. Null: none. */
function otherProjectOf(row: Row | null | undefined): string | null {
  if (!row || row.outcome || (row.state !== "open" && row.state !== "later")) return null;
  return typeof row.project === "string" && row.project ? row.project : null;
}

/** An item in no outcome drawn elsewhere: the project whose "Other" it leaves, and the one it comes to. */
interface OtherMove {
  was: string | null;
  is: string | null;
}

/** Whether what a frame, or the device's copy, says is counts by project at all: an object, never a list. */
function saysCounts(said: unknown): said is Record<string, number> {
  return typeof said === "object" && said !== null && !Array.isArray(said);
}

/** Counts by project as they are kept: only those above zero (one left out has none). */
function otherCountsOf(said: Record<string, number>): Record<string, number> {
  return Object.fromEntries(Object.entries(said).filter(([, n]) => Number.isInteger(n) && n > 0));
}

function sameCounts(a: Record<string, number> | null, b: Record<string, number> | null): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => a[k] === b[k]);
}

/**
 * A page of threads' filters as the `get` says them (snake_case), each only when defined: a hub that said
 * `threads_page_filters` narrows the page by them, another reads none; its scopes (`outcome`, `search_kind`) are read by
 * a hub that said `threads_page_scopes` alone.
 */
export function threadsPageFilters(q: ThreadsPageQuery): {
  query?: string;
  hidden_hub?: boolean;
  contact?: string;
  channel?: string;
  routine?: string;
  origin_thread?: string;
  outcome?: string;
  search_kind?: ThreadsPageQuery["searchKind"];
} {
  return {
    ...(q.outcome !== undefined ? { outcome: q.outcome } : {}),
    ...(q.query !== undefined ? { query: q.query } : {}),
    ...(q.hiddenHub !== undefined ? { hidden_hub: q.hiddenHub } : {}),
    ...(q.contact !== undefined ? { contact: q.contact } : {}),
    ...(q.channel !== undefined ? { channel: q.channel } : {}),
    ...(q.routine !== undefined ? { routine: q.routine } : {}),
    ...(q.originThread !== undefined ? { origin_thread: q.originThread } : {}),
    ...(q.searchKind !== undefined ? { search_kind: q.searchKind } : {}),
  };
}

/** The version a hub's `bye` with why `updating` names, as in "the hub is updating to 0.3.0"; empty when it names none. */
export function updatingTo(reason: string): string {
  return reason.match(/\bto\s+v?(\d+(?:\.\d+)+(?:[-+][\w.+-]*)?)/)?.[1] ?? reason.match(/\bv?(\d+\.\d+(?:\.\d+)*(?:[-+][\w.+-]*)?)/)?.[1] ?? "";
}

/** The plain web address of a feed's `/healthz`: `ws` is `http`, `wss` is `https`. */
export function healthzOf(feed: string): string {
  const u = new URL(feed);
  u.protocol = u.protocol === "wss:" ? "https:" : u.protocol === "ws:" ? "http:" : u.protocol;
  return new URL("/healthz", u).href;
}

/** The smoothed round trip from which a line through a relay is on a slow link, and up to which it no longer is; and the sample that counts toward one. */
const SLOW_RTT = 500;
const NEAR_SLOW_RTT = 450;
const FAST_RTT = 300;
/** How often a line through a relay is measured, at least, while the page is shown. */
const MEASURE_EVERY = 15_000;

/** What a hub takes a line for until it is told otherwise. */
const NOT_PACED: Pace = { t: "pace", low_bandwidth: false };
/** The most live screens of one thread kept as held back, as many as the hub keeps of a line. */
const HELD_SCREENS_MOST = 32;

/** What a `pace` asks for: that of what the client has changes with every picture, and is no reason to say one. */
function askedIn({ live_screens_received: _, ...asks }: Pace): string {
  return JSON.stringify(asks);
}

/** What a dial was given to say before its line is open (`Engine.early`): what `greet` holds it to. */
interface EarlySaid {
  /** `helloKey` of its hello. */
  hello: string;
  project: string | null;
  /** Its `pace`, as JSON; null: none was said. */
  pace: string | null;
  /** The threads it opened. */
  opens: ReadonlySet<string>;
}
/** The most threads on screen opened early: as many as the line shows at once, and few enough to fit. */
const EARLY_OPENS = 8;
/** Stands for what a socket that said nothing early said. */
const NOTHING_EARLY = {};

/** All of a hello that another cannot be taken for: not its tails (only what is not sent again) nor its project (`view` changes it). */
function helloKey({ tails: _, project: __, ...rest }: Hello): string {
  return JSON.stringify(rest);
}

/** The mode given, or `auto` for anything that is none. */
function lowBandwidthOf(mode: unknown): LowBandwidth {
  return mode === "on" || mode === "off" ? mode : "auto";
}

/** How long a command that means something only now (`onlyNow`) waits for a line that is on its way: a phone just woken. */
const ONLY_NOW_FOR = 4_000;
/** How long such a command, gone, has no answer before its line is asked whether it is there: past what counts as heard just now (`Line.nudge`). */
const ONLY_NOW_ASKS = 2_000;

interface Pending extends Waiting {
  /** None: read from the device, where nothing said which hub it was made for. Never filled in (`Engine.pin`). */
  madeFor: HubKeys | undefined;
  /** Sent on the line that is up now (or waiting its turn on it through a relay, `pace.ts`). */
  sent: boolean;
  /** Its bytes were handed to a line, this one or one before: the hub may have it. */
  gone?: boolean;
  /** Answered `done` at this revision: it stands until the copy gets there. */
  doneAt?: number;
}

/** A `cmd` or `get` waiting its turn through a relay: the frame, and its bytes as they go. */
interface Paced {
  frame: Cmd | Get;
  bytes: Uint8Array<ArrayBuffer>;
}

/** What became of a `cmd` or `get` handed to the line (`Engine.up`). */
type Up = "sent" | "waiting" | "offline" | "too_large";

interface Sub {
  sub: number;
  what: Want;
  place?: Place;
  list?: string;
  /** A list snapshot's fields, and what each member's picked fields were when last sent (as JSON). */
  picks?: { fields: string[]; last: Map<string, string> | null };
  thread?: string;
  limit?: number;
  /**
   * Of a thread at its live tail: the stored piece the window drawn last started at. Live pieces coming never move it
   * on (the first turn on screen is never let go of under the reader); older pieces read in move it back. Let go of on
   * a window jumped to, a jump to the latest, and a run read afresh (`fromRun`).
   */
  fromSeq?: number;
  /** The run `fromSeq` was read from: another one (the thread read afresh) lets go of it. */
  fromRun?: Run;
  /** Of a thread: a window of what is held was drawn, not only one that says it loads (`undrawn`). */
  drawn?: boolean;
  /**
   * Of a thread: where its reader is (`reading`), the earliest seq of the turn at the top of what is drawn while
   * scrolled up; `null` or unset at the live end. The front cut never lets go of a piece from there on (`window`).
   */
  readSeq?: number | null;
  /** Of a thread: a window with pieces was sent, so its next one is never cut to a first paint (`firstPaint`). */
  painted?: boolean;
  /** Of a thread: its first window went cut to the pieces from `from` on, the rest to follow at `timer` (`firstPaint`). */
  tail?: { from: number; timer: ReturnType<typeof setTimeout> };
  /** Of a thread: the page shows it nowhere for now (`putToRest`), so its window goes only once in a while (`REST_EVERY`). */
  resting?: boolean;
  /**
   * Of a thread: the page was sent all it asked for, live, or that the hub refused it. Until then its window goes as it
   * comes, at rest or not: one read ahead of being opened is there by the time it is.
   */
  settled?: boolean;
  /** Of a thread at rest that moved since its window was last sent: when it goes next. */
  restTimer?: ReturnType<typeof setTimeout>;
  /** Of a thread: the last `rest` that moved its view, said with each window since (`Value.gen`). */
  gen?: number;
}

const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());

/** While a catch-up streams, how far along it is is said at most this often (milliseconds); a phase change at once. */
const PROGRESS_EVERY = 150;
/**
 * A catch-up still streaming this long after a part of it ended (`first`, `threads`) is saved then, as far as it got:
 * a phone put away mid catch-up keeps its first screen and thread index. One that ends sooner is saved once, at its end.
 */
const CHECKPOINT_AFTER = 750;
/**
 * How many pieces past its limit a watch's view at a thread's live tail grows before it is cut back (`window`): with
 * the default limit of 200, a view of 200 to 400 pieces, cut back to 300.
 */
const LIVE_HOLD = 200;
/** How long (milliseconds) a thread waits for its run on the device before its window says that it loads. */
const SLOW_READ = 150;

/**
 * How long a thread with no view left stays open on the hub (and its run at its bound on screen), and how many at once:
 * switched back to, nothing is asked of the hub, and every piece that came meanwhile is held. Short: the page has kept
 * most of them a while already (`client.ts` `THREAD_GRACE_MS`) before it lets go.
 */
export const WORKER_CLOSE_GRACE_MS = 20_000;
export const WORKER_CLOSE_GRACE_MAX = 24;

/** The commands that take a task out of the open ones: what a read of the closed ones waits for (`Engine.taking`). */
const TAKES_TASK: ReadonlySet<string> = new Set(["item.close", "item.drop"]);

/** How long a list nothing watches goes on taking its rows' changes, and how many: watched again, it is sorted already. */
export const WORKER_LIST_GRACE_MS = 20_000;
export const WORKER_LIST_GRACE_MAX = 32;

/** How often (milliseconds) at most the window of a thread the page keeps but shows nowhere is sent (`putToRest`). */
export const REST_EVERY = 1_000;

/**
 * A long thread's first window is sent in two: its newest turns at once, `FIRST_PAINT` pieces or a few more, which is
 * what a screen shows, and the whole window `HYDRATE_AFTER` milliseconds later. Only where a watch asks for
 * `FIRST_PAINT_LIMIT` pieces or more, there are over `FIRST_PAINT_OVER` to send, and no turn is cut by it (`turnCut`).
 */
export const FIRST_PAINT = 40;
export const FIRST_PAINT_OVER = 48;
export const FIRST_PAINT_LIMIT = 60;
export const HYDRATE_AFTER = 16;

/** Threads' runs read from the device once caught up, before anyone opens them: the last touched, a few at a time. */
export interface Preload {
  threads: number;
  batch: number;
  /** Milliseconds from being caught up to the first batch, and between two. */
  wait: number;
}
export const PRELOAD: Preload = { threads: 16, batch: 4, wait: 50 };
/** Nothing is read ahead this soon (milliseconds) after a list or a thread was put on screen: that comes first. */
const PRELOAD_QUIET = 250;

/**
 * Where a window may be cut to its newest pieces so that what is left is read as it is in the whole of it: the last
 * place at or before `most` where a turn starts, with the messages it was started by, or where none is under way.
 * 0: nowhere. A turn cut in its middle would be drawn as another one, not running, and drawn anew once whole.
 */
export function turnCut(pieces: Piece[], most: number): number {
  let cut = 0;
  // Whether an agent's words here would belong to a turn begun before, and the first of the messages right before here.
  let open = false;
  let messages = -1;
  for (let i = 0; i <= most && i < pieces.length; i++) {
    const p = pieces[i]!;
    // Never drawn, and of no turn: words taken back.
    if (p.retract) continue;
    if (p.turn?.mark === "started") cut = messages >= 0 ? messages : i;
    else if (!open && messages < 0) cut = i;
    if (p.turn?.mark === "started") open = true;
    else if (p.turn?.mark === "ended") open = false;
    if (p.entry?.kind === "message") {
      if (messages < 0) messages = i;
    } else {
      messages = -1;
      if (p.entry || p.ask) open = true;
    }
  }
  return cut;
}

/** Where piece `seq` is among `pieces` (the one holding it, else the first after it), or -1. */
function frontAt(pieces: Piece[], seq: number): number {
  const at = pieces.findIndex((p) => firstOf(p) <= seq && seq <= p.seq);
  return at >= 0 ? at : pieces.findIndex((p) => p.seq >= seq);
}

/** Whether a read carries what is the paired hub's alone: a View's sign-in as it is connected, with its key, tokens or cookies. */
const givesSignIn = (f: Cmd | Get): boolean => f.t === "get" && f.what === "sidebar_page_auth" && f.action?.op === "connect";

/** Whether a frame is the paired hub's alone: never on a line whose welcome has not shown it is that hub (`Engine.hubSeen`). */
const waitsForWelcome = (f: Cmd | Get): boolean => (f.t === "cmd" ? cmdWaitsForWelcome(f.name, f.args) : givesSignIn(f) || readWaitsForWelcome(f));

/** The hub's keys, none known. */
const NO_KEYS: HubKeys = { hub: null, e2e: null };

/**
 * Whether what was made for `made` was made for the hub known by `keys`, so the key it does not name is that hub's: it
 * was made before any key was known, or it names one of them. Another hub may say only the key it does not name.
 */
const madeForHubOf = (made: HubKeys, keys: HubKeys): boolean =>
  (made.hub === null && made.e2e === null) || (made.hub !== null && made.hub === keys.hub) || (made.e2e !== null && made.e2e === keys.e2e);

/** Why a command that carries a secret is refused once another hub answered for the one this device is paired with. */
const ANOTHER_HUB = "The hub that answered is not the one this device was paired with, so nothing secret is sent to it: pair again, or trust its new key, then try again.";

/** The same, of one made before that: it may have gone on a line before, and its answer been lost with it. */
const ANOTHER_HUB_SINCE = "The hub that answered is not the one this device was paired with, so nothing secret is sent to it. The paired hub may already have done this: pair again, or trust the new key, then check before trying again.";

/** The most thread rows one `get` `threads` asks for whole. */
const FILL_MOST = 200;

/** Why a read or a thread was refused on the device: an id in it the hub cannot read. */
const INVALID_ID = "invalid id";

const P = ID_PREFIX;
/**
 * The typed ids each read carries, by field, as the hub reads them (`Wanted` in `crates/proto/src/client.rs`): one
 * that is not such an id fails the whole frame there, so it is never sent.
 */
const GET_IDS: Partial<Record<string, Record<string, string>>> = {
  closed_items: { project: P.project },
  threads: { threads: P.thread },
  thread_jobs: { thread: P.thread },
  items: { items: P.item },
  page: { page: P.page },
  folder: { node: P.node, place: P.place, project: P.project },
  file: { node: P.node, place: P.place, project: P.project, thread: P.thread },
  found: { node: P.node },
  changes: { thread: P.thread },
  since_seen: { project: P.project },
  channel_sent: { thread: P.thread },
  board_channels: { project: P.project },
  dictation_transcribe: { project: P.project, thread: P.thread },
  dictation_warm: { project: P.project, thread: P.thread },
  dictation_begin: { project: P.project, thread: P.thread },
  harness_sign_in: { node: P.node },
  harness_updates: { node: P.node },
  sidebar_page_auth: { page: P.sidebarPage },
  threads_page: { project: P.project, outcome: P.outcome, contact: P.contact, routine: P.routine, origin_thread: P.thread },
  notices_page: { project: P.project },
  items_page: { project: P.project, outcome: P.outcome },
  integration_session_frames: { session_id: P.integrationSession },
  terminal_open: { node: P.node },
  terminal_list: { node: P.node },
  terminal_subscribe: { node: P.node },
  terminal_unsubscribe: { node: P.node },
  terminal_input: { node: P.node },
  cua_input: { thread: P.thread, node: P.node },
  terminal_resize: { node: P.node },
  terminal_close: { node: P.node },
  terminal_status: { node: P.node },
};

/** The first field of a read holding an id the hub cannot read (null or left out is none), or null when there is none. */
export function badIdOf(get: Get): string | null {
  const fields = GET_IDS[get.what];
  if (!fields) return null;
  const frame = get as unknown as Record<string, unknown>;
  for (const [field, prefix] of Object.entries(fields)) {
    const value = frame[field];
    if (value === undefined || value === null) continue;
    if (Array.isArray(value) ? !value.every((v) => isTypedId(prefix, v)) : !isTypedId(prefix, value)) return field;
  }
  return null;
}

/**
 * Whether a thread row held cut is filled in in the background while the device is idle (`fillIdle`): not one that is
 * archived, nor a worker the hub started for itself (a hidden check-in, a worker dispatched on an item). Those are
 * thousands on a busy hub and rarely opened; they come whole when one is (`watchThread`, `keepThreadWhole`).
 */
export function fillsWhenIdle(row: Row | undefined): boolean {
  if (!row || row.state === "archived") return false;
  const origin = row.origin as { kind?: unknown; hidden?: unknown; listed?: unknown; scope?: { kind?: unknown } | null } | null | undefined;
  if (origin?.kind === "hub" && (origin.hidden === true || origin.scope?.kind === "item")) return false;
  // A worker another thread started, or a routine's run no list shows: filled while it runs, never at rest.
  // Warm is at rest: a thread that ran a turn once stays so for good.
  const resting = row.state !== "running" && row.state !== "queued";
  if (resting && origin?.kind === "thread") return false;
  if (resting && origin?.kind === "routine" && origin.listed !== true) return false;
  return true;
}

/** What the engine has done, for measuring. */
export interface Counts {
  frames: number;
  wire: number;
  json: number;
  /** Time spent applying frames and telling the page, in milliseconds. */
  busy: number;
  /** Time from a message's bytes to its frame: inflating and parsing (wall time; inflating is asynchronous). */
  readMs: number;
  /** Values sent to the page, and messages that carried them. */
  woken: number;
  posts: number;
  saves: number;
  saveMs: number;
  /** When the socket opened and the first catch-up ended (performance time). */
  opened: number;
  caughtUp: number;
  /** When this tab took over writing the device's database from another (performance time). */
  tookOver: number;
  /** When each part of the first catch-up was whole (performance time). */
  core: number;
  first: number;
  index: number;
  /** Thread rows asked for whole, and given; batches asked for while idle. */
  filled: number;
  fills: number;
  /** How long the start from the device took: its first read (the first screen can draw), and both. */
  loadMs: number;
  wholeMs: number;
  loaded: number;
  /** Batches whose start was not where the copy was. */
  broken: number;
  /** Copies let go as kept in the other mode (every row, or a working set), at the start or at a welcome. */
  modeReset: number;
  /** Frames of each kind. */
  types: Record<string, number>;
}

/**
 * How soon a change is saved just after the page is hidden (`HIDDEN_SAVE_GRACE_MS`): the app in the back (an app
 * switch, the OS's grace before it suspends the app) still hears the hub on its open line, and what it hears is on the
 * device within moments, so the copy is already current when the app comes back, or if the OS ends it meanwhile.
 * Hidden longer (a tab in the back, a window put away for hours), saves come at their usual pace.
 */
export const HIDDEN_SAVE_MS = 150;

/**
 * The most thread rows a working set's copy holds before it is let go and taken afresh (`workingSet`): a working set is
 * a few hundred threads; one that grew past this (pages read, threads opened, every batch taken whole) is compacted at
 * the next start, and a copy of every row this large meeting a hub that holds working sets is compacted at once.
 */
export const THREADS_KEPT_MOST = 1_500;

/**
 * The bound a working set's copy grows to before it is taken afresh: twice the threads its last whole catch-up sent
 * (`wsSeedThreads`, kept on the device), and never under `THREADS_KEPT_MOST`: a hub whose working set is large is not
 * taken afresh at every start.
 */
export function threadsKeptMost(seed: number | undefined): number {
  return Math.max(THREADS_KEPT_MOST, (seed ?? 0) * 2);
}

/** The most jobs a working set's copy holds before it is taken afresh, as `THREADS_KEPT_MOST`. */
export const JOBS_KEPT_MOST = 1_500;

/** The bound a working set's jobs grow to, as `threadsKeptMost`: `seed` is `wsSeedJobs`. */
export function jobsKeptMost(seed: number | undefined): number {
  return Math.max(JOBS_KEPT_MOST, (seed ?? 0) * 2);
}
export const HIDDEN_SAVE_GRACE_MS = 30_000;

/**
 * How long after the line first goes, or a first dial fails, the rest of a copy grown past its bound is left unread for
 * a line to come (`readOwedSoon`): a phone back in a moment takes it afresh, and never reads a copy it would throw away.
 */
export const OWED_GRACE = 2_000;

/** How long until the next save: `every` as usual, or `HIDDEN_SAVE_MS` within the first moments of being hidden. */
export function saveWait(every: number, hiddenFor: number | null): number {
  return hiddenFor !== null && hiddenFor < HIDDEN_SAVE_GRACE_MS ? Math.min(every, HIDDEN_SAVE_MS) : every;
}

/** How near the run held (in stored pieces) a piece jumped to is read on to contiguously, not as a window. */
export const JUMP_NEAR = 400;
/** A window jumped to holds this many stored pieces at most, the piece in its middle. */
export const JUMP_WINDOW = 200;
/** A newer page of a detached window holds this many stored pieces at most. */
export const NEWER_PAGE = 400;
const PAGE_MOST = 1_000;

/** How `jumpTo` put the piece on screen. */
export type JumpHow =
  /** It is held already (in the window, or the live tail): nothing to ask for. */
  | "held"
  /** It is near what is held: pages are asked for, read on contiguously. */
  | "paging"
  /** It is far: a window around it is asked for, one round trip. */
  | "jumping"
  /** The thread is on screen but none of it has come yet: the jump is made as soon as it does. */
  | "pending"
  /** The thread is not on screen. */
  | "unknown"
  /** The thread has no such piece (yet): past its last, at the live tail. */
  | "missing"
  /** The hub does not read windows (`page_window`). */
  | "unsupported"
  | "offline";

/** A page asked for by a jump or `moreNewer`: answered only while `gen` is still the thread's jump. */
interface Jump {
  thread: string;
  gen: number;
  /** `window`: `around`; `older` / `newer`: read on from the run toward `seq`; `more`: `moreNewer`. */
  kind: "window" | "older" | "newer" | "more";
  seq: number;
  limit: number;
  frame: Page;
  /** Pages of this jump that came and could not be put in place (the run moved meanwhile): stepped again a few times at most. */
  missed?: number;
}

/** How often a jump's page may miss the run it was asked for before the jump gives up. */
const JUMP_MISSES = 3;

export class Engine {
  readonly copy = new Copy();
  readonly threads: Threads;
  readonly line: Line;
  /** The ways to the hub and the race over them, once more than the paired one is known. */
  multi: MultiLine | null = null;
  /** Which hub this is (`hpk_…`): given, or learned from the first welcome. */
  hubKey: string | null = null;
  /** The hub's Ed25519 key: given, the paired relay key, or learned from the first welcome that says it. */
  e2eKey: string | null = null;
  /** The paired hub said another key than the one pinned: the line waits for the person to pair again or trust it. */
  hubKeyChanged: HubKeyChanged | null = null;
  private disk: Disk;
  private post: (message: ToPage) => void;
  private opts: EngineOptions;

  member: string | null = null;
  /** The device this line is, as the hub said in its welcome. */
  device: string | null = null;
  /** The hub said `notifications_v1` in its last welcome: focus and push registrations go to it, notifications come. */
  notificationsV1 = false;
  /** Whether the page last said this device is in use: said again on every welcome (`notifications_v1`). */
  private focus: { focused: boolean; surface?: string } | null = null;
  /** The push registration the page last gave: said again on every welcome until it is taken back. */
  private pushReg: Omit<RegisterPushFrame, "t"> | null = null;
  /** The welcome's features, once welcomed: what both sides of this line can do. */
  features: string[] | null = null;
  /** The hub said `working_set` on this line: the copy is a bounded working set. */
  workingSetActive = false;
  /** What the copy holds is a working set, not every row (kept on the device as `partial`). */
  private partial = false;
  /**
   * How many threads the last whole catch-up of a working set sent (kept as `wsSeedThreads`): what it may grow from.
   * Null once another begins, or the copy is let go: taken off the device too. Undefined: the device did not say.
   */
  private wsSeedThreads: number | null | undefined = undefined;
  /** The catch-up going sent the thread index whole. */
  private threadsWhole = false;
  /**
   * The copy's jobs are a working set's, taken from a hub that said `working_set_jobs` (kept on the device): one kept
   * from before may hold every job and thread ever made, so it is let go once, at the first such welcome (`welcome`).
   */
  private wsJobsBounded = false;
  /**
   * The copy was taken from a hub whose working set holds every task stuck or on a member, wherever it was opened
   * (`OVERVIEW2_FEATURE`; kept on the device). One kept from before lacks those it never held, and a catch-up says only
   * what changed since: it is let go once, at the first such welcome.
   */
  private wsFlagged = false;
  /** How many jobs the last whole catch-up of a working set sent, as `wsSeedThreads`. */
  private wsSeedJobs: number | null | undefined = undefined;
  /** The catch-up going sends the open collection (jobs in it) whole: begun, and all here only at its end. */
  private openWhole = false;
  /** Threads whose jobs were asked for since the last catch-up began (`hydrateJobs`), and those asks, by the line's `req`. */
  private jobsAsked = new Set<string>();
  /**
   * This line's welcome said `working_set_jobs`, so a thread's jobs may be asked for on it: false from a new line's
   * hello (one moved to without a drop too) until its welcome, as `binaryLine`. `features` are still the last line's
   * then, and the hub may have gone back to a version that knows no such read.
   */
  private jobsLine = false;
  /**
   * This line's welcome was read and named no other hub than the one this device is paired with (`sawHubKey`), so what
   * is that hub's alone (the device's token, its push registration, a View's sign-in, a command or a read that may carry
   * a secret) may be said on it: false from a new line's hello until then, as `jobsLine`. `welcomed` does not do: it
   * stays true on a line moved to without a drop.
   */
  private hubSeen = false;
  /**
   * Reads asked for on an open line before its welcome that wait for it (`readWaitsForWelcome`), in order: `page` is the
   * page's own number for one, as in `requests`, which holds it too. Not refused `offline`, as with no line: on an open
   * one a terminal's input would be tried again at once, over and over, and the Vault's list not until the next line.
   */
  private deferredReads: Array<{ req: number; page: number; frame: Get }> = [];
  /** Whether the line is taken as on a slow link: as measured, or as the person says. */
  private lowBandwidth: LowBandwidth;
  /** As measured, the line through a relay is on a slow link (`sawRtt`); and how many samples in a row say slow, or fast. */
  private slowMeasured = false;
  private slowSamples = 0;
  private fastSamples = 0;
  /** The hub said `slow_link_tuning` in its last welcome; and on this line, once welcomed. */
  private paces = false;
  private paceLine = false;
  /** What the hub was last asked of this line, as the `pace` that asks it (or the hello's `low_bandwidth`): `askedIn`. */
  private paceSaid = askedIn(NOT_PACED);
  /** What each dial was given to say early (`early`), by the very frames it was given: the socket that said them names them. */
  private readonly earlySaid = new WeakMap<object, EarlySaid>();
  /** The next dial says nothing early: what the last one said no longer held once its line was open. */
  private earlyOff = false;
  /** The page wants live pictures of screens held back while the line is on a slow link (`setDeferLiveScreens`). */
  private deferScreens = false;
  /** The threads on screen whose live pictures it wants all the same, the latest asked for last (`allowLiveScreen`). */
  private readonly screensAllowed = new Set<string>();
  /** The live screens the hub holds back, by thread on screen: each until its picture comes. */
  private readonly screensHeld = new Map<string, LiveScreenHeld[]>();
  /** The newest live picture that came of each screen of a thread on screen, by thread and session, the latest last. */
  private readonly screensReceived = new Map<string, LiveScreenReceived>();
  /** The round trip the last status said. */
  private rttSaid: number | null = null;
  /**
   * The collections whose rows past a first screen's (`FIRST`) are on the device, not read at the start: a copy too
   * large to (`start`), or one whose second read failed (`readRest`). Not written over, nor counted, until the hub
   * has sent the collection whole, or they are read after all (`readOwed`).
   */
  private unread = new Set<Collection>();
  /**
   * The start left the rest of the copy on the device (`unread`), which is not `whole` to the page until it is read or
   * sent: `owed`, to be read should no line come up (a copy grown past its bound, `readOwed`), or `left` there (a
   * bloated one, or one whose read failed). Null: the start read it all, or tried to.
   */
  private rest: "owed" | "left" | null = null;
  /**
   * The copy is a bloated one (`start`), whose rest is never read. What the device holds of `open` goes as soon as the
   * hub begins to send it: kept until all of it came, a line cut short would leave it for a later start to read.
   */
  private bloated = false;
  /**
   * The device's copy held all of `core` when it was read (its revision was past nothing), and nothing has emptied it
   * since: what `coreWhole` goes by for a copy whose revisions were let go at the start so the hub sends it afresh.
   */
  private savedCore = false;
  /** When the line was first gone with a rest owed, and the wait since (`readOwedSoon`). */
  private owedSince: number | null = null;
  private owedTimer: ReturnType<typeof setTimeout> | null = null;
  /** The line's last state, and how many dials in a row never opened. */
  private lastLine: LineState = "offline";
  private dialsFailed = 0;
  private jobsHydrating = new Map<number, string>();
  /** Reads the page asked for whose rows are taken into the copy (threads by id), by the line's `req`. */
  private paged = new Set<number>();
  /** A thread watched that the copy does not hold, asked for by id: by the line's `req`, and the threads asked. */
  private hydrating = new Map<number, string>();
  private hydrateAsked = new Set<string>();
  /**
   * This line's welcome said `binary_bytes`: a command's file bytes go as they are (`wire.ts` `encode`). False from a
   * new line's hello until its welcome, so what goes with the hello goes in base64.
   */
  private binaryLine = false;
  /** The first kinds are read from the device: a screen can draw. */
  ready = false;
  /** Everything the device held is read. */
  whole = false;
  private wholeRead: Promise<void> = Promise.resolve();
  /**
   * The device's outbox is all in memory (`waiting`): it was read (`loadFirst`, or a takeover's `loadOutbox`), or the
   * database held none. Only then does a whole save write the outbox over the device's (`delta`): one never read holds
   * commands memory does not, which must outlive the page.
   */
  private outboxRead = false;
  /**
   * The device's outbox is not in memory yet: from the start until the launch's read (`loadFirst`) lands, from a
   * takeover until its read (`adoptOutbox`) lands, and after either fails. Its commands are numbered by the page or tab
   * that wrote them, and this one's own numbers may be the same. Until it is read, nothing is written into it or taken
   * out of it by number, so none of those is overwritten or dropped; this engine's commands stand in memory. A read
   * that failed is tried again (`tryAdopt`) at once, when a command is made, at each save, and shortly on a quiet line
   * (`adoptRetrySoon`).
   */
  private outboxPending = false;
  /**
   * The commands answered while the outbox was pending, by id: none is taken from it as it is read, and one answered
   * while it was being written afresh is taken off the device once that is done (`adoptOutbox`).
   */
  private readonly answeredPending = new Set<string>();
  /** The read of a pending outbox on its way (`tryAdopt`): one at a time. */
  private adopting: Promise<void> | null = null;
  /** This tab took over from the one that wrote (`takeOver`). */
  private tookOver = false;
  /** The launch's read of the device's copy (`loadFirst`) has landed, or failed: no outbox is read before it. */
  private launched = settled();
  /** A failed read of a pending outbox is tried again (`adoptRetrySoon`): how many failed in a row, and the try waiting. */
  private adoptFails = 0;
  private adoptRetry: ReturnType<typeof setTimeout> | null = null;
  /**
   * The runs on the device not read yet, by thread: the last piece of each, the most lately touched first. A run is
   * read when its thread is opened, or before a save writes a run of its thread over it (`readRuns`).
   */
  private savedTails: Record<string, number> = {};
  /** Runs being read from the device, by thread. */
  private runReads = new Map<string, Promise<void>>();
  /**
   * Of those, the threads not drawn until their run is in, whatever the hub sends meanwhile. Drawn from that alone, a
   * window would say it is read and lack what the device holds: empty, where the hub had nothing newer. Once the read
   * is `slow`, a window with nothing in it says that the thread loads.
   */
  private undrawn = new Map<string, "reading" | "slow">();
  /** The waits after which a read still out is `slow`. */
  private slowWaits = new Set<ReturnType<typeof setTimeout>>();
  /**
   * The last read of runs from the device failed (a database that does not answer, say). Until one is read, threads
   * are drawn from the hub at once, rather than each wait out a read of its own (`heldBack`).
   */
  private runsFailed = false;
  /**
   * While the second read is out: the rows the hub put or took since the start, and the collections it sent whole.
   * What the second read brings of them is older, and is not taken (`readRest`). Null once the second read is in.
   */
  private sinceStart: { places: Set<Place>; reset: Set<Collection>; cleared: boolean } | null = null;
  /** The way to the hub that last answered, as kept on the device. */
  private lastRoute: LastRoute | null = null;
  /** The rows of each kind with a delta on the device. */
  private deltas = new Map<string, Set<string>>();
  /** A save failed: the next writes every kind whole. */
  private saveWhole = false;
  /**
   * Kinds the device kept that no collection holds any more (`wiki_asset`, held by an older version): never read into
   * the copy, and taken off the device at the next save (`delta.emptied`). Let go only once a save is in.
   */
  private retiredKinds = new Set<string>();
  /** The hub said the token is no paired device's, and why. */
  signedOut: string | null = null;
  /** How many welcomes this session has had: one per connection. */
  welcomes = 0;
  /** The app's version this bundle was built as, else the one the hub said in this session's first welcome. */
  appVersion: string | null = null;
  /** A welcome named a version of the line outside this app's range: why the line stopped. */
  private versionRefused: string | null = null;
  /** A later welcome said another app version: the newest one said, until the page reloads. */
  updateAvailable: string | null = null;
  /** The hub said it updates (a `bye` with why `updating`), and has not welcomed this device since: the version it named. */
  updating: { to: string } | null = null;
  private probeTimer: ReturnType<typeof setTimeout> | null = null;
  private updatingTimer: ReturnType<typeof setTimeout> | null = null;
  /** Bumped when the probe stops: an answer to an ask from before is dropped. */
  private probeRound = 0;
  /**
   * This engine writes the device's database. Another tab of the browser
   * may: then this one reads it at the start, keeps its copy in memory, and
   * writes when the other goes.
   */
  writer = false;
  private decided: Promise<void> = Promise.resolve();
  private release: (() => void) | null = null;
  caughtUp = false;
  /** A line of this session was welcomed: a dial after it reconnects. */
  private everOpened = false;
  /** A catch-up ended in this session. */
  private everCaughtUp = false;
  /** The line moved to another way with the copy caught up, and its hello is not answered yet: the welcome keeps `caughtUp`. */
  private movedWarm = false;
  /** The catch-up going is such a move's: `caughtUp` stays true through it, and its end is told by itself (`caught_up`). */
  private quietCatchUp = false;
  /**
   * The copy, or a collection of it, was emptied after a catch-up had ended, to be sent again: until the next one ends
   * it holds less than the page was shown (`Status.resent`).
   */
  private resent = false;
  /** The revision the page was last told its rows are at (`values`), and whether a status has said another since. */
  private toldRev = 0;
  private owesRev = false;
  /** What the last status said of the copy: values go before a status that says more (`status`). */
  private said = { caughtUp: false, first: false, core: false };
  /** The device held no copy it could build on when this session started (`SyncProgress.initial`). */
  private startedEmpty = false;
  /** The hub sends catch-ups in parts (its welcome said `catch_up_parts`, and this side asked for them). */
  private parted = false;
  /** The catch-up going, or the last one: what `SyncProgress` counts. */
  private prog = { rows: 0, totalRows: null as number | null, partRows: 0, partTotalRows: null as number | null, partsDone: 0, wireBytes: 0, startedAt: null as number | null };
  /** A progress status waits its turn (`PROGRESS_EVERY`); when the last status was said. */
  private progressTimer: ReturnType<typeof setTimeout> | null = null;
  private lastStatusAt = -Infinity;
  /** The line open now has been welcomed: until it is, the line is still connecting. */
  private welcomed = false;
  /** A failed save is tried again (`saveRetrySoon`): how many times in a row it has failed, and the try waiting. */
  private saveFails = 0;
  private saveRetry: ReturnType<typeof setTimeout> | null = null;
  private project: string | null = null;
  /** The board on screen and its scope: said again on every line, as the hub forgets it with the line, resuming after the newest seq pushed. */
  private board: string | null = null;
  private boardScope: string | undefined = undefined;
  /** The newest seq held (none: follow from the head); 0 is a board read empty. */
  private boardAfter: number | undefined = undefined;
  /** The revision the screen's own read was at, then of the newest frame or gap: the hub pushes what changed after it. */
  private boardRev = 0;
  /** The deliverables on screen (`project` null: the whole workspace's), or none: said again on every line, as `board`. */
  private deliverables: { project: string | null } | null = null;
  /**
   * This line's welcome said `deliverables_watch`, so what is watched may be said on it: false from a new line's hello
   * until its welcome, as `jobsLine`. An older hub is never sent the frame.
   */
  private deliverablesLine = false;
  /** The page is shown. Hidden, the line stays open and is read as ever (the app may be back in a moment); only saves come sooner. */
  private visible = true;
  /** When the page was last hidden (`saveWait`). */
  private hiddenAt = 0;
  /** `online` came before the device's copy was read: an engine told to stay offline dials once it is. */
  private onlineOwed = false;
  stopped = false;

  /** Commands not yet answered, in the order they were made. */
  private waiting: Pending[] = [];
  /**
   * Through a relay, every `cmd` and `get` is counted at what the relay holds of it until the hub answers it; one that
   * does not fit waits its turn (`pace.ts`). On only while the line is on a relay, said afresh on each line.
   */
  private pacer = new Pacer<Paced>((turn) => {
    const w = turn.key.startsWith("c:") ? this.waiting.find((w) => w.id === turn.key.slice(2) && w.doneAt === undefined) : undefined;
    if (w && this.tooLate(w)) {
      this.notAnswered(w.id, "offline");
      return "dropped";
    }
    const went = this.line.sendEncoded(turn.item.bytes);
    if (went && w) this.wentOut(w.id);
    return went;
  });
  /**
   * The commands that mean something only now (`onlyNow`) and are not answered: when each stops waiting for a line, or,
   * gone, when its line is asked.
   */
  private onlyNowWaits = new Map<string, ReturnType<typeof setTimeout>>();
  private madeN = 0;
  /** The rows as the page should draw them where a waiting command touches them. `null`: not there. */
  private overlay = new Map<Place, Row | null>();
  /**
   * How many open items each project has in no outcome, as the hub said (`other_item_counts`): only projects with any.
   * Null: it does not say, or has not yet. Of the copy's own revision: moved with the batch that moves the rows.
   */
  private hubOtherItemCounts: Record<string, number> | null = null;
  /**
   * The counts a catch-up going said, kept until it ends: they came before the items it brings, and an item a waiting
   * command moves (closed here offline, and by the hub as it was sent again) may be out of them already, which would be
   * taken off twice (`tookOtherCounts`).
   */
  private otherCountsNext: Record<string, number> | null = null;
  /**
   * While they wait: the items the waiting commands moved, by place, each from where the counts held have it. The
   * catch-up may bring a moved item's going before its end; what the command drew stands against those counts till then,
   * or the count would go back up. One drawn back where they have it (its command refused) is moved no longer.
   */
  private otherMovesHeld = new Map<Place, OtherMove>();
  /**
   * While they wait: the project whose "Other" counts each item the catch-up brought or took, by place, as the counts
   * held have it (null: none's). The copy is past those counts there: a task filed since is in none of them, so one
   * closed here before the catch-up ends takes nothing off (`keepOtherWas`). Kept over a line cut short, as they are.
   */
  private otherWas = new Map<Place, string | null>();
  /** The revision the counts held are of, as the last catch-up began or they were said. Zero: not known. */
  private otherCountsAt = 0;
  /** The counts moved since the last save. */
  private otherCountsDirty = false;
  /** What the page is to be told of the counts may have moved; and what it was last told. */
  private otherCountsOwed = false;
  private otherCountsTold: Record<string, number> | null = null;
  /**
   * The waiting commands that draw a task gone ahead of the hub (closed or dropped here): by id, the task's project, or
   * null for a task the copy does not hold, whose project is not known (`rebuildOverlay`).
   */
  private taking = new Map<string, string | null>();
  /** The tasks those of no known project take: one that comes is drawn gone, and its project known, at once (`changed`). */
  private takingUnheld = new Set<Place>();
  /** Reads of a project's closed tasks not sent yet (`askClosedItems`): the page's number, and the commands each waits on. */
  private closedReads: Array<{ page: number; project: string; after: Set<string> }> = [];

  private subs = new Map<number, Sub>();
  private rowSubs = new Map<Place, Set<number>>();
  private lists = new Map<string, { list: List; subs: Set<number>; picks: Set<number> }>();
  private listsByKind = new Map<string, Set<string>>();
  private threadSubs = new Map<string, Set<number>>();
  /** Thread rows watched whole (`Want.whole`), by the subscriptions that ask: asked for whole while any does. */
  private wholeSubs = new Map<string, Set<number>>();
  /** Thread rows newly watched whole, asked for together once the subscriptions that came with them are made. */
  private wholeOwed = new Set<string>();
  /** Pages of older pieces being asked for, by request number. */
  private paging = new Map<number, string>();
  private pagingThread = new Set<string>();
  /** Pages asked for by jumps and `moreNewer`, by request number. */
  private jumps = new Map<number, Jump>();
  /** Each thread's jump: a jump, or a jump to the latest, makes every answer to an earlier one stale. */
  private jumpGen = new Map<string, number>();
  /** The piece each thread last jumped to that is on screen, and why a jump failed. */
  private jumped = new Map<string, number>();
  private jumpFailed = new Map<string, string>();
  /**
   * The piece each thread's window is kept from, at the live tail: the piece jumped to, or the first of a window read
   * on into the live tail. The view starts no later than it, however many pieces the watch asked for.
   */
  private jumpAnchor = new Map<string, number>();
  /**
   * The anchor (`jumpAnchor`) a reader of each thread has been seen at or above since it was set: only then is a reader
   * scrolled on past it, toward the live tail, read as having left it (a `reading` sent before the reader was walked to
   * the piece jumped to says where the old view was, never that it was left).
   */
  private anchorRead = new Map<string, number>();
  /**
   * Threads whose readers all left the anchor (`reading`, the end or on past it) while a jump was still in flight, so
   * the anchor could not be let go of then: looked at again when that jump fails (`recordJumpFailed`), so a view the
   * reader left is cut back to its bound rather than kept from the old anchor until the next `reading`.
   */
  private anchorReleasePending = new Set<string>();
  /** Jumps asked for before any of their thread came (`pending`): made as soon as its first pieces do. */
  private pendingJump = new Map<string, { seq: number; gen: number; limit: number }>();
  /** Jumps with `after` or `around` still waiting when the line dropped: asked again once the welcome says `page_window`. */
  private resend: Jump[] = [];
  /** The hub reads `page` `after` and `around`. */
  windows = false;
  /** The run's `after` a page of each thread failed at: not asked again from there until `more`, a page that comes, or a new line. */
  private pageFailed = new Map<string, number>();
  private failedOpen = new Map<string, string>();
  /** When the last piece of each thread on screen reached the device. */
  private heard = new Map<string, number>();
  /**
   * Threads with no view left that the hub still has open (`WORKER_CLOSE_GRACE_MS`): on screen to `threads`, so their
   * runs stay whole and live; closed once their time is up, or without a word when the line goes.
   */
  private readonly closing: Grace;
  /**
   * Threads at rest the hub was told are closed (`unseen`), though their windows are kept: on screen to `threads`, so
   * their runs stay whole, and opened again once shown (`unpark`).
   */
  private readonly parked = new Set<string>();
  /** Lists nothing watches, still taking their rows' changes (`WORKER_LIST_GRACE_MS`), by key. */
  private readonly idleLists: Grace;
  /** How many runs are left to read ahead of being opened (`preloadSoon`), and the batch waiting. */
  private preloadLeft: number;
  private preloadTimer: ReturnType<typeof setTimeout> | null = null;
  private requests = new Map<number, number>();
  private nextReq = 1;
  /** Thread rows asked for whole, by request; and the threads asked for. */
  private filling = new Map<number, string[]>();
  private asked = new Set<string>();
  /** Threads asked for whole that the hub did not have: not asked again. */
  private missing = new Set<string>();
  private fillTimer: ReturnType<typeof setTimeout> | null = null;
  /** When a list or a thread was last put on screen, or older pieces asked for. */
  private lastLoad = 0;

  /** What changed and has not yet been sent to the page. */
  private touched = new Set<Place>();
  /**
   * Rows a catch-up changed, held back from the page while it streams: sent once when its first part ends (the first
   * screen draws), once when it ends, and when it is cut short (`releaseHeld`), never frame by frame.
   */
  private held = new Set<Place>();
  /** A save while a catch-up still streams, waiting (`checkpointSoon`). */
  private checkpointTimer: ReturnType<typeof setTimeout> | null = null;
  private touchedThreads = new Set<string>();
  private flushing = false;
  private saveTimer: ReturnType<typeof setTimeout> | null = null;
  private saving: Promise<void> = Promise.resolve();
  readonly counts: Counts = {
    frames: 0, wire: 0, json: 0, busy: 0, readMs: 0, woken: 0, posts: 0, saves: 0, saveMs: 0, opened: 0, caughtUp: 0, tookOver: 0, core: 0, first: 0, index: 0, filled: 0, fills: 0,
    loadMs: 0, wholeMs: 0, loaded: 0, broken: 0, modeReset: 0, types: {},
  };

  constructor(opts: EngineOptions) {
    this.opts = opts;
    this.lowBandwidth = lowBandwidthOf(opts.lowBandwidth);
    // Said in every hello, which the hub reads strictly: a project id it cannot read is Home (as `view` takes it).
    this.project = opts.project != null && isProjectId(opts.project) ? opts.project : null;
    this.appVersion = opts.appVersion || null;
    this.creds = opts.auth ? new Credentials(opts.auth) : null;
    this.disk = opts.disk ?? new NoDisk();
    this.post = opts.post;
    this.threads = new Threads(opts.bounds ?? BOUNDS);
    this.closing = new Grace(opts.closeGrace ?? { ms: WORKER_CLOSE_GRACE_MS, most: WORKER_CLOSE_GRACE_MAX }, (thread) => this.closeNow(thread));
    this.idleLists = new Grace(opts.listGrace ?? { ms: WORKER_LIST_GRACE_MS, most: WORKER_LIST_GRACE_MAX }, (key) => this.dropList(key));
    this.preloadLeft = (opts.preload ?? PRELOAD).threads;
    this.line = new Line({
      url: opts.url,
      socket: opts.socket ?? (opts.relay ? relaySocket(opts.relay, {}, { early: () => this.early() }) : undefined),
      ...(opts.waitFirst !== undefined ? { waitFirst: opts.waitFirst } : {}),
      ...(opts.waitMost !== undefined ? { waitMost: opts.waitMost } : {}),
      // Through the relay a dial is two answers (the relay's, the hub's):
      // it is given longer than a socket's.
      ...(opts.dialMost !== undefined ? { dialMost: opts.dialMost } : opts.relay ? { dialMost: RELAY_DIAL_MOST } : {}),
      ...(opts.waitUpdating !== undefined ? { waitUpdating: opts.waitUpdating } : {}),
      // With more ways than one, each is settled as it is raced (`multiLine`), before the race's own socket opens. One
      // still dialling as the ways came is settled here all the same.
      authorise: (ws) => (authOf(ws) ? null : this.authorise(ws, this.opts.relay ? null : this.opts.url)),
      refused: (ws) => this.creds !== null && this.creds.refused(authOf(ws)?.by ?? null),
      greet: (moved) => this.greet(moved),
      frame: (frame, size) => this.frame(frame, size),
      state: (state, why) => this.lineState(state, why),
      signedOut: (reason) => this.signOut(reason),
      rtt: (sample) => this.sawRtt(sample),
    });
    this.hubKey = isHubKey(opts.hubKey) ? opts.hubKey : null;
    const relayKey = opts.relay?.hubKey;
    this.e2eKey = isE2eKey(opts.e2eKey) ? opts.e2eKey : isE2eKey(relayKey) ? relayKey : null;
    if (opts.routes) this.multiLine(opts.routes);
  }

  /** How this browser says which device it is, where it says no token of its own. */
  private creds: Credentials | null = null;

  /** Settles what the hello on `ws` says of this device; null where it says its token, or has said it already (`early`). */
  private authorise(ws: WebSocket, url: string | null): Promise<void> | null {
    if ((ws as { saidEarly?: unknown }).saidEarly) return null;
    return this.creds ? this.creds.authorise(ws, url) : null;
  }

  /** The race over every way known, made the first time more than the paired way is: the next dial races them. With `routes`, the ways known from now on; without, those known stay. */
  private multiLine(routes?: Route[]): MultiLine {
    if (this.multi) {
      if (routes) {
        this.multi.setRoutes(routes);
        this.fitDial();
      }
      return this.multi;
    }
    const multi = new MultiLine({
      ...(this.opts.multi ?? {}),
      primary: { url: this.opts.url, ...(this.opts.relay ? { relay: this.opts.relay } : {}) },
      routes: routes ?? [],
      hubKey: this.hubKey,
      e2eKey: this.e2eKey,
      ...(this.opts.socket ? { socket: this.opts.multi?.socket ?? this.opts.socket } : {}),
      ...(this.opts.pageSecure !== undefined && this.opts.multi?.pageSecure === undefined ? { pageSecure: this.opts.pageSecure } : {}),
      authorise: (ws, url) => this.authorise(ws, url),
      idle: () => this.idle(),
      early: () => this.early(),
      learned: (keys) => this.pin({ hub: keys.hubKey, e2e: keys.e2eKey }),
      keyChanged: (changed) => this.keyChanged(changed),
      changed: () => this.status(),
      lastRoute: this.lastRoute,
      won: (route) => this.wonRoute(route),
    });
    this.multi = multi;
    this.line.opts.socket = multi.socketClass();
    multi.attach(this.line);
    // Made while the line is open on a socket of its own: that socket is the paired way's, and better ways are tried soon.
    if (this.line.open) multi.adopt();
    // What was measured of the line before is said to it, as it is from now on.
    if (this.line.rttMs !== null) multi.sawRtt(this.line.rttMs);
    multi.setSlow(this.throughRelay() && this.slowLink);
    if (this.signedOut !== null) multi.stop();
    this.fitDial();
    // Its ways said at once: what it said while being made came before `this.multi` was set, so said none.
    this.status();
    return multi;
  }

  /** A dial is given as long as racing every way known may take (unless told how long). */
  private fitDial() {
    if (this.multi && this.opts.dialMost === undefined) this.line.opts.dialMost = Math.max(this.line.opts.dialMost, this.multi.dialMost());
  }

  /** The paired hub says another key than the one pinned: no more dialling until the person pairs again or trusts it. */
  private keyChanged(changed: HubKeyChanged) {
    this.hubKeyChanged = changed;
    this.refuseSecrets();
    // Said before the line stops: what fails with it is then known to be the first hub's (`Pill.terminalInput`).
    this.status();
    this.line.stop("the hub this device was paired with now says another key: pair again, or trust the new key");
  }

  /** Nothing in flight on the line: no command, read, page or fill waits for its answer, and the copy is caught up. */
  private idle(): boolean {
    return this.caughtUp && !this.copy.catching && this.requests.size === 0 && this.paging.size === 0 && this.jumps.size === 0 && this.filling.size === 0 && this.hydrating.size === 0 && this.jobsHydrating.size === 0 && !this.waiting.some((w) => w.doneAt === undefined);
  }

  /**
   * Reads the copy from the device in two steps, and dials after the first.
   * The first takes what a first screen draws, and the revisions: the copy
   * is `ready` and the hello can go. The second takes the rest while the
   * line's frames are applied as they come: what the hub sends meanwhile is
   * newer than what the device held, so the second read never writes over a
   * row the hub put or took, nor into a collection it sent whole
   * (`sinceStart`). Nothing is saved before the second read is in.
   */
  async start(): Promise<void> {
    const t0 = now();
    // Commands may be made before the device's copy is read: none is kept or dropped on the device by number until its
    // outbox is in memory (`outboxPending`), so none takes the number of one the last page left.
    this.outboxPending = true;
    this.hold();
    void this.decided.then(() => this.status());
    let first = false;
    try {
      const saved = await this.disk.loadFirst();
      // A copy kept in the other mode (every row, or a working set) is not built on: its rows and revisions are let go
      // here, before the line is dialled, and the next save writes every collection afresh. Its commands, runs and way
      // to the hub stand.
      const otherMode = saved !== null && Boolean(saved.workingSet) !== Boolean(this.opts.workingSet);
      // A working set grown past its bound (pages read, threads opened, every batch since taken whole): let go, and
      // taken afresh, so the device's copy never grows back to every row over days. Its first screen is drawn until the
      // hub answers; the rest is read only if no line comes up (`readOwed`).
      const threads = saved?.partial === true ? saved.rows.reduce((n, [kind]) => n + (kind === "thread" ? 1 : 0), 0) : 0;
      // A working set kept by a client from before its jobs were bounded, on a hub whose working set had grown to every
      // thread that ever ran: its jobs may be every job ever made, as one text of more than a phone can parse and live.
      // What a first screen draws is kept until the hub answers; the rest is never read, with no network either
      // (`status.whole` stays false until the hub sent it), and is taken whole.
      const bloated = saved?.partial === true && saved.wsJobsBounded === undefined && threads > THREADS_KEPT_MOST;
      // Only of a collection sent whole: what a catch-up cut short had brought by then has not grown past anything, and
      // begun again at every start it would never end on a slow line. Its first screen is kept until the hub answers, as
      // a bloated copy's, so a start with no network is never an empty one.
      const threadsGrown = threads > threadsKeptMost(saved?.wsSeedThreads) && (saved?.have.threads ?? 0) > 0;
      const jobsGrown = saved?.wsJobsBounded === true && saved.wsSeedJobs !== undefined && (saved.jobsKept ?? 0) > jobsKeptMost(saved.wsSeedJobs);
      const regrown = saved?.partial === true && !bloated && (threadsGrown || jobsGrown);
      if (saved && otherMode) {
        this.member = saved.member;
        this.savedTails = { ...saved.tails };
        this.saveWhole = true;
        this.counts.modeReset++;
        if (saved.route) {
          if (this.opts.relay && saved.route.kind === "relay") rememberRelayHint(this.opts.relay, saved.route.relay);
          this.lastRoute = saved.route;
          this.multi?.remember(saved.route);
        }
        this.takeSaved(saved.outbox);
      } else if (saved) {
        first = !bloated && !regrown;
        if (regrown) this.counts.modeReset++;
        this.rest = regrown ? "owed" : bloated ? "left" : null;
        this.bloated = bloated;
        this.savedCore = saved.have.core > 0;
        this.partial = saved.partial === true;
        this.wsSeedThreads = saved.wsSeedThreads;
        this.wsJobsBounded = saved.wsJobsBounded === true;
        this.wsFlagged = saved.wsFlagged === true;
        this.wsSeedJobs = saved.wsSeedJobs;
        if (saysCounts(saved.otherItemCounts)) this.hubOtherItemCounts = otherCountsOf(saved.otherItemCounts);
        // The rest not read: the collections it is in are at nothing, so any hub sends them whole, and the save after
        // that takes what the device held of them off it. Until then the device keeps it all, revisions too.
        const { threads: at } = saved.have;
        this.copy.load(saved.rows, first ? saved.have : { core: 0, open: 0, threads: bloated ? at : 0 }, saved.slim);
        if (!first) this.unread = new Set<Collection>(["core", "open"]);
        this.member = saved.member;
        this.savedTails = { ...saved.tails };
        this.deltas = saved.deltas;
        if (saved.route) {
          if (this.opts.relay && saved.route.kind === "relay") rememberRelayHint(this.opts.relay, saved.route.relay);
          this.lastRoute = saved.route;
          this.multi?.remember(saved.route);
        }
        this.takeSaved(saved.outbox);
        this.counts.loaded = saved.rows.length;
      }
      this.outboxRead = true;
      // The outbox is in memory, unless a takeover came while it was read: the tab gone may have written after this
      // read began, so the takeover reads it again (`takeOver`).
      if (!this.tookOver) this.outboxPending = false;
    } catch {
      // A device that cannot read its own copy starts with nothing. Its outbox was not read: never written over, and
      // nothing kept or dropped in it by number until it is (`tryAdopt`; the commands the last page left are sent then).
      this.outboxRead = false;
      this.outboxPending = true;
      this.savedCore = false;
      this.copy.clear();
      this.hubOtherItemCounts = null;
    }
    this.launched.done();
    // The last page's commands, left on the device when its copy could not be read: read again at once (and taken).
    void this.tryAdopt();
    this.counts.loadMs = now() - t0;
    // A device just paired: nothing to draw until its first catch-up. One that saved a first screen before its first
    // catch-up was cut short (core and the first part) draws that at once, and is not.
    this.startedEmpty = this.copy.rev === 0 && this.copy.have.core === 0 && this.copy.size() === 0;
    this.rebuildOverlay();
    this.ready = true;
    // Threads watched before the copy was read (a relaunch, a link, a notification opening one) read their runs now:
    // `subscribe` could not, as the device's tails were not known yet. Each is drawn again once its run is in.
    void this.readRuns([...this.threadSubs.keys()]);
    // Whatever was subscribed before the copy was read is answered now.
    this.refreshAll();
    this.touched.clear();
    this.tellOtherCounts();
    this.status();
    // Of the commands the last page left (`takeSaved`), the secrets made for another hub: before any line is dialled,
    // and once the page is told the copy is ready, so it hears of them.
    this.refuseSecrets();
    if (first) this.sinceStart = { places: new Set(), reset: new Set(), cleared: false };
    this.wholeRead = first ? this.readRest(t0) : this.isWhole(t0);
    if (!this.opts.offline || this.onlineOwed) this.line.dial();
    else this.readOwed();
    await this.wholeRead;
  }

  /**
   * Asks for the writer's lock. Free: this engine writes. Held by another
   * tab: it reads, and takes over when that tab goes.
   */
  private hold() {
    const locks = this.opts.locks === undefined ? (globalThis as { navigator?: { locks?: Locks } }).navigator?.locks : this.opts.locks;
    const name = this.disk.name;
    if (!locks || !name) {
      this.writer = true;
      return;
    }
    const key = `pill-sync:${name}`;
    const held = () => new Promise<void>((resolve) => (this.release = resolve));
    this.decided = new Promise<void>((decided) => {
      void locks.request(key, { ifAvailable: true }, (lock) => {
        if (lock) {
          this.writer = true;
          decided();
          return held();
        }
        decided();
        void locks.request(key, {}, () => {
          if (this.stopped) return;
          void this.takeOver();
          return held();
        });
        return undefined;
      });
    });
  }

  /**
   * The tab that wrote went: this one writes from now on. The commands the
   * other left waiting are taken and sent (a command sent twice is applied
   * once); then everything this copy holds is written whole.
   */
  private async takeOver() {
    this.writer = true;
    this.tookOver = true;
    this.counts.tookOver = now();
    // What the tab gone left in the outbox is not in memory until it is read here (even if this tab's launch read it:
    // the other may have written since): nothing is kept or dropped there by number before, so none is overwritten.
    this.outboxPending = true;
    // A takeover during the launch's read waits for it, then for the rest of the copy.
    await this.launched.read;
    await this.wholeRead;
    if (this.signedOut !== null) {
      await this.forgetDisk();
      this.status();
      return;
    }
    // Read in the one flight (`tryAdopt`): one that fails leaves the outbox pending, this tab's own commands standing
    // and the device's as they are (a whole save writes no outbox over them) until a later read lands.
    await this.tryAdopt();
    this.rebuildOverlay();
    this.saveWhole = true;
    this.status();
    void this.saveNow();
  }

  /**
   * Takes the commands the tab that wrote left waiting on the device (sent here: one sent twice is applied once), each
   * numbered after this tab's own, and writes the outbox afresh with them.
   */
  private async adoptOutbox(): Promise<void> {
    this.outboxRead = false;
    const left = await this.disk.loadOutbox();
    // Signed out while it was read: the device is being forgotten (`signOut` clears it), nothing is taken or written.
    if (this.signedOut !== null) {
      this.outboxPending = false;
      this.answeredPending.clear();
      return;
    }
    for (const c of left) {
      if (this.answeredPending.has(c.id) || this.waiting.some((w) => w.id === c.id) || keptOffDevice(c.name, c.args)) continue;
      const madeFor = hubKeysOf(c.madeFor);
      // Made for another hub, and not here to be refused with the rest (`refuseSecrets`). Said once, though it is read
      // again when the outbox could not be written.
      if (this.notForThisHub({ ...c, madeFor })) {
        this.answeredPending.add(c.id);
        this.post({ op: "answer", answer: { id: c.id, ok: false, reason: ANOTHER_HUB_SINCE, rejected: { why: "hub_key_changed" } } });
        continue;
      }
      const w: Pending = { ...c, n: ++this.madeN, sent: false, madeFor };
      this.waiting.push(w);
      this.sendCommand(w);
    }
    // Drawn before the write is waited for: a read of the closed tasks asked meanwhile waits for these (`taking`).
    this.rebuildOverlay();
    this.schedule();
    this.outboxRead = true;
    const written = this.outboxNow();
    await this.disk.replaceOutbox(written);
    this.outboxPending = false;
    // Answered (or refused) while it was being written: on the device all the same, and not to be sent again from there.
    const answered = written.filter((w) => this.answeredPending.has(w.id));
    this.answeredPending.clear();
    await Promise.all(answered.map((w) => this.disk.dropCommand(w.n))).catch(() => {});
  }

  /**
   * Reads a pending outbox (`outboxPending`) and writes it afresh with this engine's commands, if this engine writes:
   * at once after a launch whose read failed, on a takeover, when a command is made meanwhile (which is kept on the
   * device only so), and at each save. Never before the launch's own read has landed (`launched`): one that read the
   * outbox leaves nothing pending. One read at a time; one that fails is tried again at the next of those, and shortly
   * (`adoptRetrySoon`).
   */
  private tryAdopt(): Promise<void> {
    if (!this.outboxPending) return Promise.resolve();
    this.adopting ??= this.decided
      .then(() => this.launched.read)
      .then(async () => {
        if (!this.writer || !this.outboxPending || this.signedOut !== null) return;
        await this.adoptOutbox();
        this.adoptFails = 0;
        this.schedule();
        this.status();
      })
      .catch(() => {
        // Still not read: tried again later.
        this.adoptFails++;
        this.adoptRetrySoon();
      })
      .finally(() => {
        this.adopting = null;
      });
    return this.adopting;
  }

  /**
   * A pending outbox whose read failed: read again after 1, 3, then 9 times `saveRetryEvery`, at most three times in a
   * row, so the commands the device holds (and those made here meanwhile) do not wait for a command or a save to be
   * kept and sent. Not once stopped, nor once read.
   */
  private adoptRetrySoon() {
    if (this.adoptRetry || this.stopped || this.adoptFails > 3) return;
    const wait = (this.opts.saveRetryEvery ?? 1_000) * 3 ** (this.adoptFails - 1);
    this.adoptRetry = setTimeout(() => {
      this.adoptRetry = null;
      if (this.stopped || !this.outboxPending) return;
      void this.tryAdopt();
    }, wait);
  }

  /**
   * The outbox the launch read (`loadFirst`): its commands wait first, as they were made first. One sent from memory
   * only that an older version wrote down (a file's piece) is not sent again: the upload it belonged to went with that
   * page. Its number still counts. The commands made here while it was read (none of them kept on the device yet,
   * `outboxPending`) are numbered past every one it held, and kept once it is in (`command`), so none takes the
   * number of one the last page left. A secret made for another hub is refused before any line is dialled (`start`).
   */
  private takeSaved(outbox: Waiting[]) {
    const meanwhile = this.waiting.splice(0);
    for (const w of outbox) {
      if (keptOffDevice(w.name, w.args) || meanwhile.some((m) => m.id === w.id)) continue;
      this.waiting.push({ ...w, sent: false, madeFor: hubKeysOf(w.madeFor) });
    }
    this.madeN = outbox.reduce((n, w) => Math.max(n, w.n), 0);
    for (const w of meanwhile) {
      w.n = ++this.madeN;
      this.waiting.push(w);
    }
  }

  /** The commands waiting, as the device keeps them: those not answered, and not kept off the device. */
  private outboxNow(): Waiting[] {
    return this.waiting.filter((w) => w.doneAt === undefined && !keptOffDevice(w.name, w.args)).map(({ sent: _s, gone: _g, doneAt: _d, ...w }) => w);
  }

  /**
   * The second read: every other kind. Applied under what the hub sent since the start: a row the hub put or took, or
   * one of a collection it sent whole (or of a copy forgotten), is the hub's; one the hub took that the copy never held
   * is taken off the device at the next save.
   */
  private async readRest(t0: number, owed = false): Promise<void> {
    let failed = false;
    try {
      const rest = await this.disk.loadRest();
      const since = this.sinceStart;
      if (since && !since.cleared && this.signedOut === null) {
        const rows: Array<[string, string, Row]> = [];
        for (const entry of rest.rows) {
          const [kind, key] = entry;
          const c = collectionOf(kind);
          if (!c) {
            // A kind no collection holds now (an older version's): forgotten, on the device too.
            this.retiredKinds.add(kind);
            continue;
          }
          if (since.reset.has(c)) continue;
          const place = placeOf(kind, key);
          if (since.places.has(place)) {
            // Taken by the hub before the device's row was read: the device forgets it too.
            if (this.copy.get(kind, key) === undefined && !this.copy.dirty.has(place)) this.copy.dirty.set(place, undefined);
            continue;
          }
          rows.push(entry);
        }
        this.copy.load(rows);
        for (const [kind, keys] of rest.deltas ?? []) {
          const c = collectionOf(kind);
          if (!c) {
            this.retiredKinds.add(kind);
            continue;
          }
          if (since.reset.has(c)) continue;
          const known = this.deltas.get(kind);
          if (known) for (const key of keys) known.add(key);
          else this.deltas.set(kind, new Set(keys));
        }
        if (rest.runs?.length) this.threads.load(rest.runs);
        // Read now, whatever was left of it on the device (`readOwed`): saved from here on as any kind is.
        this.unread.clear();
        this.counts.loaded += rows.length;
        if (this.retiredKinds.size > 0) this.saveSoon();
      }
    } catch {
      const since = this.sinceStart;
      // A copy let go or signed out meanwhile was to take nothing of it. Nothing was built on a rest owed (`readOwed`):
      // its collections are at nothing already, and stay unread.
      if (since && !since.cleared && this.signedOut === null && !owed) {
        failed = true;
        // The rest could not be read (or not in time): every collection is at nothing, so the hub sends them whole. What
        // is held is drawn until it does, as a bloated copy's first screen is (`start`): with no network it is never an
        // empty one. The device keeps its rows until then too (`unread`), but of what the hub sent whole already. A
        // catch-up that ended meanwhile was built on the rest, so it is caught up no more, and no part of one that came
        // whole is (`status.first`).
        Object.assign(this.copy.have, { core: 0, open: 0, threads: 0 });
        this.savedCore = false;
        this.copy.whole.clear();
        this.unread = new Set((["core", "open"] as const).filter((c) => !since.reset.has(c)));
        this.emptied();
        this.held.clear();
        this.line.restart("the device's copy could not be read whole");
      }
    }
    this.sinceStart = null;
    // One nothing watches is not worth making again.
    this.idleLists.flush();
    // Lists of the kinds read now are made again (every list, when the read failed: what the hub's frames changed in
    // them was `held`, and let go); every value is sent again.
    for (const held of this.lists.values()) {
      if (failed || !FIRST.includes(held.list.spec.kind)) held.list = new List(held.list.spec, this.rowsOf(held.list.spec.kind));
    }
    this.rebuildOverlay();
    this.refreshAll();
    // What the hub's frames touched meanwhile is told at the next flush, not left to the next frame that comes.
    if (this.touched.size > 0) this.schedule();
    // `touched` and `held` are kept: the hub's frames went on meanwhile, and the lists of the `FIRST` kinds (not made
    // again above) take what those frames changed only through them, at the next flush or when the catch-up's part
    // ends (`releaseHeld`). A row sent twice is harmless; one never sent stays missing from its list.
    await this.isWhole(t0);
  }

  /**
   * The rest of a copy grown past its bound (`rest`), read once there is no line to take it afresh from: its tasks,
   * notices, jobs and wiki pages are drawn as the device last had them, rather than as empty lists. The revisions stay
   * at nothing, so the hub still sends every collection whole, and what it sent before the line dropped, or sends while
   * this is read, stands (`sinceStart`). A start the hub answers never reads it.
   */
  private readOwed(): void {
    if (this.owedTimer) clearTimeout(this.owedTimer);
    this.owedTimer = null;
    if (this.rest !== "owed" || this.unread.size === 0 || this.stopped || this.signedOut !== null) return;
    this.rest = "left";
    // What a catch-up cut short brought of a collection still unread is newer than the device's.
    const places = new Set<Place>();
    for (const c of this.unread) for (const kind of KINDS[c]) if (!FIRST.includes(kind)) for (const key of this.copy.kind(kind).keys()) places.add(placeOf(kind, key));
    this.sinceStart = { places, reset: new Set(COLLECTIONS.filter((c) => !this.unread.has(c))), cleared: false };
    this.whole = false;
    this.wholeRead = this.wholeRead.then(() => this.readRest(now(), true));
  }

  /**
   * The line went, or a dial failed: the rest owed is read once two dials in a row failed, or `OWED_GRACE` after the
   * first time there was no line, whichever comes first. A line open by then is left to send it; should it go before it
   * has, the wait is over and the rest is read at once, so one that comes and goes never keeps the lists empty.
   */
  private readOwedSoon(): void {
    if (this.rest !== "owed" || this.unread.size === 0) return;
    this.owedSince ??= now();
    const left = this.owedSince + (this.opts.owedGrace ?? OWED_GRACE) - now();
    if (this.dialsFailed >= 2 || left <= 0) {
      this.readOwed();
      return;
    }
    this.owedTimer ??= setTimeout(() => {
      this.owedTimer = null;
      if (this.line.state !== "open") this.readOwed();
    }, left);
  }

  /** Rows the device holds are neither read nor being sent: the lists they are in are short of them (`Status.whole`). */
  private short(): boolean {
    if (this.rest === null) return false;
    const coming = this.copy.catching && this.openWhole;
    for (const c of this.unread) if (c !== "open" || !coming) return true;
    return false;
  }

  /** The collections a catch-up's frame leaves nothing of the device's in: `open` only once all of it came (`openCame`). */
  private replaced(frame: Rows): Collection[] {
    return (frame.reset ?? []).filter((c) => c !== "open" || this.bloated);
  }

  /** The catch-up that sent `open` whole ended: it is the hub's, and nothing the device held of it is wanted. */
  private openCame() {
    this.unread.delete("open");
    this.sinceStart?.reset.add("open");
    this.bloated = false;
  }

  /** What a `rows` frame applied changed, noted while the second read is out (`sinceStart`). */
  private noteSinceStart(frame: Rows) {
    const since = this.sinceStart;
    if (!since) return;
    for (const c of this.replaced(frame)) since.reset.add(c);
    for (const change of frame.changes) {
      if (change.change === "put") {
        const kind = heldKind(change.row.kind);
        if (!FIRST.includes(kind)) since.places.add(placeOf(kind, keyOf(kind, change.row.row)));
      } else if (change.change === "gone") {
        const kind = heldKind(change.row.kind);
        if (!FIRST.includes(kind)) since.places.add(placeOf(kind, change.row.id));
      }
    }
  }

  private async isWhole(t0: number): Promise<void> {
    this.whole = true;
    this.counts.wholeMs = now() - t0;
    this.status();
  }

  /** The last piece held of a thread, read from the device or not. */
  /** The scope and resume point the board on screen is asked for with. */
  private boardSub(): { scope?: string; after?: number; rev?: number } {
    return {
      ...(this.boardScope !== undefined ? { scope: this.boardScope } : {}),
      ...(this.boardAfter !== undefined ? { after: this.boardAfter } : {}),
      ...(this.boardAfter !== undefined && this.boardRev > 0 ? { rev: this.boardRev } : {}),
    };
  }

  private lastOf(thread: string): number {
    const run = this.threads.run(thread);
    return run ? liveLast(run) : (this.savedTails[thread] ?? 0);
  }

  /** The last piece of each run held, in memory or on the device not read yet: the most lately touched first, 256 at most. */
  private allTails(most = 256, without?: ReadonlySet<string>): Record<string, number> {
    const out = this.threads.tails(most);
    // Said in the hello, which the hub reads strictly: a thread id it cannot read (a run kept on the device under one)
    // is left out, or no hello would ever be welcomed.
    for (const thread of Object.keys(out)) if (!isThreadId(thread)) delete out[thread];
    let n = Object.keys(out).length;
    for (const [thread, last] of Object.entries(this.savedTails)) {
      if (n >= most) break;
      if (thread in out || !isThreadId(thread) || this.threads.run(thread) || without?.has(thread)) continue;
      out[thread] = last;
      n++;
    }
    return out;
  }

  /**
   * Reads the runs of these threads from the device, those not read yet. A run the hub sent meanwhile is newer and
   * stays; the device's is put in front of it when it ends where the newer one starts (pieces sent after the `tails`
   * the hello said), so no piece the device held is lost. Each thread read is drawn again.
   */
  private readRuns(threads: Iterable<string>): Promise<void> {
    const waits: Array<Promise<void>> = [];
    const wanted: string[] = [];
    for (const t of threads) {
      const reading = this.runReads.get(t);
      if (reading) waits.push(reading);
      else if (t in this.savedTails) wanted.push(t);
    }
    if (wanted.length && this.disk.loadRuns) {
      let slow: ReturnType<typeof setTimeout> | undefined;
      // Over before its threads are drawn: none is while it waits for its read (`undrawn`).
      const over = (failed: boolean) => {
        clearTimeout(slow);
        if (slow) this.slowWaits.delete(slow);
        this.runsFailed = failed;
        for (const t of wanted) {
          if (this.runReads.get(t) !== read) continue;
          this.runReads.delete(t);
          this.undrawn.delete(t);
        }
      };
      const read: Promise<void> = this.disk.loadRuns(wanted).then(
        (runs) => (over(false), this.takeDiskRuns(wanted, runs)),
        // Not read: the runs stay on the device, still counted as there (`savedTails`), and their threads are drawn, with
        // those of any other read still out that wait for it no longer (`heldBack`).
        () => {
          over(true);
          this.drawThreads([...wanted, ...this.undrawn.keys()]);
        },
      );
      for (const t of wanted) {
        this.runReads.set(t, read);
        // One on screen already (its run read again before a save) goes on being drawn as pieces come.
        if (!this.onScreen(t)) this.undrawn.set(t, "reading");
      }
      const waiting = wanted.filter((t) => this.undrawn.has(t));
      if (waiting.length) {
        slow = setTimeout(() => {
          const still = waiting.filter((t) => this.undrawn.has(t));
          for (const t of still) this.undrawn.set(t, "slow");
          this.drawThreads(still);
        }, this.opts.slowRead ?? SLOW_READ);
        this.slowWaits.add(slow);
      }
      waits.push(read);
    } else if (wanted.length) {
      this.takeDiskRuns(wanted, []);
    }
    return Promise.all(waits).then(() => undefined);
  }

  private takeDiskRuns(asked: string[], runs: Run[]) {
    // Signed out, or forgotten meanwhile: nothing the device held is taken.
    const gone = asked.filter((t) => !(t in this.savedTails));
    for (const t of asked) delete this.savedTails[t];
    const fresh: Run[] = [];
    for (const disk of runs) {
      if (gone.includes(disk.thread) || this.signedOut !== null) continue;
      const mem = this.threads.run(disk.thread);
      if (!mem) fresh.push(disk);
      else if (!mem.detached && disk.pieces.length && disk.last === mem.after) {
        this.threads.takeOlder({ t: "pieces", thread: disk.thread, after: disk.after, pieces: disk.pieces, has_older: disk.hasOlder ?? disk.after > 0 });
      }
    }
    this.threads.load(fresh);
    this.drawThreads(asked);
  }

  /** Whether a watch of this thread has a window of what is held. */
  private onScreen(thread: string): boolean {
    for (const id of this.threadSubs.get(thread) ?? []) if (this.subs.get(id)?.drawn) return true;
    return false;
  }

  /**
   * Whether a thread waits for its run on the device before it is drawn (`undrawn`). Not while the device's reads fail
   * and there is the hub to draw from: the line is up, or a run is held. With neither, it would be drawn empty, as if
   * that were all of it. Nor once the hub sent a tail of its own, one that does not follow on from the device's run: that
   * run is let go of when it comes (`takeDiskRuns`), so there is nothing to wait for.
   */
  private heldBack(thread: string): boolean {
    if (!this.undrawn.has(thread)) return false;
    const run = this.threads.run(thread);
    if (run && run.pieces.length > 0 && (run.detached || run.after !== this.savedTails[thread])) return false;
    return !(this.runsFailed && (this.line.open || run !== undefined));
  }

  /**
   * Whether a thread that waits for its run on the device is drawn with what the hub sent since that run, saying that it
   * loads, rather than wait: there is a first screen of it, or the read is slow. A piece or two are not drawn at once:
   * the device's are most often a moment away, and the thread would jump from one line to its last screenful.
   */
  private ahead(thread: string): boolean {
    const n = this.threads.run(thread)?.pieces.length ?? 0;
    return n >= FIRST_PAINT || (n > 0 && this.undrawn.get(thread) === "slow");
  }

  /** Threads watched among these are drawn again at the next flush. */
  private drawThreads(threads: string[]) {
    for (const t of threads) if (this.threadSubs.has(t)) this.touchedThreads.add(t);
    this.schedule();
  }

  // ------------------------------------------------------------------ the line

  /** The hello, as this device stands now. `auth`: what the socket it goes on settled it says of the device (`authOf`). */
  private hello(tails: Record<string, number>, auth?: HelloAuth): Hello {
    return {
      t: "hello",
      token: auth ? auth.token : this.opts.token,
      ...(auth?.proof ? { proof: auth.proof } : {}),
      have: { ...this.copy.have },
      project: this.project,
      tails,
      ...(this.opts.whole ? {} : { parts: true }),
      version: VERSION,
      min_version: MIN_VERSION,
      max_version: VERSION,
      features: this.opts.workingSet ? [...FEATURES, WORKING_SET_FEATURE, WORKING_SET_JOBS_FEATURE] : [...FEATURES],
      ...(this.paces && this.slowLink ? { low_bandwidth: true } : {}),
    };
  }

  /** The threads on screen, to open on a new line. */
  private opens(): Array<{ t: "open"; thread: string; have: number }> {
    return [...this.threads.onScreen].filter((thread) => isThreadId(thread) && !this.parked.has(thread)).map((thread) => ({ t: "open", thread, have: this.lastOf(thread) }));
  }

  /**
   * The line's first frames for a dial to say in its end-to-end hello, a round trip before the line is open: the hello,
   * with the tails that fit (a hub sends anew what it is not told of), and the threads on screen. Only what a relay may
   * play to the hub again: no command, and nothing that waits for an answer. `greet` says the rest, and what changed.
   * A browser that proves which device it is (`Credentials`) says nothing early: it does so by a challenge of the very
   * line, and no token of its goes ahead of one.
   */
  private early(): readonly Uint8Array[] | null {
    if (this.creds) return null;
    if (!this.ready || this.earlyOff) {
      this.earlyOff = false;
      return null;
    }
    const pace = this.paceFrame();
    for (const [tails, threads] of [[32, EARLY_OPENS], [8, 1], [0, 0]] as const) {
      const hello = this.hello(tails === 0 ? {} : this.allTails(tails));
      const opens = this.opens().slice(0, threads);
      const frames = [hello, ...(pace.defer_live_screens ? [pace] : []), ...opens].map((frame) => encode(frame));
      if (frames.reduce((n, f) => n + 4 + f.length, 16) > MAX_EARLY) continue;
      this.earlySaid.set(frames, {
        hello: helloKey(hello),
        project: this.project,
        pace: pace.defer_live_screens ? JSON.stringify(pace) : null,
        opens: new Set(opens.map((o) => o.thread)),
      });
      return frames;
    }
    return null;
  }

  private greet(moved: boolean): Array<ClientFrame | Uint8Array<ArrayBuffer>> {
    this.counts.opened = now();
    this.movedWarm = moved && this.caughtUp && this.everCaughtUp && !this.opts.whole;
    this.quietCatchUp = false;
    this.binaryLine = false;
    this.jobsLine = false;
    this.hubSeen = false;
    this.deliverablesLine = false;
    this.line.takesBytes = false;
    this.paceLine = false;
    // The hub says anew what it holds back from this line, as its threads are opened on it: one before it said may not.
    this.noneHeld();
    // Off the relay: what was measured of it says nothing of this way.
    if (!this.throughRelay()) this.measuredFast();
    // The catch-up begins at the hello: a hub known to pace a line is told in it, any other after its welcome.
    // Ahead of the threads it opens, so no picture of theirs comes that is to be held back.
    const pace = this.paceFrame();
    const slow: Pace = { ...NOT_PACED, low_bandwidth: this.paces && this.slowLink };
    this.paceSaid = askedIn(slow);
    // A new line: nothing of it is in flight. Reads waiting their turn on the line before (moved off it while open)
    // are offered again below; commands are, as every command not yet answered is.
    const turns = this.pacer.reset(this.throughRelay(), this.lineFragment());
    // Moved to this line without a drop, too: a thread nothing shows is not opened on it.
    this.forgetClosing();
    const hello = this.hello(this.allTails(), authOf(this.line.socket));
    const out: Array<ClientFrame | Uint8Array<ArrayBuffer>> = [];
    // What this socket said before it was open. A copy let go or taken since cannot go on from what that hello said the
    // device holds: said afresh, on another line.
    const early = this.earlySaid.get((this.line.socket as { saidEarly?: readonly Uint8Array[] | null } | null)?.saidEarly ?? NOTHING_EARLY);
    if (!early) out.push(hello);
    else if (early.hello !== helloKey(hello)) {
      this.earlyOff = true;
      this.line.restart("the device's copy changed as the line was dialled");
      return [];
    } else {
      if (early.project !== this.project) out.push({ t: "view", project: this.project });
      if (early.pace && !pace.defer_live_screens) {
        out.push(pace);
        this.paceSaid = askedIn(pace);
      }
    }
    if (pace.defer_live_screens) {
      if (early?.pace !== JSON.stringify(pace)) out.push(pace);
      this.paceSaid = askedIn(pace);
    }
    // Thread rows asked for whole on the line before are asked for again.
    this.filling.clear();
    this.asked.clear();
    // Moved to this line without a drop, too: the catch-up that follows may leave out jobs of threads on screen.
    this.forgetJobsAsked();
    const fill = [...new Set([...this.threads.onScreen, ...this.wholeSubs.keys()])].filter((t) => isThreadId(t) && this.copy.slim.has(t));
    for (let at = 0; at < fill.length; at += FILL_MOST) {
      const part = fill.slice(at, at + FILL_MOST);
      const req = this.nextReq++;
      this.filling.set(req, part);
      for (const t of part) this.asked.add(t);
      this.greetUp(out, `r:${req}`, { t: "get", req, what: "threads", threads: part });
    }
    // Every command not yet answered goes again, those held in memory alone (`ALWAYS_SECRET`) too: one made with the line
    // down, and one that went on the line before and whose answer was lost with it. Through a relay, only as many as fit
    // at once, the rest in turn. One that can never cross the relay is refused, so it is not sent again on every line after.
    // One that carries a secret waits for this line's welcome (`flushDeferred`), and every one made after it does too:
    // they go in the order they were made. `sent` says so: on a line moved to without a drop it still stands from before.
    let held = false;
    for (const w of [...this.waiting]) {
      if (w.doneAt !== undefined) continue;
      // One that means something only now went on the line before: never again (`onlyNow`).
      if (w.gone && onlyNow(w.name)) {
        this.notAnswered(w.id, "the line dropped");
        continue;
      }
      if (this.tooLate(w)) {
        this.notAnswered(w.id, "offline");
        continue;
      }
      held ||= cmdWaitsForWelcome(w.name, w.args);
      if (held) {
        w.sent = false;
        continue;
      }
      const up = this.greetUp(out, `c:${w.id}`, commandFrame(w));
      if (up === "too_large") this.refuseTooLarge(w.id, commandFrame(w));
      else w.sent = this.isUp(up);
      if (up === "sent") this.wentOut(w.id);
    }
    for (const turn of turns) {
      const f = turn.item.frame;
      // Never sent, and not to be before this line's welcome: refused, as one asked for now is (`ask`).
      if (f.t === "get" && givesSignIn(f)) {
        const page = this.requests.get(f.req);
        this.requests.delete(f.req);
        if (page !== undefined) this.post({ op: "reply", req: page, failed: "offline" });
        continue;
      }
      if (f.t === "get" && readWaitsForWelcome(f)) {
        const page = this.requests.get(f.req);
        if (page !== undefined) this.deferredReads.push({ req: f.req, page, frame: f });
        continue;
      }
      if (f.t === "get" && (this.requests.has(f.req) || this.filling.has(f.req))) this.greetUp(out, turn.key, f);
    }
    // One waits its turn: a read receipt after everything that went, so it goes as soon as the hub has read them.
    const receipt = this.pacer.receipt();
    if (receipt !== null) out.push({ t: "ping", n: receipt });
    const opens = this.opens();
    for (const open of opens) if (!early?.opens.has(open.thread)) out.push(open);
    for (const thread of early?.opens ?? []) if (!opens.some((o) => o.thread === thread)) out.push({ t: "close", thread });
    this.paging.clear();
    this.pagingThread.clear();
    this.pageFailed.clear();
    // A jump still waiting is asked again on the new line, for its thread's latest jump only. One with `after` or
    // `around` waits for the welcome: the hub may no longer read them.
    // Those still parked from a line that dropped before its welcome go again too.
    const jumps = [...this.resend, ...this.jumps.values()];
    this.jumps.clear();
    this.resend = [];
    for (const jump of jumps) {
      if (jump.gen !== this.jumpGen.get(jump.thread) || !this.threads.onScreen.has(jump.thread)) continue;
      if (jump.frame.after !== undefined || jump.frame.around !== undefined) {
        this.resend.push(jump);
        continue;
      }
      const req = this.nextReq++;
      const frame: Page = { ...jump.frame, req };
      this.jumps.set(req, { ...jump, frame });
      out.push(frame);
    }
    return out;
  }

  private lineState(state: LineState, _why?: string) {
    this.multi?.lineState(state);
    if (state === "open") this.dialsFailed = 0;
    else if (state === "offline" && this.lastLine !== "open") this.dialsFailed++;
    this.lastLine = state;
    // When the dial or catch-up going started: a fresh dial starts the clock again; no line, no clock.
    if (state === "dialling") this.prog.startedAt = Date.now();
    if (state === "stopped" || state === "offline") this.prog.startedAt = null;
    if (state !== "open") {
      // A new line is connecting until its own welcome. `caughtUp` stays: the copy is still drawn from offline.
      this.welcomed = false;
      this.hubSeen = false;
      // What was held back from the line is not to be had with none.
      this.noneHeld();
      // A catch-up cut short: what it brought is saved now (its revisions say what it lacks), not left to the next one.
      const wasCatching = this.copy.catching;
      // What was in flight went with the line; what waited its turn goes again on the next (commands) or fails (reads).
      this.pacer.reset(false);
      for (const w of this.waiting) w.sent = false;
      // One that means something only now is not kept for the next line: what became of it is said here (`onlyNow`). One
      // that never went still has its moment, unless no line is to come.
      for (const w of this.waiting.filter((w) => w.doneAt === undefined && onlyNow(w.name))) {
        if (w.gone) this.notAnswered(w.id, "the line dropped");
        else if (state === "stopped") this.notAnswered(w.id, "offline");
      }
      this.forgetClosing();
      this.threads.offline();
      this.copy.catching = false;
      for (const page of this.requests.values()) this.post({ op: "reply", req: page, failed: "the line dropped" });
      this.requests.clear();
      this.deferredReads = [];
      for (const read of this.closedReads.splice(0)) this.post({ op: "reply", req: read.page, failed: "the line dropped" });
      this.paged.clear();
      this.hydrating.clear();
      this.hydrateAsked.clear();
      this.forgetJobsAsked();
      for (const thread of this.threadSubs.keys()) this.touchedThreads.add(thread);
      // A catch-up cut short: what it brought is drawn now.
      this.cancelCheckpoint();
      this.releaseHeld();
      this.schedule();
      if (wasCatching) this.saveSoon();
    }
    // No line: what a copy grown past its bound left on the device is wanted, now if none is to come.
    if (state === "stopped") this.readOwed();
    else if (state === "offline") this.readOwedSoon();
    this.status(_why);
  }

  private frame(frame: HubFrame, size: { wire: number; json: number; heard: number; readMs: number }) {
    const t0 = now();
    let heldBack = false;
    let ownRow = false;
    this.counts.frames++;
    this.counts.wire += size.wire;
    this.counts.json += size.json;
    this.counts.readMs += size.readMs;
    this.counts.types[frame.t] = (this.counts.types[frame.t] ?? 0) + 1;
    // An answer to a read still waiting for the welcome is made up, as the read was never sent: it settles nothing.
    if (this.deferredReads.some((r) => r.req === (frame as { req?: unknown }).req)) return;
    // An answer frees what its command or read held of the relay, and all sent before it; a read receipt's `pong`, all
    // sent before the receipt (`pace.ts`). What waited goes, and if something still waits, a receipt follows it.
    if (this.pacer.on) {
      if (frame.t === "done" || frame.t === "refused") this.pacer.answered(`c:${frame.id}`);
      else if (frame.t === "pong") this.pacer.receipted(frame.n);
      else if (typeof (frame as { req?: unknown }).req === "number") this.pacer.answered(`r:${(frame as { req: number }).req}`);
      this.sendReceipt();
    }
    switch (frame.t) {
      case "welcome":
        // A hub that answers with a version outside what this app speaks
        // cannot be read: said once, and not dialled again (a reload brings
        // an app that speaks it).
        if (frame.version !== undefined && (frame.version < MIN_VERSION || frame.version > VERSION)) {
          this.versionRefused = `the hub answered with version ${frame.version} of the line; this app speaks ${MIN_VERSION}-${VERSION}: reload to get the hub's app`;
          this.line.stop(this.versionRefused);
          return;
        }
        {
          // Which hub this is: learned from the first welcome, and another one is not talked to.
          const refused = this.sawHubKey(frame.hub_key, frame.hub_e2e_key);
          if (refused) {
            // The paired hub's key changed: stopped, waiting for the person. Another way's: dial again without it.
            if (this.hubKeyChanged) this.line.stop(refused);
            else this.line.restart(refused);
            return;
          }
        }
        {
          // A copy that holds a working set, from a hub that holds none (an older one): it is not every row, so it is
          // let go and taken whole from nothing, never built on as if it were.
          const workingSet = (frame.features ?? []).includes(WORKING_SET_FEATURE);
          const jobsBounded = workingSet && (frame.features ?? []).includes(WORKING_SET_JOBS_FEATURE);
          if (this.partial && !workingSet) {
            this.letGo(false);
            this.wsJobsBounded = false;
            this.line.restart("the hub holds no working set: the copy is taken whole");
            return;
          }
          // A copy of every row (kept from a hub before it held working sets) much larger than a working set: let go,
          // and taken as one from nothing, so a device upgraded with its hub holds a working set at once.
          if (workingSet && !this.partial && this.copy.kind("thread").size > THREADS_KEPT_MOST) {
            this.letGo(true);
            this.workingSetActive = true;
            this.wsJobsBounded = jobsBounded;
            this.line.restart("the hub holds working sets: the copy is taken as one");
            return;
          }
          // A working set kept from before its jobs (and the threads that once ran) were bounded: let go once, and taken
          // afresh. Never twice: `wsJobsBounded` is set before the line is dialled again, and only a hub that holds no
          // working set at all unsets it (above), so the next welcome goes on. It is saved with the copy let go, or with
          // what comes after it; a page ended before any save starts from the same copy and does this once more. A copy
          // of which nothing was taken yet needs none.
          if (jobsBounded && !this.wsJobsBounded) {
            this.wsJobsBounded = true;
            if (this.copy.have.open > 0 || this.copy.have.threads > 0) {
              this.letGo(true);
              this.workingSetActive = true;
              this.line.restart("the hub bounds a working set's jobs: the copy is taken afresh");
              return;
            }
          }
          // The same, once, of one kept from before a working set held every task stuck or on a member: a project's page
          // would count too few. From a hub that does not offer that page it may lack them again.
          const flagged = workingSet && (frame.features ?? []).includes(OVERVIEW2_FEATURE);
          const lacks = flagged && !this.wsFlagged && this.partial && this.copy.have.open > 0;
          this.wsFlagged = flagged;
          if (lacks) {
            this.letGo(true);
            this.workingSetActive = true;
            this.line.restart("the hub's working set holds what is stuck or on a member: the copy is taken afresh");
            return;
          }
          this.workingSetActive = workingSet;
          if (workingSet && !this.partial) {
            // What comes from here on is a working set: the copy is no longer every row. Its revisions are kept apart
            // from now on (`wsHave`), so a client from before working sets never builds on it.
            this.partial = true;
            this.copy.haveDirty = true;
          }
        }
        this.line.welcomed();
        this.creds?.welcomed((frame.features ?? []).includes(WEB_TOKEN_HARDENING));
        this.welcomes++;
        // A catch-up follows: said so before anything below posts a status, so none says `ready` in between.
        this.beginCatchUp();
        this.threadsWhole = this.openWhole = false;
        // Moved to another way without closing, the copy caught up: what it missed is a moment's, and `caughtUp` stays
        // true while it comes, as on `behind`. After a drop, or on a first line, it is not caught up until it says so.
        this.quietCatchUp = this.movedWarm;
        this.movedWarm = false;
        if (!this.quietCatchUp) this.caughtUp = false;
        this.welcomed = true;
        this.parted = !this.opts.whole && (frame.features ?? []).includes("catch_up_parts");
        this.windows = (frame.features ?? []).includes(PAGE_WINDOW);
        this.threads.exactOlder = this.windows;
        this.resendJumps();
        this.beginProgress(size.wire);
        // The app version first: the status that says the hub is back says whether it serves another app.
        this.sawAppVersion(frame.app_version);
        this.backFromUpdate();
        this.everOpened = true;
        if (this.member !== frame.member) {
          this.member = frame.member;
          this.memberDirty = true;
        }
        this.device = frame.device ?? null;
        this.features = Array.isArray(frame.features) ? frame.features.filter((f): f is string => typeof f === "string") : [];
        this.notificationsV1 = this.features.includes("notifications_v1");
        // `sawHubKey` let it by, above, and `features` are this line's from here on.
        this.hubSeen = true;
        // Taken only where this hub proved its key end to end on this very line.
        const proven = (this.line.socket as { provenKey?: string | null } | null)?.provenKey;
        if (proven) {
          this.multi?.gaveEarlyKey(proven, frame.relay_early_key);
          if (this.opts.relay?.hubKey === proven) hubGaveEarlyKey(this.opts.relay, frame.relay_early_key);
        }
        this.binaryLine = this.features.includes(BINARY_BYTES);
        this.jobsLine = this.workingSetActive && this.features.includes(WORKING_SET_JOBS_FEATURE);
        this.forgetJobsAsked();
        // A hub that says no counts keeps none current: those kept go. What a catch-up cut short said waits for the
        // next one's (`tookOtherCounts`).
        if (!this.features.includes(OTHER_ITEM_COUNTS)) {
          this.standOtherCounts(null);
        }
        this.line.takesBytes = this.binaryLine;
        this.deliverablesLine = this.features.includes(DELIVERABLES_WATCH);
        // The paired hub, and all this line does known: what waited for that goes, ahead of what the welcome has said.
        this.flushDeferred();
        if (this.board !== null && isProjectId(this.board)) this.line.send({ t: "board", project: this.board, ...this.boardSub() });
        if (this.deliverables) {
          this.sayDeliverables();
          // What changed between the last line and this watch was told to nobody: anything may have. Said after the
          // watch, so what is read for it is read once the hub tells of whatever comes later. On the first line nothing
          // was missed: the list is read as it opens.
          if (this.deliverablesLine && this.welcomes > 1) this.post({ op: "deliverables", project: null, rev: frame.rev, deliverables: [] });
        }
        // A new line knows nothing of this device's focus or push registration: both said again.
        this.sayFocus();
        this.sayPushReg();
        this.paces = this.paceLine = this.features.includes(SLOW_LINK_TUNING);
        this.linkChanged();
        this.status();
        break;
      case "behind":
        // A catch-up again on a line already caught up: `caughtUp` stays true (the copy is whole as of before) while
        // `copy.catching` is, so the phase says `history`, as for the rest of a first catch-up.
        this.beginCatchUp();
        this.threadsWhole = this.openWhole = false;
        // The catch-up says nothing of jobs that came and went in threads the working set does not hold.
        this.forgetJobsAsked();
        this.beginProgress(size.wire);
        this.status();
        break;
      case "rows": {
        this.keepOtherWas(frame);
        const applied = this.copy.applyRows(frame, undefined, !this.bloated);
        let nowWhole = false;
        if (frame.to === undefined && frame.reset) {
          const short = this.short();
          for (const c of this.replaced(frame)) this.unread.delete(c);
          // Sent whole again: what the last one sent bounds nothing now, on the device either, should this be cut short.
          if (frame.reset.includes("threads")) {
            this.threadsWhole = true;
            this.wsSeedThreads = null;
          }
          if (frame.reset.includes("open")) {
            this.openWhole = true;
            this.wsSeedJobs = null;
          }
          // Nothing the device held is left unread but what comes now: `whole`, said once the rows below are taken.
          nowWhole = short && !this.short();
        }
        if (applied.broken) {
          this.counts.broken++;
          this.line.restart(applied.broken);
          break;
        }
        this.noteSinceStart(frame);
        if (saysCounts(frame.other_items) && this.hubOtherItemCounts) this.setOtherCounts(otherCountsOf({ ...this.hubOtherItemCounts, ...frame.other_items }));
        // A collection sent whole after a move, or on a line that fell behind: no moment's catch-up, so it is said as
        // any other. One after a drop is said too: the lists it empties are drawn before it ends.
        if (frame.to === undefined && frame.reset?.length) {
          if (frame.reset.includes("core")) this.savedCore = false;
          this.emptied();
        }
        // A catch-up's rows are held back from the page until a part of it the page draws ends (`releaseHeld`).
        heldBack = frame.to === undefined && this.copy.catching;
        this.changed(applied, heldBack);
        if (frame.to !== undefined) {
          ownRow = this.member !== null && applied.changed.has(placeOf("member", this.member));
          if (this.settle()) this.status();
        } else {
          // Part of a catch-up: how far along it is, said at most every `PROGRESS_EVERY`.
          if (frame.catch_up_total !== undefined) this.prog.totalRows = frame.catch_up_total;
          if (frame.part_total !== undefined) this.prog.partTotalRows = frame.part_total;
          this.prog.rows += frame.changes.length;
          this.prog.partRows += frame.changes.length;
          this.prog.wireBytes += size.wire;
          if (nowWhole) this.status();
          else this.progressSoon();
        }
        break;
      }
      case "caught_up":
        // The rows kept from before that it did not send go with what it brought.
        this.changed(this.copy.caughtUp(frame.rev, frame.part), frame.part !== undefined);
        this.tookOtherCounts(frame);
        this.prog.wireBytes += size.wire;
        this.prog.partsDone++;
        this.prog.partRows = 0;
        this.prog.partTotalRows = null;
        if (frame.part) {
          this.parted = true;
          // The thread index is whole here, and saved so if the line drops before the end (`checkpointSoon`).
          if (frame.part === "threads") this.seedThreads();
          const at = frame.part === "core" ? "core" : frame.part === "first" ? "first" : "index";
          if (!this.counts[at]) this.counts[at] = now();
          // The page is told what came once the first screen is whole (and at `core`, when it watches core rows), in
          // one message; the thread index's rows wait for the end. Said first, so a screen draws before anything is
          // written down.
          if (frame.part === "first" || (frame.part === "core" && this.watchesCore())) this.releaseHeld(true);
          this.status();
          // Nothing is saved while a catch-up streams (every save writes a collection sent whole whole again, and
          // blocks the worker while it does). A catch-up that goes on a while after its first part, or after its
          // thread index, is saved then, as far as it got (`checkpointSoon`); one that ends soon is saved once, at
          // its end.
          if (frame.part === "first" || frame.part === "threads") this.checkpointSoon();
          break;
        }
        if (this.openWhole) this.openCame();
        this.cancelCheckpoint();
        this.releaseHeld();
        if (!this.caughtUp) this.counts.caughtUp = now();
        this.everCaughtUp = true;
        this.prog.partsDone = Math.max(this.prog.partsDone, this.partsTotal());
        this.prog.startedAt = null;
        this.fillSoon();
        this.preloadSoon();
        this.fillMany(new Set([...this.threads.onScreen, ...this.wholeSubs.keys()]));
        this.seedThreads();
        if (this.partial && this.openWhole) {
          this.wsSeedJobs = this.copy.kind("job").size;
          this.openWhole = false;
        }
        // A thread on screen the working set does not hold is asked for by id, and every one's jobs.
        for (const t of this.threadSubs.keys()) {
          this.hydrate(t);
          this.hydrateJobs(t);
        }
        this.caughtUp = true;
        this.resent = false;
        this.settle();
        // What it brought goes to the page before anything that says it ended.
        this.flush();
        this.status();
        if (this.quietCatchUp) {
          this.quietCatchUp = false;
          // While the device's copy is still being read the page was not told it is caught up: the status that does
          // (`isWhole`) tells this end too.
          if (this.whole) this.post({ op: "caught_up" });
        }
        break;
      case "done":
        this.answered(frame.id, { id: frame.id, ok: true, rev: frame.rev, output: frame.output, ...(frame.again ? { again: true } : {}) }, frame.rev);
        break;
      case "refused":
        this.answered(frame.id, { id: frame.id, ok: false, reason: frame.reason, rejected: frame.rejected });
        break;
      case "pieces":
        if (frame.req !== undefined && this.jumps.has(frame.req)) {
          this.landed(frame);
        } else if (frame.req !== undefined && frame.window) {
          // A window no jump waits for any more (asked on a line since dropped): let go.
          break;
        } else if (frame.req !== undefined) {
          const thread = this.paging.get(frame.req);
          this.paging.delete(frame.req);
          if (thread) {
            this.pagingThread.delete(thread);
            this.pageFailed.delete(thread);
          }
          this.threads.takeOlder(frame);
        } else {
          this.bridging(frame.thread, () => this.threads.takePieces(frame));
          if (frame.live) this.failedOpen.delete(frame.thread);
          this.stepPending(frame.thread);
        }
        this.touchedThreads.add(frame.thread);
        break;
      case "piece":
        if (this.bridging(frame.thread, () => this.threads.takePiece(frame.thread, frame.p)) !== "ignored") {
          this.touchedThreads.add(frame.thread);
          // Only a thread on screen: a piece still on its way after a close (or one of a warm run nobody shows) never
          // puts back an entry the close let go.
          if (this.threadSubs.has(frame.thread)) this.heard.set(frame.thread, size.heard);
        }
        break;
      case "warm":
        this.threads.setWarm(frame.threads);
        break;
      case "files": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { page: frame.page ?? null, piece: frame.piece ?? null } });
        break;
      }
      case "page_read": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { rev: frame.rev, page: frame.page, version: frame.version, content: frame.content, notes: frame.notes ?? [], open_notes: frame.open_notes ?? 0 } });
        break;
      }
      case "picture_read": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { at: frame.at, media_type: frame.media_type, data: frame.data } });
        break;
      }
      case "changes": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined)
          this.post({ op: "reply", req, value: { thread: frame.thread, branch: frame.branch ?? null, files: frame.files, additions: frame.additions, deletions: frame.deletions, truncated: frame.truncated, notes: frame.notes ?? [] } });
        break;
      }
      case "board_got": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { rev: frame.rev, name: frame.name, result: frame.result } });
        break;
      }
      case "board_frame":
        if (frame.project !== this.board) break;
        this.boardAfter = Math.max(this.boardAfter ?? 0, frame.to);
        this.boardRev = Math.max(this.boardRev, frame.rev);
        this.post({ op: "board_frame", project: frame.project, rev: frame.rev, from: frame.from, to: frame.to, msgs: frame.msgs });
        break;
      case "board_gap":
        if (frame.project !== this.board) break;
        // `from` past `to`: no range to page, the board is read afresh (only older messages changed, or what is held is
        // of a record since rolled back). Either way the hub has sent up to `to` at `rev`.
        this.boardAfter = Math.max(this.boardAfter ?? 0, frame.to);
        this.boardRev = Math.max(this.boardRev, frame.rev);
        this.post({ op: "board_gap", project: frame.project, rev: frame.rev, from: frame.from, to: frame.to });
        break;
      case "board":
        // Only what changed, and where: the screen reads what it wants again.
        if (frame.project === this.board) this.post({ op: "board", project: frame.project, rev: frame.rev, channels: frame.channels, ...(frame.schedules ? { schedules: true } : {}), ...(frame.tasks ? { tasks: true } : {}) });
        break;
      case "deliverables":
        // Only what changed, and where: the screen reads what it wants again. One late from a watch let go is dropped.
        if (!this.deliverables) break;
        this.post({ op: "deliverables", project: frame.project ?? null, rev: frame.rev, deliverables: frame.deliverables ?? [], ...(frame.pages ? { pages: true } : {}) });
        break;
      case "since_seen": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { project: frame.project, lines: frame.lines, since: frame.since } });
        break;
      }
      case "channel_sent": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { thread: frame.thread, rev: frame.rev, sent: frame.sent } });
        break;
      }
      case "providers": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { providers: frame.providers } });
        break;
      }
      case "read_got": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: frame.answer });
        break;
      }
      case "usage_dashboard": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: frame.view });
        break;
      }
      case "usage_settings": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: frame.settings });
        break;
      }
      case "dictation_result": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        const { t: _t, req: _r, ...result } = frame;
        if (req !== undefined) this.post({ op: "reply", req, value: result as Json });
        break;
      }
      case "dictation_status": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: frame.status });
        break;
      }
      case "sidebar_page_auth": {
        // How the member's sign-ins for a View stand: metadata alone, to the screen that asked, kept nowhere.
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { ...(frame.status ? { status: frame.status } : {}), items: frame.items ?? [] } as unknown as Json });
        break;
      }
      case "sidebar_page_auth_changed":
        // Metadata alone: to the screen as it came, not into the copy.
        this.post({ op: "sidebar_page_auth_changed", change: { ...(frame.page ? { page: frame.page } : {}), status: frame.status } });
        break;
      case "harness_sign_in": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { harness: frame.harness, nodes: frame.nodes ?? [] } as unknown as Json });
        break;
      }
      case "cua_pip": {
        // A live picture of the screen a thread drives: only for a thread this client has open, handed to the page as
        // it came and never kept (the preview draws the newest, by `seq`).
        const { t: _t, ...pip } = frame;
        if (this.unseen(frame.thread_id)) break;
        this.post({ op: "cua_pip", frame: pip });
        this.screenReceived(frame.thread_id, undefined, frame);
        break;
      }
      case "live_screen_held": {
        const { t: _t, ended, ...held } = frame;
        if (ended) this.screenReceived(held.thread_id, held.session_id, null);
        else if (!this.unseen(held.thread_id)) this.screenHeld(held);
        break;
      }
      case "integration_pip": {
        // A live picture of a metered session's screen (a cloud simulator, a cloud browser): only for a thread this
        // client has open, handed on as it came and never kept (the viewer draws the newest, by `seq`).
        const { t: _t, ...pip } = frame;
        if (this.unseen(frame.thread_id)) break;
        this.post({ op: "integration_pip", frame: pip });
        if (frame.thread_id !== undefined) this.screenReceived(frame.thread_id, frame.session_id, frame);
        break;
      }
      case "terminal_opened":
      case "terminal_subscribed":
      case "terminal_status": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: frame.session as unknown as Json });
        break;
      }
      case "terminal_clipboard": {
        // Handed to whoever asked, never kept.
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: frame.text });
        break;
      }
      case "terminal_listed": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { sessions: frame.sessions ?? [], notes: frame.notes ?? [] } as unknown as Json });
        break;
      }
      case "terminal_ack": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: null });
        break;
      }
      case "terminal_event": {
        // A terminal this line watches: handed to the page as it came, never kept (its screen holds what it shows).
        const { t: _t, ...event } = frame;
        this.post({ op: "terminal_event", frame: event });
        break;
      }
      case "integration_session_frames": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        // A cloud browser's whole live view rides along while it is active: handed to the page, never kept.
        const live = typeof frame.live_url === "string" && frame.live_url ? { live_url: frame.live_url, live_url_seq: Number(frame.live_url_seq) || 0 } : {};
        if (req !== undefined) this.post({ op: "reply", req, value: { session_id: frame.session_id, frames: frame.frames ?? [], ...live } as unknown as Json });
        break;
      }
      case "integration_session_live_url": {
        // A cloud browser's whole live view, as it arrives or rotates: a bearer address, handed on and never kept (no
        // disk, no outbox, no log).
        const { t: _t, ...live } = frame;
        if (this.unseen(frame.thread_id)) break;
        this.post({ op: "integration_live_url", frame: live });
        break;
      }
      case "notify": {
        // A notification for this member: handed to the page as it came (it decides whether to show it), never kept.
        const { t: _t, ...notify } = frame;
        this.post({ op: "notify", frame: notify });
        break;
      }
      case "notify_dismiss": {
        const { t: _t, ...dismiss } = frame;
        this.post({ op: "notify_dismiss", frame: dismiss });
        break;
      }
      case "harness_updates": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { harness: frame.harness, nodes: frame.nodes ?? [] } as unknown as Json });
        break;
      }
      case "usage_tick":
        this.post({ op: "usage_tick", tick: { from: frame.from, watermark: frame.watermark, at: frame.at, deltas: frame.deltas, ...(frame.dims ? { dims: frame.dims } : {}) } });
        break;
      case "settings": {
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) this.post({ op: "reply", req, value: { settings: frame.settings, not_commands: frame.not_commands ?? [] } });
        break;
      }
      case "threads_page":
      case "notices_page":
      case "items_page": {
        const rows = Array.isArray(frame.rows) ? frame.rows : [];
        const held = this.ingestPaged(rows, true, frame.rev);
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) {
          // The rows it took reach the screens' lists before its answer does: a screen counting from the answer
          // (Settled's `foldCount`) never sees the page's ids while a row it gave still stands where it was.
          if (held) this.flush();
          const value = { rev: frame.rev, rows, total: frame.total ?? 0, hasMore: frame.has_more === true, nextCursor: frame.next_cursor ?? null, held };
          this.post({ op: "reply", req, value: value as unknown as Json });
        }
        break;
      }
      case "detail":
      case "got": {
        if (frame.t === "got") {
          const hydrated = this.hydrating.get(frame.req);
          if (hydrated !== undefined) {
            this.hydrating.delete(frame.req);
            this.hydrateAsked.delete(hydrated);
            this.ingestPaged(frame.rows ?? [], false, frame.rev);
            this.touchedThreads.add(hydrated);
            break;
          }
          const jobsOf = this.jobsHydrating.get(frame.req);
          if (jobsOf !== undefined) {
            this.jobsHydrating.delete(frame.req);
            // Not taken: asked for again when it is opened again, or at the next catch-up.
            if (!this.ingestPaged(frame.rows ?? [], false, frame.rev)) this.jobsAsked.delete(jobsOf);
            break;
          }
          if (this.paged.has(frame.req)) {
            this.paged.delete(frame.req);
            // As a page: the rows taken reach the screens before the answer (`threads_page`).
            if (this.ingestPaged(frame.rows ?? [], false, frame.rev)) this.flush();
          }
        }
        const fill = frame.t === "got" ? this.filling.get(frame.req) : undefined;
        if (fill && frame.t === "got") {
          this.filling.delete(frame.req);
          for (const t of fill) this.asked.delete(t);
          const rows = frame.rows.filter((r) => r.kind === "thread").map((r) => r.row);
          const given = new Set(rows.map((r) => r.id as string));
          for (const t of fill) if (!given.has(t)) this.missing.add(t);
          const applied = this.copy.fill(rows);
          this.counts.filled += applied.changed.size;
          this.changed(applied);
          break;
        }
        const req = this.requests.get(frame.req);
        this.requests.delete(frame.req);
        if (req !== undefined) {
          if (frame.t === "got") this.post({ op: "reply", req, value: { rev: frame.rev, rows: frame.rows } });
          else this.post({ op: "reply", req, value: frame.detail ?? null });
        }
        break;
      }
      case "failed": {
        this.paged.delete(frame.req);
        const hydrated = this.hydrating.get(frame.req);
        if (hydrated !== undefined) {
          this.hydrating.delete(frame.req);
          this.hydrateAsked.delete(hydrated);
        }
        // Its jobs not given: asked for again when it is opened again, or at the next catch-up.
        const jobsOf = this.jobsHydrating.get(frame.req);
        if (jobsOf !== undefined) {
          this.jobsHydrating.delete(frame.req);
          this.jobsAsked.delete(jobsOf);
        }
        // A fill refused (the hub's reads queue was full, say): its rows may be asked for again, and `idle()` frees.
        const filled = this.filling.get(frame.req);
        if (filled) {
          this.filling.delete(frame.req);
          for (const t of filled) this.asked.delete(t);
        }
        if (frame.thread && frame.req === 0) {
          // Only a thread still on screen: a refusal landing after its last view closed never puts back an entry the
          // close let go (as `heard`).
          if (this.threadSubs.has(frame.thread)) this.failedOpen.set(frame.thread, frame.reason);
          // The hub does not have it open: opened again, it is asked for afresh.
          else if (this.closing.take(frame.thread)) this.threads.show(frame.thread, false);
          this.touchedThreads.add(frame.thread);
        }
        const jump = this.jumps.get(frame.req);
        if (jump) {
          this.jumps.delete(frame.req);
          if (jump.gen === this.jumpGen.get(jump.thread)) {
            this.recordJumpFailed(jump.thread, frame.reason);
            this.touchedThreads.add(jump.thread);
          }
        }
        const thread = this.paging.get(frame.req);
        if (thread) {
          this.paging.delete(frame.req);
          this.pagingThread.delete(thread);
          // Not asked again from here on every flush (a piece that comes, a window sent): only `more`, a page that
          // comes, or a new line asks again.
          const run = this.threads.run(thread);
          if (run && this.threadSubs.has(thread)) this.pageFailed.set(thread, run.after);
          this.touchedThreads.add(thread);
        }
        const req = this.requests.get(frame.req);
        if (req !== undefined) {
          this.requests.delete(frame.req);
          this.post({ op: "reply", req, failed: frame.reason });
        }
        break;
      }
      case "health": {
        // Not saved: it is about now, and the hub sends it after each welcome.
        const changed = fresh();
        this.copy.kind("health").set(HEALTH_KEY, frame.row);
        changed.changed.set(placeOf("health", HEALTH_KEY), frame.row);
        changed.kinds.add("health");
        this.changed(changed);
        this.schedule();
        break;
      }
      case "sign_in_link":
        // It can carry a secret: to the screen as it came, not into the copy.
        this.post({ op: "sign_in_link", account: frame.account, link: frame.link, ...(frame.code ? { code: frame.code } : {}) });
        break;
      case "verification_required": {
        // Its address is a one-time sign-in: to the screen as it came, not into the copy.
        const { t: _t, ...required } = frame;
        this.post({ op: "verification_required", frame: required });
        break;
      }
      case "verification_cleared":
        this.post({ op: "verification_cleared", thread: frame.thread });
        break;
      case "oauth_capture": {
        // How a sign-in under way stands now: to the screen as it came, not into the copy.
        const { t: _t, ...said } = frame;
        this.post({ op: "oauth_capture", said });
        break;
      }
      case "sidebar_page_store_changed":
        // A member's own state for a View: to the screen as it came, not into the copy.
        this.post({
          op: "sidebar_page_store_changed",
          change: {
            page: frame.page,
            scope: frame.scope === "member" ? "member" : "page",
            key: frame.key,
            ...(frame.value !== undefined && !frame.removed ? { value: frame.value } : {}),
            entry_rev: frame.entry_rev ?? 0,
            removed: frame.removed === true,
            updated_at: frame.updated_at ?? 0,
          },
        });
        break;
      case "view_contract_changed": {
        // A View's slot to read again: to the screen as it came, not into the copy. A kind this side does not know is
        // the strictest one it does (`reset`: the lease is let go and opened again).
        const kind = frame.kind === "invalidate" || frame.kind === "unavailable" ? frame.kind : "reset";
        this.post({
          op: "view_contract_changed",
          change: { page: String(frame.page ?? ""), slot: String(frame.slot ?? ""), seq: Number(frame.seq) || 0, kind, generation: Number(frame.generation) || 0 },
        });
        break;
      }
      case "device_key_kept": {
        const { t: _t, ...kept } = frame;
        this.post({ op: "device_key_kept", kept });
        break;
      }
      case "bye":
        this.line.bye(frame.why, frame.reason);
        if (frame.why === "updating") this.hubUpdating(frame.to || updatingTo(frame.reason));
        break;
      default:
        break;
    }
    this.counts.busy += now() - t0;
    // A catch-up's rows wake nothing: what they changed is told at its parts' ends. What else they touched (a row
    // drawn ahead of a command, `rebuildOverlay`) is told at once.
    if (!heldBack || this.touched.size || this.touchedThreads.size) this.schedule();
    // While a catch-up streams nothing is saved: it is saved after its parts' ends (`checkpointSoon`) and when it ends.
    // The member's own row (their theme, their language) is saved at once: a page loaded again within `saveEvery` would
    // start from the row before it.
    if (!this.copy.catching) {
      if (ownRow) this.saveAtOnce();
      else this.saveSoon();
    }
  }

  private memberDirty = false;

  // ------------------------------------------------------------- commands

  /** A command made on this device: drawn at once, kept, and sent. */
  command(id: string, name: string, args: Json, expect?: Waiting["expect"]): void {
    if (this.signedOut !== null) {
      this.post({ op: "answer", answer: { id, ok: false, reason: this.signedOut, rejected: { why: "signed_out" } } });
      return;
    }
    // Not kept for whichever hub the person goes on with: it was meant for the one paired with.
    if (this.hubKeyChanged !== null && cmdWaitsForWelcome(name, args)) {
      this.post({ op: "answer", answer: { id, ok: false, reason: ANOTHER_HUB, rejected: { why: "hub_key_changed" } } });
      return;
    }
    const w: Pending = { n: ++this.madeN, id, name, args, made: Date.now(), sent: false, madeFor: { hub: this.hubKey, e2e: this.e2eKey }, ...(expect ? { expect } : {}) };
    this.waiting.push(w);
    this.keep(w);
    this.rebuildOverlay();
    this.sendCommand(w);
    if (onlyNow(name)) this.waitForLine(w);
    this.schedule();
    this.status();
  }

  /**
   * One that means something only now (`onlyNow`), just made: not gone, it waits a moment for a line, dialled now, and no
   * longer. Gone, its line is asked: one that is dead and not known to be would leave it unanswered for `DEAD_AFTER`.
   */
  private waitForLine(w: Pending) {
    if (!this.waiting.includes(w)) return;
    if (w.gone) return this.line.nudge("gentle");
    if (this.stopped || this.line.state === "stopped") return this.notAnswered(w.id, "offline");
    this.onlyNowWaits.set(
      w.id,
      setTimeout(() => {
        // Still behind what a relay holds, it is not to go once its press was said to have come to nothing.
        this.pacer.withdraw(`c:${w.id}`);
        this.notAnswered(w.id, "offline");
      }, ONLY_NOW_FOR),
    );
    if (this.ready && this.line.state === "offline") this.line.nudge();
  }

  /**
   * One that means something only now, not gone, whose moment is over by the day's clock: its timer may not have run yet,
   * as timers stand still while a device sleeps. Asked wherever one that waited would go.
   */
  private tooLate(w: Pending): boolean {
    return onlyNow(w.name) && !w.gone && Date.now() - w.made > ONLY_NOW_FOR;
  }

  /** A command that means something only now came to nothing here: `offline` never went, `the line dropped` lost its answer. */
  private notAnswered(id: string, reason: "offline" | "the line dropped") {
    this.answered(id, { id, ok: false, reason, rejected: { why: "offline" } });
  }

  /** The command `id` was handed to the line: its wait for one, if it had any, is over. */
  private wentOut(id: string) {
    const w = this.waiting.find((w) => w.id === id);
    if (w) w.gone = true;
    this.endWait(id);
    // A line heard from just now is not asked as it goes (`waitForLine`): it is once this has had no answer a moment.
    if (w && onlyNow(w.name)) this.onlyNowWaits.set(id, setTimeout(() => this.line.nudge("gentle"), ONLY_NOW_ASKS));
  }

  private endWait(id: string) {
    const wait = this.onlyNowWaits.get(id);
    if (wait === undefined) return;
    clearTimeout(wait);
    this.onlyNowWaits.delete(id);
  }

  /**
   * Sends a command not yet answered: through a relay in its turn; one that can never cross it is refused. Before the
   * line's welcome, one that carries a secret waits for it, and so does one made after any that has not gone.
   */
  private sendCommand(w: Pending) {
    if (!this.hubSeen) {
      const before = this.waiting.slice(0, Math.max(0, this.waiting.indexOf(w)));
      if (cmdWaitsForWelcome(w.name, w.args) || before.some((b) => b.doneAt === undefined && !b.sent)) return;
    }
    const frame = commandFrame(w);
    const up = this.up(`c:${w.id}`, frame);
    if (up === "too_large") this.refuseTooLarge(w.id, frame);
    else if (up !== "offline") w.sent = true;
    if (up === "sent") this.wentOut(w.id);
  }

  /** This line's welcome showed the paired hub: what waited for it goes, the commands in the order made, then the reads. */
  private flushDeferred() {
    for (const w of [...this.waiting]) {
      if (w.doneAt !== undefined || w.sent) continue;
      if (this.tooLate(w)) this.notAnswered(w.id, "offline");
      else this.sendCommand(w);
    }
    for (const { req, page, frame } of this.deferredReads.splice(0)) if (this.requests.has(req)) this.sendRead(req, page, frame);
  }

  /**
   * Whether a command carries a secret that is not for the hub this device goes on with: all of them while the paired
   * hub's key changed undecided, and then one made for a hub of any other key than those pinned, or by a version that
   * did not say which. With no key pinned yet nothing tells them apart: asked again as one is learned (`pin`).
   */
  private notForThisHub(w: Waiting): boolean {
    if (!cmdWaitsForWelcome(w.name, w.args)) return false;
    const { hub, e2e } = w.madeFor ?? NO_KEYS;
    return this.hubKeyChanged !== null || (this.hubKey !== null && hub !== this.hubKey) || (this.e2eKey !== null && e2e !== this.e2eKey);
  }

  /** Refuses the commands waiting that carry a secret for another hub (`notForThisHub`): never kept for the one gone on with. */
  private refuseSecrets() {
    for (const w of this.waiting.filter((w) => w.doneAt === undefined && this.notForThisHub(w))) {
      this.answered(w.id, { id: w.id, ok: false, reason: ANOTHER_HUB_SINCE, rejected: { why: "hub_key_changed" } });
    }
  }

  /**
   * Writes a waiting command on the device, if this engine writes: as it is made, and as the hub it is for is known
   * better (`pin`). One carrying a secret or a file's bytes is sent from memory only: never written to the device. It is
   * kept as it stands when written: one made before the launch's read landed is numbered again then.
   */
  private keep(w: Pending) {
    if (keptOffDevice(w.name, w.args)) return;
    const put = () => {
      if (!this.writer || this.stopped || this.outboxPending || w.doneAt !== undefined || !this.waiting.includes(w)) return undefined;
      const { n, id, name, args, made, madeFor, expect } = w;
      return this.disk.putCommand({ n, id, name, args, made, madeFor, ...(expect ? { expect } : {}) });
    };
    void this.decided.then(put).catch(() => {});
    // An outbox not read yet: it is read first (and written afresh), then this command kept, so it never takes the
    // number of one the device held (an adoption already under way may have written the outbox as it stood before).
    if (this.outboxPending) void this.tryAdopt().then(put).catch(() => {});
  }

  /**
   * Hands a `cmd` or `get` to the line. Through a relay its bytes are counted until the hub answers it (`pace.ts`):
   * `"waiting"` when it waits its turn (it goes on this line once there is room), `"too_large"` when it can never
   * cross the relay (nothing is sent). `"offline"`: no line is open, or the frame is the paired hub's alone and this
   * line's welcome has not shown it yet (what waits for it does so before it comes here: this holds whatever asks).
   */
  private up(key: string, frame: Cmd | Get): Up {
    if (!this.line.open || (!this.hubSeen && waitsForWelcome(frame))) return "offline";
    if (!this.pacer.on) {
      if (!bytesOf(frame)) return this.line.send(frame) ? "sent" : "offline";
      // A file's bytes: as they are on a line that takes them, else in base64.
      const bytes = encodeOrNull(frame, this.binaryLine);
      return bytes && this.line.sendEncoded(bytes) ? "sent" : "offline";
    }
    const bytes = encodeOrNull(frame, this.binaryLine);
    if (!bytes) return "too_large";
    const r = this.pacer.offer(key, relayCost(bytes.length, this.pacer.fragment), { frame, bytes });
    if (r === "wait") {
      this.sendReceipt();
      return "waiting";
    }
    if (r === "too_large") return r;
    if (this.line.sendEncoded(bytes)) return "sent";
    this.pacer.unsent(key);
    return "offline";
  }

  /** As `up`, for the hello's frames: one that may go now joins `out`, encoded; one that must wait waits its turn. */
  private greetUp(out: Array<ClientFrame | Uint8Array<ArrayBuffer>>, key: string, frame: Cmd | Get): Up {
    if (!this.hubSeen && waitsForWelcome(frame)) return "offline";
    if (!this.pacer.on) {
      // `line.ts` encodes it as it sends it, and skips one it cannot.
      out.push(frame);
      return "sent";
    }
    const bytes = encodeOrNull(frame);
    if (!bytes) return "too_large";
    const r = this.pacer.offer(key, relayCost(bytes.length, this.pacer.fragment), { frame, bytes });
    if (r === "go") out.push(bytes);
    return r === "go" ? "sent" : r === "wait" ? "waiting" : "too_large";
  }

  /** Through a relay, when a frame waits its turn behind bytes held, a read receipt to free them once read (`pace.ts`). */
  private sendReceipt() {
    const n = this.pacer.receipt();
    if (n !== null) this.line.send({ t: "ping", n });
  }

  /** The line is taken as on a slow link: as the person says, else as measured. */
  get slowLink(): boolean {
    return this.lowBandwidth === "auto" ? this.slowMeasured : this.lowBandwidth === "on";
  }

  /** Whether the line is taken as on a slow link: as measured (`auto`), or always, or never. Kept for the session. */
  setLowBandwidth(mode: LowBandwidth): void {
    const next = lowBandwidthOf(mode);
    if (next === this.lowBandwidth) return;
    this.lowBandwidth = next;
    this.linkChanged();
    this.status();
  }

  private measuredFast() {
    this.slowMeasured = false;
    this.slowSamples = this.fastSamples = 0;
  }

  /**
   * A round trip was measured on the line. A line through a relay is on a slow link once its smoothed round trip is
   * `SLOW_RTT`, or two samples in a row are near it (the smoothed one takes a while to climb); and no more once the
   * smoothed one was `FAST_RTT` or less for two in a row. Between the two it stays as it was.
   */
  private sawRtt(sample: number) {
    const srtt = this.line.srttMs ?? sample;
    this.multi?.sawRtt(srtt);
    const was = this.slowLink;
    if (!this.throughRelay()) this.measuredFast();
    else if (this.slowMeasured) {
      this.fastSamples = srtt <= FAST_RTT ? this.fastSamples + 1 : 0;
      if (this.fastSamples >= 2) this.measuredFast();
    } else {
      this.slowSamples = sample >= NEAR_SLOW_RTT ? this.slowSamples + 1 : 0;
      if (srtt >= SLOW_RTT || this.slowSamples >= 2) {
        this.slowMeasured = true;
        this.slowSamples = this.fastSamples = 0;
      }
    }
    if (was !== this.slowLink) this.linkChanged();
    // The welcome's own is said with it.
    if (this.welcomed && (was !== this.slowLink || this.rttSaid === null || Math.abs(srtt - this.rttSaid) >= Math.max(20, this.rttSaid / 10))) this.status();
  }

  /** The link, or what is taken of it, changed: the hub, the ways and the line's own measuring go by it. */
  private linkChanged() {
    const relay = this.throughRelay();
    this.multi?.setSlow(relay && this.slowLink);
    // A busy line sends no pings of its own: one through a relay is measured all the same while the page is shown.
    this.line.measureEvery = relay && this.visible && this.lowBandwidth === "auto" ? MEASURE_EVERY : 0;
    this.sayPace();
    if (!this.screensDeferred()) this.noneHeld();
  }

  /** Tells the hub how this line is to be paced, if it was told otherwise. */
  private sayPace() {
    if (!this.paceLine || !this.line.open) return;
    const pace = this.paceFrame();
    const said = askedIn(pace);
    if (said !== this.paceSaid && this.line.send(pace)) this.paceSaid = said;
  }

  /** How the line is to be paced: of live screens nothing is said unless they are to be held back. */
  private paceFrame(): Pace {
    if (!this.screensDeferred()) return { t: "pace", low_bandwidth: this.slowLink };
    const received = [...this.screensReceived.values()].filter((of) => this.screensAllowed.has(of.thread_id));
    return {
      t: "pace",
      low_bandwidth: true,
      defer_live_screens: true,
      ...(this.screensAllowed.size ? { live_screen_threads: [...this.screensAllowed] } : {}),
      ...(received.length ? { live_screens_received: received } : {}),
    };
  }

  /** Whether live pictures are held back: the page asked, the line is slow, and the hub said (in its last welcome) that it can. */
  private screensDeferred(): boolean {
    return this.deferScreens && this.slowLink && this.paces && this.features?.includes(CUA_FRAME_DEFERRAL) === true;
  }

  /**
   * Whether live pictures of the screens threads drive (`cua_pip`, `integration_pip`) are held back while the line is on
   * a slow link, on a hub that can: off until a page says so, which it does only if it can ask for one
   * (`allowLiveScreen`). Kept for the session.
   */
  setDeferLiveScreens(defer: boolean): void {
    if (this.deferScreens === (defer === true)) return;
    this.deferScreens = defer === true;
    this.sayPace();
    if (!this.screensDeferred()) this.noneHeld();
    this.status();
  }

  /**
   * Whether a thread's live pictures come even so: the hub sends its newest at once, then each as it is taken. Only of a
   * thread on screen, and until it is no more; at most `LIVE_SCREEN_THREADS_MOST`, the one asked for first let go for
   * another. Said again on every new line.
   */
  allowLiveScreen(thread: string, allow: boolean): void {
    if (this.screensAllowed.has(thread) === (allow === true)) return;
    if (allow !== true) this.screensAllowed.delete(thread);
    else {
      if (!isThreadId(thread) || !this.threadSubs.has(thread)) return;
      const oldest = this.screensAllowed.size >= LIVE_SCREEN_THREADS_MOST ? [...this.screensAllowed][0] : undefined;
      if (oldest !== undefined) {
        this.screensAllowed.delete(oldest);
        this.tellScreen(oldest);
      }
      this.screensAllowed.add(thread);
      // Asked for anew, it is sent though it came before: the page may draw it no more.
      this.forgetReceived(thread);
    }
    this.sayPace();
    this.tellScreen(thread);
  }

  /** The hub held a live screen's picture back: what it shows is kept in place of what was said of that screen before. */
  private screenHeld(held: LiveScreenHeld) {
    // Closed here, or no longer held back, while it was on its way.
    if (!this.threadSubs.has(held.thread_id) || !this.screensDeferred()) return;
    const others = (this.screensHeld.get(held.thread_id) ?? []).filter((other) => other.session_id !== held.session_id);
    this.screensHeld.set(held.thread_id, [...others, held].slice(-HELD_SCREENS_MOST));
    this.tellScreen(held.thread_id);
  }

  /** Nothing is held back: no line, a new one, or one whose pictures all come. */
  private noneHeld() {
    const threads = [...this.screensHeld.keys()];
    this.screensHeld.clear();
    for (const thread of threads) this.tellScreen(thread);
  }

  /** A live picture of a screen came, or (null) the screen is no more: it is not held back any more. */
  private screenReceived(thread: string, session: string | undefined, picture: { seq: number; timestamp_ms: number } | null) {
    const key = `${thread} ${session ?? ""}`;
    this.screensReceived.delete(key);
    if (picture && this.threadSubs.has(thread)) {
      this.screensReceived.set(key, { thread_id: thread, ...(session === undefined ? {} : { session_id: session }), seq: picture.seq, timestamp_ms: picture.timestamp_ms });
      const oldest = this.screensReceived.size > LIVE_SCREENS_RECEIVED_MOST ? [...this.screensReceived.keys()][0] : undefined;
      if (oldest !== undefined) this.screensReceived.delete(oldest);
    }
    const held = this.screensHeld.get(thread);
    if (!held) return;
    const rest = held.filter((other) => other.session_id !== session);
    if (rest.length === held.length) return;
    if (rest.length) this.screensHeld.set(thread, rest);
    else this.screensHeld.delete(thread);
    this.tellScreen(thread);
  }

  private forgetReceived(thread: string) {
    for (const [key, of] of this.screensReceived) if (of.thread_id === thread) this.screensReceived.delete(key);
  }

  private tellScreen(thread: string) {
    this.post({ op: "live_screen", thread, allowed: this.screensAllowed.has(thread), held: this.screensHeld.get(thread) ?? [] });
  }

  /** A thread is on screen no more: asking for its live pictures ends with it, as the hub ends it too. */
  private forgetScreens(thread: string) {
    this.forgetReceived(thread);
    const allowed = this.screensAllowed.delete(thread);
    const held = this.screensHeld.delete(thread);
    if (allowed) this.sayPace();
    if (allowed || held) this.tellScreen(thread);
  }

  /** Whether the line is on a pill.link relay now: the way it won the race by, else the way the device was paired by. */
  private throughRelay(): boolean {
    return this.lineRoute()?.kind === "relay";
  }

  /** The most data one sealed frame carries on the line now (`RelaySocket.fragment`): 0 when not sealed, or not known. */
  private lineFragment(): number {
    return (this.line.socket as unknown as { fragment?: number } | null)?.fragment ?? 0;
  }

  /** The way the line is on now: the one it won the race by, else the way the device was paired by. */
  private lineRoute(): Route | null {
    const ws = this.line.socket as unknown as { route?: Route | null } | null;
    if (ws && "route" in ws) return ws.route ?? null;
    if (this.opts.relay) return { id: "paired", kind: "relay", url: this.opts.url, relay: this.opts.relay };
    return { id: "paired", kind: kindOfFeed(this.opts.url), url: this.opts.url };
  }

  /**
   * The hub's own `http(s)` address while the line is open straight to it, where its files are read by plain HTTP
   * (`/files/stream/<ticket>`): `null` offline, through a relay, and on any way that goes end to end (`/e2e`, the local
   * network or a plain `ws://` to another machine), whose bytes are never sent in the clear (`directHttpOriginOf`).
   * One exception, on a page that is not secure (`pageSecure: false`): a plain way the hub lists at a Tailscale address
   * gives its `http://` origin, since WireGuard carries those bytes encrypted.
   */
  directHttpOrigin(): string | null {
    return this.line.state === "open" ? directHttpOriginOf(this.lineRoute(), { pageSecure: this.opts.pageSecure ?? pageIsSecure() }) : null;
  }

  /**
   * A command too large to cross the relay, or one that cannot be written out at all: refused here, and dropped from
   * the device, so it never closes a line or stops a hello.
   */
  private refuseTooLarge(id: string, frame: Cmd) {
    this.answered(id, { id, ok: false, ...cannotSend(frame, this.pacer.messageMost, this.pacer.fragment) });
  }

  private answered(id: string, answer: Answer, rev?: number) {
    // The first of this id not yet answered: a command sent again under its
    // id is answered again, once for each time it was sent.
    const at = this.waiting.findIndex((w) => w.id === id && w.doneAt === undefined);
    if (at < 0) return; // answered before, on another line
    this.endWait(id);
    const w = this.waiting[at]!;
    // At once: an outbox being read may land before what follows does, and this one is no longer among those waiting.
    if (this.outboxPending) this.answeredPending.add(w.id);
    void this.decided
      .then(() => {
        // Asked again: a takeover may have come since.
        if (this.outboxPending) this.answeredPending.add(w.id);
        else if (this.writer) return this.disk.dropCommand(w.n);
        return undefined;
      })
      .catch(() => {});
    if (answer.ok && rev !== undefined && this.copy.rev < rev) {
      // What was drawn ahead stands until the copy has the rows the
      // command changed.
      w.doneAt = rev;
    } else {
      this.waiting.splice(at, 1);
      this.rebuildOverlay();
    }
    this.post({ op: "answer", answer });
    this.releaseClosedReads(id);
    this.status();
  }

  /** Drops what was drawn ahead for commands the copy has now caught up with; whether there was any. */
  private settle(): boolean {
    const rev = this.copy.rev;
    const before = this.waiting.length;
    this.waiting = this.waiting.filter((w) => w.doneAt === undefined || w.doneAt > rev);
    if (this.waiting.length === before) return false;
    this.rebuildOverlay();
    return true;
  }

  /** Works out again what every waiting command draws, and marks what moved. */
  private rebuildOverlay() {
    const old = this.overlay;
    const next = new Map<Place, Row | null>();
    const taking = new Map<string, string | null>();
    const unheld = new Set<Place>();
    const get = (kind: string, key: string): Row | undefined => {
      const place = placeOf(kind, key);
      if (next.has(place)) return next.get(place) ?? undefined;
      return this.copy.get(kind, key);
    };
    // Every row of a kind as `get` reads it: the copy's, each drawn over by what the commands before drew.
    const copy = this.copy;
    const all = function* (kind: string): Iterable<[string, Row]> {
      for (const [key, row] of copy.kind(kind)) {
        const place = placeOf(kind, key);
        if (!next.has(place)) yield [key, row];
      }
      for (const [place, row] of next) {
        if (!row) continue;
        const [k, key] = splitPlace(place);
        if (k === kind) yield [key, row];
      }
    };
    for (const w of this.waiting) {
      if (w.doneAt !== undefined && this.copy.rev >= w.doneAt) continue;
      const predict = PREDICT[w.name];
      if (!predict) continue;
      let edits: Edit[] = [];
      try {
        edits = predict(w.args, { id: w.id, member: this.member ?? "", now: w.made, get, all });
      } catch {
        edits = [];
      }
      const gone = w.doneAt === undefined ? edits.find((e) => e.kind === "item" && e.row === null) : undefined;
      // Read before it is drawn gone. A task in no project is in no project's closed list.
      const project = gone && get("item", gone.key)?.project;
      if (typeof project === "string") taking.set(w.id, project);
      else if (w.doneAt === undefined && TAKES_TASK.has(w.name)) {
        // Its task is neither held nor drawn gone by a command before: a relaunch has the outbox before the tasks
        // (`readRest`), and a copy too large waits for the hub to send them.
        const item = (w.args as { item?: unknown } | null)?.item;
        if (typeof item === "string" && !next.has(placeOf("item", item)) && !this.copy.get("item", item)) {
          taking.set(w.id, null);
          unheld.add(placeOf("item", item));
        }
      }
      for (const e of edits) next.set(placeOf(e.kind, e.key), e.row);
    }
    this.overlay = next;
    this.taking = taking;
    this.takingUnheld = unheld;
    this.otherCountsOwed = true;
    for (const place of old.keys()) if (!next.has(place) || next.get(place) !== old.get(place)) this.touched.add(place);
    for (const place of next.keys()) if (!old.has(place)) this.touched.add(place);
  }

  /** The counts of items in no outcome are these now: kept at the next save, and told at the next flush. */
  private setOtherCounts(counts: Record<string, number> | null) {
    if (sameCounts(this.hubOtherItemCounts, counts)) return;
    this.hubOtherItemCounts = counts;
    this.otherCountsDirty = this.otherCountsOwed = true;
    this.schedule();
  }

  /** The counts are these from now on, of revision `at`, and none wait for a catch-up's end: nor does what was held against those before. */
  private standOtherCounts(counts: Record<string, number> | null, at = 0) {
    if (this.otherCountsNext) this.otherCountsOwed = true;
    this.otherCountsNext = null;
    this.otherMovesHeld.clear();
    this.otherWas.clear();
    this.otherCountsAt = at;
    this.setOtherCounts(counts);
  }

  /** A catch-up follows. The counts held are of the copy's revision, unless one before it was cut short: then as they were. */
  private beginCatchUp() {
    const { core, open, threads } = this.copy.have;
    if (core === open && open === threads) this.otherCountsAt = open;
    this.copy.beginCatchUp();
  }

  /**
   * Before a catch-up's rows are taken, while its counts wait for its end: where the counts held have each item they
   * bring or take (`otherWas`), the first time alone, as a second catch-up finds the copy moved by one cut short. An item
   * the copy does not hold is in none of them when it was made since; one made before was only not held here (a working
   * set), and is counted where its row has it. So is one last changed no later than those counts, whatever was held or
   * kept of it: counts that stood before a line was cut are past the items that line never brought.
   */
  private keepOtherWas(frame: Rows) {
    if (!this.otherCountsNext || frame.to !== undefined) return;
    const keep = (key: string, held: Row | undefined, came?: Row, rev: unknown = came?.rev) => {
      const place = placeOf("item", key);
      if (Number(rev ?? Infinity) <= this.otherCountsAt) {
        const was = otherProjectOf(came);
        this.otherWas.set(place, was);
        // Moved here before its row came, from where the device held it: from where the counts have it now.
        const moved = this.otherMovesHeld.get(place);
        if (moved && moved.was !== was) {
          this.otherMovesHeld.set(place, { ...moved, was });
          this.otherCountsOwed = true;
        }
        return;
      }
      if (this.otherWas.has(place)) return;
      const since = !held && this.otherCountsAt > 0 && Number(came?.created_rev ?? 0) > this.otherCountsAt;
      this.otherWas.set(place, since ? null : otherProjectOf(held ?? came));
    };
    const items = this.copy.kind("item");
    // Sent whole: those held may go at once (`applyRows`).
    if (frame.reset?.includes("open")) for (const [key, row] of items) keep(key, row);
    for (const change of frame.changes) {
      if (heldKind(change.row.kind) !== "item") continue;
      if (change.change === "put") {
        const key = keyOf("item", change.row.row);
        keep(key, items.get(key), change.row.row);
      } else if (change.change === "gone") keep(change.row.id, items.get(change.row.id), undefined, change.rev);
    }
  }

  /**
   * A `caught_up`: the counts it says stand in place of those held. Said on the first part, before the items of the
   * catch-up: with a command on an item waiting they stand only at its end (`otherCountsNext`), when the copy's items
   * are of the same revision and what the command draws is counted once. With none held to show till then (a copy from
   * before the counts were kept) they stand at once.
   */
  private tookOtherCounts(frame: CaughtUp) {
    if (saysCounts(frame.other_items)) {
      const said = otherCountsOf(frame.other_items);
      if (frame.part && this.hubOtherItemCounts && this.waiting.some((w) => w.name.startsWith("item."))) {
        // One cut short may have taken a moved item's row already: what was held of it stands on.
        this.otherCountsNext = said;
        // Those of now, before any row of the catch-up.
        this.otherMoves();
      } else this.standOtherCounts(said, frame.rev);
    }
    if (!frame.part && this.otherCountsNext) this.standOtherCounts(this.otherCountsNext, frame.rev);
  }

  /**
   * The items in no outcome that the waiting commands draw elsewhere than the counts held have them: the project each
   * leaves, and comes to. That is where the copy holds the item, or, while a catch-up's counts wait for its end, where
   * it was held as they began to (`otherMovesHeld`, `otherWas`): the copy may be past the counts held by then.
   */
  private otherMoves(): OtherMove[] {
    const out = this.otherCountsNext ? this.otherMovesHeld : new Map<Place, OtherMove>();
    for (const place of new Set([...out.keys(), ...this.overlay.keys()])) {
      const [kind, key] = splitPlace(place);
      if (kind !== "item") continue;
      const held = out.get(place);
      const kept = this.otherWas.get(place);
      const was = held ? held.was : kept !== undefined ? kept : otherProjectOf(this.copy.get(kind, key));
      const is = otherProjectOf(this.read(kind, key));
      if (was !== is) out.set(place, { was, is });
      else out.delete(place);
    }
    return [...out.values()];
  }

  /** The counts as the page should draw them: the hub's, with what the waiting commands move. Null when the hub says none. */
  private otherItemCounts(): Record<string, number> | null {
    if (!this.hubOtherItemCounts) return null;
    const moves = this.otherMoves();
    if (!moves.length) return this.hubOtherItemCounts;
    const counts = { ...this.hubOtherItemCounts };
    const add = (project: string, n: number) => {
      counts[project] = (Object.hasOwn(counts, project) ? counts[project]! : 0) + n;
    };
    for (const { was, is } of moves) {
      if (was) add(was, -1);
      if (is) add(is, 1);
    }
    return otherCountsOf(counts);
  }

  /** The row as the page should draw it. */
  read(kind: string, key: string): Row | undefined {
    const place = placeOf(kind, key);
    if (this.overlay.has(place)) return this.overlay.get(place) ?? undefined;
    return this.copy.get(kind, key);
  }

  /** Rows changed: told to the page at the next flush, or, `held` (a catch-up's), when `releaseHeld` says. */
  private changed(applied: Applied, held = false) {
    let overlaid = false;
    const into = held ? this.held : this.touched;
    for (const place of applied.changed.keys()) {
      into.add(place);
      if (this.overlay.has(place) || this.takingUnheld.has(place)) overlaid = true;
    }
    if (overlaid) this.rebuildOverlay();
  }

  /** The rows a catch-up changed so far are told to the page: in the next flush, or `now`. */
  private releaseHeld(now = false) {
    if (this.held.size === 0) return;
    for (const place of this.held) this.touched.add(place);
    this.held.clear();
    if (now) this.flush();
    else this.schedule();
  }

  /** Whether the page watches any core row, a list of core rows, or a snapshot of one. */
  private watchesCore(): boolean {
    for (const [kind, keys] of this.listsByKind) if (collectionOf(kind) === "core") for (const key of keys) if (!this.idleLists.has(key)) return true;
    for (const [place, subs] of this.rowSubs) if (subs.size && collectionOf(splitPlace(place)[0]) === "core") return true;
    return false;
  }

  /** Says the kept focus on the line, to a hub that speaks `notifications_v1`; kept for the next welcome otherwise. */
  private sayFocus() {
    if (!this.focus || !this.notificationsV1 || !this.line.open) return;
    this.line.send({ t: "focus", focused: this.focus.focused, ...(this.focus.surface ? { surface: this.focus.surface } : {}) });
  }

  /** Says which deliverables are on screen, or that none are: only on a line whose hub takes it. */
  private sayDeliverables() {
    if (!this.deliverablesLine || !this.line.open) return;
    const project = this.deliverables?.project;
    this.line.send({ t: "deliverables", watch: this.deliverables !== null, ...(project ? { project } : {}) });
  }

  /** Says the kept push registration on the line, as `sayFocus`, but never before its welcome: it carries the device's push token. */
  private sayPushReg() {
    if (!this.pushReg || !this.notificationsV1 || !this.hubSeen || !this.line.open) return;
    this.line.send({ t: "register_push", ...this.pushReg });
  }

  // ---------------------------------------------------------- subscriptions

  handle(message: ToWorker): void {
    switch (message.op) {
      case "sub":
        this.subscribe(message.sub, message.what);
        break;
      case "unsub":
        this.unsubscribe(message.sub);
        break;
      case "subs":
        this.subscribeMany(message.subs, message.unsubs);
        break;
      case "cmd":
        this.command(message.id, message.name, message.args, message.expect);
        break;
      case "more": {
        this.lastLoad = now();
        const sub = this.subs.get(message.sub);
        if (sub?.thread && sub.tail) {
          // The older pieces asked for are held already, and were about to follow (`firstPaint`): they go now.
          this.wholeNow(sub);
          this.touchedThreads.add(sub.thread);
          this.schedule();
        } else if (sub?.thread) {
          // Counted from what the view shows: a view held at its live tail may show more than its limit (live pieces
          // added at its foot), so a limit counted from the run's end alone would ask for nothing more.
          let shown = sub.limit ?? 200;
          const run = this.threads.run(sub.thread);
          if (run && !run.detached && sub.fromSeq !== undefined && sub.fromRun === run) {
            const front = frontAt(run.pieces, sub.fromSeq);
            if (front >= 0) shown = Math.max(shown, run.pieces.length - front);
          }
          sub.limit = shown + (message.count ?? 200);
          this.pageFailed.delete(sub.thread);
          this.fill(sub.thread, sub.limit, true);
          this.touchedThreads.add(sub.thread);
          this.schedule();
        }
        break;
      }
      case "reading":
        this.reading(message.sub, message.seq);
        break;
      case "rest":
        this.putToRest(message.sub, message.gen);
        break;
      case "wake":
        this.wake(message.sub);
        this.post({ op: "woken", sub: message.sub });
        break;
      case "jump":
        this.jumpTo(message.thread, message.seq, message.limit !== undefined ? { limit: message.limit } : {});
        break;
      case "newer":
        this.moreNewer(message.thread);
        break;
      case "latest":
        this.jumpToLatest(message.thread);
        break;
      case "detail": {
        // An id the hub cannot read is never sent: it would fail there anyway.
        if (!isThreadId(message.thread)) {
          this.post({ op: "reply", req: message.req, failed: INVALID_ID });
          break;
        }
        const req = this.nextReq++;
        this.requests.set(req, message.req);
        if (!this.line.send({ t: "detail", req, thread: message.thread, seq: message.seq })) {
          this.requests.delete(req);
          this.post({ op: "reply", req: message.req, failed: "offline" });
        }
        break;
      }
      case "files":
      case "get":
        this.ask(message.req, (req) => ({ t: "get", req, ...message.ask }) as Get);
        break;
      case "closed_items":
        this.askClosedItems(message.req, message.project);
        break;
      case "threads_page": {
        const q = message.query;
        const req = this.ask(message.req, (req) => ({
          t: "get",
          req,
          what: "threads_page",
          ...(q.project ? { project: q.project } : {}),
          ...(q.homeOnly ? { home_only: true } : {}),
          ...(q.bucket && q.bucket !== "all" ? { bucket: q.bucket } : {}),
          ...(q.after ? { after: q.after } : {}),
          ...(q.limit !== undefined ? { limit: q.limit } : {}),
          ...threadsPageFilters(q),
        }));
        break;
      }
      case "notices_page": {
        const q = message.query;
        const req = this.ask(message.req, (req) => ({
          t: "get",
          req,
          what: "notices_page",
          ...(q.project ? { project: q.project } : {}),
          ...(q.homeOnly ? { home_only: true } : {}),
          ...(q.after ? { after: q.after } : {}),
          ...(q.limit !== undefined ? { limit: q.limit } : {}),
        }));
        break;
      }
      case "items_page": {
        const q = message.query;
        // Never sent to a hub that reads no such field: it would answer the whole project's items as if they were these.
        if (q.noOutcome && this.features && !this.features.includes(ITEMS_PAGE_NO_OUTCOME)) {
          this.post({ op: "reply", req: message.req, failed: "this hub does not page the items in no outcome alone" });
          break;
        }
        this.ask(message.req, (req) => ({
          t: "get",
          req,
          what: "items_page",
          ...(q.project ? { project: q.project } : {}),
          ...(q.homeOnly ? { home_only: true } : {}),
          ...(q.outcome ? { outcome: q.outcome } : {}),
          ...(q.noOutcome ? { no_outcome: true } : {}),
          ...(q.after ? { after: q.after } : {}),
          ...(q.limit !== undefined ? { limit: q.limit } : {}),
        }));
        break;
      }
      case "fetch_items": {
        // Only ids the hub reads go: one malformed id never fails the others' read, and none at all is answered here.
        const items = message.items.filter(isItemId);
        if (items.length === 0) {
          this.post({ op: "reply", req: message.req, value: { rows: [] } });
          break;
        }
        const req = this.ask(message.req, (req) => ({ t: "get", req, what: "items", items }));
        if (req !== null) this.paged.add(req);
        break;
      }
      case "fetch_threads": {
        const threads = message.threads.filter(isThreadId);
        if (threads.length === 0) {
          this.post({ op: "reply", req: message.req, value: { rows: [] } });
          break;
        }
        const req = this.ask(message.req, (req) => ({ t: "get", req, what: "threads", threads }));
        if (req !== null) this.paged.add(req);
        break;
      }
      case "view": {
        // A project id the hub cannot read is Home to it: never sent as it is.
        const project = message.project !== null && isProjectId(message.project) ? message.project : null;
        this.project = project;
        this.line.send({ t: "view", project });
        break;
      }
      case "board":
        // No board is watched under an id the hub cannot read.
        if (message.project !== null && !isProjectId(message.project)) {
          this.board = null;
          this.line.send({ t: "board", project: null });
          break;
        }
        this.board = message.project;
        this.boardScope = message.scope;
        this.boardAfter = message.after;
        this.boardRev = message.rev ?? 0;
        this.line.send({ t: "board", project: message.project, ...this.boardSub() });
        break;
      case "deliverables":
        // As a board: none are watched under an id the hub cannot read.
        this.deliverables = message.watch && (message.project === null || isProjectId(message.project)) ? { project: message.project } : null;
        this.sayDeliverables();
        break;
      case "shown":
        if (!message.visible && this.visible) this.hiddenAt = now();
        this.visible = message.visible;
        this.multi?.setVisible(message.visible);
        this.linkChanged();
        // Before the device's copy is read the engine has not dialled, and dials by itself once it has (`start`): a
        // wake then would dial with nothing held, and a save would have nothing to save.
        if (!this.ready) break;
        // Hidden, the line is left open and read as ever: an app switch is often back within seconds, and what the hub
        // says meanwhile is saved as it comes (`saveWait`), so the copy is current whenever it is shown again.
        if (message.visible) this.line.nudge();
        else void this.saveNow();
        break;
      case "nudge":
        // The page was never put away: its ways and their pace stay as they are, only the line is asked.
        if (this.ready) this.line.nudge("gentle");
        break;
      case "low_bandwidth":
        this.setLowBandwidth(message.mode);
        break;
      case "defer_live_screens":
        this.setDeferLiveScreens(message.defer);
        break;
      case "live_screen":
        this.allowLiveScreen(message.thread, message.allow);
        break;
      case "trust_hub_key":
        this.trustHubKey();
        break;
      case "focus":
        this.focus = { focused: message.focused === true, ...(message.surface ? { surface: message.surface } : {}) };
        this.sayFocus();
        break;
      case "register_push":
        this.pushReg = { ...message.reg };
        this.sayPushReg();
        break;
      case "unregister_push":
        this.pushReg = null;
        if (this.notificationsV1 && this.line.open) this.line.send({ t: "unregister_push" });
        break;
      case "device_key_add":
        // It carries the device's own token: only to the hub this line's welcome showed, not one yet to say which it is.
        if (this.line.open && this.hubSeen && this.features?.includes(WEB_TOKEN_HARDENING)) this.line.send({ t: "device_key_add", public_key: message.public_key, token: message.token });
        else this.post({ op: "device_key_kept", kept: { error: "the hub is not reached, or keeps no device keys" } });
        break;
      case "auth":
        // The line that is open stays as it is: the next one says it this way.
        this.creds = new Credentials(message.auth);
        this.status();
        break;
      case "online":
        // Before the device's copy is read (the worker hears `online` itself, from its first moment), it is owed: an
        // engine told to stay offline dials once it is ready; any other dials then anyway.
        if (!this.ready) {
          this.onlineOwed = true;
          break;
        }
        this.line.nudge(message.back ? "back" : "online");
        break;
      case "routes":
        this.multiLine(Array.isArray(message.routes) ? message.routes : []);
        break;
      case "select_route":
        try {
          // Before the device's copy is read the choice is kept, not dialled: the engine dials it once ready (`start`).
          this.multiLine().select(message.id, this.ready);
        } catch (e) {
          this.status((e as Error).message);
        }
        break;
      case "probe_routes": {
        const req = message.req;
        void this.multiLine()
          .probe()
          .then(
            (snapshot) => req !== undefined && this.post({ op: "reply", req, value: snapshot }),
            (e: unknown) => req !== undefined && this.post({ op: "reply", req, failed: e instanceof Error ? e.message : String(e) }),
          );
        break;
      }
      case "stats":
        this.post({ op: "reply", req: message.req, value: this.stats() });
        break;
      case "digest":
        this.post({ op: "reply", req: message.req, value: this.digest() });
        break;
      case "stop":
        this.stop(message.forget === true);
        if (message.req !== undefined) this.post({ op: "reply", req: message.req, value: true });
        break;
    }
  }

  /**
   * Many subscriptions at once (a list's visible rows, a screen's first
   * rows): those let go first, then those made, answered in one message.
   */
  private subscribeMany(subs: Array<{ sub: number; what: Want }>, unsubs: number[]) {
    for (const id of unsubs) this.unsubscribe(id);
    const made: Sub[] = [];
    for (const { sub, what } of subs) {
      const s = this.subscribe(sub, what, false);
      if (s) made.push(s);
    }
    this.fillOwed();
    if (!this.ready || made.length === 0) return;
    const out: Value[] = [];
    for (const s of made) this.valueOf(s, out);
    this.send(out);
  }

  private subscribe(id: number, what: Want, answer = true): Sub | undefined {
    const was = this.subs.get(id);
    if (was?.thread !== undefined && "thread" in what && was.thread === what.thread) {
      // The same watch asking for more pieces: nothing of the thread is let go of on the way, neither its run nor what is
      // known of it, and the page is never sent less than it draws.
      was.what = what;
      was.limit = Math.max(was.limit ?? 200, what.limit ?? 200);
      was.settled = false;
      this.lastLoad = now();
      this.wholeNow(was);
      this.touchedThreads.add(was.thread);
      this.schedule();
      return undefined;
    }
    if (was) this.unsubscribe(id);
    if (!("row" in what)) this.lastLoad = now();
    const sub: Sub = { sub: id, what };
    this.subs.set(id, sub);
    if ("row" in what) {
      sub.place = placeOf(what.row.kind, what.row.key);
      let set = this.rowSubs.get(sub.place);
      if (!set) this.rowSubs.set(sub.place, (set = new Set()));
      set.add(id);
      // Watched whole: a thread id the hub can read, asked for whole once (with the others watched whole beside it).
      if (what.whole && what.row.kind === "thread" && isThreadId(what.row.key)) {
        let whole = this.wholeSubs.get(what.row.key);
        if (!whole) this.wholeSubs.set(what.row.key, (whole = new Set()));
        if (whole.size === 0) this.wholeOwed.add(what.row.key);
        whole.add(id);
        if (answer) this.fillOwed();
      }
    } else if ("list" in what || "picks" in what) {
      const spec = "list" in what ? what.list : what.picks;
      const key = specKey(spec);
      sub.list = key;
      let held = this.lists.get(key);
      if (!held) {
        held = { list: new List(spec, this.rowsOf(spec.kind)), subs: new Set(), picks: new Set() };
        this.lists.set(key, held);
        let byKind = this.listsByKind.get(spec.kind);
        if (!byKind) this.listsByKind.set(spec.kind, (byKind = new Set()));
        byKind.add(key);
      } else this.idleLists.take(key);
      if ("picks" in what) {
        sub.picks = { fields: [...what.fields], last: null };
        held.picks.add(id);
      } else held.subs.add(id);
    } else {
      sub.thread = what.thread;
      sub.limit = what.limit ?? 200;
      let set = this.threadSubs.get(what.thread);
      if (!set) this.threadSubs.set(what.thread, (set = new Set()));
      const first = set.size === 0;
      set.add(id);
      // A thread id the hub cannot read is never opened, filled or asked for: its window says so (`window`).
      if (first && isThreadId(what.thread)) {
        // One the hub still has open (`closing`) is taken up as it stands: every piece since is held already.
        if (!this.closing.take(what.thread)) {
          this.threads.show(what.thread, true);
          this.failedOpen.delete(what.thread);
          this.line.send({ t: "open", thread: what.thread, have: this.lastOf(what.thread) });
        }
        this.fillWhole(what.thread);
        // Not in the working set: its row is asked for by id (a deep link, a push, a search opens one).
        if (this.caughtUp && !this.copy.catching) {
          this.hydrate(what.thread);
          this.hydrateJobs(what.thread);
        }
        // Its run on the device, read now: the window is drawn once it is in (`readRuns` touches the thread).
        void this.readRuns([what.thread]);
      } else this.unpark(what.thread);
    }
    // A thread whose run is still being read from the device is drawn when it is in (`undrawn`), not empty first.
    if (answer && this.ready) this.refresh(sub);
    return sub;
  }

  /** Asks for a thread's row whole when the copy holds it cut. */
  /**
   * Thread rows held cut are filled in while the device is idle: a small
   * batch at a time, never while a catch-up, a list, a thread or older
   * pieces are loading, until every row is whole.
   */
  private fillSoon() {
    if (this.fillTimer || this.stopped || this.opts.whole) return;
    // Through a relay nothing is filled in the background: every row there crosses the relay, and a hub's thousands
    // of rows would be dozens of large reads. A row comes whole when it is shown (`fillWhole`).
    if (this.throughRelay()) return;
    // A thread no longer held cut (filled, or gone from the copy) need not be remembered as missing.
    for (const t of this.missing) if (!this.copy.slim.has(t)) this.missing.delete(t);
    if ([...this.copy.slim].every((t) => this.missing.has(t))) return;
    const every = this.opts.fillEvery ?? 2_000;
    this.fillTimer = setTimeout(() => {
      this.fillTimer = null;
      this.fillIdle(every);
    }, every);
  }

  private fillIdle(every: number) {
    if (this.stopped || this.signedOut !== null) return;
    const busy =
      this.line.state !== "open" ||
      !this.caughtUp ||
      this.copy.catching ||
      this.filling.size > 0 ||
      this.paging.size > 0 ||
      this.jumps.size > 0 ||
      this.requests.size > 0 ||
      now() - this.lastLoad < every;
    if (this.throughRelay()) return;
    if (!busy) {
      // A hub holding a working set takes threads by id 200 at a time at most.
      const batch = this.idleBatch(this.workingSetActive ? Math.min(this.opts.fillBatch ?? 200, FILL_MOST) : (this.opts.fillBatch ?? 200));
      // Nothing left worth filling: the timer stops (a later catch-up starts it again).
      if (!batch.length) return;
      const req = this.nextReq++;
      if (this.isUp(this.up(`r:${req}`, { t: "get", req, what: "threads", threads: batch }))) {
        this.filling.set(req, batch);
        for (const t of batch) this.asked.add(t);
        this.counts.fills++;
      }
    }
    this.fillSoon();
  }

  /**
   * The next thread rows to fill in while idle: those of the place on screen (Home, or the project) first, then the
   * rest; never one `fillsWhenIdle` passes over.
   */
  private idleBatch(most: number): string[] {
    const rows = this.copy.kind("thread");
    const here: string[] = [];
    const later: string[] = [];
    for (const t of this.copy.slim) {
      if (here.length >= most) break;
      if (this.asked.has(t) || this.missing.has(t) || !isThreadId(t)) continue;
      const row = rows.get(t);
      if (!fillsWhenIdle(row)) continue;
      if (((row!.project as string | null | undefined) ?? null) === this.project) here.push(t);
      else if (later.length < most) later.push(t);
    }
    return [...here, ...later].slice(0, most);
  }

  /**
   * Asks for these thread rows whole where they are held cut and not asked for yet: `FILL_MOST` to a `get`. Only for
   * threads on screen and rows watched whole (`Want.whole`): a row watched plainly (a list's, a search's) draws from
   * its cut row, which holds what a list draws.
   */
  private fillMany(threads: Iterable<string>) {
    const want = [...threads].filter((t) => isThreadId(t) && this.copy.slim.has(t) && !this.asked.has(t));
    for (let at = 0; at < want.length; at += FILL_MOST) {
      const part = want.slice(at, at + FILL_MOST);
      const req = this.nextReq++;
      if (!this.isUp(this.up(`r:${req}`, { t: "get", req, what: "threads", threads: part }))) return;
      this.filling.set(req, part);
      for (const t of part) this.asked.add(t);
    }
  }

  private fillWhole(thread: string) {
    this.fillMany([thread]);
  }

  /**
   * Thread rows newly watched whole, asked for together. One the copy does not hold cut yet (the catch-up has not
   * brought it) is asked for when the catch-up ends, and on every new line, as a thread on screen is.
   */
  private fillOwed() {
    if (this.wholeOwed.size === 0) return;
    const owed = [...this.wholeOwed];
    this.wholeOwed.clear();
    this.fillMany(owed);
  }

  /** Whether what was handed to the line goes on it: now, or in its turn. */
  private isUp(up: Up): boolean {
    return up === "sent" || up === "waiting";
  }

  /**
   * A read the page asked for (`page` is its own number for it): sent, or waiting for the line's welcome (its number on
   * the line), or answered at once offline or too large (null).
   */
  private ask(page: number, frame: (req: number) => Get): number | null {
    const req = this.nextReq++;
    const f = frame(req);
    // A typed id the hub cannot read fails the read here: sent, it would only fail there.
    const bad = badIdOf(f);
    if (bad !== null) {
      this.post({ op: "reply", req: page, failed: `${INVALID_ID}: ${bad}` });
      return null;
    }
    // Only to the hub this line's welcome showed, as `device_key_add`.
    if (!this.hubSeen && givesSignIn(f)) {
      this.post({ op: "reply", req: page, failed: "offline" });
      return null;
    }
    this.requests.set(req, page);
    if (!this.hubSeen && this.line.open && readWaitsForWelcome(f)) {
      this.deferredReads.push({ req, page, frame: f });
      return req;
    }
    return this.sendRead(req, page, f) ? req : null;
  }

  /** Sends a read in `requests`; one that does not go is answered at once, offline or too large. */
  private sendRead(req: number, page: number, f: Get): boolean {
    const up = this.up(`r:${req}`, f);
    if (this.isUp(up)) return true;
    this.requests.delete(req);
    this.post({ op: "reply", req: page, failed: up === "too_large" ? cannotSend(f, this.pacer.messageMost, this.pacer.fragment).reason : "offline" });
    return false;
  }

  /**
   * Reads a project's closed tasks, once every task of it drawn gone here is answered for (another project's hold
   * nothing up; one whose project is not known yet may be of any, and holds them all). A task closed here leaves the
   * copy before the hub has the close, and that is when its screen asks for this list; the hub reads beside a line's
   * commands, not after them, so asked at once the list could come back without the task, in neither place from then on.
   */
  private askClosedItems(page: number, project: string): void {
    const takes = (id: string) => this.taking.get(id) === project || this.taking.get(id) === null;
    const after = new Set(this.waiting.filter((w) => w.doneAt === undefined && takes(w.id)).map((w) => w.id));
    if (this.line.open && after.size) this.closedReads.push({ page, project, after });
    else this.sendClosedItems(page, project);
  }

  private sendClosedItems(page: number, project: string): void {
    this.ask(page, (req) => ({ t: "get", req, what: "closed_items", project, since: 0 }));
  }

  /**
   * The command `id` is answered (taken or refused): the reads that waited on it alone are asked again. They go now,
   * or wait on what is drawn gone by then: a task closed and then dropped here is taken by the drop once the close is
   * refused, and as it never came back to the screen, nothing asks for the list again.
   */
  private releaseClosedReads(id: string): void {
    const ready = this.closedReads.filter((r) => r.after.delete(id) && !r.after.size);
    if (!ready.length) return;
    this.closedReads = this.closedReads.filter((r) => r.after.size);
    for (const r of ready) this.askClosedItems(r.page, r.project);
  }

  /**
   * Rows read on demand at the hub's revision `rev` taken into the copy (`Copy.ingest`): never over a newer row, never
   * moving `have`, and only by a copy caught up to at most `rev` (a page read before a batch the copy took may hold a
   * row that batch took away), never one made after the copy's revision (the batch that made it brings it, whole). None
   * while a catch-up is applied. Told to the page at the next flush, and kept on the device at the next save; while the
   * device's own copy is still being read, the device's rows of the same places are not read over them (`sinceStart`).
   */
  private ingestPaged(rows: AnyRow[], slim: boolean, rev: number): boolean {
    if (!this.caughtUp || this.copy.catching) return false;
    // Read before a batch the copy took: none of it is taken.
    if (rows.some(({ kind }) => {
      const c = collectionOf(heldKind(kind));
      return c !== undefined && rev < this.copy.have[c];
    })) return false;
    if (!rows.length) return true;
    const applied = this.copy.ingest(rows, slim, rev);
    if (applied.changed.size === 0) return true;
    const since = this.sinceStart;
    if (since) for (const place of applied.changed.keys()) if (!FIRST.includes(splitPlace(place)[0])) since.places.add(place);
    this.changed(applied);
    this.schedule();
    this.saveSoon();
    return true;
  }

  /** A thread watched that a working set does not hold is asked for by id, once at a time; its row is taken into the copy. */
  private hydrate(thread: string) {
    if (!this.workingSetActive || !isThreadId(thread) || this.hydrateAsked.has(thread) || this.copy.get("thread", thread) !== undefined) return;
    const req = this.nextReq++;
    if (!this.isUp(this.up(`r:${req}`, { t: "get", req, what: "threads", threads: [thread] }))) return;
    this.hydrating.set(req, thread);
    this.hydrateAsked.add(thread);
  }

  /**
   * A thread watched has its jobs asked for: a working set holds only those under way of a thread it does not hold, and
   * only the newest of other threads' that wake one it does; a catch-up leaves out those that came and went there. Once
   * between catch-ups: from then on every batch brings what changes. Never of a hub that did not say `working_set_jobs`
   * on this line (`jobsLine`), which knows no such read: one opened before the welcome is asked for as the catch-up
   * after it ends.
   */
  private hydrateJobs(thread: string) {
    if (!this.jobsLine || !isThreadId(thread) || this.jobsAsked.has(thread)) return;
    const req = this.nextReq++;
    if (!this.isUp(this.up(`r:${req}`, { t: "get", req, what: "thread_jobs", thread }))) return;
    this.jobsHydrating.set(req, thread);
    this.jobsAsked.add(thread);
  }

  /** A working set's thread index was sent whole: what it may grow from (`threadsKeptMost`). */
  private seedThreads() {
    if (!this.partial || !this.threadsWhole) return;
    this.wsSeedThreads = this.copy.kind("thread").size;
    this.threadsWhole = false;
  }

  /** What was asked of threads' jobs no longer holds: a new line or catch-up, or the copy let go. */
  private forgetJobsAsked() {
    this.jobsAsked.clear();
    this.jobsHydrating.clear();
  }

  /**
   * The copy is let go: every row and revision, on the device at the next save too. `partial`: what comes next is a
   * working set (a copy of every row compacted to one), or every row (a working set the hub no longer holds).
   */
  private letGo(partial: boolean) {
    this.partial = partial;
    this.counts.modeReset++;
    if (this.sinceStart) this.sinceStart.cleared = true;
    this.copy.clear();
    this.savedCore = false;
    this.emptied();
    this.held.clear();
    this.forgetJobsAsked();
    // What the copy let go of started from bounds nothing of the one that comes.
    this.wsSeedThreads = this.wsSeedJobs = null;
    this.unread.clear();
    this.bloated = false;
    this.standOtherCounts(null);
    this.saveWhole = true;
    this.idleLists.flush();
    for (const held of this.lists.values()) held.list = new List(held.list.spec, this.rowsOf(held.list.spec.kind));
    this.rebuildOverlay();
    this.refreshAll();
    for (const thread of this.threadSubs.keys()) this.touchedThreads.add(thread);
    this.schedule();
  }

  /**
   * The copy, or a collection of it, was just emptied and is sent again: not caught up until that ends. Said before any
   * list is sent emptied, so the page never reads an empty list as the hub's own word. Before a first catch-up ended, or
   * while one emptied is still being sent, only `core` may have been said: that it no longer holds is said at once too.
   */
  private emptied() {
    this.quietCatchUp = this.movedWarm = false;
    if (this.resent || !this.everCaughtUp) {
      if (this.said.core && !this.coreWhole()) this.status();
      return;
    }
    this.resent = true;
    this.caughtUp = false;
    this.status();
  }

  private unsubscribe(id: number) {
    const sub = this.subs.get(id);
    if (!sub) return;
    this.subs.delete(id);
    if (sub.place) {
      const set = this.rowSubs.get(sub.place);
      set?.delete(id);
      if (set?.size === 0) this.rowSubs.delete(sub.place);
      const what = sub.what as Extract<Want, { row: unknown }>;
      const whole = what.whole ? this.wholeSubs.get(what.row.key) : undefined;
      if (whole) {
        whole.delete(id);
        if (whole.size === 0) {
          this.wholeSubs.delete(what.row.key);
          this.wholeOwed.delete(what.row.key);
        }
      }
    } else if (sub.list) {
      const held = this.lists.get(sub.list);
      held?.subs.delete(id);
      held?.picks.delete(id);
      if (held && held.subs.size === 0 && held.picks.size === 0) this.idleLists.hold(sub.list);
    } else if (sub.thread) {
      this.wholeNow(sub);
      this.sentNow(sub);
      const set = this.threadSubs.get(sub.thread);
      set?.delete(id);
      if (set?.size === 0) {
        this.threadSubs.delete(sub.thread);
        const refused = this.failedOpen.has(sub.thread);
        // Everything kept of a thread on screen goes with its last view: a thread opened and closed once never leaves
        // an entry behind (a reopen asks afresh, as a new line does).
        this.heard.delete(sub.thread);
        this.failedOpen.delete(sub.thread);
        this.pageFailed.delete(sub.thread);
        this.forgetJumps(sub.thread);
        // With no line, or refused, the hub does not have it open: nothing is spared by waiting. Nor is one
        // waited for whose live pictures are asked for or held back (`screensKnown`).
        if (this.parked.delete(sub.thread)) this.threads.show(sub.thread, false);
        else if (this.line.open && !refused && isThreadId(sub.thread) && !this.screensKnown(sub.thread)) {
          // Off the screen it is at its live tail again, as `threads.show` leaves it.
          this.threads.jumpToLatest(sub.thread);
          this.closing.hold(sub.thread);
        } else this.closeNow(sub.thread);
        this.forgetScreens(sub.thread);
      } else if (this.screensKnown(sub.thread)) this.unseen(sub.thread);
    }
  }

  /** A thread no view shows is off the screen, here and on the hub. */
  private closeNow(thread: string) {
    this.threads.show(thread, false);
    if (isThreadId(thread)) this.closeOnHub(thread);
  }

  /** The hub is told that a thread is closed, and the page that nothing more is said of it. */
  private closeOnHub(thread: string) {
    this.line.send({ t: "close", thread });
    this.post({ op: "thread_closed", thread });
  }

  /** The line threads were still open on (`closing`) is gone or about to be: they are off the screen, the hub told nothing. */
  private forgetClosing() {
    for (const thread of this.closing.clear()) {
      this.threads.show(thread, false);
      this.post({ op: "thread_closed", thread });
    }
  }

  /**
   * A live picture of a screen (or where one is watched) came for `thread`: whether nobody here sees it, the thread only
   * kept. The hub takes a thread open here as watched, and has its screen captured and sent for as long: it is closed
   * there at once, its window still kept. One this client does not know is left to the page, as any frame of it is.
   */
  private unseen(thread: string | undefined): boolean {
    if (!thread) return false;
    if (this.closing.take(thread)) {
      this.closeNow(thread);
      return true;
    }
    const subs = [...(this.threadSubs.get(thread) ?? [])];
    if (subs.length === 0 || !subs.every((id) => this.subs.get(id)?.resting)) return false;
    if (!this.parked.has(thread)) {
      this.parked.add(thread);
      const run = this.threads.run(thread);
      if (run) run.live = false;
      this.closeOnHub(thread);
      this.forgetScreens(thread);
    }
    return true;
  }

  /**
   * Whether a thread's live pictures are asked for, or held back by the hub. It says a held screen's words only as they
   * change, so for one nobody sees any more no frame may come to tell (`unseen`): it is closed there without waiting.
   */
  private screensKnown(thread: string): boolean {
    return this.screensAllowed.has(thread) || this.screensHeld.has(thread);
  }

  /**
   * A thread shown again that the hub does not have open, closed there (`unseen`) or refused (`failedOpen`), is opened
   * there from the last piece held, as one opened afresh is. Whether it was.
   */
  private unpark(thread: string): boolean {
    const refused = this.failedOpen.delete(thread);
    if (!this.parked.delete(thread) && !refused) return false;
    this.line.send({ t: "open", thread, have: this.lastOf(thread) });
    return true;
  }

  /** A list nothing watches is let go of. */
  private dropList(key: string) {
    const held = this.lists.get(key);
    if (!held || held.subs.size > 0 || held.picks.size > 0) return;
    this.lists.delete(key);
    this.listsByKind.get(held.list.spec.kind)?.delete(key);
  }

  /**
   * Reads the runs of the threads last touched from the device ahead of being opened (`PRELOAD`), so one switched to
   * after a reload is drawn from memory: a few at a time, once caught up, and never while anything else is read or was
   * just put on screen. So many in all for a session, not for each catch-up; none past the runs memory holds.
   */
  private preloadSoon(wait = (this.opts.preload ?? PRELOAD).wait) {
    if (this.preloadTimer || this.stopped || this.preloadLeft <= 0 || !this.disk.loadRuns) return;
    this.preloadTimer = setTimeout(() => {
      this.preloadTimer = null;
      this.preloadNext();
    }, wait);
  }

  private preloadNext() {
    // Not caught up: the catch-up's end begins it again. A device that fails its reads is left alone.
    if (this.stopped || this.signedOut !== null || !this.caughtUp || this.copy.catching || this.runsFailed) return;
    if (!this.whole || this.runReads.size > 0 || now() - this.lastLoad < PRELOAD_QUIET) {
      this.preloadSoon(PRELOAD_QUIET);
      return;
    }
    const most = Math.min((this.opts.preload ?? PRELOAD).batch, this.preloadLeft, this.threads.bounds.runs - this.threads.runs.size);
    const next: string[] = [];
    for (const thread of Object.keys(this.savedTails)) {
      if (next.length >= most) break;
      if (isThreadId(thread) && !this.threads.run(thread)) next.push(thread);
    }
    if (next.length === 0) {
      this.preloadLeft = 0;
      return;
    }
    this.preloadLeft -= next.length;
    void this.readRuns(next).then(() => this.preloadSoon());
  }

  /** Every row of a kind as the page should draw it. */
  private *rowsOf(kind: string): Iterable<[string, Row]> {
    for (const [key, row] of this.copy.kind(kind)) {
      const place = placeOf(kind, key);
      if (this.overlay.has(place)) continue;
      yield [key, row];
    }
    for (const [place, row] of this.overlay) {
      const [k, key] = splitPlace(place);
      if (k === kind && row) yield [key, row];
    }
  }

  private pending(place: Place): boolean {
    return this.overlay.has(place);
  }

  /**
   * A row as a subscription to it is sent it: `pending` when drawn ahead of a command's answer; `cut` to one that asks
   * for a thread row whole (`Want.whole`) while the copy still holds it cut, so the page can tell a row on its way
   * whole from one that is whole (a whole row may leave any field it holds unset).
   */
  private rowValue(id: number, place: Place, kind: string, key: string, row: Row | null): Value {
    const v: Value = { sub: id, value: row };
    if (this.pending(place)) v.pending = true;
    if (row && kind === "thread" && this.copy.slim.has(key)) {
      const what = this.subs.get(id)?.what;
      if (what && "row" in what && what.whole) v.cut = true;
    }
    return v;
  }

  private refresh(sub: Sub) {
    const out: Value[] = [];
    this.valueOf(sub, out);
    this.send(out);
  }

  /** Every subscription answered afresh, in one message. */
  private refreshAll() {
    const out: Value[] = [];
    for (const sub of this.subs.values()) this.valueOf(sub, out);
    this.send(out);
  }

  /** A list snapshot as it stands, remembered as what was last sent. */
  private picksOf(sub: Sub, list: List): Picks {
    const fields = sub.picks!.fields;
    const picked: Record<string, Row> = {};
    const last = new Map<string, string>();
    for (const key of list.keys) {
      const row = list.row(key);
      const p = row ? pick(row, fields) : {};
      ownPick(picked, key, p);
      last.set(key, JSON.stringify(p));
    }
    sub.picks!.last = last;
    return { keys: list.keys, picked };
  }

  /**
   * What changed in a list snapshot since the last one sent, from the rows
   * that changed: only those are picked and compared. Nothing when neither the
   * order nor any member's picked fields moved.
   */
  private picksDelta(sub: Sub, list: List, changes: Iterable<[string, Row | undefined]>, moved: boolean): PicksDelta | null {
    const { fields, last } = sub.picks!;
    const seen = last!;
    const picked: Record<string, Row> = {};
    const gone: string[] = [];
    let any = false;
    for (const [key] of changes) {
      if (!list.has(key)) {
        if (seen.delete(key)) gone.push(key);
        continue;
      }
      const row = list.row(key);
      const p = row ? pick(row, fields) : {};
      const json = JSON.stringify(p);
      if (json === seen.get(key)) continue;
      seen.set(key, json);
      ownPick(picked, key, p);
      any = true;
    }
    if (!moved && !any && gone.length === 0) return null;
    return { since: true, ...(moved ? { keys: list.keys } : {}), picked, ...(gone.length ? { gone } : {}) };
  }

  private valueOf(sub: Sub, out: Value[]) {
    if (sub.place) {
      const [kind, key] = splitPlace(sub.place);
      out.push(this.rowValue(sub.sub, sub.place, kind, key, this.read(kind, key) ?? null));
    } else if (sub.list) {
      const held = this.lists.get(sub.list);
      if (held) out.push({ sub: sub.sub, value: sub.picks ? this.picksOf(sub, held.list) : held.list.keys });
    } else if (sub.thread) {
      this.threadValue(sub, sub.thread, out);
    }
  }

  /** A thread's window; none yet while it waits for its run on the device, or once that is slow, one that says it loads. */
  private threadValue(sub: Sub, thread: string, out: Value[]) {
    if (!this.heldBack(thread)) {
      // Drawn: never held back again by the read still out.
      this.undrawn.delete(thread);
      sub.drawn = true;
    } else if (this.undrawn.get(thread) !== "slow" && !this.ahead(thread)) return;
    this.sentNow(sub);
    const value = this.firstPaint(sub, thread, this.window(thread, sub.limit ?? 200, sub));
    if (value.failed !== undefined || (value.live && !value.loading && !value.hydrating)) sub.settled = true;
    out.push({ sub: sub.sub, value, ...(sub.gen !== undefined ? { gen: sub.gen } : {}) });
  }

  /** The window of a thread at rest goes, or is wanted no more: none is owed. */
  private sentNow(sub: Sub) {
    if (sub.restTimer) clearTimeout(sub.restTimer);
    sub.restTimer = undefined;
  }

  /** A thread at rest moved: its window goes at the end of `REST_EVERY`, with all that moved by then. */
  private restLater(sub: Sub, thread: string) {
    sub.restTimer ??= setTimeout(() => {
      sub.restTimer = undefined;
      const out: Value[] = [];
      this.threadValue(sub, thread, out);
      this.send(out);
    }, this.opts.restEvery ?? REST_EVERY);
  }

  /**
   * A watch's first window of a long thread, cut to its newest turns (`FIRST_PAINT`): a fraction of the pieces to copy to
   * the page and read there before anything is on screen. The whole window follows (`HYDRATE_AFTER`). Until then it says
   * so (`hydrating`), with more to come; pieces that come meanwhile are added at its foot. Only a plain view of the live
   * tail is cut (a piece jumped to, or a reader up in it, is sent whole, and at once), never in the middle of a turn, and
   * only where it spares half the window or more.
   */
  private firstPaint(sub: Sub, thread: string, w: Window): Window {
    const wait = this.opts.hydrateAfter ?? HYDRATE_AFTER;
    const plain =
      wait > 0 &&
      w.pieces.length > FIRST_PAINT_OVER &&
      (sub.limit ?? 200) >= FIRST_PAINT_LIMIT &&
      !w.detached &&
      !w.failed &&
      w.jumping === undefined &&
      w.jumped === undefined &&
      w.jumpFailed === undefined &&
      !this.jumpAnchor.has(thread) &&
      (sub.readSeq ?? null) === null;
    const at = plain && !sub.painted ? turnCut(w.pieces, w.pieces.length - FIRST_PAINT) : 0;
    if (at > 0 && at * 2 >= w.pieces.length) {
      const timer = setTimeout(() => {
        sub.tail = undefined;
        const out: Value[] = [];
        this.threadValue(sub, thread, out);
        this.send(out);
      }, wait);
      sub.tail = { from: firstOf(w.pieces[at]!), timer };
    } else if (!plain) this.wholeNow(sub);
    if (w.pieces.length > 0) sub.painted = true;
    const cut = sub.tail ? frontAt(w.pieces, sub.tail.from) : 0;
    if (cut <= 0) {
      this.wholeNow(sub);
      return w;
    }
    return { ...w, after: w.pieces[cut - 1]!.seq, pieces: w.pieces.slice(cut), more: true, hydrating: true };
  }

  /** A watch's next window goes whole: nothing is left to follow a first one that was cut. */
  private wholeNow(sub: Sub) {
    if (sub.tail) clearTimeout(sub.tail.timer);
    sub.tail = undefined;
  }

  /** `wholeNow`, for every watch of a thread. */
  private wholeNowOf(thread: string) {
    for (const id of this.threadSubs.get(thread) ?? []) {
      const sub = this.subs.get(id);
      if (sub) this.wholeNow(sub);
    }
  }

  private window(thread: string, limit: number, sub?: Sub): Window {
    // One that waits for its run on the device has nothing to show of it yet (`undrawn`), or only what the hub sent since
    // (`ahead`): it loads until that run is in.
    const reading = this.undrawn.has(thread);
    const waits = reading && !this.ahead(thread);
    const run = waits ? undefined : this.threads.run(thread);
    if (sub && (!run || run.detached || run.pieces.length === 0 || sub.fromRun !== run)) {
      sub.fromSeq = undefined;
      sub.fromRun = undefined;
    }
    const failed = (waits ? undefined : this.failedOpen.get(thread)) ?? (isThreadId(thread) ? undefined : INVALID_ID);
    const gen = this.jumpGen.get(thread);
    const pending = this.pendingJump.get(thread);
    if (!run) {
      return {
        thread, after: 0, last: 0, pieces: [], more: false, live: false, loading: (this.line.open || this.runReads.has(thread)) && !failed,
        ...(failed ? { failed } : {}),
        ...(pending && pending.gen === gen ? { jumping: pending.seq } : {}),
      };
    }
    // A window jumped to is shown whole (it is bounded as a run on screen is): the piece jumped to stays in it. At the
    // live tail the view starts no later than the piece it is anchored at (a jump, or a window read on into the tail).
    let start = run.detached ? 0 : Math.max(0, run.pieces.length - limit);
    const anchor = this.jumpAnchor.get(thread);
    if (!run.detached && anchor !== undefined && anchor <= run.after) {
      // Live pieces trimmed the run past it: the view is the watch's last pieces again.
      this.jumpAnchor.delete(thread);
      this.jumped.delete(thread);
      this.anchorRead.delete(thread);
      this.anchorReleasePending.delete(thread);
    } else if (!run.detached && anchor !== undefined && start > 0) {
      let at = run.pieces.findIndex((p) => firstOf(p) <= anchor && anchor <= p.seq);
      if (at < 0) at = run.pieces.findIndex((p) => p.seq >= anchor);
      if (at >= 0) start = Math.min(start, at);
    }
    // At the live tail, a watch's view starts no later than it did: a live piece adds to its foot rather than take its
    // first piece away (the turn read would go from under the reader, and the page would shrink above a view held at its
    // end with every piece). Held so up to `LIVE_HOLD` pieces past its limit; past that it is cut back in one step, to
    // half as many past it, so each cut buys that many pieces with none taken: what is posted stays bounded however long
    // the thread runs. Trimmed past its first piece (the run's bound on screen), it starts again from the run's front.
    // Kept from the first view drawn live: what the device held, read in before the thread's catch-up came, is no view
    // the reader has been reading (its catch-up shows the last pieces).
    if (sub && !run.detached && run.pieces.length > 0 && (sub.fromSeq !== undefined || run.live)) {
      const len = run.pieces.length;
      const extra = Math.min(limit, LIVE_HOLD);
      const cap = limit + extra;
      // Where the reader is, scrolled up (`reading`): no cut lets go of a piece from there on. At or before the run's
      // front (its first piece, or one the run was trimmed past already), the whole run is kept.
      const read = sub.readSeq ?? null;
      const guardAt = read === null ? len : read <= run.after || read <= firstOf(run.pieces[0]!) ? 0 : frontAt(run.pieces, read);
      const guard = guardAt < 0 ? len : guardAt;
      // Cut back (trimmed past, or over the cap): the view's first piece is where it starts again, later or not.
      let cut = false;
      if (sub.fromSeq !== undefined && sub.fromSeq <= run.after) {
        start = len > cap ? Math.min(start, Math.max(0, len - limit), guard) : 0;
        cut = true;
      } else if (sub.fromSeq !== undefined) {
        const at = frontAt(run.pieces, sub.fromSeq);
        if (at >= 0) start = Math.min(start, at);
      }
      // A view a jump put on screen (or read on to the tail) is shown whole: never cut under the piece jumped to. Nor
      // under the reader: held past the cap while scrolled up, it is cut back once the reader is at the end again.
      if (len - start > cap && !this.jumpAnchor.has(thread)) {
        const to = Math.min(Math.max(0, len - (limit + Math.floor(extra / 2))), guard);
        if (to > start) {
          start = to;
          cut = true;
        }
      }
      // From the run's front, where it starts (a call there may since be its result, a later number in its place).
      const first = start === 0 ? Math.min(run.after + 1, firstOf(run.pieces[0]!)) : firstOf(run.pieces[start]!);
      // Otherwise it only ever moves back: a call at its front replaced by its result in place (a later number at the
      // same place) leaves it where it was, so a trim past that piece is still seen as one.
      sub.fromSeq = cut || sub.fromSeq === undefined ? first : Math.min(sub.fromSeq, first);
      sub.fromRun = run;
    }
    let jumping: number | undefined = pending && pending.gen === gen ? pending.seq : undefined;
    let newer = false;
    for (const jump of this.jumps.values()) {
      if (jump.thread !== thread || jump.gen !== gen) continue;
      if (jump.kind === "more") newer = true;
      else jumping = jump.seq;
    }
    const jumped = this.jumped.get(thread);
    const jumpFailed = this.jumpFailed.get(thread);
    return {
      thread,
      after: start === 0 ? run.after : (run.pieces[start - 1]?.seq ?? run.after),
      last: run.last,
      pieces: run.pieces.slice(start),
      more: start > 0 || (run.detached ? !!run.hasOlder : run.after > 0),
      live: run.live,
      loading: reading || this.pagingThread.has(thread),
      ...(this.heard.has(thread) ? { heard: this.heard.get(thread)! } : {}),
      ...(failed ? { failed } : {}),
      ...(run.detached ? { detached: true, newer: !!run.hasNewer || run.last < liveLast(run) } : {}),
      ...(newer ? { loadingNewer: true } : {}),
      ...(jumping !== undefined ? { jumping } : {}),
      ...(jumped !== undefined ? { jumped } : {}),
      ...(jumpFailed !== undefined ? { jumpFailed } : {}),
    };
  }

  // ------------------------------------------------------------------ jumps

  /**
   * Puts piece `seq` of a thread on screen (a search hit, a link far back). Held already: nothing is asked for. Within
   * `JUMP_NEAR` stored pieces of what is held: pages are read on to it, contiguously. Farther: one page `around` it
   * (`limit` stored pieces, `JUMP_WINDOW` when left out) becomes a window away from the live tail, which keeps coming,
   * put aside, until `moreNewer` reads on into it or `jumpToLatest`. Every jump makes the answers to earlier ones
   * stale: only the latest lands. The window says `jumping` until it lands, then `jumped`.
   */
  jumpTo(thread: string, seq: number, opts: { limit?: number } = {}): JumpHow {
    const gen = (this.jumpGen.get(thread) ?? 0) + 1;
    this.jumpGen.set(thread, gen);
    this.jumped.delete(thread);
    this.jumpFailed.delete(thread);
    this.wholeNowOf(thread);
    this.lastLoad = now();
    // The anchor stays until this jump lands (`landedAt`): stepping from match to match keeps the view where it is.
    this.pendingJump.delete(thread);
    const limit = Math.min(PAGE_MOST, Math.max(1, Math.floor(opts.limit ?? JUMP_WINDOW)));
    const target = Math.max(1, Math.floor(seq));
    let how = this.stepJump(thread, target, gen, limit);
    if (how === "unknown" && this.threadSubs.has(thread)) {
      // On screen, but nothing of it has come yet (a thread opened and jumped into at once): made when it does.
      this.pendingJump.set(thread, { seq: target, gen, limit });
      how = "pending";
    }
    this.touchedThreads.add(thread);
    this.schedule();
    return how;
  }

  /** Says why a jump could not be made, on the window, when it could not. */
  private failJump(thread: string, how: JumpHow): JumpHow {
    if (how === "unsupported") this.recordJumpFailed(thread, "this hub cannot read a thread's pieces from far back");
    else if (how === "offline") this.recordJumpFailed(thread, "offline");
    return how;
  }

  /**
   * Says why a jump failed, on the window. A reader that left the anchor while this jump was in flight (`reading`, which
   * could not let go of it then: `anchorReleasePending`) has it let go of now, if no other jump is on its way and every
   * watch of the thread is still at the end or on past the anchor (having been at it).
   */
  private recordJumpFailed(thread: string, reason: string) {
    this.jumpFailed.set(thread, reason);
    if (!this.anchorReleasePending.has(thread) || this.jumpInFlight(thread) || this.threads.run(thread)?.detached) return;
    this.anchorReleasePending.delete(thread);
    const anchor = this.jumpAnchor.get(thread);
    if (anchor === undefined) return;
    const past = this.anchorRead.get(thread) === anchor;
    for (const id of this.threadSubs.get(thread) ?? []) {
      const read = this.subs.get(id)?.readSeq ?? null;
      if (read !== null && !(past && read > anchor)) return;
    }
    this.jumpAnchor.delete(thread);
    this.jumped.delete(thread);
    this.anchorRead.delete(thread);
    this.touchedThreads.add(thread);
    this.schedule();
  }

  /** A jump of the thread's latest asking (`jumpGen`) still on its way: waiting for its pieces, asked, or to be asked again. */
  private jumpInFlight(thread: string): boolean {
    if (this.pendingJump.has(thread)) return true;
    // An answer to an earlier jump is stale (`landed` drops it): it never lands, nor fails.
    const gen = this.jumpGen.get(thread);
    for (const jump of this.jumps.values()) if (jump.thread === thread && jump.gen === gen) return true;
    for (const jump of this.resend) if (jump.thread === thread && jump.gen === gen) return true;
    return false;
  }

  /** A jump asked for before its thread came: made now that its first pieces have. */
  private stepPending(thread: string) {
    const pending = this.pendingJump.get(thread);
    if (!pending) return;
    this.pendingJump.delete(thread);
    if (pending.gen !== this.jumpGen.get(thread)) return;
    // Still nothing live to go by (pieces from the device, or a frame before the open's): it waits on.
    if (this.stepJump(thread, pending.seq, pending.gen, pending.limit) === "unknown") this.pendingJump.set(thread, pending);
    this.touchedThreads.add(thread);
  }

  /** Jumps waiting since the line dropped, asked again now the welcome says whether the hub reads windows. */
  private resendJumps() {
    const waiting = this.resend;
    this.resend = [];
    for (const jump of waiting) {
      if (jump.gen !== this.jumpGen.get(jump.thread) || !this.threads.onScreen.has(jump.thread)) continue;
      this.touchedThreads.add(jump.thread);
      if (!this.windows) {
        this.failJump(jump.thread, "unsupported");
        continue;
      }
      const { frame, ...rest } = jump;
      if (!this.askJump(rest, { after: frame.after, around: frame.around, limit: frame.limit })) this.failJump(jump.thread, "offline");
    }
  }

  /**
   * Where a watch's reader is (`ToWorker` `reading`): the earliest seq of the turn at the top of what is drawn while
   * scrolled up, `null` back at the live end. Kept on the watch, it guards the front cut (`window`). Back at the end,
   * a view held past its cap for the reader is cut back, and a view kept from a piece jumped to (`jumpAnchor`) is let
   * go of to the watch's bound again: once no jump is in flight and no other watch of the thread is scrolled up. So is
   * one the reader scrolled on past (having been at it), toward the live tail: the reader's place guards it then. Left
   * while a jump is in flight, it is let go of if that jump fails (`anchorReleasePending`, `recordJumpFailed`).
   */
  private reading(id: number, seq: number | null) {
    const sub = this.subs.get(id);
    const thread = sub?.thread;
    if (!sub || !thread) return;
    const at = typeof seq === "number" && Number.isFinite(seq) ? Math.max(0, Math.floor(seq)) : null;
    // A window jumped to (or none come yet) has no live front to guard: what the reader says there is not kept, so a
    // `null` from it never clobbers where the reader was at the live tail, nor skips putting the limit back after.
    const run = this.threads.run(thread);
    if (!run || run.detached) return;
    const was = sub.readSeq ?? null;
    sub.readSeq = at;
    const anchor = this.jumpAnchor.get(thread);
    if (anchor !== undefined && at !== null && at <= anchor) this.anchorRead.set(thread, anchor);
    // The same place again is nothing new, but for a reader at the end of a view still kept from an anchor: a watch
    // shared by its key (`watchThread`) kept by a screen that never says where it reads (a warmer) while a jump landed,
    // then a pane drawn at the end, says `null` to a watch already at `null`. The anchor is let go of then, as below.
    if (was === at && !(at === null && anchor !== undefined)) return;
    let touched = false;
    // Back at the end, the watch keeps to its own limit again: older pieces read in while the reader was up (`more`,
    // counted from a view the reader's turn held past its cap) raised it, and a raised limit raises the cap with it, so
    // the view would never be cut back.
    const own = "thread" in sub.what ? (sub.what.limit ?? 200) : 200;
    if (at === null && was !== null && (sub.limit ?? 200) > own) {
      sub.limit = own;
      touched = true;
    }
    // Held past its cap for the reader, the view is cut back now the reader is at the end again.
    if (at === null && sub.fromSeq !== undefined && sub.fromRun === run) {
      const front = frontAt(run.pieces, sub.fromSeq);
      const limit = sub.limit ?? 200;
      if (front >= 0 && run.pieces.length - front > limit + Math.min(limit, LIVE_HOLD)) touched = true;
    }
    if (anchor !== undefined) {
      const inFlight = this.jumpInFlight(thread);
      // Other watches of the thread scrolled up: distinct engine subs only. Panes of one tab share a thread's one sub
      // (`watchThread`'s `t:${thread}` key), each `reading` overwriting its `readSeq`; `splitPane.ts` never shows one
      // thread in both panes today. Two panes on the same thread would need a `readSeq` per pane (or a sub each) for this
      // to see them.
      let othersUp = false;
      for (const other of this.threadSubs.get(thread) ?? []) if (other !== id && (this.subs.get(other)?.readSeq ?? null) !== null) othersUp = true;
      const left = at === null ? !othersUp : at > anchor && this.anchorRead.get(thread) === anchor;
      if (left && inFlight) {
        // Not let go of under a jump on its way (it may land and anchor afresh); looked at again if it fails.
        this.anchorReleasePending.add(thread);
      } else if (left) {
        this.jumpAnchor.delete(thread);
        this.jumped.delete(thread);
        this.anchorRead.delete(thread);
        this.anchorReleasePending.delete(thread);
        touched = true;
      } else if (at !== null) {
        // Scrolled up, at or above the anchor: the reader holds it again, whatever the jump in flight does.
        this.anchorReleasePending.delete(thread);
      }
    }
    if (touched) {
      this.touchedThreads.add(thread);
      this.schedule();
    }
  }

  /** The piece is on screen: the jump landed, and the view is kept from it. */
  private landedAt(thread: string, seq: number) {
    this.jumped.set(thread, seq);
    this.jumpAnchor.set(thread, seq);
    // A new anchor: no reader has been seen at it yet (even one at the same piece before, the thread since closed).
    this.anchorRead.delete(thread);
    this.anchorReleasePending.delete(thread);
  }

  /** Runs `take`; if it read a window on into the live tail, the view is kept from the window's first piece. */
  private bridging<T>(thread: string, take: () => T): T {
    const run = this.threads.run(thread);
    const from = run?.detached ? run.after + 1 : undefined;
    const out = take();
    if (from !== undefined && this.threads.run(thread)?.detached === false) {
      this.jumpAnchor.set(thread, from);
      this.anchorRead.delete(thread);
      this.anchorReleasePending.delete(thread);
    }
    return out;
  }

  /** One step of a jump toward `seq`: says it landed, or asks for the page that brings it nearer. */
  private stepJump(thread: string, seq: number, gen: number, limit: number, missed = 0): JumpHow {
    let run = this.threads.run(thread);
    if (!run || !this.threadSubs.has(thread)) return "unknown";
    const half = Math.max(1, Math.floor(limit / 2));
    const held = (r: Run) => seq > r.after && seq <= r.last;
    if (held(run)) {
      this.landedAt(thread, seq);
      return "held";
    }
    if (!run.detached && seq > run.last) {
      // Past the last piece held. Not live yet (pieces kept on the device, the open's not come): it may be in what
      // comes, so the jump waits for it. Live: the thread has no such piece yet.
      if (!run.live) return "unknown";
      this.recordJumpFailed(thread, `no piece ${seq} in the thread yet`);
      return "missing";
    }
    const tail = run.detached ? run.parkedTail : undefined;
    if (tail && (seq > tail.after || (seq > run.last && tail.after - seq <= JUMP_NEAR))) {
      // In the parked tail, or nearer it than the window: from the live tail, read back if need be.
      this.threads.jumpToLatest(thread);
      run = this.threads.run(thread)!;
      if (held(run)) {
        this.landedAt(thread, seq);
        return "held";
      }
      if (seq > run.last) {
        if (!run.live) return "unknown";
        this.recordJumpFailed(thread, `no piece ${seq} in the thread yet`);
        return "missing";
      }
    } else if (tail && seq > run.last && seq - run.last <= JUMP_NEAR) {
      if (!this.windows) return this.failJump(thread, "unsupported");
      const want = Math.min(PAGE_MOST, tail.after - run.last, seq - run.last + half);
      return this.failJump(thread, this.askJump({ thread, gen, kind: "newer", seq, limit, missed }, { after: run.last, limit: want }) ? "paging" : "offline");
    }
    if (seq <= run.after && run.after - seq <= JUMP_NEAR) {
      const want = Math.min(PAGE_MOST, run.after - seq + half);
      return this.failJump(thread, this.askJump({ thread, gen, kind: "older", seq, limit, missed }, { before: run.after + 1, limit: want }) ? "paging" : "offline");
    }
    if (!this.windows) return this.failJump(thread, "unsupported");
    return this.failJump(thread, this.askJump({ thread, gen, kind: "window", seq, limit, missed }, { around: seq, limit }) ? "jumping" : "offline");
  }

  private askJump(jump: Omit<Jump, "frame">, ask: Pick<Page, "before" | "after" | "around" | "limit">): boolean {
    if (!isThreadId(jump.thread)) return false;
    const req = this.nextReq++;
    const frame: Page = { t: "page", req, thread: jump.thread };
    if (ask.before !== undefined) frame.before = ask.before;
    if (ask.after !== undefined) frame.after = ask.after;
    if (ask.around !== undefined) frame.around = ask.around;
    if (ask.limit !== undefined && ask.limit !== null) frame.limit = ask.limit;
    if (!this.line.send(frame)) return false;
    this.jumps.set(req, { ...jump, frame });
    return true;
  }

  /** A page a jump or `moreNewer` asked for: put in its place if it is still the thread's latest jump. */
  private landed(frame: Pieces) {
    const jump = this.jumps.get(frame.req!)!;
    this.jumps.delete(frame.req!);
    if (jump.gen !== this.jumpGen.get(jump.thread)) return; // stale: a later jump, or the latest, since
    this.touchedThreads.add(jump.thread);
    const thread = jump.thread;
    let took = "";
    switch (jump.kind) {
      case "window": {
        this.threads.takeWindow(frame);
        const run = this.threads.run(thread);
        if (run && jump.seq > run.after && jump.seq <= run.last) this.landedAt(thread, jump.seq);
        else this.recordJumpFailed(thread, `no piece ${jump.seq} in the thread`);
        return;
      }
      case "more":
        this.bridging(thread, () => this.threads.takeNewer(frame));
        return;
      case "older":
        took = this.threads.takeOlder(frame);
        break;
      case "newer":
        took = this.bridging(thread, () => this.threads.takeNewer(frame));
        break;
    }
    if (took === "ignored") {
      // The run moved while the page was on its way (a page `fill` or `more` asked for came first, or live pieces
      // trimmed it): step again from where it is now, a few times at most.
      const missed = (jump.missed ?? 0) + 1;
      if (missed > JUMP_MISSES) this.recordJumpFailed(thread, "the thread moved while its pieces were read");
      else this.stepJump(thread, jump.seq, jump.gen, jump.limit, missed);
      return;
    }
    // Read on until the piece is held; a page that brought nothing ends it there.
    if (frame.pieces.length === 0) {
      const run = this.threads.run(thread);
      if (run && jump.seq > run.after && jump.seq <= run.last) this.landedAt(thread, jump.seq);
      else this.recordJumpFailed(thread, `no piece ${jump.seq} in the thread`);
      return;
    }
    this.stepJump(thread, jump.seq, jump.gen, jump.limit, jump.missed ?? 0);
  }

  /**
   * Of a window jumped to: asks for the newer pieces after it, up to the parked live tail. A window read on to the
   * tail joins it and is at the live tail again. Says what it did.
   */
  moreNewer(thread: string): "paging" | "latest" | "live" | "unsupported" | "offline" {
    const run = this.threads.run(thread);
    const tail = run?.detached ? run.parkedTail : undefined;
    if (!run || !tail) return "live";
    const gen = this.jumpGen.get(thread) ?? 0;
    for (const jump of this.jumps.values()) if (jump.thread === thread && jump.gen === gen && jump.kind === "more") return "paging";
    this.lastLoad = now();
    this.touchedThreads.add(thread);
    this.schedule();
    if (run.last >= tail.after) {
      this.bridging(thread, () => this.threads.bridge(run));
      return "latest";
    }
    if (!this.windows) return this.failJump(thread, "unsupported") as "unsupported";
    const limit = Math.min(NEWER_PAGE, tail.after - run.last);
    if (this.askJump({ thread, gen, kind: "more", seq: run.last + limit, limit }, { after: run.last, limit })) return "paging";
    this.failJump(thread, "offline");
    return "offline";
  }

  /** Back to the live tail at once, with every piece that came while a window was on screen; answers to jumps in flight are let go. */
  jumpToLatest(thread: string): boolean {
    this.jumpGen.set(thread, (this.jumpGen.get(thread) ?? 0) + 1);
    this.jumped.delete(thread);
    this.jumpFailed.delete(thread);
    this.jumpAnchor.delete(thread);
    this.anchorRead.delete(thread);
    this.anchorReleasePending.delete(thread);
    this.pendingJump.delete(thread);
    this.letGoOfFront(thread);
    this.wholeNowOf(thread);
    const back = this.threads.jumpToLatest(thread) !== "ignored";
    this.touchedThreads.add(thread);
    this.schedule();
    return back;
  }

  /**
   * Nothing on the page shows the thread for now (`ToWorker` `rest`), though it is watched still: its window goes once in
   * a while alone (`restLater`). With `gen`, its view was moved, and is again what a watch just made has, sent at once: so
   * drawn again it is at the live tail with the pieces the watch asked for. Where another watch shows the thread, a jump
   * is that one's too, and stays.
   */
  private putToRest(id: number, gen?: number) {
    const sub = this.subs.get(id);
    const thread = sub?.thread;
    if (!sub || !thread) return;
    if (gen === undefined) {
      sub.resting = true;
      if (this.screensKnown(thread)) this.unseen(thread);
      return;
    }
    sub.resting = false;
    sub.gen = gen;
    sub.readSeq = null;
    sub.limit = "thread" in sub.what ? (sub.what.limit ?? 200) : 200;
    if (this.threadSubs.get(thread)?.size === 1) this.jumpToLatest(thread);
    else {
      sub.fromSeq = undefined;
      sub.fromRun = undefined;
      this.touchedThreads.add(thread);
    }
    this.flush();
    sub.resting = true;
    if (this.screensKnown(thread)) this.unseen(thread);
  }

  /**
   * The page shows the thread again (`ToWorker` `wake`): what moved while it was at rest goes now. Nothing older is asked
   * for at rest, so what its view lacks since (a new line sent the hub's own tail, shorter than the view) is asked for.
   * One the hub was told is closed, or that it refused, is no longer live, and says so until the hub has sent what came.
   */
  private wake(id: number) {
    const sub = this.subs.get(id);
    if (!sub?.thread) return;
    sub.resting = false;
    const reopened = this.unpark(sub.thread);
    if (!this.heldBack(sub.thread)) this.fill(sub.thread, sub.limit ?? 200);
    if (!reopened && !sub.restTimer && !this.pagingThread.has(sub.thread)) return;
    this.touchedThreads.add(sub.thread);
    this.flush();
  }

  /** The latest asked for: every watch of the thread is the run's last pieces again (`window`'s `fromSeq`). */
  private letGoOfFront(thread: string) {
    for (const id of this.threadSubs.get(thread) ?? []) {
      const sub = this.subs.get(id);
      if (sub) (sub.fromSeq = undefined), (sub.fromRun = undefined);
    }
  }

  /** A thread off the screen: nothing it jumped to is kept, and answers still on their way are stale. */
  private forgetJumps(thread: string) {
    this.jumpGen.set(thread, (this.jumpGen.get(thread) ?? 0) + 1);
    this.jumped.delete(thread);
    this.jumpFailed.delete(thread);
    this.jumpAnchor.delete(thread);
    this.anchorRead.delete(thread);
    this.anchorReleasePending.delete(thread);
    this.pendingJump.delete(thread);
    this.resend = this.resend.filter((jump) => jump.thread !== thread);
    for (const [req, jump] of this.jumps) if (jump.thread === thread) this.jumps.delete(req);
  }

  /**
   * Asks for older pieces until the run holds `limit` joined pieces, or the thread's start. A window jumped to is
   * read back only when the reader asks (`more`, `asked`), one page each time.
   */
  private fill(thread: string, limit: number, asked = false) {
    if (!isThreadId(thread)) return;
    const run = this.threads.run(thread);
    if (!run || this.pagingThread.has(thread)) return;
    if (run.detached) {
      if (!asked || !run.hasOlder || run.after === 0) return;
    } else if (run.after === 0 || run.pieces.length >= limit) return;
    if (this.pageFailed.get(thread) === run.after) return;
    const req = this.nextReq++;
    if (this.line.send({ t: "page", req, thread, before: run.after + 1 })) {
      this.paging.set(req, thread);
      this.pagingThread.add(thread);
    }
  }

  /** Sends the page, in one message, every value that changed. */
  private schedule() {
    if (this.flushing) return;
    this.flushing = true;
    queueMicrotask(() => {
      this.flushing = false;
      this.flush();
    });
  }

  flush(): void {
    if (!this.ready) return;
    const t0 = now();
    try {
      this.flushNow();
    } finally {
      this.counts.busy += now() - t0;
    }
  }

  private flushNow(): void {
    const out: Value[] = [];
    if (this.touched.size) {
      const byKind = new Map<string, Array<[string, Row | undefined]>>();
      for (const place of this.touched) {
        const subs = this.rowSubs.get(place);
        if (subs) {
          const [kind, key] = splitPlace(place);
          const row = this.read(kind, key) ?? null;
          for (const sub of subs) out.push(this.rowValue(sub, place, kind, key, row));
        }
        const [kind, key] = splitPlace(place);
        if (this.listsByKind.get(kind)?.size) {
          let changes = byKind.get(kind);
          if (!changes) byKind.set(kind, (changes = []));
          changes.push([key, this.read(kind, key)]);
        }
      }
      this.touched.clear();
      for (const [kind, changes] of byKind) {
        for (const key of this.listsByKind.get(kind) ?? []) {
          const held = this.lists.get(key);
          if (!held) continue;
          const moved = held.list.update(changes);
          if (moved) for (const sub of held.subs) out.push({ sub, value: held.list.keys });
          for (const id of held.picks) {
            const sub = this.subs.get(id);
            if (!sub?.picks) continue;
            // Sent again when the list moved, or when a member's picked fields changed: whole the first time, then
            // only what changed (a reorder of ten thousand sends their order, not their fields again).
            if (sub.picks.last === null) {
              out.push({ sub: id, value: this.picksOf(sub, held.list) });
              continue;
            }
            const delta = this.picksDelta(sub, held.list, changes, moved);
            if (delta) out.push({ sub: id, value: delta });
          }
        }
      }
    }
    if (this.touchedThreads.size) {
      for (const thread of this.touchedThreads) {
        const held = this.heldBack(thread);
        for (const id of this.threadSubs.get(thread) ?? []) {
          const sub = this.subs.get(id);
          if (sub?.resting && sub.settled) this.restLater(sub, thread);
          else if (sub) {
            if (!held) this.fill(thread, sub.limit ?? 200);
            this.threadValue(sub, thread, out);
          }
        }
      }
      this.touchedThreads.clear();
    }
    this.send(out);
    // After the rows they go with, in the same turn.
    this.tellOtherCounts();
  }

  /** Tells the page the counts of items in no outcome, when they are not what it was last told. */
  private tellOtherCounts(): void {
    if (!this.otherCountsOwed) return;
    this.otherCountsOwed = false;
    const counts = this.otherItemCounts();
    if (sameCounts(this.otherCountsTold, counts)) return;
    this.otherCountsTold = counts;
    this.post({ op: "other_item_counts", counts });
  }

  private send(values: Value[]) {
    // Rows still to be told (a watch answered before the flush they wait for, a catch-up's held back until its part ends):
    // the page is not at their revision yet.
    if (this.touched.size === 0 && this.held.size === 0) {
      if (values.length === 0 && !this.owesRev) return;
      this.toldRev = this.copy.rev;
      this.owesRev = false;
    } else if (values.length === 0) return;
    this.counts.woken += values.length;
    this.counts.posts++;
    this.post({ op: "values", values, rev: this.toldRev });
  }

  /**
   * The hub's keys a welcome said. None known: learned and kept (a malformed
   * one is ignored). Another one than the one kept: the reason the line is
   * closed. On the paired way (or with no other way) that is `hubKeyChanged`:
   * the line waits for the person, rather than say hello again and again; on
   * another way, that way is left out a while.
   */
  private sawHubKey(hubKey: string | undefined, e2eKey: string | undefined): string | null {
    if (this.multi) {
      const refused = this.multi.welcome(hubKey, e2eKey);
      if (refused) this.status(refused);
      return refused;
    }
    const said = { hub_key: isHubKey(hubKey) ? hubKey : null, hub_e2e_key: isE2eKey(e2eKey) ? e2eKey : null };
    for (const [key, pinned] of [["hub_key", this.hubKey], ["hub_e2e_key", this.e2eKey]] as const) {
      const now = said[key];
      if (now && pinned && now !== pinned) {
        this.hubKeyChanged = { key, pinned, said: now, routeId: null, primary: true };
        this.refuseSecrets();
        const why = "the hub that answered is another hub than the one this device was paired with";
        this.status(why);
        return why;
      }
    }
    this.pin({ hub: this.hubKey ?? said.hub_key, e2e: this.e2eKey ?? said.hub_e2e_key });
    return null;
  }

  /**
   * The hub's keys as pinned from now on: learned from a welcome, or trusted by the person. What was made for this hub
   * before both were known (`madeForHubOf`) names them from here on, on the device too, so a relaunch knows it; a secret
   * made for any other, or that nothing says the hub of, is refused.
   */
  private pin(keys: HubKeys) {
    if (keys.hub === this.hubKey && keys.e2e === this.e2eKey) return;
    this.hubKey = keys.hub;
    this.e2eKey = keys.e2e;
    const named: Pending[] = [];
    for (const w of this.waiting) {
      if (!w.madeFor || !madeForHubOf(w.madeFor, keys)) continue;
      w.madeFor = { hub: w.madeFor.hub ?? keys.hub, e2e: w.madeFor.e2e ?? keys.e2e };
      named.push(w);
    }
    this.refuseSecrets();
    for (const w of named) this.keep(w);
  }

  /** The person trusts the key the paired hub says now: it is pinned in place of the old one, and the line dials again. */
  private trustHubKey() {
    // A change caught on the line alone, before the ways came, is pushed into them too: they pin the key trusted.
    const changed = this.multi?.keyChanged ?? this.hubKeyChanged;
    if (!changed) return;
    this.multi?.trust(changed);
    this.pin(changed.key === "hub_key" ? { hub: changed.said, e2e: this.e2eKey } : { hub: this.hubKey, e2e: changed.said });
    this.hubKeyChanged = null;
    this.line.resume();
    this.status();
  }

  /**
   * The app version a welcome said. The first one is the session's; another
   * one later (the hub was upgraded and the line came back) is an update to
   * offer. A hub that says none changes nothing.
   */
  private sawAppVersion(version: string | undefined) {
    if (!version) return;
    if (this.appVersion === null) {
      this.appVersion = version;
      return;
    }
    const next = version === this.appVersion ? null : version;
    if (next !== this.updateAvailable) {
      this.updateAvailable = next;
      this.status();
    }
  }

  /**
   * The hub swaps its binary now: said to the screen (`status.updating`), the line dials again in quick steps, and
   * `/healthz` is asked meanwhile so the line dials the moment the new hub is healthy. The next welcome ends it; so
   * does `updatingMost` with no word, though a schema migration that moves on keeps the wait going.
   */
  private hubUpdating(to: string) {
    this.updating = { to };
    this.stopProbe();
    const round = this.probeRound;
    const ask = this.opts.healthz === undefined ? healthy : this.opts.healthz;
    const every = this.opts.probeEvery ?? 250;
    let url = "";
    try {
      url = healthzOf(this.multi?.activeFeed() ?? this.opts.url);
    } catch {
      /* not an address /healthz can be asked at: the quick redial alone */
    }
    let step = -1;
    if (ask && url) {
      const probe = () => {
        this.probeTimer = setTimeout(() => {
          this.probeTimer = null;
          void ask(url)
            .catch(() => false)
            .then((said) => {
              // Stopped, back, or another update begun since this ask went: it is not this one's to act on.
              if (round !== this.probeRound || !this.updating || this.stopped) return;
              const h: HubHealth = typeof said === "boolean" ? { ok: said } : said;
              // Healthy: dial now, unless a dial is on its way already (a nudge would begin it again).
              if (h.ok && this.line.state === "offline") this.line.nudge();
              // A migration that moved on: the hub is busy, not gone.
              if (!h.ok && h.phase === "migrating_schema" && typeof h.step === "number" && h.step > step) {
                step = h.step;
                this.giveUpIn(round);
              }
              probe();
            });
        }, every);
      };
      probe();
    }
    this.giveUpIn(round);
    this.status();
  }

  /** Not back in time: the screen says what it says for any hub not reached, and the line backs off as for one. */
  private giveUpIn(round: number) {
    if (this.updatingTimer) clearTimeout(this.updatingTimer);
    this.updatingTimer = setTimeout(() => {
      this.updatingTimer = null;
      if (round !== this.probeRound || !this.updating) return;
      this.updating = null;
      this.stopProbe();
      this.line.endUpdating();
      this.status();
    }, this.opts.updatingMost ?? 120_000);
  }

  private backFromUpdate() {
    if (!this.updating) return;
    this.updating = null;
    this.stopProbe();
    this.status();
  }

  private stopProbe() {
    this.probeRound++;
    if (this.probeTimer) clearTimeout(this.probeTimer);
    this.probeTimer = null;
    if (this.updatingTimer) clearTimeout(this.updatingTimer);
    this.updatingTimer = null;
  }

  /** A catch-up begins (`welcome`, `behind`): its counts start afresh, and nothing is saved until its parts end. */
  private beginProgress(wire: number) {
    this.prog.rows = 0;
    this.prog.totalRows = null;
    this.prog.partRows = 0;
    this.prog.partTotalRows = null;
    this.prog.partsDone = 0;
    this.prog.wireBytes = wire;
    this.prog.startedAt = Date.now();
    this.cancelSave();
  }

  private partsTotal(): number {
    return this.parted ? 4 : 1;
  }

  /** A progress status, at most every `PROGRESS_EVERY`: at once if the last was long enough ago, else in its turn. */
  private progressSoon() {
    if (this.progressTimer || this.stopped) return;
    const wait = this.lastStatusAt + PROGRESS_EVERY - now();
    if (wait <= 0) {
      this.status();
      return;
    }
    this.progressTimer = setTimeout(() => {
      this.progressTimer = null;
      if (!this.stopped) this.status();
    }, wait);
  }

  private syncPhase(): SyncPhase {
    const line = this.line.state;
    if (this.signedOut !== null || this.hubKeyChanged || line === "stopped" || line === "offline") return "offline";
    if (line === "dialling") return this.everOpened ? "reconnecting" : "connecting";
    // Open: before its welcome, still connecting; then the catch-up's parts; then ready.
    if (!this.welcomed) return this.everOpened ? "reconnecting" : "connecting";
    // Caught up while the rest of the device's copy is still being read: `history`, until it is in.
    if (!this.copy.catching) return this.caughtUp ? (this.whole ? "ready" : "history") : this.everOpened ? "reconnecting" : "connecting";
    if (this.caughtUp) return "history";
    if (!this.parted) return "core";
    if (this.copy.whole.has("first") || this.copy.whole.has("threads")) return "history";
    if (this.copy.whole.has("core")) return "first";
    return "core";
  }

  private syncProgress(): SyncProgress {
    return {
      phase: this.syncPhase(),
      initial: this.startedEmpty && !this.everCaughtUp,
      rows: this.prog.rows,
      totalRows: this.prog.totalRows,
      partRows: this.prog.partRows,
      partTotalRows: this.prog.partTotalRows,
      partsDone: this.prog.partsDone,
      partsTotal: this.partsTotal(),
      wireBytes: this.prog.wireBytes,
      startedAt: this.prog.startedAt,
      viaRelay: this.throughRelay(),
    };
  }

  /**
   * The copy holds all of the hub's `core` (`Status.core`): nothing of it is left unread on the device, and it is caught
   * up, or came whole in the catch-up going, or is held from a revision, or was whole on the device (`savedCore`).
   * While the rest left at the start is read (`readOwed`, which `whole` waits for) it holds as it did, unless `core` is
   * itself among what is read (`unread`): the hub sent it, and that read takes nothing into it.
   */
  private coreWhole(): boolean {
    return (
      this.signedOut === null &&
      (this.whole || this.rest === "left") &&
      !this.unread.has("core") &&
      (this.caughtUp || this.copy.whole.has("core") || this.copy.have.core > 0 || this.savedCore)
    );
  }

  /**
   * Tells the page how the line and the copy stand. `caughtUp` and `first` are said only once the rest of the device's
   * copy is read too (`whole`): until then a list of any kind outside `FIRST` is empty for want of reading, not because
   * the hub holds none. `core` goes by its own kinds alone (`coreWhole`), so it may be said while the rest left at the
   * start is still being read. A status that begins to say any of them goes after every value it speaks for.
   */
  private status(why?: string) {
    const caughtUp = this.whole && this.caughtUp;
    const first = caughtUp || (this.whole && this.copy.whole.has("first"));
    const core = this.coreWhole();
    const more = (caughtUp && !this.said.caughtUp) || (first && !this.said.first) || (core && !this.said.core);
    this.said = { caughtUp, first, core };
    if (more) this.flush();
    if (this.progressTimer) clearTimeout(this.progressTimer);
    this.progressTimer = null;
    this.lastStatusAt = now();
    const rtt = this.line.rttMs;
    this.rttSaid = rtt;
    const status: Status = {
      line: this.line.state,
      rttMs: rtt === null ? null : Math.round(rtt),
      slowLink: this.slowLink,
      lowBandwidth: this.lowBandwidth,
      ...(this.screensDeferred() ? { liveScreensDeferred: true as const } : {}),
      sync: this.syncProgress(),
      ready: this.ready,
      whole: this.whole && !this.short(),
      caughtUp,
      first,
      core,
      ...(this.resent ? { resent: true as const } : {}),
      writer: this.writer,
      rev: this.copy.rev,
      member: this.member,
      device: this.device,
      ...(this.features ? { features: [...this.features] } : {}),
      workingSetActive: this.workingSetActive,
      threadsPageFilters: this.features?.includes(THREADS_PAGE_FILTERS) === true,
      threadsPageScopes: this.features?.includes(THREADS_PAGE_SCOPES) === true,
      itemsPageNoOutcome: this.features?.includes(ITEMS_PAGE_NO_OUTCOME) === true,
      waiting: this.waiting.filter((w) => w.doneAt === undefined).length,
      updateAvailable: this.updateAvailable,
      updating: this.updating,
      ...(this.hubKey ? { hubKey: this.hubKey } : {}),
      ...(this.e2eKey ? { e2eKey: this.e2eKey } : {}),
      ...(this.hubKeyChanged ? { hubKeyChanged: this.hubKeyChanged } : {}),
      ...(this.multi ? this.multi.snapshot() : {}),
      directHttpOrigin: this.directHttpOrigin(),
      ...(this.pacer.on && this.lineFragment() > NARROW_FRAGMENT ? { relayWide: true, relayFragment: this.lineFragment() } : {}),
      ...(why || this.versionRefused ? { why: why || this.versionRefused! } : {}),
      ...(this.signedOut !== null ? { signedOut: this.signedOut } : {}),
      ...(this.creds ? { authLost: this.creds.lost } : {}),
    };
    this.post({ op: "status", status });
    // Its rows may have changed nothing the page watches: that they are all told is said by itself.
    if (this.copy.rev !== this.toldRev) {
      this.owesRev = true;
      this.schedule();
    }
  }

  // ------------------------------------------------------------------ saving

  private saveSoon() {
    if (this.saveTimer || this.stopped) return;
    const every = saveWait(this.opts.saveEvery ?? 1_000, this.visible ? null : now() - this.hiddenAt);
    this.saveTimer = setTimeout(() => {
      this.saveTimer = null;
      void this.saveNow();
    }, every);
  }

  /** Saves now what `saveSoon` would in a moment, in place of a save waiting its turn. */
  private saveAtOnce() {
    if (this.stopped) return;
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    void this.saveNow();
  }

  /** A catch-up's part ended: unless the catch-up ends first, it is saved as far as it got in a moment. */
  private checkpointSoon() {
    if (this.checkpointTimer || this.stopped) return;
    this.checkpointTimer = setTimeout(() => {
      this.checkpointTimer = null;
      if (!this.stopped && this.copy.catching) void this.saveNow();
    }, this.opts.checkpointAfter ?? CHECKPOINT_AFTER);
  }

  private cancelCheckpoint() {
    if (this.checkpointTimer) clearTimeout(this.checkpointTimer);
    this.checkpointTimer = null;
  }

  /** A way to the hub answered (`MultiLine`): kept on the device, to be dialled first and at once next time. */
  private wonRoute(route: LastRoute) {
    const last = this.lastRoute;
    if (last && last.id === route.id && last.url === route.url && last.kind === route.kind && last.hubKey === route.hubKey && (last.rttMs === undefined) === (route.rttMs === undefined) && sameRelayHint(last.relay, route.relay) && Math.abs((last.relay?.at ?? 0) - (route.relay?.at ?? 0)) < 60_000) return;
    this.lastRoute = route;
    if (!this.disk.saveRoute) return;
    void this.decided
      .then(() => (this.writer && this.signedOut === null ? this.disk.saveRoute?.(route) : undefined))
      .catch(() => {});
  }

  /** A save waiting its turn is called off: a catch-up begins, and is saved at its parts' ends instead. */
  private cancelSave() {
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    if (this.saveRetry) clearTimeout(this.saveRetry);
    this.saveRetry = null;
  }

  /**
   * A save failed: tried again after 1, 3, then 9 times `saveRetryEvery`, at most three times in a row. Not while a
   * catch-up streams (its parts' ends save), nor once stopped. A save that succeeds counts afresh.
   */
  private saveRetrySoon() {
    if (this.saveRetry || this.stopped || this.saveFails > 3) return;
    const wait = (this.opts.saveRetryEvery ?? 1_000) * 3 ** (this.saveFails - 1);
    this.saveRetry = setTimeout(() => {
      this.saveRetry = null;
      if (this.stopped || this.copy.catching) return;
      void this.saveNow();
    }, wait);
  }

  /** Saves what changed, after any save still going. */
  saveNow(): Promise<void> {
    this.saving = this.saving.then(async () => {
      // Nothing is saved before the device's own copy is read whole.
      await this.wholeRead;
      await this.decided;
      if (this.signedOut !== null) return;
      if (!this.writer) {
        // Another tab writes. What changed is let go: taking over writes
        // everything whole.
        this.copy.takeDirty();
        this.threads.dirty.clear();
        this.threads.dropped.clear();
        this.memberDirty = false;
        this.otherCountsDirty = false;
        this.saveWhole = false;
        return;
      }
      // An outbox not read yet (its read at the start or by a takeover failed) is read now, before anything is written.
      await this.tryAdopt();
      if (!this.saveWhole && !this.copy.unsaved && this.threads.dirty.size === 0 && this.threads.dropped.size === 0 && !this.memberDirty && !this.otherCountsDirty && this.retiredKinds.size === 0) return;
      const t0 = now();
      // A run about to be written over one on the device not read yet: the device's is read first, and joined to it.
      const unread = [...this.threads.dirty].filter((t) => t in this.savedTails);
      if (unread.length) await this.readRuns(unread);
      if (this.signedOut !== null) return;
      const retired = [...this.retiredKinds];
      const delta = this.delta();
      try {
        await this.disk.save(delta);
        this.saveFails = 0;
        // Kinds no collection holds are off the device now; a save that fails keeps them, to be taken off at the next.
        for (const kind of retired) this.retiredKinds.delete(kind);
        // Runs gone from the device (let go from memory, or never read and past the bound) are no longer counted there.
        for (const t of delta.runsGone) delete this.savedTails[t];
      } catch {
        // Not saved: what is in memory is still right. The deltas on the
        // device may now be short of what this one held, so the next save
        // writes everything whole; it is tried again shortly.
        this.saveWhole = true;
        this.saveFails++;
        this.saveRetrySoon();
      }
      this.counts.saves++;
      this.counts.saveMs += now() - t0;
    });
    return this.saving;
  }

  /**
   * What a save writes, taken all at once so it describes one state of the
   * copy. A kind sent whole, or with more deltas than `deltaMost`, is
   * written whole; otherwise its changed rows are written one by one.
   */
  private delta(): Delta {
    const all = this.saveWhole;
    this.saveWhole = false;
    const taken = this.copy.takeDirty();
    const changed = new Map<string, Array<[string, Row | undefined]>>();
    for (const [place, row] of taken.rows) {
      const [kind, key] = splitPlace(place);
      let of = changed.get(kind);
      if (!of) changed.set(kind, (of = []));
      of.push([key, row]);
    }
    const wholeKinds = new Set<string>();
    for (const c of taken.emptied) for (const kind of KINDS[c]) wholeKinds.add(kind);
    const unread = (kind: string) => !FIRST.includes(kind) && this.unread.has(collectionOf(kind)!);
    if (all) for (const kind of this.copy.rows.keys()) if (collectionOf(kind) && !unread(kind)) wholeKinds.add(kind);
    const delta: Delta = { wholes: [], emptied: [], rows: new Map(), have: all ? { ...this.copy.have } : taken.have, runs: [], runsGone: [] };
    for (const [kind, rows] of changed) {
      const known = this.deltas.get(kind) ?? new Set<string>();
      // A kind not read is never folded: the copy holds only what the hub changed of it.
      if (wholeKinds.has(kind) || (!unread(kind) && known.size + rows.length > deltaMost(this.copy.kind(kind).size))) {
        wholeKinds.add(kind);
        continue;
      }
      for (const [key, row] of rows) {
        delta.rows.set(placeOf(kind, key), row);
        known.add(key);
      }
      this.deltas.set(kind, known);
    }
    for (const kind of wholeKinds) {
      const held = this.copy.kind(kind);
      if (held.size === 0) delta.emptied.push(kind);
      // The rows as they are now, turned into text by the disk a chunk at a time: every kind's text at once is several
      // times the copy, more than a phone gives a page.
      else delta.wholes.push([kind, [...held.values()]]);
      this.deltas.delete(kind);
    }
    // Kinds an older version kept that no collection holds now: their base and deltas go from the device.
    for (const kind of this.retiredKinds) if (!wholeKinds.has(kind)) delta.emptied.push(kind);
    const dirty = all ? [...this.threads.runs.keys()] : [...this.threads.dirty];
    delta.runs = dirty.map((t) => this.threads.run(t)).filter((r) => r !== undefined).map((r) => this.threads.forDisk(r));
    delta.runsGone = [...this.threads.dropped];
    if (delta.runs.length || delta.runsGone.length) {
      // The device keeps as many runs as memory may (`bounds.runs`): runs it holds that were never read go, the least
      // lately touched first, once those in memory need their room. `savedTails` forgets them (and runs let go) only
      // once the save is in (`saveNow`): a save that fails leaves them counted as on the device, as they still are.
      const unread = Object.keys(this.savedTails).filter((t) => !this.threads.run(t));
      const room = Math.max(0, this.threads.bounds.runs - this.threads.runs.size);
      for (const t of unread.slice(room)) delta.runsGone.push(t);
      delta.tails = this.allTails(256, new Set(delta.runsGone));
    }
    this.threads.dirty.clear();
    this.threads.dropped.clear();
    if (taken.slim) delta.slim = taken.slim;
    else if (all) delta.slim = [...this.copy.slim];
    if ((this.memberDirty || all) && this.member) delta.member = this.member;
    delta.workingSet = Boolean(this.opts.workingSet);
    delta.partial = this.partial;
    if (this.wsSeedThreads !== undefined) delta.wsSeedThreads = this.wsSeedThreads;
    // Not said before a hub was heard: a copy kept from before stays known as one.
    if (this.wsJobsBounded || this.features) delta.wsJobsBounded = this.wsJobsBounded;
    if (this.wsFlagged || this.features) delta.wsFlagged = this.wsFlagged;
    if (this.wsSeedJobs !== undefined) delta.wsSeedJobs = this.wsSeedJobs;
    if (!this.unread.has("open")) delta.jobsKept = this.copy.kind("job").size;
    // As the hub said them: what a waiting command moves is worked out again from the outbox.
    if (this.otherCountsDirty || all) delta.otherItemCounts = this.hubOtherItemCounts;
    this.otherCountsDirty = false;
    // A whole save writes the outbox too: after a database made afresh under the page (deleted, evicted), the commands
    // waiting are on the device again, so a relaunch still sends them. Only an outbox read whole is written over: one
    // never read (its read failed) may hold commands memory does not.
    if (all && this.outboxRead) delta.outbox = this.outboxNow();
    this.memberDirty = false;
    return delta;
  }

  /**
   * The hub said the token is no paired device's: the device was signed
   * out, or was never paired. It dials no more, its waiting commands are
   * refused here and never sent again, and everything it held is forgotten,
   * on the device and in memory. The screen shows `status.signedOut`.
   */
  private signOut(reason: string): void {
    if (this.signedOut !== null) return;
    this.signedOut = reason;
    // Nothing more is tried in the background, and no probe dials.
    this.multi?.stop();
    const refused = this.waiting.filter((w) => w.doneAt === undefined);
    this.waiting = [];
    this.deferredReads = [];
    for (const id of [...this.onlyNowWaits.keys()]) this.endWait(id);
    this.overlay.clear();
    this.taking.clear();
    this.takingUnheld.clear();
    this.copy.clear();
    this.standOtherCounts(null);
    if (this.sinceStart) this.sinceStart.cleared = true;
    this.held.clear();
    this.cancelCheckpoint();
    this.forgetClosing();
    this.parked.clear();
    if (this.preloadTimer) clearTimeout(this.preloadTimer);
    this.preloadTimer = null;
    this.threads.clear();
    this.savedTails = {};
    this.undrawn.clear();
    this.lastRoute = null;
    this.deltas.clear();
    this.retiredKinds.clear();
    this.failedOpen.clear();
    this.pageFailed.clear();
    this.jumps.clear();
    this.jumped.clear();
    this.jumpFailed.clear();
    this.jumpAnchor.clear();
    this.anchorRead.clear();
    this.anchorReleasePending.clear();
    this.pendingJump.clear();
    this.resend = [];
    this.missing.clear();
    this.heard.clear();
    this.forgetJobsAsked();
    this.unread.clear();
    this.savedCore = false;
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = null;
    // The tab that writes forgets what the device held; a tab that reads
    // leaves it to that one, or forgets it when it takes over. Neither goes
    // on holding the database open.
    this.saving = this.saving
      .then(() => this.decided)
      .then(() => (this.writer ? this.forgetDisk() : this.letGoOfDisk()))
      .catch(() => {});
    for (const w of refused) {
      this.post({ op: "answer", answer: { id: w.id, ok: false, reason, rejected: { why: "signed_out" } } });
    }
    this.idleLists.flush();
    for (const held of this.lists.values()) held.list = new List(held.list.spec, []);
    this.refreshAll();
    for (const sub of this.subs.values()) this.sentNow(sub);
    this.touched.clear();
    this.status(reason);
  }

  /**
   * Signed out, in the tab that writes: what the device held is forgotten, then the disk closed for good. A tab left
   * open on its signed-out screen may be frozen, and a frozen one cannot step aside: its connection would hold up the
   * delete of the copy, and the open after it, in the tab this device is paired again in.
   */
  private async forgetDisk(): Promise<void> {
    await this.disk.clear().catch(() => {});
    this.disk.close();
  }

  /**
   * Signed out, in a tab that reads: its connection is let go too, once no read of the launch's or of a run is left to
   * open it again. Not closed for good: this tab forgets the copy should it take over (`takeOver`), which closes it.
   */
  private async letGoOfDisk(): Promise<void> {
    await this.launched.read;
    await this.wholeRead;
    await Promise.allSettled([...this.runReads.values()]);
    if (!this.writer) this.disk.letGo?.();
  }

  /** The digest of the copy's rows (`digest.ts`), and its revision. */
  digest(): { rev: number; catching: boolean; rows: number; digest: string; slim: string[] } {
    const rows: Array<[string, string, Row]> = [];
    for (const [kind, held] of this.copy.rows) {
      if (!collectionOf(kind)) continue;
      for (const [key, row] of held) rows.push([kind, key, row]);
    }
    return { rev: this.copy.rev, catching: this.copy.catching, ...digest(rows), slim: [...this.copy.slim] };
  }

  /**
   * Stops: no line, no timers, then the last save and the lock let go to a tab still open. `forget` (this device signed
   * out here, its copy about to be deleted): no last save, and the disk closed, so nothing late (a save, a command kept,
   * a route) opens the copy again after it is deleted.
   */
  stop(forget = false): void {
    this.stopped = true;
    this.closing.clear();
    this.idleLists.flush();
    for (const sub of this.subs.values()) {
      this.wholeNow(sub);
      this.sentNow(sub);
    }
    if (this.preloadTimer) clearTimeout(this.preloadTimer);
    this.preloadTimer = null;
    this.stopProbe();
    this.multi?.stop();
    for (const wait of this.slowWaits) clearTimeout(wait);
    this.slowWaits.clear();
    for (const wait of this.onlyNowWaits.values()) clearTimeout(wait);
    this.onlyNowWaits.clear();
    if (this.progressTimer) clearTimeout(this.progressTimer);
    this.progressTimer = null;
    if (this.owedTimer) clearTimeout(this.owedTimer);
    this.owedTimer = null;
    if (this.saveRetry) clearTimeout(this.saveRetry);
    this.saveRetry = null;
    if (this.adoptRetry) clearTimeout(this.adoptRetry);
    this.adoptRetry = null;
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.cancelCheckpoint();
    if (this.fillTimer) clearTimeout(this.fillTimer);
    this.fillTimer = null;
    this.line.stop("the client stopped");
    this.deferredReads = [];
    if (forget) {
      this.writer = false;
      this.disk.close();
      this.release?.();
      this.release = null;
      return;
    }
    // The last save, then the lock goes to a tab still open.
    void this.saveNow().then(() => {
      this.writer = false;
      this.release?.();
      this.release = null;
    });
  }

  stats() {
    return {
      rows: this.copy.size(),
      rev: this.copy.rev,
      have: { ...this.copy.have },
      runs: this.threads.runs.size,
      runBytes: this.threads.memory(),
      warm: this.threads.warm.length,
      warmThreads: [...this.threads.warm],
      waiting: this.waiting.length,
      relay: { on: this.pacer.on, inFlight: this.pacer.inFlight, waiting: this.pacer.waiting },
      subs: this.subs.size,
      lists: this.lists.size,
      resets: this.copy.resets,
      slim: this.copy.slim.size,
      anew: this.threads.anew,
      counts: { ...this.counts, types: { ...this.counts.types } },
    };
  }
}

/** A promise and what settles it, once (`Engine.launched`). */
function settled(): { read: Promise<void>; done: () => void } {
  let done = () => {};
  const read = new Promise<void>((resolve) => (done = resolve));
  return { read, done };
}

/** A command as the line sends it. */
function commandFrame(w: Pick<Waiting, "id" | "name" | "args" | "expect">): Cmd {
  return { t: "cmd", id: w.id, name: w.name, args: w.args, ...(w.expect ? { expect: w.expect } : {}) };
}

/** Bytes as a person reads them: `1.3 MB`, `960 KB`. */
function sizeWords(bytes: number): string {
  return bytes >= 1024 * 1024 ? `${(bytes / (1024 * 1024)).toFixed(1)} MB` : `${Math.round(bytes / 1024)} KB`;
}

/**
 * Where a way's hub answers plain HTTP for its files, as the hub allows it (`file_stream.rs` `allowed_peer`): a
 * `wss://` way's `https://` address (`tailscale serve`, the owner's own TLS name), and a `ws://` way's `http://` one on
 * this machine (`localhost`, `127.0.0.0/8`, `[::1]`). Never a relay's, never a way that goes end to end (`/e2e`: the
 * local network, a plain way to another machine), and nothing for an address that cannot be read. One exception, only
 * when told the page is not secure (`pageSecure: false`, so plain HTTP is not mixed content): a plain way the hub lists
 * at a Tailscale address (`100.64.0.0/10`, `fd7a:115c:a1e0::/48`), whose bytes WireGuard carries encrypted and whose
 * peer it authenticates; never one typed by hand (`e2e`). A feed under a path (`wss://host/hub/`) keeps it
 * (`https://host/hub`), so `/files/stream/…` is asked beside the feed.
 */
export function directHttpOriginOf(route: Route | null | undefined, opts: { pageSecure?: boolean } = {}): string | null {
  if (!route || route.kind === "relay") return null;
  let u: URL;
  try {
    u = new URL(route.url);
  } catch {
    return null;
  }
  if (u.username || u.password) return null;
  const plain = u.protocol === "ws:" || u.protocol === "http:";
  const tailnet = plain && opts.pageSecure === false && route.kind !== "lan" && route.e2e !== true && isTailscaleIp(u.hostname);
  if (!tailnet && needsE2e(route)) return null;
  if (u.protocol === "wss:" || u.protocol === "https:") u.protocol = "https:";
  else if (plain && (tailnet || isLoopbackHost(u.hostname))) u.protocol = "http:";
  else return null;
  const path = u.pathname.replace(/\/+$/, "");
  return `${u.protocol}//${u.host}${path}`;
}

/** Why a message was not sent through the relay: it says `TOO_LARGE_FOR_RELAY`, and how large it is. */
function tooLargeReason(cost: number, most: number): string {
  return `It is ${TOO_LARGE_FOR_RELAY}: about ${sizeWords(cost)}, and at most ${sizeWords(most)} goes at once. Make it smaller and try again.`;
}

/**
 * A frame as it goes on the line, or `null` when it cannot be written out (a cycle, a BigInt). `binary`: the line takes
 * a command's file bytes as they are (`wire.ts` `encode`); else they go in base64.
 */
function encodeOrNull(frame: ClientFrame, binary = false): Uint8Array<ArrayBuffer> | null {
  try {
    return encode(frame, binary);
  } catch {
    return null;
  }
}

/**
 * `picked[key] = p` as an own, plain field, whatever the key is: set, a member keyed `__proto__` would become the
 * snapshot's prototype instead, which structuredClone drops on its way to the page (and so `foldPicks`). As
 * `protocol.ts`'s `own`.
 */
function ownPick(picked: Record<string, Row>, key: string, p: Row): void {
  Object.defineProperty(picked, key, { value: p, writable: true, enumerable: true, configurable: true });
}

/** Why a frame refused before it went (`Up` `"too_large"`) cannot be sent: too large for the relay, or not writable. */
function cannotSend(frame: Cmd | Get, most: number, fragment?: number): { reason: string; rejected: Rejected } {
  const bytes = encodeOrNull(frame);
  if (!bytes) return { reason: "It could not be sent: it holds a value that cannot be written out.", rejected: { why: "unencodable" } };
  const size = relayCost(bytes.length, fragment);
  return { reason: tooLargeReason(size, most), rejected: { why: "too_large", bytes: size, most } };
}

export { fresh };
