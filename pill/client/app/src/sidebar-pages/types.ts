// Sidebar Pages (S3): the wire between a Page's sandboxed frame and the app, and what the app hands the runtime.
// Nothing here draws: the shell (S4) mounts a Page with `mountPage` (sandbox.ts) and answers its calls through a
// `HostApi`. Spec: wiki `architecture/sidebar-pages`.

import type { AccentFill, Palette } from "../appearance/types";

/**
 * The native kit's version (`kit`), the newest this app draws: 2 adds the Built-In Views helpers (filterBar, dataGrid,
 * splitPane, diffViewer, timeline, inspector), 3 the workbench. A View that needs a newer kit than this app has is not
 * mounted (ViewScreen says to update).
 */
export const KIT_VERSION = 3;

/** The kit of a View that uses nothing newer, and of one whose kit nobody worked out. */
export const KIT_LEAST = 2;

export type Mode = "dark" | "light";
export type Frame = "desk" | "phone";
export type Pointer = "fine" | "coarse";

/** How the app is drawn around a Page now: pushed into the frame live, never by reloading it. */
export interface ThemeState {
  mode: Mode;
  frame: Frame;
  pointer: Pointer;
  /** The bottom safe area, in px (the phone's home indicator). */
  safeB: number;
  /** The on-screen keyboard's height over the frame, in px. */
  kb: number;
  /** The palette and the accent the app is drawn with; left out, Pill Default and none. */
  palette?: Palette;
  accent?: AccentFill | null;
  /** The member's text size, 1 at 100%. */
  scale?: number;
}

/** What a Page asks the app for, by name: the only calls a frame can make. */
export const CALLS = [
  "call",
  "data.list",
  "files.list",
  "files.read",
  "files.pick",
  "actions.cached",
  "actions.run",
  "store.get",
  "store.set",
  "store.delete",
  "auth.status",
  "auth.connect",
  "auth.disconnect",
  "export.csv",
  "route.get",
  "route.set",
  "open",
  "menu",
  "confirm",
  "select",
  "toast",
  "badge.set",
  "badge.clear",
  "contract.call",
  "clipboard.write",
  "discuss",
] as const;
export type CallName = (typeof CALLS)[number];

/** What a Page can follow: each delivers values until the Page lets go (or the mount ends). */
export const FEEDS = ["data", "actions", "store", "route", "auth", "contract"] as const;
export type FeedName = (typeof FEEDS)[number];

export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };

export interface DataQuery {
  filter?: Record<string, unknown>;
  sort?: string | string[];
  limit?: number;
  /** The keys of a whole row to give (at most `DATA_FIELDS_MOST`); left out, rows are the hub's brief ones. */
  fields?: string[];
}

/** A View's own status badge on its sidebar row (`pill.badge.set`), as the hub keeps it. */
export interface BadgeOpts {
  /** 0 with no `icon` clears it. */
  count?: number;
  /** `attention` (left out): something waits on the member. `neutral`: a quiet total. */
  tone?: "attention" | "neutral";
  /** One of the kit's icons, in an `attention` badge alone. */
  icon?: string;
  label?: string;
}

/** The most a badge counts to, and its longest icon name and label (`SIDEBAR_PAGE_BADGE_COUNT_MOST`, `_LABEL_MOST`). */
export const BADGE_MOST = { count: 999999, icon: 40, label: 80 } as const;

/** The most `fields` a `pill.data` read names. */
export const DATA_FIELDS_MOST = 64;

/** The most a `pill.clipboard.write` text holds, in UTF-8 bytes. */
export const CLIPBOARD_BYTES_MOST = 256 * 1024;

/**
 * What a View hands Pill to open a new discussion about (`pill.discuss`): a brief the member reads, edits and sends
 * themselves, never sent for them. Held by the bridge to these keys and caps (`DISCUSS_MOST`).
 */
export interface DiscussBrief {
  title: string;
  subject?: string;
  kind?: string;
  facts?: [string, string][];
  instruction?: string;
  prompt?: string;
  /** Accepted, never carried (`views/discuss.ts`): every word that reaches Hive is one the member sees in the brief. */
  context?: string;
}

/** The most each part of a `pill.discuss` brief holds, in characters (facts: pairs, then each label and value). */
export const DISCUSS_MOST = { title: 120, subject: 120, kind: 40, facts: 12, fact: 160, instruction: 1000, prompt: 200, context: 8000 } as const;

export interface MenuItem {
  id: string;
  label: string;
  danger?: boolean;
  disabled?: boolean;
  /** A choice that is on or off: a check beside it, or the room for one. */
  checked?: boolean;
  /** A quiet word at its end, at most 40 characters. */
  hint?: string;
}

/** A menu's item, or `"-"` for a rule between groups of them. */
export type MenuLine = MenuItem | "-";

/** The box a menu opens under, in the frame's own CSS pixels. */
export interface MenuAnchor {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * What a View gives `pill.menu`. An element for an anchor is sent to the app as its box; with none said, what was pressed
 * for the menu is its anchor (frame.ts `anchored`). `null` is the app's sheet.
 */
export type MenuOpts = MenuLine[] | { items: MenuLine[]; anchor?: Element | MenuAnchor | null };

export interface ConfirmOpts {
  title: string;
  body?: string;
  confirm?: string;
  danger?: boolean;
}

export interface SelectOpts {
  title?: string;
  options: { id: string; label: string }[];
  multiple?: boolean;
}

/**
 * Whose store a `pill.store` call reaches: the View's own, shared by everyone who sees it (`page`, the default), or
 * the viewing member's own (`member`), synced across that member's devices and never seen by another member or an
 * agent. Left out, the call reaches the View's shared store exactly as before.
 */
export type StoreScope = "page" | "member";

export interface StoreScopeOpts {
  scope?: StoreScope;
}

export interface StoreSetOpts extends StoreScopeOpts {
  /** Compare-and-set: written only if the key is still at this revision (the hub's `expected_rev`). */
  expectedRev?: number;
}

/** One key of a store as it is now, as the app's `store.subscribe` hears it (the hub's `sidebar_page_store_changed`). */
export interface StoreChange {
  /** The View it is of: a change naming another View's is never this one's. */
  page?: string;
  key: string;
  value?: unknown;
  removed?: boolean;
  entry_rev?: number;
  scope?: StoreScope;
}

/** The prefix a View's `window.localStorage` keys are kept under in the member's own store. */
export const LS_PREFIX = "__ls__:";
/** The most a View's `window.localStorage` holds, keys (with `__ls__:`) and values (as JSON) together, in bytes. */
export const LS_BYTES_MOST = 256 * 1024;
/** The longest `window.localStorage` key, in characters (with `__ls__:`, a store key's 128 at most). */
export const LS_KEY_MOST = 120;
/** The most one `window.localStorage` value holds, as JSON, in bytes (a store key's most). */
export const LS_VALUE_MOST = 64 * 1024;
/** The most keys a View's `window.localStorage` holds (a member's own store's most). */
export const LS_KEYS_MOST = 500;
/** How long `window.localStorage` writes are held to be sent together. */
export const LS_FLUSH_MS = 250;

/** One change to a View's `window.localStorage`, both ways: written in the View (`ls`) or on another device (`ls_sync`). */
export type LsOp = { op: "set"; k: string; v: string } | { op: "remove"; k: string } | { op: "clear" };

/** What a member's sign-in for a View is (`pill.auth`). */
export type AuthKind = "api_key" | "bearer" | "oauth" | "cookies";
/** Where it is kept: for this View alone (`page`, the default) or for all the member's Views (`workspace`). */
export type AuthScope = "page" | "workspace";
export const AUTH_KINDS: readonly AuthKind[] = ["api_key", "bearer", "oauth", "cookies"];

/**
 * How a member's sign-in stands, all a View is ever told of it (bridge.ts `sanitizeAuthStatus` holds a View to these
 * fields): never a value.
 */
export interface AuthStatus {
  connected: boolean;
  provider: string;
  scope: AuthScope;
  kind?: AuthKind;
  account_label?: string;
  updated_at?: number;
  expires_at?: number;
  expired: boolean;
  version?: number;
}

export interface AuthScopeOpts {
  scope: AuthScope;
}

/** What a View asks the host's sign-in sheet for (`pill.auth.connect`), checked by the bridge. */
export interface AuthConnectOpts extends AuthScopeOpts {
  kind: AuthKind;
  /** The provider's name as the sheet shows it ("GitHub"); the provider's id when left out. */
  label?: string;
  /** The provider's own page the sheet links to, for the member to find a key there: `https://` alone. */
  loginUrl?: string;
  /** A line the sheet shows under its fields, as text. */
  hint?: string;
}

/**
 * Data Contracts (Foundations F2): a View reads and writes its declared slots (`pill.contract`) through the host,
 * whatever fills them (Kept in Pill, a connection), never knowing which. Every answer is one of two shapes; a call
 * never throws.
 */
export const CONTRACT_CODES = ["unavailable", "unsupported", "invalid", "conflict", "confirmation_required", "denied", "rate_limited", "unknown_outcome"] as const;
export type ContractCode = (typeof CONTRACT_CODES)[number];
export type ContractResult = { ok: true; data: unknown; rev: string | null } | { ok: false; code: ContractCode; retryAfterMs?: number };
/** What a slot's feed tells a View: read it again (`invalidate`), its source moved on (`reset`), or gone (`unavailable`). */
export type ContractEventKind = "invalidate" | "reset" | "unavailable";
export interface ContractEvent {
  seq: number;
  kind: ContractEventKind;
}
/** A slot's name, as the manifest declares it. */
export const CONTRACT_SLOT = /^[a-z][a-z0-9_]{0,31}$/;
/** An operation's name (`list`, `set_state`...). */
export const CONTRACT_OP = /^[a-z][a-z0-9_]{0,31}$/;
/** The most a contract call's `input` takes, as JSON, in bytes. */
export const CONTRACT_INPUT_MOST = 64 * 1024;
/** The most slots one mount follows (`pill.contract.subscribe`). */
export const CONTRACT_FEEDS_MOST = 8;
/** The most reads one mount has under way at once; one more is told to wait (`rate_limited`). */
export const CONTRACT_READS_MOST = 4;
/** How long a View is told to wait before reading again once over `CONTRACT_READS_MOST`. */
export const CONTRACT_RETRY_MS = 250;
/** The longest `key` (an idempotency key) and `expectedRev` a write names. */
export const CONTRACT_KEY_MOST = 128;

export interface ContractCallOpts {
  /** The write's idempotency key: the same key and input answer the same once. */
  key?: string;
  /** Compare-and-set: the row's `rev` as last read. */
  expectedRev?: string;
}

/**
 * A thing in Pill a Page opens in the app (a thread, an item, a wiki page...); or, of kind `OPEN_URL`, a web page outside
 * it, its `https://` address the `id` (bridge.ts `linkUrl`): only from the member's own press in the Page, on a hub that
 * offers it, and asked about the first time for each site. That one answers whether it opened.
 */
export interface OpenTarget {
  kind: string;
  id: string;
}

/** The `kind` of a web page (`pill.open`), and the most characters its address holds, as given and as it is opened. */
export const OPEN_URL = "url";
export const OPEN_URL_MOST = 2000;
/** How long after a press in the Page a web page may be opened for it (as long as a browser counts one as active). */
export const PRESS_MS = 5000;

/**
 * The app's side of the bridge. Every method runs with the viewing member's own authority; the runtime only checks
 * shapes and who is asking (the mounted frame, with its token). A method the app leaves out answers `unsupported`.
 * `subscribe` methods return the function that stops the feed.
 */
export interface HostApi {
  call?(tool: string, args: Record<string, unknown>): Promise<unknown> | unknown;
  data?: {
    list?(collection: string, opts: DataQuery): Promise<unknown> | unknown;
    /** The rows now and as they change; `fail` ends the feed with a refusal of the query itself the View is told. */
    subscribe?(collection: string, query: DataQuery, emit: (patch: unknown) => void, fail?: (err: unknown) => void): () => void;
  };
  files?: {
    list?(node: string, path: string): Promise<unknown> | unknown;
    read?(node: string, path: string): Promise<unknown> | unknown;
    pick?(opts: { accept?: string[]; multiple?: boolean }): Promise<unknown> | unknown;
  };
  actions?: {
    cached?(name: string): Promise<unknown> | unknown;
    run?(name: string, args: Record<string, unknown>): Promise<unknown> | unknown;
    subscribe?(name: string, emit: (value: unknown) => void): () => void;
  };
  /**
   * The View's store. `opts.scope` is passed only when the View names one (`"page"` or `"member"`); left out, each
   * method is called exactly as before. The runtime itself keeps the View's `window.localStorage` in the member's own
   * store, under `__ls__:` keys (`set`/`delete` with `{ scope: "member" }`), and follows it with
   * `subscribe(emit, { scope: "member" })`, which hears `StoreChange`s.
   */
  store?: {
    get?(key: string, opts?: StoreScopeOpts): Promise<unknown> | unknown;
    set?(key: string, value: unknown, opts: StoreSetOpts): Promise<unknown> | unknown;
    delete?(key: string, opts?: StoreScopeOpts): Promise<unknown> | unknown;
    subscribe?(emit: (change: unknown) => void, opts?: StoreScopeOpts): () => void;
  };
  export?: {
    /** `filename` is already safe to save under and `csv` is the rows as safe CSV text (bridge.ts `toCsv`). */
    csv?(opts: { filename: string; rows: unknown[][]; csv: string }): Promise<unknown> | unknown;
  };
  route?: {
    get?(): Promise<Record<string, string>> | Record<string, string>;
    set?(params: Record<string, string>): Promise<unknown> | unknown;
    subscribe?(emit: (params: Record<string, string>) => void): () => void;
  };
  /**
   * The viewing member's own sign-ins for this View (`pill.auth`): the host draws its own sheet to connect or
   * disconnect one (auth-sheet.ts `createHostAuth`) and keeps it sealed on the member's hub. Every answer is how it
   * stands (`AuthStatus`), never a value; the bridge passes on only those fields.
   */
  auth?: {
    status?(provider: string, opts: AuthScopeOpts): Promise<unknown> | unknown;
    connect?(provider: string, opts: AuthConnectOpts): Promise<unknown> | unknown;
    disconnect?(provider: string, opts: AuthScopeOpts): Promise<unknown> | unknown;
    /**
     * Each change of how it stands; `fail` ends the feed with a refusal the View is told (the hub refusing its first
     * answer, say, for a scope a sealed View may not use): nothing is emitted before that first answer.
     */
    subscribe?(provider: string, opts: AuthScopeOpts, emit: (status: unknown) => void, fail?: (err: unknown) => void): () => void;
  };
  /**
   * The View's Data Contract slots (Foundations F2), under a lease the host holds for the version it mounted. `call`
   * answers the hub's `{ ok, data, rev }` / `{ ok: false, code, retry_after_ms? }` (the bridge holds it to
   * `ContractResult`); `op` `list` reads, any other writes with both `key` and `expectedRev`. `subscribe` hears
   * `{ seq, kind }` alone for one slot.
   */
  contract?: {
    call?(slot: string, op: string, input: Record<string, unknown>, opts: ContractCallOpts): Promise<unknown> | unknown;
    subscribe?(slot: string, emit: (event: unknown) => void): () => void;
  };
  open?(target: OpenTarget): Promise<unknown> | unknown;
  /**
   * Text a View copies (`pill.clipboard.write`): the frame's opaque origin cannot reach `navigator.clipboard`, so the
   * host writes it. Answers whether it was written. Left out, the View is answered `false`, never refused.
   */
  clipboard?: { write(text: string): Promise<boolean> | boolean };
  /** `anchor`: the box it opens under, never an element. Left out or null, the app's sheet. */
  menu?(items: MenuLine[], anchor?: MenuAnchor | null): Promise<string | null> | string | null;
  confirm?(opts: ConfirmOpts): Promise<boolean> | boolean;
  select?(opts: SelectOpts): Promise<unknown> | unknown;
  toast?(message: string, action?: { label: string }): Promise<unknown> | unknown;
  /** The View's own status badge, never another View's. Left out where the hub keeps none: refused `unsupported`. */
  badge?: { set(badge: BadgeOpts): Promise<unknown> | unknown; clear(): Promise<unknown> | unknown };
  /** A new discussion about what the View shows, its brief prefilled and never sent (`pill.discuss`). */
  discuss?(brief: DiscussBrief): Promise<unknown> | unknown;
}

/** Something the page did wrong, as the app records it (a ring of the latest). */
export interface PageError {
  at: number;
  kind: "error" | "rejection" | "console";
  level?: "error" | "warn" | "log";
  message: string;
  stack?: string;
}

/**
 * Why a mount ended or could not start. The shell shows its fallback (`Roll back` / `Fix with agent`) on any of the
 * View's own; `host` is the app's (its sandbox host page never said it was ready), never told against the View.
 */
export type Fault =
  | { kind: "navigation"; detail: string }
  | { kind: "host"; detail: string }
  | { kind: "timeout"; errors: PageError[] }
  | { kind: "crash"; errors: PageError[] };

/** What a person picked in the page for `Edit with agent`, with what the app knows of the moment. */
export interface Picked {
  selector: string;
  quote: string;
  html: string;
  box: { x: number; y: number; w: number; h: number };
  viewport: { w: number; h: number; scrollY: number };
  route: Record<string, string>;
  errors: PageError[];
}

/**
 * The one message a frame sends the app's window: the mount's token and, transferred with it, the frame's end of
 * its channel. Nothing else is ever heard on the window.
 */
export interface HelloMessage {
  pill: string;
  t: "hello";
  kit: number;
}

/** Messages a frame sends the app over its channel (after `hello`). None carries the token. */
export type FrameMessage =
  | { t: "call"; id: number; m: CallName; a: unknown[] }
  | { t: "sub"; id: number; m: FeedName; a: unknown[] }
  | { t: "unsub"; id: number }
  | { t: "ready" }
  | { t: "error"; kind: "error" | "rejection"; message: string; stack?: string }
  | { t: "console"; level: "error" | "warn" | "log"; message: string }
  | { t: "dirty"; dirty: boolean }
  | { t: "scroll"; y: number }
  | { t: "picked"; selector: string; quote?: string; html?: string; box?: Picked["box"]; viewport?: Picked["viewport"] }
  | { t: "ls"; ops: LsOp[] }
  | { t: "leave" }
  /** The member pressed in the View (a pointer or a key, trusted by the browser): what one web page may be opened for. */
  | { t: "press" }
  /** Only as the answer to the app's `vouch`: its document finished loading and was never reset. */
  | { t: "loaded" }
  /** Its document was reset (`document.open()`), told as it is seen or in answer to `vouch`. */
  | { t: "reset" };

/** Messages the app sends a frame over its channel. */
export type HostMessage =
  | { t: "reply"; id: number; ok: true; value: unknown }
  | { t: "reply"; id: number; ok: false; error: { code: string; message: string } }
  | { t: "event"; id: number; value: unknown }
  | { t: "tokens"; mode: Mode; frame: Frame; pointer: Pointer; vars: Record<string, string> }
  | { t: "pick"; on: boolean }
  /** The View's settings changed: the text of its `pill-customize` block now. */
  | { t: "customize"; text: string }
  | { t: "ls_sync"; ops: LsOp[] }
  /** Asked once the frame loads its second document (sandbox.ts): is that document the bootstrap's own, finished and never reset? */
  | { t: "vouch" };
