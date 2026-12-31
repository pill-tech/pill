// What the page and the worker say to each other. The page never parses a
// frame: it asks for what it draws, and the worker sends it, and sends it
// again whenever it changes.

import type { AuthWay, DeviceAuth } from "./browserKeys.js";
import type { DeviceKeyKept, OauthCaptureSaid, TerminalEventFrame, TerminalGet, VerificationRequiredFrame } from "./frames.js";
import type { AnyRow, Expect, ThreadPageBucket, HarnessSignInAction, HarnessUpdatesAction, PageAuthClientAction, PageAuthScope, PageAuthStatus, Json, Piece, Rejected, Row, UsageChange, UsageFilter, UsageGroup, UsageRange, UsageTickFrame, CuaPipFrame, LiveScreenHeld, IntegrationPipFrameEvent, IntegrationSessionLiveUrlEvent, NotifyFrame, NotifyDismissFrame, RegisterPushFrame } from "./frames.js";
import type { LineState } from "./line.js";
import type { ListSpec } from "./lists.js";
import type { ThreadSearchKind } from "./uiPrefs.js";
import type { HubKeyChanged } from "./multiline.js";
import type { Route, RouteKind, RouteStatus } from "./routes.js";

/**
 * One key of a View's store as it is now, as the hub sent it: the member's
 * own (`scope: "member"`, which reaches this member's devices alone) or the
 * View's shared store's (`scope: "page"`). `value` is left out when
 * `removed`. What a View's host passes to its `store.subscribe` listeners.
 */
export interface SidebarPageStoreChange {
  page: string;
  scope: "page" | "member";
  key: string;
  value?: unknown;
  entry_rev: number;
  removed: boolean;
  updated_at: number;
}

/** What a subscription is to. */
export type Want =
  /**
   * A row. `whole`: a thread row the copy holds cut (`SLIM_THREAD`) is asked for whole while it is watched so, as a
   * thread opened is: for a screen that draws what a list's cut row leaves out (where a task's worker runs: its
   * `target` and `node`), from a thread that is never opened nor filled while idle (a worker at rest).
   */
  | { row: { kind: string; key: string }; whole?: true }
  | { list: ListSpec }
  | { thread: string; limit?: number }
  /**
   * A list snapshot: the list's keys and, for each member, only these fields.
   * Sent again when the membership, the order or one of these fields changes,
   * never when another field of a member does. A long list is drawn from one
   * of these without a subscription per row.
   */
  | { picks: ListSpec; fields: string[] };

/** What a list snapshot (`picks`) holds: the keys in order and each member's picked fields. */
export interface Picks {
  keys: string[];
  picked: Record<string, Row>;
}

/**
 * A list snapshot sent again as what changed since the last one sent: the
 * order when it moved (`keys`), the members whose picked fields changed
 * (`picked`), and the members that left (`gone`). A reorder alone carries no
 * member's fields. The page folds it into the snapshot it holds (`foldPicks`).
 */
export interface PicksDelta {
  since: true;
  keys?: string[];
  picked: Record<string, Row>;
  gone?: string[];
}

/** A snapshot with a delta folded in: the members' fields kept as they were when none changed or left. */
export function foldPicks(prev: Picks | undefined, d: PicksDelta): Picks {
  const keys = d.keys ?? prev?.keys ?? [];
  const changed = Object.keys(d.picked).length > 0 || (d.gone?.length ?? 0) > 0;
  if (prev && !changed) return { keys, picked: prev.picked };
  // Every member is put in as an own field (never `picked[k] = …` or `Object.assign`, which set): a member keyed
  // `__proto__` stays a member, and never becomes the snapshot's prototype.
  const gone = new Set(d.gone ?? []);
  const picked: Record<string, Row> = {};
  for (const [k, r] of Object.entries(prev?.picked ?? {})) if (!gone.has(k)) own(picked, k, r);
  for (const [k, r] of Object.entries(d.picked)) own(picked, k, r);
  return { keys, picked };
}

/** `o[k] = v` as an own, plain field, whatever `k` is (`__proto__` too). */
function own(o: Record<string, Row>, k: string, v: Row): void {
  Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true });
}

/** Whether a value is a snapshot's delta rather than a whole one. */
export function isPicksDelta(v: unknown): v is PicksDelta {
  return !!v && typeof v === "object" && (v as { since?: unknown }).since === true && !Array.isArray(v);
}

/** What to read of a board: a project's channels as rows, or one of the board's reads with its arguments. */
export type BoardAsk =
  | { what: "board_channels"; project: string }
  | { what: "board_read"; name: string; args: Record<string, unknown> };

/** The usage dashboard (`live`: ticks follow), or the usage settings after a change. */
export type UsageAsk =
  | { what: "usage_dashboard"; range: UsageRange; tz?: string; group_by: UsageGroup; filter?: UsageFilter; live: boolean }
  | { what: "usage_settings"; change?: UsageChange };

/** Speech written down on the hub, or how dictation stands. */
export type DictationAsk =
  | { what: "dictation_transcribe"; project?: string; thread?: string; audio_base64: string; mime_type: string; filename?: string; skip_cleanup?: boolean }
  | { what: "dictation_status" }
  | { what: "dictation_warm"; project?: string; thread?: string }
  | { what: "dictation_begin"; id: string; rate: number; project?: string; thread?: string; skip_cleanup?: boolean; mime_type?: string; filename?: string }
  | { what: "dictation_chunk"; id: string; seq: number; pcm_b64: string }
  | { what: "dictation_end"; id: string }
  | { what: "dictation_abort"; id: string };

/** A harness's own account on the member's machines: how it stands, or a sign-in started, called off, or a sign-out on `node`. */
export type HarnessSignInAsk = { what: "harness_sign_in"; node?: string; harness: string; action: HarnessSignInAction };
export type HarnessUpdatesAsk = { what: "harness_updates"; node?: string; harness: string; action: HarnessUpdatesAction };
/** A standalone terminal's ask (`get` `terminal_*`), as `TerminalGet` without its `t` and `req`. */
export type TerminalAsk = TerminalGet extends infer G ? (G extends { t: "get"; req: number } ? Omit<G, "t" | "req"> : never) : never;
/** The member's own sign-ins for a View (`get` `sidebar_page_auth`): never a value back. */
export type PageAuthAsk = { what: "sidebar_page_auth"; page?: string; scope?: PageAuthScope; provider: string; action?: PageAuthClientAction };
/** One of the member's sign-ins for Views as it stands now (`sidebar_page_auth_changed`): metadata alone. */
export interface PageAuthChange {
  page?: string;
  status: PageAuthStatus;
}

/**
 * A View's Data Contract slot changed (`view_contract_changed`, Foundations F2), as the hub tells the member's devices:
 * `invalidate` (read it again), `reset` (its binding moved on: a new `generation`) or `unavailable`. Never a row, never
 * where its data comes from. What a View's host passes on to the View as `{ seq, kind }`.
 */
export interface ViewContractChange {
  page: string;
  slot: string;
  seq: number;
  kind: "invalidate" | "reset" | "unavailable";
  generation: number;
}

/**
 * What to read on a place or a node: a folder's page (after the name the last ended at) or a file's piece. `node`: the
 * paired machine it is read on, by its id (the Files screen browses any of them; a thread's file names the node it ran
 * on). A folder asked for at `~` is read at the node's home, and its page says the path it resolved to.
 */
export type FilesAsk =
  | { what: "folder"; node?: string | null; place?: string | null; project?: string | null; path: string; after?: string | null; limit?: number | null }
  /** `thread`: a file the thread made or names, read where it runs, in its folder (a path not absolute is in it). */
  | { what: "file"; node?: string | null; place?: string | null; project?: string | null; path: string; offset?: number; length?: number | null; thread?: string };

/** Which threads `Pill.threadsPage` reads: a project's (Home's alone with `homeOnly`; every place when neither), of a bucket, after a page's `nextCursor`. */
export interface ThreadsPageQuery {
  project?: string;
  homeOnly?: boolean;
  bucket?: ThreadPageBucket;
  after?: string;
  /** 50 when none is said; 1 to 200. */
  limit?: number;
  // Filters: sent only when defined, and read only by a hub that said `threads_page_filters` (`Status.threadsPageFilters`);
  // another answers the whole bucket.
  /** The title holds it, case aside (trimmed; empty is none; past 500 characters the page is refused). */
  query?: string;
  /** True: the hub's hidden check-ins alone; false: all but them. */
  hiddenHub?: boolean;
  /** A contact's conversations: those a channel began with them, and the Assistant's sessions with them (no routine's run). */
  contact?: string;
  /** Those on this line, as `contact` reads them; with `contact`, the same source says both. */
  channel?: string;
  /** The threads a routine opened. */
  routine?: string;
  /** The threads a thread started. */
  originThread?: string;
  // Scopes: sent only when defined, and read only by a hub that said `threads_page_scopes` (`Status.threadsPageScopes`);
  // another answers the page unscoped.
  /** The hub's workers that bear on this outcome: scoped to it or a part of it (any depth), or to a task in any of them. */
  outcome?: string;
  /** A project's Discussions as search lists them, or every other thread (a hidden check-in is neither). */
  searchKind?: ThreadSearchKind;
}
/** Which notices `Pill.noticesPage` reads, newest first. */
export interface NoticesPageQuery {
  project?: string;
  homeOnly?: boolean;
  after?: string;
  limit?: number;
}
/** Which open items `Pill.itemsPage` reads: a project's (Home's alone with `homeOnly`; every project's when neither), of an outcome when named, in their order. */
export interface ItemsPageQuery {
  project?: string;
  homeOnly?: boolean;
  outcome?: string;
  /**
   * Those in no outcome alone; never with `outcome`. Asked only of a hub that said `items_page_no_outcome`
   * (`Status.itemsPageNoOutcome`): on another the read fails here, as that hub would answer the whole project's.
   */
  noOutcome?: boolean;
  after?: string;
  limit?: number;
}
/** A page read: its rows (and those that go with them: a thread's `seen`, a notice's thread), how many match in all, and the next page's cursor. */
export interface PageResult {
  rev: number;
  rows: AnyRow[];
  total: number;
  hasMore: boolean;
  nextCursor: string | null;
  /**
   * Its rows were taken into the copy. False when the copy could not take them (a catch-up was going, or the copy was
   * already past the page's revision): draw from `rows` meanwhile, and ask again once caught up.
   */
  held: boolean;
}

export type ToWorker =
  | { op: "sub"; sub: number; what: Want }
  | { op: "unsub"; sub: number }
  /** Many subscriptions made and let go at once: answered in one `values` message. */
  | { op: "subs"; subs: Array<{ sub: number; what: Want }>; unsubs: number[] }
  | { op: "cmd"; id: string; name: string; args: Json; expect?: Expect[] }
  | { op: "more"; sub: number; count?: number }
  /**
   * Where the reader of a thread's window is: the earliest seq of the turn at the top of what is drawn, scrolled up;
   * `null` back at the live end. The engine's front cut never lets go of pieces from there on (`Engine.window`).
   */
  | { op: "reading"; sub: number; seq: number | null }
  /**
   * Nothing on the page shows this thread for now, though it is still watched: its window is sent once in a while alone
   * (`REST_EVERY`), until `wake`. `gen`: its view was moved, so it goes back to that of a watch just made (the live tail,
   * its own limit, no reader) and is sent so at once; every window from then on says it (`Value.gen`).
   */
  | { op: "rest"; sub: number; gen?: number }
  /**
   * The page shows the thread again: its window goes now, if it moved since it was last sent, and then as it moves. Each
   * is answered (`woken`), after that window.
   */
  | { op: "wake"; sub: number }
  /** Puts piece `seq` of a thread on screen (`Engine.jumpTo`). */
  | { op: "jump"; thread: string; seq: number; limit?: number }
  /** Of a window jumped to: newer pieces after it (`Engine.moreNewer`). */
  | { op: "newer"; thread: string }
  /** Back to the live tail (`Engine.jumpToLatest`). */
  | { op: "latest"; thread: string }
  | { op: "detail"; req: number; thread: string; seq: number }
  | { op: "closed_items"; req: number; project: string }
  /**
   * A page of threads (`get` `threads_page`) or notices (`notices_page`) a working set does not hold: its rows are taken
   * into the copy (never over a newer one, never moving what the copy says it is caught up to), and answered with the page.
   */
  | { op: "threads_page"; req: number; query: ThreadsPageQuery }
  | { op: "notices_page"; req: number; query: NoticesPageQuery }
  | { op: "items_page"; req: number; query: ItemsPageQuery }
  /** Thread rows by id, whole (`get` `threads`): taken into the copy as a page is, and answered with them. */
  | { op: "fetch_threads"; req: number; threads: string[] }
  /** Open items by id, with their links to things (`get` `items`): taken into the copy as a page is, and answered with them. */
  | { op: "fetch_items"; req: number; items: string[] }
  /** A folder's page or a file's piece on a place (`get` `folder` / `file`). */
  | { op: "files"; req: number; ask: FilesAsk }
  /** A page and one version's content (`get` `page`), or the record's list of settings (`get` `settings`). */
  | { op: "get"; req: number; ask: { what: "page"; page: string; version?: number } | { what: "settings" } | { what: "picture"; at: string } | { what: "changes"; thread: string; scope?: "turn" | "branch" | "working" } | { what: "since_seen"; project: string } | { what: "channel_sent"; thread: string } | { what: "providers" } | { what: "read"; name: string; args?: Json } | { what: "integration_session_frames"; session_id: string; limit?: number; refresh_live_url?: boolean } | BoardAsk | UsageAsk | DictationAsk | HarnessSignInAsk | HarnessUpdatesAsk | PageAuthAsk | TerminalAsk }
  /** The board on screen (`board.sub`) and its scope, resuming after `after` and what changed after `rev` (the screen's read); or none. */
  | { op: "board"; project: string | null; scope?: string; after?: number; rev?: number }
  /** The deliverables a list on screen is of (`project` null: the whole workspace's), or, with `watch` false, none any more. */
  | { op: "deliverables"; watch: boolean; project: string | null }
  | { op: "view"; project: string | null }
  | { op: "shown"; visible: boolean }
  /** The app is in front again after something lay over it a moment (Notification Center): the line is asked, never dropped unasked. */
  | { op: "nudge"; mode: "gentle" }
  /** The device has a network again. `back`: rather, the OS woke the app in the back to fetch (`SYNC_WAKE_EVENT`). */
  | { op: "online"; back?: true }
  /** Every way to the hub known now (`routesOf` of the workspace's connection): raced best first, beside the way the device was paired by. */
  | { op: "routes"; routes: Route[] }
  /** Use only this way (`null`: every way again, best first). */
  | { op: "select_route"; id: string | null }
  /** Try every way now; answered (with `req`) with what `Status` says of them. */
  | { op: "probe_routes"; req?: number }
  /** The person trusts the key the paired hub says now (`Status.hubKeyChanged`): it is pinned, and the line dials again. */
  | { op: "trust_hub_key" }
  /** Whether the line is taken as on a slow link (`Status.lowBandwidth`): kept for the session. */
  | { op: "low_bandwidth"; mode: LowBandwidth }
  /** Whether live pictures of screens are held back while the line is on a slow link (`Status.liveScreensDeferred`): kept for the session. */
  | { op: "defer_live_screens"; defer: boolean }
  /** Whether a thread's live pictures come all the same: kept until this client has the thread on screen no more. */
  | { op: "live_screen"; thread: string; allow: boolean }
  /** Whether this device is in use now (`notifications_v1`): kept, and said again on every welcome. */
  | { op: "focus"; focused: boolean; surface?: string }
  /** This device takes pushes (`notifications_v1`): kept for the session, and said again on every welcome. */
  | { op: "register_push"; reg: Omit<RegisterPushFrame, "t"> }
  /** This device takes no more pushes: the kept registration is forgotten. */
  | { op: "unregister_push" }
  /** The public half of this browser's own key, for the hub to keep, with the device's token: answered `device_key_kept`. */
  | { op: "device_key_add"; public_key: string; token: string }
  /** How this browser says which device it is from the next line on (`deviceAuth.ts`). */
  | { op: "auth"; auth: DeviceAuth }
  | { op: "stats"; req: number }
  | { op: "digest"; req: number }
  /**
   * The engine stops. `forget`: this device signed out here, and its copy is about to be deleted: no last save, and the
   * disk closed so nothing late opens it again; answered (`req`) once the disk is closed.
   */
  | { op: "stop"; req?: number; forget?: boolean };

/** A thread as a window: its last pieces, as many as were asked for. */
export interface Window {
  thread: string;
  /** The stored piece before the first in `pieces`; zero: the thread's start is in it. */
  after: number;
  /** The last stored piece held. */
  last: number;
  pieces: Piece[];
  /** Older pieces than these are held on the device, or can be asked for. */
  more: boolean;
  /** New pieces come as they arrive. */
  live: boolean;
  /** Older pieces were asked for and have not come. */
  loading: boolean;
  /**
   * The newest turns alone, of a thread just put on screen: the rest of the window is held, and follows in a moment
   * (`Engine.firstPaint`). Nothing was asked of the hub for it, so it is not `loading`.
   */
  hydrating?: boolean;
  /** When the last piece that came live reached the device (milliseconds since 1970, `clock()`). */
  heard?: number;
  /** The thread could not be opened, and why. */
  failed?: string;
  /** A window jumped to, away from the live tail: `live` pieces keep coming, put aside until `jumpToLatest`. */
  detached?: boolean;
  /** Of a detached window: newer pieces than these can be asked for (`moreNewer`). */
  newer?: boolean;
  /** Newer pieces were asked for and have not come. */
  loadingNewer?: boolean;
  /** A jump to this piece was asked for and has not landed. */
  jumping?: number;
  /** The piece last jumped to: it is in `pieces`. */
  jumped?: number;
  /** The last jump failed, and why. */
  jumpFailed?: string;
}

export interface Value {
  sub: number;
  /** A row (`null`: none), a list's keys, a list snapshot, or a window. */
  value: Row | null | string[] | Window | Picks | PicksDelta;
  /** A row drawn ahead of a command's answer. */
  pending?: boolean;
  /**
   * To a subscription that asks for a thread row whole (`Want.whole`): the copy still holds the row cut
   * (`SLIM_THREAD`), its whole row on its way. Left out once it is whole, and to every other subscription.
   */
  cut?: true;
  /** Of a thread: the last `rest` that moved its view (`ToWorker` `rest`'s `gen`), which this window comes after. */
  gen?: number;
}

/**
 * Where the line and the copy are, for a screen that says so: dialling (`connecting` the first time this session,
 * `reconnecting` after a line that was open dropped), the parts of a catch-up (`core`; `first`, what a first screen
 * draws; `history`, the rest of the thread index and the rest), `ready` once caught up, `offline` with no line and
 * none being dialled (stopped, signed out, between dials).
 */
export type SyncPhase = "connecting" | "reconnecting" | "core" | "first" | "history" | "ready" | "offline";

/** How far the line and the catch-up going are (`Status.sync`). Counts are of the catch-up going, or the last one. */
export interface SyncProgress {
  phase: SyncPhase;
  /** The device held nothing to draw when this session started (a device just paired), until its first catch-up ends. */
  initial: boolean;
  /** Rows received so far in the catch-up. */
  rows: number;
  /** How many rows the catch-up sends, as the hub said (`catch_up_total`); null from a hub that does not say, or before it did. */
  totalRows: number | null;
  /** Rows received so far in the catch-up's part going. */
  partRows: number;
  /** How many rows that part sends, as the hub said (`part_total`); null when it did not. */
  partTotalRows: number | null;
  /** The catch-up's parts that are whole (0..=`partsTotal`). */
  partsDone: number;
  /** 4 for a catch-up taken in parts (core, first, threads, the rest), 1 for one taken whole. */
  partsTotal: number;
  /** Bytes read off the line (compressed, as they came) in the catch-up. */
  wireBytes: number;
  /** When the dial or the catch-up going started (milliseconds since 1970); null when neither is going. */
  startedAt: number | null;
  /** The line is on, or being dialled through, a pill.link relay. */
  viaRelay: boolean;
}

/** Whether the line is taken as on a slow link: as measured (`auto`), or as the person says. */
export type LowBandwidth = "auto" | "on" | "off";

export interface Status {
  line: LineState;
  /** The round trip to the hub on the line open now, smoothed, in milliseconds; null while none is open, or before one was measured on it. */
  rttMs: number | null;
  /**
   * The line is taken as on a slow link: as `lowBandwidth` says, else (`auto`) when it goes through a relay and its round
   * trips are slow. It holds through a moment's better or worse, so a screen may draw from it.
   */
  slowLink: boolean;
  lowBandwidth: LowBandwidth;
  /**
   * The hub holds back the live pictures of screens on this line, but those of the threads asked for
   * (`Pill.allowLiveScreen`): the page asked for that, the line is taken as slow, and the hub can.
   */
  liveScreensDeferred?: true;
  /** How far the line and the catch-up are: for a screen that shows it. */
  sync?: SyncProgress;
  why?: string;
  /** The copy can be drawn from: its first kinds read from the device (`FIRST` in `disk.ts`), or caught up. */
  ready: boolean;
  /**
   * Everything the device held is read (or could not be); the line's frames are applied from then on. False while a copy
   * grown too large is left on the device but for its first screen, until it is read or the hub sends it afresh: a list
   * of any other kind is then empty for want of reading. False again should the line go before the hub has sent all of
   * it, until the device's rows are read in (soon after, unless a line is back first): a line cut short never leaves the
   * tasks, jobs and notices the device held out, nor takes them off it. But for a copy let go to be taken afresh,
   * whatever its size (one kept from before its jobs were bounded, say, or in the other mode: every row, or a working
   * set): what the device held of it is let go, there too, by the time the hub begins to send it. A line cut then leaves
   * its lists with only what came, and this true all the same (`caughtUp` is not), until a later line has sent them all.
   */
  whole: boolean;
  /** The hub said this device's token is no paired device's (revoked, or never paired), and why. Everything it held is forgotten and it dials no more. */
  signedOut?: string;
  /**
   * The copy is at the hub's revision as of the last catch-up, and everything the device held is read (`whole`). Every
   * value it speaks for was sent before it, so a list that is empty then is empty.
   */
  caughtUp: boolean;
  /** What a first screen draws is whole: caught up, or the catch-up's `first` part came (core, the asks, the threads of the project on screen), and everything the device held is read. */
  first: boolean;
  /**
   * The copy holds every row of the hub's `core` collection (the workspace, the accounts, the harnesses, the models, the
   * projects, the roles and the rest of `KINDS.core`), read from the device or sent by the hub, and every value of them was
   * sent before it: a list of a core kind is all there is, with no network too. It may be true while the tasks or the
   * threads are still on their way, and is false from the moment the hub begins to send `core` again until all of it came.
   */
  core: boolean;
  /** The copy, or a collection of it, was emptied after it had caught up and is being sent again: lists may be short of what they were until `caughtUp`. */
  resent?: true;
  /** This tab writes the device's database; another tab may, and this one takes over when it goes. */
  writer: boolean;
  rev: number;
  member: string | null;
  /** The device this line is, once the hub welcomed it. */
  device?: string | null;
  /** What the hub said this line can do beyond its version's frames (the welcome's `features`, those both have), once welcomed. */
  features?: string[];
  /**
   * The copy is a bounded working set (`workingSet` asked, and the hub said `working_set`): threads and notices beyond it are
   * read a page at a time (`threadsPage`, `noticesPage`) or by id (`fetchThreads`). False until welcomed.
   */
  workingSetActive?: boolean;
  /**
   * The hub narrows a page of threads by its filters (`ThreadsPageQuery` `query`, `hiddenHub`, `contact`, `channel`,
   * `routine`, `originThread`): its welcome said `threads_page_filters`. False until welcomed with it.
   */
  threadsPageFilters?: boolean;
  /**
   * The hub narrows a page of threads by its scopes too (`ThreadsPageQuery` `outcome`, `searchKind`): its welcome said
   * `threads_page_scopes`. False until welcomed with it.
   */
  threadsPageScopes?: boolean;
  /**
   * The hub narrows a page of items to those in no outcome (`ItemsPageQuery` `noOutcome`): its welcome said
   * `items_page_no_outcome`. False until welcomed with it.
   */
  itemsPageNoOutcome?: boolean;
  /**
   * The line is through a relay that agreed fragments past 16 KiB (`PLK2`): a new pill.link, which holds 4 MiB a
   * stream, so more may be in flight on it (`pace.ts` `RELAY_IN_FLIGHT_WIDE`, the app's reads ahead).
   */
  relayWide?: boolean;
  /**
   * The fragment the line's relay agreed (`PLK2`, bytes), while the line is through a relay that agreed past 16 KiB:
   * 512 KiB on a Phase 3b pill.link, where the app keeps more pieces on their way (`attach/transfer.ts`).
   */
  relayFragment?: number;
  /** Commands not yet answered. */
  waiting: number;
  /** The hub serves a newer app than the one this session started with (its version), or null. Never acted on by itself: the screen offers a reload. */
  updateAvailable: string | null;
  /**
   * The hub said it is updating (a `bye` with why `updating`) and has not welcomed this device again: the version it
   * said it updates to (empty when it named none). Null otherwise. The line dials back quickly meanwhile.
   */
  updating: { to: string } | null;
  /** Of the ways this browser says which device it is (`deviceAuth.ts`), those that no longer work; left out where it says its token. */
  authLost?: AuthWay[];
  /** Which hub this is (`hpk_…`): kept by the page beside the token, and given back to the worker (`hubKey`) so it is pinned from the start. Learned from the first welcome. */
  hubKey?: string | null;
  /** The hub's Ed25519 key, kept and given back the same way (`e2eKey`): what a way to the local network is checked against. */
  e2eKey?: string | null;
  /**
   * The hub this device was paired with now says another key than the one pinned (`hpk_…` or Ed25519): the line
   * stopped, and dials again only once the person pairs again, or trusts the new key (`Pill.trustHubKey`).
   */
  hubKeyChanged?: HubKeyChanged | null;
  /** With more than one way known (`routes`): the one the line is on, the one chosen (`select_route`), and how each stands. */
  activeRouteId?: string | null;
  activeRouteKind?: RouteKind | null;
  pinnedRouteId?: string | null;
  routes?: RouteStatus[];
  /**
   * The hub's own `http(s)` address while the line is open straight to it (`Engine.directHttpOrigin`), where a file is
   * read by plain HTTP with a ticket (`files.stream_ticket`, `/files/stream/<ticket>`); null offline, through a relay,
   * or on a way that goes end to end.
   */
  directHttpOrigin?: string | null;
}

export type Answer =
  | { id: string; ok: true; rev: number; output: Row; again?: boolean }
  | { id: string; ok: false; reason: string; rejected: Rejected };

export type ToPage =
  /**
   * What changed of what the page watches. `rev`: the copy's revision these bring the page to: every row up to it that
   * the page watches is in this message or came before. With no values, a revision a status said that changed none.
   */
  | { op: "values"; values: Value[]; rev: number }
  /** A thread shown again (`wake`): the page has its window as it is held now, not as last sent while it was at rest. */
  | { op: "woken"; sub: number }
  | { op: "answer"; answer: Answer }
  | { op: "status"; status: Status }
  /** The copy caught up again after the line moved to another way, `Status.caughtUp` true all along: told as any catch-up's end. */
  | { op: "caught_up" }
  /**
   * How many open items each project has in no outcome (one left out: none), as the hub counts them, with what this
   * device's waiting commands change of it. Null: the hub does not say, and a screen counts what the device holds. Said
   * when any changes, after the values it goes with.
   */
  | { op: "other_item_counts"; counts: Record<string, number> | null }
  | { op: "reply"; req: number; value?: unknown; failed?: string }
  /** A watched board changed: which of its channels, at which revision. */
  | { op: "board"; project: string; rev: number; channels: string[]; schedules?: boolean; tasks?: boolean }
  /** Watched deliverables or pages changed in one place, at which revision; with none named and no `pages`, anything watched may have. */
  | { op: "deliverables"; project: string | null; rev: number; deliverables: string[]; pages?: boolean }
  /** What the record wrote since a usage view was read: applied by `usage.ts`. */
  | { op: "usage_tick"; tick: Omit<UsageTickFrame, "t"> }
  /** A live computer-use frame of a thread this client has open (`CuaPipFrameEvent`): handed on, never kept. */
  | { op: "cua_pip"; frame: Omit<CuaPipFrame, "t"> }
  /** A thread's live screens as they stand now, whole (`Pill.liveScreen`): whether its pictures are asked for, and what is held back. */
  | { op: "live_screen"; thread: string; allowed: boolean; held: LiveScreenHeld[] }
  /** One event of a terminal this line watches (`terminal_event`): handed on, never kept. */
  | { op: "terminal_event"; frame: Omit<TerminalEventFrame, "t"> }
  /** A live frame of a metered integration session of a thread this client has open (`IntegrationPipFrameEvent`): handed on, never kept. */
  | { op: "integration_pip"; frame: IntegrationPipFrameEvent }
  /** A cloud browser's whole live view of a thread this client has open (`IntegrationSessionLiveUrlEvent`): handed on, never kept. */
  | { op: "integration_live_url"; frame: IntegrationSessionLiveUrlEvent }
  /** A notification for this member (`notifications_v1`): handed on, never kept. */
  | { op: "notify"; frame: Omit<NotifyFrame, "t"> }
  /** Notifications with this collapse id leave the screen; an empty one names none, and only the badge is set (`notifications_v1`). */
  | { op: "notify_dismiss"; frame: Omit<NotifyDismissFrame, "t"> }
  /** Messages that changed on the board on screen, in its scope. */
  | { op: "board_frame"; project: string; rev: number; from: number; to: number; msgs: Row[] }
  /**
   * More changed than frames carry: read `from`..`to` (`to` the head at `rev`); `from` past `to`: read the board afresh,
   * as only older messages changed, or what is held is of a record since rolled back.
   */
  | { op: "board_gap"; project: string; rev: number; from: number; to: number }
  /** A sign-in address from the hub (`sign_in_link`): passed on as it came, kept nowhere. */
  | { op: "sign_in_link"; account: string; link: string; code?: string }
  /** An account an open thread's person must verify (`verification_required`): passed on as it came, kept nowhere. */
  | { op: "verification_required"; frame: Omit<VerificationRequiredFrame, "t"> }
  /** An open thread's verification is over (`verification_cleared`). */
  | { op: "verification_cleared"; thread: string }
  /** A thread is closed on the hub, which says nothing more of it: what it said of it once alone may be untrue from here. */
  | { op: "thread_closed"; thread: string }
  /** How a sign-in's catchers stand (`oauth_capture`): passed on as it came, kept nowhere. */
  | { op: "oauth_capture"; said: OauthCaptureSaid }
  /** One key of a View's store changed (`sidebar_page_store_changed`): passed on as it came, kept nowhere. */
  | { op: "sidebar_page_store_changed"; change: SidebarPageStoreChange }
  /** One of the member's sign-ins for Views changed (`sidebar_page_auth_changed`): metadata alone, kept nowhere. */
  | { op: "sidebar_page_auth_changed"; change: PageAuthChange }
  /** A View's Data Contract slot changed (`view_contract_changed`): passed on as it came, kept nowhere. */
  | { op: "view_contract_changed"; change: ViewContractChange }
  /** The hub kept this browser's key, or why not. */
  | { op: "device_key_kept"; kept: Omit<DeviceKeyKept, "t"> }
  /** The worker could not start its engine (`worker.ts`): `Pill.start` fails with these words rather than wait. */
  | { op: "boot_error"; message: string };
