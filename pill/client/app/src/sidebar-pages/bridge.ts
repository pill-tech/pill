// The app's side of a Page's `window.pill`. On the app's window it hears one thing only: the frame's `hello`, from
// the mounted frame (`event.source` is its window) with the mount's token and a `MessagePort`, at most once per
// mount. From then on every message both ways goes over that port, which only the document the app made holds: a
// navigated document, another frame or the Page writing to the app's window is never heard. It answers the calls a
// Page may make (types.ts `CALLS`) through the app's `HostApi`, delivers feeds (data patches coalesced), and keeps
// what went wrong for the crash fallback and `sidebar_page_diagnostics`. Revoked, it closes the port, hears nothing
// more and every feed it opened is stopped.
//
// It keeps the View's `window.localStorage` in the member's own store too: what the frame writes (`{ t: "ls" }`) is
// written in order under `__ls__:` keys (`scope: "member"`), and what another device writes (heard through the app's
// `store.subscribe`, or pushed with `syncLocalStorage`) is sent to the frame (`{ t: "ls_sync" }`), never its own
// writes coming back.

import { AUTH_KINDS, BADGE_MOST, CALLS, CLIPBOARD_BYTES_MOST, CONTRACT_CODES, CONTRACT_FEEDS_MOST, CONTRACT_INPUT_MOST, CONTRACT_KEY_MOST, CONTRACT_OP, CONTRACT_READS_MOST, CONTRACT_RETRY_MS, CONTRACT_SLOT, DATA_FIELDS_MOST, DISCUSS_MOST, FEEDS, LS_PREFIX, OPEN_URL, OPEN_URL_MOST, PRESS_MS } from "./types";
import type { AuthKind, AuthScope, AuthStatus, BadgeOpts, CallName, ContractCallOpts, ContractCode, ContractEvent, ContractResult, DataQuery, DiscussBrief, FeedName, Fault, HostApi, LsOp, MenuAnchor, MenuLine, PageError, Picked, StoreChange, StoreScope } from "./types";
import { ICON_NAMES } from "./icons";

// A menu as the bridge hands it on is typed once, in types.ts; its screens (`views/`) take it from here.
export type { MenuAnchor, MenuItem as HostMenuItem, MenuLine } from "./types";

/** How long a Page has to say `pill.ready()` before the app shows its fallback. */
export const READY_MS = 5000;
/** How long data patches are held to be delivered together. */
export const COALESCE_MS = 16;
/** The most feeds one mount may hold open. */
export const MAX_FEEDS = 64;
/** The most errors and console lines kept. */
export const ERRORS_KEPT = 50;
export const CONSOLE_KEPT = 100;
/** The most keys a Page's route may hold (`pill.route.set`). */
export const ROUTE_KEYS_MOST = 32;
/** The most rows a CSV export takes. */
export const CSV_ROWS_MOST = 200_000;

/** The most characters of a menu item's `hint`. */
export const MENU_HINT_MOST = 40;

/** Timers, stood in for by the tests. */
export interface Clock {
  set(fn: () => void, ms: number): unknown;
  clear(handle: unknown): void;
  now(): number;
}

export const realClock: Clock = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
  now: () => Date.now(),
};

/** 128 bits from the platform's random source, as hex. */
export function mint(random?: (b: Uint8Array) => Uint8Array): string {
  const buf = new Uint8Array(16);
  const bytes = random ? random(buf) : crypto.getRandomValues(buf);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** A fixed number of the latest things, oldest dropped first. */
export class Ring<T> {
  private items: T[] = [];
  constructor(private readonly cap: number) {}
  push(x: T): void {
    this.items.push(x);
    if (this.items.length > this.cap) this.items.splice(0, this.items.length - this.cap);
  }
  latest(n = this.cap): T[] {
    return this.items.slice(-n);
  }
  get size(): number {
    return this.items.length;
  }
}

/** The app's end of a mount's channel (a `MessagePort`, or a stand-in in the tests). */
export interface PortLike {
  postMessage(message: unknown): void;
  start?(): void;
  close(): void;
  onmessage: ((e: { data: unknown }) => void) | null;
}

class Refusal extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

const isStr = (v: unknown, most = 512): v is string => typeof v === "string" && v.length > 0 && v.length <= most;
const isObj = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const objOr = (v: unknown): Record<string, unknown> => (v === undefined ? {} : isObj(v) ? v : bad("an object"));
function bad(what: string): never {
  throw new Refusal("bad_args", `expected ${what}`);
}
const str = (v: unknown, what: string, most?: number) => (isStr(v, most) ? v : bad(what));
/** `scope` of a `pill.store` call's options: left out, `"page"` or `"member"`. */
function scopeOf(o: Record<string, unknown>): StoreScope | undefined {
  const s = o.scope;
  if (s === undefined) return undefined;
  return s === "page" || s === "member" ? s : bad('`scope` as "page" or "member"');
}
/** Refuses any key not named: a misspelt option is an error, never silently dropped. */
function only(o: Record<string, unknown>, allowed: readonly string[], what: string): void {
  for (const k of Object.keys(o)) if (!allowed.includes(k)) bad(`${what} with only ${allowed.map((a) => `\`${a}\``).join(", ")} (not \`${k}\`)`);
}

/**
 * A badge's icon: one a View's sidebar row takes (`ICON_NAMES`), never one kit 3 draws inside a View alone. The hub's
 * smoke check (`sidebar_page_smoke.rs`) refuses the same names in the same words: the two change together
 * (`sidebar-views-sdk-parity.test.mjs`).
 */
function badgeIcon(v: unknown): string {
  const name = str(v, "`icon` as one of pill.icons", BADGE_MOST.icon);
  return ICON_NAMES.includes(name) ? name : bad(`\`icon\` as one of the ${ICON_NAMES.length} sidebar icons (${ICON_NAMES.join(", ")})`);
}

/**
 * A menu's lines: each item by the fields named here alone, and "-" for a rule. A rule that parts nothing (first, last,
 * or after another) is left out. `checked` and `hint` are taken only as what they are said to be, and a longer hint is
 * cut: a View that had such a key of its own before they meant anything still opens its menu.
 */
function menuLines(given: unknown[]): MenuLine[] {
  const out: MenuLine[] = [];
  for (const it of given) {
    if (it === "-") {
      if (out.length && out[out.length - 1] !== "-") out.push("-");
      continue;
    }
    const i = isObj(it) ? it : bad("menu items as { id, label }");
    const hint = typeof i.hint === "string" ? Array.from(oneLine(i.hint)).slice(0, MENU_HINT_MOST).join("").trim() : "";
    out.push({
      id: str(i.id, "a menu item id", 80),
      label: str(i.label, "a menu item label", 80),
      ...(i.danger === true ? { danger: true } : {}),
      ...(i.disabled === true ? { disabled: true } : {}),
      ...(typeof i.checked === "boolean" ? { checked: i.checked } : {}),
      ...(hint ? { hint } : {}),
    });
  }
  if (out[out.length - 1] === "-") out.pop();
  return out.length ? out : bad("a menu with an item to choose");
}

/** A menu's anchor: four finite numbers and nothing else of it, or null. */
function menuAnchor(v: unknown): MenuAnchor | null {
  if (!isObj(v)) return null;
  const { x, y, w, h } = v;
  const four = [x, y, w, h].every((n) => typeof n === "number" && Number.isFinite(n));
  return four ? { x: x as number, y: y as number, w: Math.max(0, w as number), h: Math.max(0, h as number) } : null;
}

/** The options of `pill.data.list` and `pill.data.subscribe`: `{ filter?, sort?, limit?, fields? }`, nothing else. */
function dataQuery(v: unknown): DataQuery {
  const q = objOr(v);
  only(q, ["filter", "sort", "limit", "fields"], "options");
  const limit = q.limit === undefined ? undefined : typeof q.limit === "number" && Number.isInteger(q.limit) && q.limit > 0 && q.limit <= 10000 ? q.limit : bad("`limit` from 1 to 10000");
  const sort = q.sort === undefined ? undefined : typeof q.sort === "string" || (Array.isArray(q.sort) && q.sort.every((s) => typeof s === "string")) ? (q.sort as string | string[]) : bad("`sort` as a field or fields");
  const filter = q.filter === undefined ? undefined : isObj(q.filter) ? q.filter : bad("`filter` as an object");
  const fields = q.fields === undefined ? undefined : Array.isArray(q.fields) && q.fields.length > 0 && q.fields.length <= DATA_FIELDS_MOST && q.fields.every((f) => isStr(f, 64) && f.trim() === f) ? (q.fields as string[]) : bad(`\`fields\` as 1 to ${DATA_FIELDS_MOST} keys of a row`);
  return { ...(filter ? { filter } : {}), ...(sort ? { sort } : {}), ...(limit ? { limit } : {}), ...(fields ? { fields } : {}) };
}

const PURE_NUMBER = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$/;

/** One CSV cell: a spreadsheet never reads it as a formula (RFC 4180 quoting; `'` before `= + @ \t \r` and a `-` that is not a number). */
export function csvCell(v: unknown): string {
  let s: string;
  if (v === null || v === undefined) s = "";
  else if (typeof v === "number") return Number.isFinite(v) ? String(v) : "";
  else if (typeof v === "boolean") return v ? "true" : "false";
  else if (typeof v === "bigint") return String(v);
  else if (typeof v === "string") s = v;
  else {
    try {
      s = JSON.stringify(v) ?? "";
    } catch {
      s = String(v);
    }
  }
  const first = s.charAt(0);
  if (first === "=" || first === "+" || first === "@" || first === "\t" || first === "\r" || (first === "-" && !PURE_NUMBER.test(s))) s = `'${s}`;
  return /[",\r\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
}

/** Rows as CSV text (RFC 4180: CRLF between rows), every cell made safe to open in a spreadsheet. */
export function toCsv(rows: readonly (readonly unknown[])[]): string {
  return rows.map((r) => r.map(csvCell).join(",")).join("\r\n") + (rows.length ? "\r\n" : "");
}

/**
 * `pill.export.csv`'s `rows`, as lists: a list of lists as it is, or a list of plain objects as a header row (every key
 * the rows name, in the order first named) and a row of each one's values (a key it lacks is an empty cell). An empty
 * list is no rows. Anything else (a mix, an object row naming no key at all, too many rows) is `null`.
 */
export function csvRows(v: unknown, most = CSV_ROWS_MOST): unknown[][] | null {
  if (!Array.isArray(v) || v.length > most) return null;
  if (v.every(Array.isArray)) return v as unknown[][];
  if (!v.every(isObj)) return null;
  const header: string[] = [];
  const seen = new Set<string>();
  for (const row of v as Record<string, unknown>[])
    for (const k of Object.keys(row))
      if (!seen.has(k)) {
        seen.add(k);
        header.push(k);
      }
  if (!header.length) return null;
  return [header, ...(v as Record<string, unknown>[]).map((row) => header.map((k) => (Object.prototype.hasOwnProperty.call(row, k) ? row[k] : null)))];
}

/** UTF-8 bytes of `s` (checked only once its length in characters is within the most). */
function utf8Bytes(s: string): number {
  return new TextEncoder().encode(s).length;
}

/** A file name the app can save a CSV under: no folders, no `..`, no control characters, ending in `.csv`. */
export function safeCsvFilename(name: unknown): string {
  let base = (typeof name === "string" ? name : "")
    .replace(/[\u0000-\u001f\u007f-\u009f]/g, "")
    .replace(/[\\/]+/g, "-")
    .replace(/[<>:"|?*]/g, "-")
    .replace(/\.{2,}/g, ".")
    .trim()
    .replace(/\.csv$/i, "")
    .replace(/^[.\s-]+/, "")
    .replace(/[.\s]+$/, "");
  if (base.length > 116) base = base.slice(0, 116).replace(/[.\s]+$/, "");
  return base ? `${base}.csv` : "export.csv";
}

/** Which app method a call reaches, with its arguments checked. A method the app does not have is `unsupported`. */
/** The refusal of a member-scoped store call to an app whose hub keeps no member-scoped store. */
export const MEMBER_STORE_UNSUPPORTED = "this hub does not support member-scoped View storage yet";

/** A store call's scope, refused when it is the member's and the hub keeps no member-scoped store. */
function scopeFor(o: Record<string, unknown>, memberStore: boolean): StoreScope | undefined {
  const scope = scopeOf(o);
  if (scope === "member" && !memberStore) throw new Refusal("unsupported", MEMBER_STORE_UNSUPPORTED);
  return scope;
}

/** The refusal of `pill.auth` by an app whose hub keeps no member's sign-ins for Views. */
export const PAGE_AUTH_UNSUPPORTED = "this hub does not keep sign-ins for Views yet";

/** A provider's name: 1 to 64 of `a-z`, `0-9`, `_` and `-`, starting with a letter or a digit (the hub's rule). */
const PROVIDER = /^[a-z0-9][a-z0-9_-]{0,63}$/;

function providerOf(v: unknown): string {
  return typeof v === "string" && PROVIDER.test(v) ? v : bad("a provider (1 to 64 of a-z, 0-9, `_` and `-`)");
}

/** `scope` of a `pill.auth` call's options: `"page"` (the default) or `"workspace"`. */
function authScopeOf(o: Record<string, unknown>): AuthScope {
  const s = o.scope;
  if (s === undefined) return "page";
  return s === "page" || s === "workspace" ? s : bad('`scope` as "page" or "workspace"');
}

/** Unicode's invisible and direction-changing characters: a View's words for the sheet never hide or reorder text. */
const BIDI_FORMAT = /[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/g;

/** A View's words for the sheet (`label`, `hint`) as text alone: no invisible or direction-changing characters. */
export function plainWords(v: string): string {
  return v.replace(BIDI_FORMAT, "").trim();
}

/** Words on one line: control characters and direction overrides taken out, runs of space made one. */
export function oneLine(v: string): string {
  return plainWords(v.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ")).replace(/ {2,}/g, " ");
}

/** A block of text: its lines kept (tabs and newlines), every other control character and direction override gone. */
export function textBlock(v: string): string {
  return plainWords(v.replace(/\r\n?/g, "\n").replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g, ""));
}

/** A sign-in page the sheet may link to: an `https://` address with a host, nothing else (no `javascript:`, no `http:`). */
export function httpsUrl(v: unknown): string {
  if (typeof v !== "string" || v.length > 2000) bad("`loginUrl` as an https:// address");
  let url: URL;
  try {
    url = new URL(v);
  } catch {
    return bad("`loginUrl` as an https:// address");
  }
  if (url.protocol !== "https:" || !url.hostname || url.username || url.password) bad("`loginUrl` as an https:// address");
  return url.href;
}

/** What no address may hold as given: space, a backslash, or a character that is not seen (control, format, unassigned). */
const UNSEEN = /[\s\\\p{C}]/u;

/**
 * A web page a View asks to open (`pill.open({ kind: "url" })`), as the browser reads it: `https://` alone, no name or
 * password in it, `OPEN_URL_MOST` characters at most. What the member is asked about and what is opened is this answer,
 * all of it ASCII: a host in another script is its `xn--` form, never the letters it is drawn with. The hub's smoke check
 * (`sidebar_page_smoke.rs`) refuses the same in the same words.
 */
export function linkUrl(v: unknown): string {
  const what = `\`id\` as an https:// address of at most ${OPEN_URL_MOST} characters, with no space, name or password in it`;
  if (typeof v !== "string" || v.length > OPEN_URL_MOST || UNSEEN.test(v) || !/^https:\/\/[^/?#]/i.test(v) || /^https:\/\/[^/?#]*@/i.test(v)) return bad(what);
  let url: URL;
  try {
    url = new URL(v);
  } catch {
    return bad(what);
  }
  if (url.protocol !== "https:" || !url.hostname || url.username || url.password || url.href.length > OPEN_URL_MOST) return bad(what);
  return url.href;
}

/** The refusal of a web page with no press in the View behind it, or a second for one press. */
export const OPEN_NEEDS_PRESS = "a tap or a key press in the View behind each web page it opens";

/**
 * How a sign-in stands, as a View may be told it: only these fields, each checked, whatever the app answered (a token
 * in it, a field it added): `{ connected, provider, scope, kind?, account_label?, updated_at?, expires_at?, expired, version? }`.
 */
export function sanitizeAuthStatus(v: unknown, provider: string, scope: AuthScope): AuthStatus {
  const o = isObj(v) ? v : {};
  const at = (x: unknown) => (typeof x === "number" && Number.isFinite(x) && x >= 0 ? Math.floor(x) : undefined);
  const out = { connected: o.connected === true, provider, scope } as AuthStatus;
  if (typeof o.kind === "string" && (AUTH_KINDS as readonly string[]).includes(o.kind)) out.kind = o.kind as AuthKind;
  if (typeof o.account_label === "string" && o.account_label.trim()) out.account_label = o.account_label.replace(/[\u0000-\u001f\u007f-\u009f]/g, "").slice(0, 120);
  const updated = at(o.updated_at);
  if (updated !== undefined) out.updated_at = updated;
  const expires = at(o.expires_at);
  if (expires !== undefined) out.expires_at = expires;
  out.expired = o.expired === true;
  const version = at(o.version);
  if (version !== undefined) out.version = version;
  return out;
}

/** A contract call as a View made it, checked: or `null`, answered `invalid` without the app being asked. */
export interface ContractCall {
  slot: string;
  op: string;
  input: Record<string, unknown>;
  opts: ContractCallOpts;
  /** `list` reads; any other operation writes. */
  write: boolean;
}

/** A `key` or `expectedRev`: 1 to 128 characters, none a control character (a revision number is taken as its text). */
function contractToken(v: unknown): string | null {
  const t = typeof v === "number" && Number.isSafeInteger(v) && v >= 0 ? String(v) : v;
  return typeof t === "string" && t.length >= 1 && t.length <= CONTRACT_KEY_MOST && !/[\u0000-\u001f\u007f-\u009f]/.test(t) ? t : null;
}

/** The bytes of a value as JSON, or -1 when it is not JSON. */
function jsonBytes(v: unknown): number {
  try {
    const text = JSON.stringify(v);
    return typeof text === "string" ? new TextEncoder().encode(text).length : -1;
  } catch {
    return -1;
  }
}

/**
 * `pill.contract.call(slot, op, input?, opts?)`'s arguments, checked: a declared slot's name, an operation's name, an
 * object `input` of at most 64 KiB as JSON, and `opts` naming only `key` and `expectedRev`. A read (`list`) names
 * neither; a write names both.
 */
export function contractCall(a: readonly unknown[]): ContractCall | null {
  const [slot, op, rawInput, rawOpts] = a;
  if (typeof slot !== "string" || !CONTRACT_SLOT.test(slot) || typeof op !== "string" || !CONTRACT_OP.test(op)) return null;
  const input = rawInput === undefined || rawInput === null ? {} : isObj(rawInput) ? rawInput : null;
  if (!input) return null;
  const bytes = jsonBytes(input);
  if (bytes < 0 || bytes > CONTRACT_INPUT_MOST) return null;
  const o = rawOpts === undefined ? {} : isObj(rawOpts) ? rawOpts : null;
  if (!o || Object.keys(o).some((k) => k !== "key" && k !== "expectedRev")) return null;
  const write = op !== "list";
  const key = o.key === undefined ? undefined : contractToken(o.key);
  const expectedRev = o.expectedRev === undefined ? undefined : contractToken(o.expectedRev);
  if (key === null || expectedRev === null) return null;
  if (write ? key === undefined || expectedRev === undefined : key !== undefined || expectedRev !== undefined) return null;
  return { slot, op, input, opts: write ? { key, expectedRev } : {}, write };
}

/**
 * What a View is told of a contract call, whatever the app answered: `{ ok, data, rev }` or `{ ok: false, code,
 * retryAfterMs? }`. An answer that is neither is `unavailable` for a read, and `unknown_outcome` for a write (`write`):
 * it was sent and may have been taken, so it is never said as not done.
 */
export function contractResult(v: unknown, write = false): ContractResult {
  const o = isObj(v) ? v : null;
  if (o?.ok === true) return { ok: true, data: o.data === undefined ? null : o.data, rev: typeof o.rev === "string" ? o.rev : typeof o.rev === "number" && Number.isFinite(o.rev) ? String(o.rev) : null };
  const code = typeof o?.code === "string" && (CONTRACT_CODES as readonly string[]).includes(o.code) ? (o.code as ContractCode) : write ? "unknown_outcome" : "unavailable";
  const wait = o?.retry_after_ms ?? o?.retryAfterMs;
  return typeof wait === "number" && Number.isFinite(wait) && wait >= 0 ? { ok: false, code, retryAfterMs: Math.ceil(wait) } : { ok: false, code };
}

/** What a View's slot feed tells it: `{ seq, kind }` and nothing else (no row, no source). */
export function contractEvent(v: unknown): ContractEvent {
  const o = isObj(v) ? v : {};
  const seq = typeof o.seq === "number" && Number.isSafeInteger(o.seq) && o.seq >= 0 ? o.seq : 0;
  const kind = o.kind === "invalidate" || o.kind === "unavailable" ? o.kind : "reset";
  return { seq, kind };
}

/** The store's own tools, by either name, as `pill.call` reaches them. */
const STORE_TOOLS: readonly string[] = ["sidebar_page.store_set", "sidebar_page_store_set", "sidebar_page.store_get", "sidebar_page_store_get"];

function route(host: HostApi, m: CallName, a: unknown[], memberStore: boolean, pageAuth: boolean, pressed: () => boolean): () => unknown {
  const need = <F>(f: F | undefined, name: string): F => {
    if (!f) throw new Refusal("unsupported", `this app does not offer pill.${name}`);
    return f;
  };
  switch (m) {
    case "call": {
      const tool = str(a[0], "a tool name", 64);
      if (!/^[a-z][a-z0-9_.]*$/.test(tool)) bad("a tool name (letters, digits, `_` and `.`)");
      const args = objOr(a[1]);
      // A hub that keeps no member-scoped store drops `scope`: a member's own write would land in the shared store.
      if (!memberStore && STORE_TOOLS.includes(tool) && args.scope !== undefined && args.scope !== null && args.scope !== "page")
        throw new Refusal("unsupported", MEMBER_STORE_UNSUPPORTED);
      const f = need(host.call, "call");
      return () => f.call(host, tool, args);
    }
    case "data.list": {
      const c = str(a[0], "a collection name", 128);
      const o = dataQuery(a[1]);
      const f = need(host.data?.list, "data.list");
      return () => f.call(host.data, c, o);
    }
    case "files.list":
    case "files.read": {
      const node = str(a[0], "a node", 128);
      const path = str(a[1], "a path", 4096);
      const f = need(m === "files.list" ? host.files?.list : host.files?.read, m);
      return () => f.call(host.files, node, path);
    }
    case "files.pick": {
      const o = objOr(a[0]);
      only(o, ["accept", "multiple"], "options");
      const accept = o.accept === undefined ? undefined : Array.isArray(o.accept) && o.accept.every((x) => isStr(x, 128)) ? (o.accept as string[]) : bad("`accept` as a list of types");
      const f = need(host.files?.pick, "files.pick");
      return () => f.call(host.files, { ...(accept ? { accept } : {}), multiple: o.multiple === true });
    }
    case "actions.cached": {
      const name = str(a[0], "an action name", 128);
      const f = need(host.actions?.cached, m);
      return () => f.call(host.actions, name);
    }
    case "actions.run": {
      const name = str(a[0], "an action name", 128);
      const args = objOr(a[1]);
      const f = need(host.actions?.run, m);
      return () => f.call(host.actions, name, args);
    }
    case "store.get":
    case "store.delete": {
      const key = str(a[0], "a key", 256);
      const o = objOr(a[1]);
      only(o, ["scope"], "options");
      const scope = scopeFor(o, memberStore);
      const f = need(m === "store.get" ? host.store?.get : host.store?.delete, m);
      // Left out, the app is called exactly as before scopes.
      return () => (scope === undefined ? f.call(host.store, key) : f.call(host.store, key, { scope }));
    }
    case "store.set": {
      const key = str(a[0], "a key", 256);
      const o = objOr(a[2]);
      only(o, ["expectedRev", "scope"], "options");
      const expectedRev = o.expectedRev === undefined ? undefined : typeof o.expectedRev === "number" && Number.isInteger(o.expectedRev) && o.expectedRev >= 0 ? o.expectedRev : bad("`expectedRev` as a revision number");
      const scope = scopeFor(o, memberStore);
      const f = need(host.store?.set, m);
      return () => f.call(host.store, key, a[1], { ...(expectedRev === undefined ? {} : { expectedRev }), ...(scope === undefined ? {} : { scope }) });
    }
    case "auth.status":
    case "auth.disconnect": {
      if (!pageAuth) throw new Refusal("unsupported", PAGE_AUTH_UNSUPPORTED);
      const provider = providerOf(a[0]);
      const o = objOr(a[1]);
      only(o, ["scope"], "options");
      const scope = authScopeOf(o);
      const f = need(m === "auth.status" ? host.auth?.status : host.auth?.disconnect, m);
      return () => Promise.resolve(f.call(host.auth, provider, { scope })).then((v) => sanitizeAuthStatus(v, provider, scope));
    }
    case "auth.connect": {
      if (!pageAuth) throw new Refusal("unsupported", PAGE_AUTH_UNSUPPORTED);
      const provider = providerOf(a[0]);
      const o = isObj(a[1]) ? a[1] : bad("{ kind, scope?, label?, loginUrl?, hint? }");
      only(o, ["kind", "scope", "label", "loginUrl", "hint"], "options");
      const kind = typeof o.kind === "string" && (AUTH_KINDS as readonly string[]).includes(o.kind) ? (o.kind as AuthKind) : bad('`kind` as "api_key", "bearer", "oauth" or "cookies"');
      const scope = authScopeOf(o);
      const label = o.label === undefined ? undefined : plainWords(str(o.label, "`label` as 1 to 60 characters", 60));
      const loginUrl = o.loginUrl === undefined ? undefined : httpsUrl(o.loginUrl);
      const hint = o.hint === undefined ? undefined : plainWords(str(o.hint, "`hint` as 1 to 200 characters", 200));
      const f = need(host.auth?.connect, m);
      const opts = { kind, scope, ...(label ? { label } : {}), ...(loginUrl ? { loginUrl } : {}), ...(hint ? { hint } : {}) };
      return () => Promise.resolve(f.call(host.auth, provider, opts)).then((v) => sanitizeAuthStatus(v, provider, scope));
    }
    case "export.csv": {
      const o = isObj(a[0]) ? a[0] : bad("{ filename, rows }");
      only(o, ["filename", "rows"], "{ filename, rows }");
      const filename = safeCsvFilename(str(o.filename, "a filename", 200));
      const rows = csvRows(o.rows, CSV_ROWS_MOST) ?? bad(`\`rows\` as a list of at most ${CSV_ROWS_MOST} lists, or of objects naming their columns`);
      const f = need(host.export?.csv, m);
      return () => f.call(host.export, { filename, rows, csv: toCsv(rows) });
    }
    case "route.get": {
      const f = need(host.route?.get, m);
      return () => f.call(host.route);
    }
    case "route.set": {
      const p = isObj(a[0]) ? a[0] : bad("route params as an object");
      const names = Object.keys(p);
      if (names.length > ROUTE_KEYS_MOST) bad(`at most ${ROUTE_KEYS_MOST} route keys (not ${names.length})`);
      const params: Record<string, string> = {};
      for (const k of names) {
        const v = p[k];
        if (!/^[A-Za-z0-9_-]{1,40}$/.test(k)) bad("route keys of letters, digits, `_` and `-`");
        params[k] = typeof v === "string" ? v.slice(0, 400) : typeof v === "number" || typeof v === "boolean" ? String(v) : bad("route values as strings");
      }
      const f = need(host.route?.set, m);
      return () => f.call(host.route, params);
    }
    case "open": {
      const t = isObj(a[0]) ? a[0] : bad("{ kind, id }");
      const kind = str(t.kind, "a kind", 40);
      const target = { kind, id: kind === OPEN_URL ? linkUrl(t.id) : str(t.id, "an id", 200) };
      const f = need(host.open, m);
      // Never on its own: one web page for each press in the View, whatever else the app then holds it to.
      if (kind === OPEN_URL && !pressed()) bad(OPEN_NEEDS_PRESS);
      return () => f.call(host, target);
    }
    case "menu": {
      // A list of items, or `{ items, anchor? }`: the box it opens under. One that is not a box is passed over, as every
      // app before this one passed over any: the menu is then the host's sheet.
      const given = isObj(a[0]) ? (only(a[0], ["items", "anchor"], "{ items }"), a[0].items) : a[0];
      const items = Array.isArray(given) && given.length > 0 && given.length <= 40 ? (given as unknown[]) : bad("a list of 1 to 40 menu items");
      const lines = menuLines(items);
      const anchor = isObj(a[0]) ? menuAnchor(a[0].anchor) : null;
      const f = need(host.menu, m);
      return () => (anchor ? f.call(host, lines, anchor) : f.call(host, lines));
    }
    case "confirm": {
      const o = isObj(a[0]) ? a[0] : bad("{ title, body?, confirm?, danger? }");
      // `confirmLabel` is taken for `confirm` when `confirm` is left out. Words alone, or left out when none are left
      // (`" "`): the host's sheet then says its own "OK", never a blank action button.
      const label = o.confirm === undefined ? o.confirmLabel : o.confirm;
      const words = label === undefined ? "" : plainWords(str(label, "a confirm label", 40));
      const opts = {
        title: str(o.title, "a title", 120),
        ...(o.body === undefined ? {} : { body: str(o.body, "a body", 1000) }),
        ...(words ? { confirm: words } : {}),
        ...(o.danger === true ? { danger: true } : {}),
      };
      const f = need(host.confirm, m);
      return () => f.call(host, opts);
    }
    case "select": {
      const o = isObj(a[0]) ? a[0] : bad("{ options }");
      const options = Array.isArray(o.options) && o.options.length > 0 && o.options.length <= 500 ? o.options : bad("1 to 500 options");
      const opts = {
        ...(o.title === undefined ? {} : { title: str(o.title, "a title", 120) }),
        options: options.map((x) => {
          const i = isObj(x) ? x : bad("options as { id, label }");
          return { id: str(i.id, "an option id", 200), label: str(i.label, "an option label", 200) };
        }),
        multiple: o.multiple === true,
      };
      const f = need(host.select, m);
      return () => f.call(host, opts);
    }
    case "badge.set": {
      const o = isObj(a[0]) ? a[0] : bad("a badge as { count?, tone?, icon?, label? }");
      only(o, ["count", "tone", "icon", "label"], "a badge");
      const M = BADGE_MOST;
      const badge: BadgeOpts = {};
      if (o.count !== undefined) badge.count = typeof o.count === "number" && Number.isInteger(o.count) && o.count >= 0 && o.count <= M.count ? o.count : bad(`\`count\` as a whole number from 0 to ${M.count}`);
      if (o.tone !== undefined) badge.tone = o.tone === "attention" || o.tone === "neutral" ? o.tone : bad('`tone` as "attention" or "neutral"');
      if (o.icon !== undefined) badge.icon = o.tone === "neutral" ? bad("no `icon` in a neutral badge") : badgeIcon(o.icon);
      const label = o.label === undefined ? "" : plainWords(str(o.label, `\`label\` as 1 to ${M.label} characters`, M.label));
      if (label) badge.label = label;
      const f = need(host.badge?.set, m);
      return () => f.call(host.badge, badge);
    }
    case "badge.clear": {
      const f = need(host.badge?.clear, m);
      return () => f.call(host.badge);
    }
    case "clipboard.write": {
      const text = typeof a[0] === "string" && a[0].length > 0 && a[0].length <= CLIPBOARD_BYTES_MOST && utf8Bytes(a[0]) <= CLIPBOARD_BYTES_MOST ? a[0] : bad("text of 1 byte to 256 KiB");
      const clip = host.clipboard;
      // No clipboard in this app: not copied, never refused. A copy the host fails is not copied either.
      if (!clip || typeof clip.write !== "function") return () => false;
      return () =>
        Promise.resolve()
          .then(() => clip.write.call(clip, text))
          .then((v) => v === true, () => false);
    }
    case "contract.call":
      // Answered by the bridge itself (`Bridge.contractCall`): its caps are the mount's.
      throw new Refusal("unsupported", "pill.contract.call is answered by the bridge");
    case "discuss": {
      const o = isObj(a[0]) ? a[0] : bad("a brief as { title, subject?, kind?, facts?, instruction?, prompt?, context? }");
      only(o, ["title", "subject", "kind", "facts", "instruction", "prompt", "context"], "a brief");
      const M = DISCUSS_MOST;
      // One line each (control characters and direction overrides gone); `instruction` and `context` keep their lines.
      const line = (v: unknown, what: string, most: number) => oneLine(str(v, what, most)) || bad(what);
      const text = (v: unknown, what: string, most: number) => textBlock(str(v, what, most)) || bad(what);
      const brief: DiscussBrief = { title: line(o.title, `\`title\` as 1 to ${M.title} characters`, M.title) };
      if (o.subject !== undefined) brief.subject = line(o.subject, `\`subject\` as 1 to ${M.subject} characters`, M.subject);
      if (o.kind !== undefined) brief.kind = line(o.kind, `\`kind\` as 1 to ${M.kind} characters`, M.kind);
      if (o.facts !== undefined) {
        const list = Array.isArray(o.facts) && o.facts.length <= M.facts ? (o.facts as unknown[]) : bad(`\`facts\` as at most ${M.facts} [label, value] pairs`);
        const what = `fact labels and values of 1 to ${M.fact} characters`;
        brief.facts = list.map((p) => {
          const pair = Array.isArray(p) && p.length === 2 ? p : bad("each fact as a [label, value] pair");
          return [line(pair[0], what, M.fact), line(pair[1], what, M.fact)] as [string, string];
        });
      }
      if (o.instruction !== undefined) brief.instruction = text(o.instruction, `\`instruction\` as 1 to ${M.instruction} characters`, M.instruction);
      if (o.prompt !== undefined) brief.prompt = line(o.prompt, `\`prompt\` as 1 to ${M.prompt} characters`, M.prompt);
      if (o.context !== undefined) brief.context = text(o.context, `\`context\` as 1 to ${M.context} characters`, M.context);
      const f = need(host.discuss, m);
      return () => f.call(host, brief);
    }
    case "toast": {
      const msg = str(a[0], "a message", 200);
      const act = a[1] === undefined ? undefined : isObj(a[1]) ? { label: str(a[1].label, "an action label", 40) } : bad("an action as { label }");
      const f = need(host.toast, m);
      return () => (act ? f.call(host, msg, act) : f.call(host, msg));
    }
  }
}

/** Which app feed a subscription opens, with its arguments checked; it returns the function that stops it. */
function feed(host: HostApi, m: FeedName, a: unknown[], emit: (v: unknown) => void, fail: (err: unknown) => void, memberStore: boolean, pageAuth: boolean): () => void {
  const need = <F>(f: F | undefined, name: string): F => {
    if (!f) throw new Refusal("unsupported", `this app does not offer pill.${name}.subscribe`);
    return f;
  };
  switch (m) {
    case "data": {
      const c = str(a[0], "a collection name", 128);
      const q = dataQuery(a[1]);
      // Refused after it opened (`fields` no row has, say): the feed ends, and the View is told why.
      return need(host.data?.subscribe, "data").call(host.data, c, q, emit, fail);
    }
    case "actions":
      return need(host.actions?.subscribe, "actions").call(host.actions, str(a[0], "an action name", 128), emit);
    case "store": {
      const o = objOr(a[0]);
      only(o, ["scope"], "options");
      const scope = scopeFor(o, memberStore);
      const f = need(host.store?.subscribe, "store");
      return scope === undefined ? f.call(host.store, emit) : f.call(host.store, emit, { scope });
    }
    case "route":
      return need(host.route?.subscribe, "route").call(host.route, emit as (p: Record<string, string>) => void);
    case "auth": {
      if (!pageAuth) throw new Refusal("unsupported", PAGE_AUTH_UNSUPPORTED);
      const provider = providerOf(a[0]);
      const o = objOr(a[1]);
      only(o, ["scope"], "options");
      const scope = authScopeOf(o);
      // Refused after it opened (the hub's first answer): the feed ends, and the View is told why.
      return need(host.auth?.subscribe, "auth").call(host.auth, provider, { scope }, (v: unknown) => emit(sanitizeAuthStatus(v, provider, scope)), fail);
    }
    case "contract": {
      const slot = typeof a[0] === "string" && CONTRACT_SLOT.test(a[0]) ? a[0] : bad("a slot's name");
      // `{ seq, kind }` alone, whatever the app passed on.
      return need(host.contract?.subscribe, "contract").call(host.contract, slot, (v: unknown) => emit(contractEvent(v)));
    }
  }
}

export interface BridgeOpts {
  token: string;
  /** The mounted frame's window now (null once it is gone). Only its `hello` is heard. */
  source: () => unknown;
  host: HostApi;
  clock?: Clock;
  readyMs?: number;
  coalesceMs?: number;
  /** The frame's channel is open: the Page's bootstrap ran. */
  onHello?: () => void;
  onReady?: () => void;
  onFault?: (f: Fault) => void;
  onError?: (e: PageError) => void;
  onDirty?: (dirty: boolean) => void;
  onScroll?: (y: number) => void;
  onPicked?: (p: Omit<Picked, "route" | "errors"> | null) => void;
  onLeave?: () => void;
  /** The frame's bootstrap vouched, as asked (`vouch`), that the document the frame loaded is its own: finished and never reset. */
  onLoaded?: () => void;
  /**
   * The frame's bootstrap says its document was reset (`document.open()`: the page and the bootstrap's own listeners
   * wiped), unasked as it sees it or as its answer to `vouch`. The document the app made is gone.
   */
  onReset?: () => void;
  /** The member's own `window.localStorage` for this View, as the frame was given it (sandbox.ts `lsSnapshot`). */
  localStorage?: Record<string, string>;
  /**
   * Whether the hub keeps a member-scoped store (`Pill.hasFeature("sidebar_page_member_store")`). True when left out.
   * False: nothing is written to or followed in `host.store` with `{ scope: "member" }` (the View's `localStorage`
   * stays in its frame), and `pill.store` calls with `{ scope: "member" }` are refused: an older hub would drop the
   * scope and keep the member's own state in the View's shared store.
   */
  memberStore?: boolean;
  /** The View's id: a store change naming another View's is never this one's. */
  pageId?: string;
  /**
   * Whether the hub keeps the member's sign-ins for Views (`Pill.hasFeature("sidebar_page_auth")`). True when left
   * out. False: every `pill.auth` call and feed is refused (`unsupported`), whatever the app offers.
   */
  pageAuth?: boolean;
}

/** The most `localStorage` writes a mount sends at once, as a burst (a click, a toggle). */
export const LS_BURST = 12;
/** After the burst: one write more every this many ms (two a second). Writes to a key held meanwhile are merged. */
export const LS_REFILL_MS = 500;

/** The most ops one `ls` or `ls_sync` message carries. */
const LS_OPS_MOST = 1000;
/** How many of its own writes per key the bridge remembers, to know them when they come back. */
const LS_SENT_KEPT = 16;

const lsKeyOk = (k: unknown): k is string => {
  if (typeof k !== "string" || k.length < 1 || k.length > 120) return false;
  for (let i = 0; i < k.length; i++) {
    const c = k.charCodeAt(i);
    if (c < 0x20 || (c >= 0x7f && c <= 0x9f)) return false;
  }
  return true;
};

/** `localStorage` ops as a frame or the app sends them, checked: anything else is dropped. */
export function lsOps(v: unknown): LsOp[] {
  if (!Array.isArray(v)) return [];
  const out: LsOp[] = [];
  for (const raw of v.slice(0, LS_OPS_MOST)) {
    const op = raw as Record<string, unknown> | null;
    if (!op || typeof op !== "object") continue;
    if (op.op === "clear") out.push({ op: "clear" });
    else if (op.op === "set" && lsKeyOk(op.k) && typeof op.v === "string") out.push({ op: "set", k: op.k, v: op.v });
    else if (op.op === "remove" && lsKeyOk(op.k)) out.push({ op: "remove", k: op.k });
  }
  return out;
}

interface Open {
  stop: () => void;
  held: unknown[] | null;
  last: { v: unknown } | null;
  /**
   * A store feed's changes held, the newest per key, in the order each key was first heard: a change is one key's own
   * (never the whole store), so one key's change is never dropped for another's. A change naming no key is held on its
   * own, never merged.
   */
  keyed: Map<unknown, unknown> | null;
  timer: unknown;
  /** Every value delivered, held together (data patches, a slot's events), never only the latest. */
  data: boolean;
  /** A slot's feed (`pill.contract.subscribe`), counted against `CONTRACT_FEEDS_MOST`. */
  contract: boolean;
}

export class Bridge {
  readonly errors = new Ring<PageError>(ERRORS_KEPT);
  readonly console = new Ring<PageError>(CONSOLE_KEPT);
  private readonly clock: Clock;
  private readonly feeds = new Map<number, Open>();
  private readyTimer: unknown = null;
  private revoked = false;
  private readied = false;
  private picking = false;
  private port: PortLike | null = null;
  private greeted = false;
  /** The latest pushes made before the frame's channel opened, sent as it opens. */
  private early: { tokens: Record<string, unknown> | null; pick: boolean | null; vouch: boolean; customize: string | null } = { tokens: null, pick: null, vouch: false, customize: null };
  /** The app asked the bootstrap to vouch for its document and has not heard `loaded` yet. */
  private vouching = false;
  /** The View's `localStorage` as the member's store holds it, as far as this mount knows. */
  private readonly ls = new Map<string, string>();
  /** This mount's own writes per key, newest last (`null`: removed), to know each when it comes back. */
  private readonly lsSent = new Map<string, (string | null)[]>();
  /** The writes, one after another, in the order the frame made them. */
  private lsChain: Promise<unknown> = Promise.resolve();
  /** Writes held by the rate (`LS_BURST`, `LS_REFILL_MS`), the newest value per key: sent in order as it allows. */
  private readonly lsDirty = new Map<string, string | null>();
  private lsTokens = LS_BURST;
  /** Keys the frame was told a change of (another device's, a read back, the app's push), since its own last write of each. */
  private readonly lsTold = new Set<string>();
  /**
   * Keys the frame wrote after it was told a change of them: the frame may have taken the change after its own write
   * left it, so the echo of that write is told to it even when this mount's copy holds it already.
   */
  private readonly lsRetell = new Set<string>();
  /** Per key, moved on by every change this mount takes (the frame's, the hub's, the app's): a read back older than one is dropped. */
  private readonly lsGen = new Map<string, number>();
  private lsRefilled = 0;
  private lsTimer: unknown = null;
  private lsStop: (() => void) | null = null;
  /** Another device's changes heard before the frame's channel opened, sent as it opens. */
  private lsEarly: LsOp[] = [];
  /** Contract reads under way (`CONTRACT_READS_MOST`), and the slots with a write under way (one each). */
  private contractReads = 0;
  private readonly contractWrites = new Set<string>();
  /** When the member last pressed in the View, until a web page is opened for it; null: no press, or that one is spent. */
  private pressedAt: number | null = null;

  constructor(private readonly o: BridgeOpts) {
    this.clock = o.clock ?? realClock;
    this.lsRefilled = this.clock.now();
    for (const [k, v] of Object.entries(o.localStorage ?? {})) if (lsKeyOk(k) && typeof v === "string") this.ls.set(k, v);
    // Another device's writes to this View's `localStorage`, as they come (only from a hub that keeps them apart).
    const store = o.host.store;
    if (store?.subscribe && this.memberStore) {
      try {
        const stop = store.subscribe.call(store, (c: unknown) => this.lsHeard(c), { scope: "member" });
        this.lsStop = typeof stop === "function" ? stop : null;
      } catch {
        /* the app's own: the View still has its copy, unsynced */
      }
    }
  }

  /** Starts the wait for `pill.ready()`; the fallback shows if it does not come in time. */
  arm(): void {
    if (this.revoked || this.readied || this.readyTimer !== null) return;
    this.readyTimer = this.clock.set(() => {
      this.readyTimer = null;
      if (this.revoked || this.readied) return;
      const errors = this.errors.latest(10);
      this.o.onFault?.(errors.length ? { kind: "crash", errors } : { kind: "timeout", errors });
    }, this.o.readyMs ?? READY_MS);
  }

  get alive(): boolean {
    return !this.revoked;
  }

  get ready(): boolean {
    return this.readied;
  }

  /** Whether the frame's channel is open. */
  get connected(): boolean {
    return this.port !== null;
  }

  /**
   * A message the app's window heard. Only the frame's one `hello` is taken: from the mounted frame, with the token
   * and a port. Returns whether it was taken.
   */
  handle(e: { source: unknown; data: unknown; ports?: readonly unknown[] }): boolean {
    if (this.revoked || this.greeted) return false;
    const src = this.o.source();
    if (!src || e.source !== src) return false;
    const d = e.data as Record<string, unknown> | null;
    if (!d || typeof d !== "object" || d.t !== "hello" || d.pill !== this.o.token) return false;
    const port = e.ports && e.ports.length === 1 ? (e.ports[0] as PortLike) : null;
    if (!port || typeof port.postMessage !== "function" || typeof port.close !== "function") return false;
    this.greeted = true;
    this.port = port;
    port.onmessage = (ev) => this.take(ev.data);
    port.start?.();
    const { tokens, pick, vouch, customize } = this.early;
    this.early = { tokens: null, pick: null, vouch: false, customize: null };
    if (tokens) this.send({ ...tokens, t: "tokens" });
    if (customize !== null) this.send({ t: "customize", text: customize });
    if (pick !== null) this.send({ t: "pick", on: pick });
    if (vouch) this.send({ t: "vouch" });
    const lsEarly = this.lsEarly;
    this.lsEarly = [];
    if (lsEarly.length) this.send({ t: "ls_sync", ops: lsEarly });
    this.o.onHello?.();
    return true;
  }

  /** A message over the frame's channel. */
  private take(data: unknown): void {
    if (this.revoked) return;
    const d = data as Record<string, unknown> | null;
    if (!d || typeof d !== "object" || typeof d.t !== "string") return;
    switch (d.t) {
      case "call":
        this.call(d.id, d.m, d.a);
        break;
      case "sub":
        this.subscribe(d.id, d.m, d.a);
        break;
      case "unsub":
        if (typeof d.id === "number") this.unsubscribe(d.id);
        break;
      case "ready":
        if (!this.readied) {
          this.readied = true;
          if (this.readyTimer !== null) this.clock.clear(this.readyTimer);
          this.readyTimer = null;
          this.o.onReady?.();
        }
        break;
      case "error": {
        const err: PageError = { at: this.clock.now(), kind: d.kind === "rejection" ? "rejection" : "error", message: cut(d.message), ...(d.stack ? { stack: cut(d.stack, 4000) } : {}) };
        this.errors.push(err);
        this.o.onError?.(err);
        break;
      }
      case "console": {
        const level = d.level === "error" || d.level === "warn" ? d.level : "log";
        const line: PageError = { at: this.clock.now(), kind: "console", level, message: cut(d.message) };
        this.console.push(line);
        if (level === "error") this.errors.push(line);
        break;
      }
      case "dirty":
        this.o.onDirty?.(d.dirty === true);
        break;
      case "scroll":
        if (typeof d.y === "number" && Number.isFinite(d.y)) this.o.onScroll?.(Math.max(0, Math.round(d.y)));
        break;
      case "picked":
        // Only an answer to the app's own Pick: a Page cannot make one up.
        if (!this.picking) break;
        this.picking = false;
        this.o.onPicked?.(typeof d.selector === "string" && d.selector ? pickedOf(d) : null);
        break;
      case "ls":
        this.lsWrite(lsOps(d.ops));
        break;
      case "leave":
        this.o.onLeave?.();
        break;
      case "press":
        this.pressedAt = this.clock.now();
        break;
      case "loaded":
        // Only an answer to the app's own ask: a Page cannot make one up, and the bootstrap says it only when asked.
        if (!this.vouching) break;
        this.vouching = false;
        this.o.onLoaded?.();
        break;
      case "reset":
        this.o.onReset?.();
        break;
    }
  }

  /** The View's `localStorage` as this mount knows the member's store holds it (what a reload starts from). */
  lsSnapshot(): Record<string, string> {
    return Object.fromEntries(this.ls);
  }

  /**
   * Another device's changes to this View's `localStorage`, pushed by the app (as `store.subscribe` would tell
   * them): kept, and sent to the frame, which fires `storage` for each. What it holds already is passed over.
   */
  syncLocalStorage(ops: unknown): void {
    if (this.revoked) return;
    const changed: LsOp[] = [];
    for (const op of lsOps(ops)) {
      if (op.op === "clear") {
        if (!this.ls.size) continue;
        for (const k of this.ls.keys()) {
          this.lsMoved(k);
          this.lsTold.add(k);
        }
        this.ls.clear();
        changed.push(op);
      } else if (op.op === "set") {
        if (this.ls.get(op.k) === op.v) continue;
        this.lsMoved(op.k);
        this.lsTold.add(op.k);
        this.ls.set(op.k, op.v);
        changed.push(op);
      } else {
        if (!this.ls.has(op.k)) continue;
        this.lsMoved(op.k);
        this.lsTold.add(op.k);
        this.ls.delete(op.k);
        changed.push(op);
      }
    }
    if (changed.length) this.lsTell(changed);
  }

  /** The frame changed `k`: told a change of it since its last own write, the frame may have taken that change after this write left it. */
  private lsWrote(k: string): void {
    this.lsMoved(k);
    if (this.lsTold.delete(k)) this.lsRetell.add(k);
  }

  /** A change of `k` taken: a read back of `k` started before it is older. */
  private lsMoved(k: string): void {
    this.lsGen.set(k, (this.lsGen.get(k) ?? 0) + 1);
  }

  /** Sent to the frame now, or as its channel opens. */
  private lsTell(ops: LsOp[]): void {
    if (this.port) this.send({ t: "ls_sync", ops });
    else this.lsEarly.push(...ops);
  }

  /** What the frame wrote: the member's store is written to match, in order, only where it differs. */
  private lsWrite(ops: LsOp[]): void {
    for (const op of ops) {
      if (op.op === "clear") {
        for (const k of Array.from(this.ls.keys())) {
          this.lsWrote(k);
          this.lsPut(k, null);
        }
        this.ls.clear();
      } else if (op.op === "set") {
        if (this.ls.get(op.k) === op.v) continue;
        this.lsWrote(op.k);
        this.ls.set(op.k, op.v);
        this.lsPut(op.k, op.v);
      } else {
        if (!this.ls.has(op.k)) continue;
        this.lsWrote(op.k);
        this.ls.delete(op.k);
        this.lsPut(op.k, null);
      }
    }
  }

  /** Whether this mount writes the View's `localStorage` to the member's store at all, and can write `v`. */
  private lsWritable(v: string | null): boolean {
    const store = this.o.host.store;
    return this.memberStore && !!store && !!(v === null ? store.delete : store.set);
  }

  /**
   * One write to the member's own store: held as the newest value of its key, and sent as the rate allows (a burst of
   * `LS_BURST`, then one every `LS_REFILL_MS`). A key written again while held is sent once, with its last value.
   */
  private lsPut(k: string, v: string | null): void {
    if (!this.lsWritable(v)) return;
    this.lsDirty.set(k, v);
    this.lsDrain();
  }

  /** Sends what the rate allows now, and waits for the next write's turn if more is held. */
  private lsDrain(): void {
    const now = this.clock.now();
    this.lsTokens = Math.min(LS_BURST, this.lsTokens + Math.max(0, now - this.lsRefilled) / LS_REFILL_MS);
    this.lsRefilled = now;
    while (this.lsDirty.size && this.lsTokens >= 1) {
      const [k, v] = this.lsDirty.entries().next().value as [string, string | null];
      this.lsDirty.delete(k);
      this.lsTokens -= 1;
      this.lsSend(k, v);
    }
    if (this.lsDirty.size && this.lsTimer === null) {
      const wait = Math.max(1, Math.ceil((1 - this.lsTokens) * LS_REFILL_MS));
      this.lsTimer = this.clock.set(() => {
        this.lsTimer = null;
        this.lsDrain();
      }, wait);
    }
  }

  /** One write, after every one before it. A refused one is noted, never thrown, and the key read back. */
  private lsSend(k: string, v: string | null): void {
    const store = this.o.host.store;
    const del = store?.delete;
    const put = store?.set;
    if (!store || (v === null ? !del : !put)) return;
    const sent = this.lsSent.get(k) ?? [];
    sent.push(v);
    if (sent.length > LS_SENT_KEPT) sent.splice(0, sent.length - LS_SENT_KEPT);
    this.lsSent.set(k, sent);
    const key = LS_PREFIX + k;
    this.lsChain = this.lsChain
      .then(() => (v === null ? del?.call(store, key, { scope: "member" }) : put?.call(store, key, v, { scope: "member" })))
      .catch((err: unknown) => {
        // Never written: it will not come back, so it is not looked for.
        const kept = this.lsSent.get(k);
        const at = kept ? kept.lastIndexOf(v) : -1;
        if (kept && at >= 0) kept.splice(at, 1);
        // A newer write of the key, sent after this one, is what the store will hold: no read back. Older ones still
        // looked for (a write that changed nothing never comes back, nor one sent while the line was down) do not
        // stop it.
        const newer = !!kept && at >= 0 && kept.length > at;
        if (kept && !kept.length) this.lsSent.delete(k);
        const e = err as { message?: unknown } | null;
        this.console.push({ at: this.clock.now(), kind: "console", level: "warn", message: cut(`localStorage \`${k}\` was not kept: ${typeof e?.message === "string" ? e.message : String(err)}`, 500) });
        if (!newer) this.lsReconcile(k);
      });
  }

  /**
   * After a refused write: the key read back from the member's store, and the View told what it holds, so the frame
   * and this mount never keep a value the store refused. Not while a newer write of the key is held or on its way.
   */
  private lsReconcile(k: string): void {
    const store = this.o.host.store;
    const get = store?.get;
    if (!store || !get || this.lsDirty.has(k)) return;
    // Read back as of now: any change of `k` this mount takes before the answer is newer than it.
    const gen = this.lsGen.get(k) ?? 0;
    Promise.resolve()
      .then(() => get.call(store, LS_PREFIX + k, { scope: "member" }))
      .then(
        (got) => {
          if (this.revoked || this.lsDirty.has(k) || (this.lsGen.get(k) ?? 0) !== gen) return;
          const raw = got && typeof got === "object" && "value" in got ? (got as { value: unknown }).value : got;
          const v = typeof raw === "string" ? raw : raw === null || raw === undefined ? null : undefined;
          if (v !== undefined) this.lsApply(k, v);
        },
        () => {
          /* not read: the next change of the key puts it right */
        },
      );
  }

  /** What the member's store holds for `k` now: kept, and told to the frame if it differs. */
  private lsApply(k: string, v: string | null): void {
    if (this.revoked) return;
    const had = this.ls.has(k) ? (this.ls.get(k) as string) : null;
    if (had === v) return;
    if (v === null) this.ls.delete(k);
    else this.ls.set(k, v);
    this.lsTold.add(k);
    this.lsTell([v === null ? { op: "remove", k } : { op: "set", k, v }]);
  }

  /**
   * A change of the member's own store, as the app's `store.subscribe` hears it (`scope: "member"` alone, this View's
   * alone). Every change the store made is passed on, so the frame ends on what the store holds; its newest own
   * write only when the copy here changes or another change of the key crossed the frame's write on the port
   * (`lsRetell`); never one of this mount's own writes it has written over since (the newer one is still to come
   * back), nor a key with a newer write of this mount's still held (that write is what the store will hold). The
   * frame passes over a value it holds and a key it has a write of its own for.
   */
  private lsHeard(change: unknown): void {
    if (this.revoked || !this.memberStore) return;
    const c = change as StoreChange | null;
    if (!c || typeof c !== "object" || typeof c.key !== "string" || !c.key.startsWith(LS_PREFIX)) return;
    if (c.scope !== "member") return;
    if (this.o.pageId && c.page !== undefined && c.page !== this.o.pageId) return;
    const k = c.key.slice(LS_PREFIX.length);
    if (!lsKeyOk(k)) return;
    const v = c.removed === true || c.value === null || c.value === undefined ? null : typeof c.value === "string" ? c.value : undefined;
    if (v === undefined) return;
    this.lsMoved(k);
    const sent = this.lsSent.get(k);
    const at = sent ? sent.indexOf(v) : -1;
    if (sent && at >= 0) {
      const newest = at === sent.length - 1;
      sent.splice(0, at + 1);
      if (!sent.length) this.lsSent.delete(k);
      if (!newest || this.lsDirty.has(k)) return;
      // Its newest own write, as the store holds it now. Told to the frame when this mount's copy held something
      // else, or when the frame was told a change of the key and then wrote it (the change may have crossed its own
      // write on the way, and the frame taken it after). Otherwise not: a write of the frame's still on the port
      // would be answered with its own older value.
      const had = this.ls.has(k) ? (this.ls.get(k) as string) : null;
      if (v === null) this.ls.delete(k);
      else this.ls.set(k, v);
      if (had !== v || this.lsRetell.delete(k)) this.lsTell([v === null ? { op: "remove", k } : { op: "set", k, v }]);
      return;
    }
    if (this.lsDirty.has(k)) return;
    this.lsApply(k, v);
  }

  /** Pushes how the app is drawn now (Dark / Light, frame, pointer, safe area, keyboard). */
  tokens(msg: { mode: string; frame: string; pointer: string; vars: Record<string, string> }): void {
    if (this.revoked) return;
    if (!this.port) {
      this.early.tokens = { ...msg };
      return;
    }
    this.send({ ...msg, t: "tokens" });
  }

  /** The page's settings block as it reads now (`customize.ts` `textWith`): the frame puts it in and tells the page. */
  customize(text: string): void {
    if (this.revoked) return;
    if (!this.port) {
      this.early.customize = text;
      return;
    }
    this.send({ t: "customize", text });
  }

  /**
   * Asks the frame's bootstrap to vouch that the document the frame just loaded is its own: finished (it heard its own
   * window's trusted `load`) and never reset (no `document.open()` since it ran). It answers over the port, which only
   * the document the app made holds: `loaded` (`onLoaded`) or `reset` (`onReset`). A document the frame navigated to
   * cannot answer at all. Asked before the channel opens, it is asked as it opens.
   */
  vouch(): void {
    if (this.revoked) return;
    this.vouching = true;
    if (!this.port) {
      this.early.vouch = true;
      return;
    }
    this.send({ t: "vouch" });
  }

  pick(on: boolean): void {
    if (this.revoked) return;
    this.picking = on;
    if (!this.port) {
      this.early.pick = on;
      return;
    }
    this.send({ t: "pick", on });
  }

  /** Whether the hub keeps a member-scoped store (`BridgeOpts.memberStore`). */
  get memberStore(): boolean {
    return this.o.memberStore !== false;
  }

  /** Whether the hub keeps the member's sign-ins for Views (`BridgeOpts.pageAuth`). */
  get pageAuth(): boolean {
    return this.o.pageAuth !== false;
  }

  /** The latest errors (and console errors) and console lines, for the fallback and for diagnostics. */
  diagnostics(): { errors: PageError[]; console: PageError[] } {
    return { errors: this.errors.latest(), console: this.console.latest() };
  }

  /**
   * Every `localStorage` write the rate still holds, sent now. For the app alone, as the mount ends or the app itself may
   * be going: a View that could ask for it would write past its rate.
   */
  flushLs(): void {
    if (this.lsTimer !== null) this.clock.clear(this.lsTimer);
    this.lsTimer = null;
    for (const [k, v] of Array.from(this.lsDirty)) {
      this.lsDirty.delete(k);
      this.lsSend(k, v);
    }
  }

  /** Nothing more is heard or sent: the port is closed, every feed is stopped and the ready wait ends. */
  revoke(): void {
    if (this.revoked) return;
    this.revoked = true;
    if (this.readyTimer !== null) this.clock.clear(this.readyTimer);
    this.readyTimer = null;
    for (const id of Array.from(this.feeds.keys())) this.unsubscribe(id);
    // Writes already taken still finish (they are the member's). Nothing more is heard.
    this.flushLs();
    const lsStop = this.lsStop;
    this.lsStop = null;
    this.lsEarly = [];
    this.lsTold.clear();
    this.lsRetell.clear();
    try {
      lsStop?.();
    } catch {
      /* the app's own */
    }
    const port = this.port;
    this.port = null;
    if (port) {
      port.onmessage = null;
      try {
        port.close();
      } catch {
        /* already gone */
      }
    }
  }

  private send(msg: Record<string, unknown>): void {
    if (this.revoked || !this.port) return;
    try {
      this.port.postMessage(msg);
    } catch {
      /* the frame is gone, or the value cannot be sent: the call it answers fails on its side */
    }
  }

  private reply(id: number, r: { ok: true; value: unknown } | { ok: false; code: string; message: string }): void {
    if (this.revoked || !this.port) return;
    if (r.ok) {
      try {
        this.port.postMessage({ t: "reply", id, ok: true, value: r.value });
        return;
      } catch {
        r = { ok: false, code: "unsendable", message: "the answer could not be sent to the page" };
      }
    }
    this.send({ t: "reply", id, ok: false, error: { code: r.code, message: r.message } });
  }

  /** Whether the member pressed in the View just now, and nothing was opened for that press yet: asked once, it is spent. */
  private spendPress(): boolean {
    const at = this.pressedAt;
    this.pressedAt = null;
    return at !== null && this.clock.now() - at <= PRESS_MS;
  }

  private call(id: unknown, m: unknown, a: unknown): void {
    if (typeof id !== "number" || !Number.isInteger(id)) return;
    if (typeof m !== "string" || !(CALLS as readonly string[]).includes(m)) return this.reply(id, { ok: false, code: "unknown_call", message: `pill has no ${String(m)}` });
    if (m === "contract.call") return this.contractCall(id, Array.isArray(a) ? a : []);
    let run: () => unknown;
    try {
      run = route(this.o.host, m as CallName, Array.isArray(a) ? a : [], this.memberStore, this.pageAuth, () => this.spendPress());
    } catch (err) {
      return this.reply(id, refusal(err, m));
    }
    Promise.resolve()
      .then(run)
      .then(
        (value) => this.reply(id, { ok: true, value: value === undefined ? null : value }),
        (err) => this.reply(id, refusal(err, m)),
      );
  }

  /**
   * `pill.contract.call`: always answered with a `ContractResult`, never a refusal. Checked first (`invalid`), held to
   * the mount's caps (`CONTRACT_READS_MOST` reads at once, one write per slot: `rate_limited`), then the app's own
   * answer, held to its shape. Revoked meanwhile, nothing is sent (`reply` sends nothing once revoked).
   */
  private contractCall(id: number, a: unknown[]): void {
    const answer = (r: ContractResult) => this.reply(id, { ok: true, value: r });
    const c = contractCall(a);
    if (!c) return answer({ ok: false, code: "invalid" });
    const f = this.o.host.contract?.call;
    if (!f) return answer({ ok: false, code: "unsupported" });
    if (c.write ? this.contractWrites.has(c.slot) : this.contractReads >= CONTRACT_READS_MOST) return answer({ ok: false, code: "rate_limited", retryAfterMs: CONTRACT_RETRY_MS });
    if (c.write) this.contractWrites.add(c.slot);
    else this.contractReads++;
    const done = () => {
      if (c.write) this.contractWrites.delete(c.slot);
      else this.contractReads--;
    };
    Promise.resolve()
      .then(() => f.call(this.o.host.contract, c.slot, c.op, c.input, c.opts))
      // A write the app failed on may have been taken: `unknown_outcome`, never `unavailable`.
      .then(
        (v) => contractResult(v, c.write),
        (): ContractResult => ({ ok: false, code: c.write ? "unknown_outcome" : "unavailable" }),
      )
      .then((r) => {
        done();
        answer(r);
      });
  }

  private subscribe(id: unknown, m: unknown, a: unknown): void {
    if (typeof id !== "number" || !Number.isInteger(id) || this.feeds.has(id)) return;
    const fail = (code: string, message: string) => this.send({ t: "event", id, value: { error: { code, message } } });
    if (typeof m !== "string" || !(FEEDS as readonly string[]).includes(m)) return fail("unknown_feed", `pill has no ${String(m)}.subscribe`);
    if (this.feeds.size >= MAX_FEEDS) return fail("too_many_feeds", `a page holds at most ${MAX_FEEDS} subscriptions`);
    if (m === "contract" && Array.from(this.feeds.values()).filter((f) => f.contract).length >= CONTRACT_FEEDS_MOST)
      return fail("too_many_feeds", `a page follows at most ${CONTRACT_FEEDS_MOST} contract slots`);
    const open: Open = { stop: () => {}, held: null, last: null, keyed: null, timer: null, data: m === "data" || m === "contract", contract: m === "contract" };
    this.feeds.set(id, open);
    const flush = () => {
      open.timer = null;
      if (this.revoked || this.feeds.get(id) !== open) return;
      if (open.data) {
        const patches = open.held ?? [];
        open.held = null;
        if (patches.length) this.send({ t: "event", id, value: patches });
      } else if (open.keyed) {
        const changes = Array.from(open.keyed.values());
        open.keyed = null;
        for (const value of changes) this.send({ t: "event", id, value });
      } else if (open.last) {
        const v = open.last.v;
        open.last = null;
        this.send({ t: "event", id, value: v });
      }
    };
    const emit = (v: unknown) => {
      if (this.revoked || this.feeds.get(id) !== open) return;
      if (open.data) (open.held ??= []).push(v);
      else if (m === "store") {
        const key = v && typeof v === "object" && typeof (v as { key?: unknown }).key === "string" ? (v as { key: string }).key : {};
        (open.keyed ??= new Map()).set(key, v);
      } else open.last = { v };
      if (open.timer === null) open.timer = this.clock.set(flush, this.o.coalesceMs ?? COALESCE_MS);
    };
    // The app refuses a feed it opened (its first answer refused): let go, and its refusal sent as any refusal is.
    const refused = (err: unknown) => {
      if (this.revoked || this.feeds.get(id) !== open) return;
      this.feeds.delete(id);
      if (open.timer !== null) this.clock.clear(open.timer);
      open.timer = null;
      open.last = null;
      open.held = null;
      open.keyed = null;
      try {
        open.stop();
      } catch {
        /* the app's own */
      }
      const r = refusal(err, `${m}.subscribe`);
      if (!r.ok) fail(r.code, r.message);
    };
    try {
      const stop = feed(this.o.host, m as FeedName, Array.isArray(a) ? a : [], emit, refused, this.memberStore, this.pageAuth);
      open.stop = typeof stop === "function" ? stop : () => {};
      // Revoked or let go while the app was opening it: stop it now.
      if (this.revoked || this.feeds.get(id) !== open) open.stop();
    } catch (err) {
      this.feeds.delete(id);
      const r = refusal(err, `${m}.subscribe`);
      if (!r.ok) fail(r.code, r.message);
    }
  }

  private unsubscribe(id: number): void {
    const open = this.feeds.get(id);
    if (!open) return;
    this.feeds.delete(id);
    if (open.timer !== null) this.clock.clear(open.timer);
    open.timer = null;
    open.last = null;
    open.held = null;
    open.keyed = null;
    try {
      open.stop();
    } catch {
      /* the app's own */
    }
  }

  /** How many feeds are open (for the tests and diagnostics). */
  get openFeeds(): number {
    return this.feeds.size;
  }
}

function cut(v: unknown, n = 2000): string {
  const s = typeof v === "string" ? v : String(v ?? "");
  return s.length > n ? `${s.slice(0, n)}…` : s;
}

function refusal(err: unknown, m: string): { ok: false; code: string; message: string } {
  if (err instanceof Refusal) return { ok: false, code: err.code, message: `pill.${m}: ${err.message}` };
  const e = err as { code?: unknown; message?: unknown } | null;
  return { ok: false, code: typeof e?.code === "string" ? e.code : "failed", message: cut(typeof e?.message === "string" ? e.message : String(err), 500) };
}

function pickedOf(d: Record<string, unknown>): Omit<Picked, "route" | "errors"> {
  const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? Math.round(v) : 0);
  const b = (d.box ?? {}) as Record<string, unknown>;
  const v = (d.viewport ?? {}) as Record<string, unknown>;
  return {
    selector: cut(d.selector, 400),
    quote: cut(d.quote ?? "", 200),
    html: cut(d.html ?? "", 4000),
    box: { x: n(b.x), y: n(b.y), w: n(b.w), h: n(b.h) },
    viewport: { w: n(v.w), h: n(v.h), scrollY: n(v.scrollY) },
  };
}
