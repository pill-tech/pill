// The Deliverable Layer's line to the hub: the `deliverables.*` reads, a file's stream ticket and its address,
// every `deliverable.*` command, and the editors' save sink. Everything goes through
// the app's own `read` and `send` (`sync.ts`); nothing here is new on the wire.
//
// A file's bytes come from `/files/stream/<ticket>` on the hub's own HTTP address, which only a screen that reaches
// the hub directly has (this machine, or the tailnet: the hub answers no other peer). A local network way is end to end
// only, unless the page itself is one the hub serves on this machine or the tailnet: its own origin streams then
// (`streamOrigin`). Through a pill.link relay alone there is no such address: the bytes are read over the line instead
// (`attachment.file` for a file the hub keeps, the node's file read for one on a machine) and held on this device
// (`localBytes.ts`), so a preview shows wherever the app runs.

import { lineTakesBytes, link, mayCrossRelay, read, send, status, the } from "../sync";
import { ReadStopped, uploadFile } from "../attach/transfer";
import { droppedHere } from "../thread/pending";
import { readKept, readWholeBlob } from "../files/threadFile";
import { DeliverableSaveConflict, type DeliverableSaveInfo, type DeliverableSaveSink } from "./hostContext";
import { holdState, readNotesThreadAware, repliesState, sendHoldAware, sendRepliesAware, sendTextAware, sendVoiceAware, textState, threadingState, voiceState, type HoldState, type RepliesState, type TextState, type ThreadingState, type VoiceState } from "./holdCompat";
import type { DeliveredPage, Kind } from "./library";
import { commandDeliverable, notifyDeliverableChanged } from "./deliverableBus";
export { deliverableSeen, notifyDeliverableChanged, onDeliverableChanged } from "./deliverableBus";
import { sha256OfBlob } from "./sha256Stream";
import { holdLocalFile, holdLocalRange, holdLocalStream } from "./localBytes";
import { RelayRangeSource, keptBackend, nodeBackend } from "../files/relayRange";
import { openRelayStream } from "../files/relayStream";
import { machineAway } from "./viewGuards";
import { deliverableRefusalWords } from "./hubWords";
import { readError, tooLargeHere } from "../files/explorer";
import { answers, directUpload, hubPipelinesUploads, relayFragment } from "../files/stream";
import { BINARY_DATA_EXT, SVG_EXT, extOf, kindFor, mimeOf } from "./adapters/routing";
import { CARD_MOST, TEXT_MOST } from "./adapters/safety";
import { SVG_MOST } from "../md/imageRef";
import { readBody } from "../files/progress";
import type { OnProgress } from "../files/progress";
import type {
  DeliverableCommandName,
  DeliverableDetail,
  DeliverableId,
  DeliverableNoteId,
  DeliverableNoteRecord,
  DeliverablePinRecord,
  DeliverableRecord,
  DeliverableRevisionId,
  DeliverableRevisionRecord,
  DeliverableRole,
  DeliverableSource,
  ThreadDeliverableRevision,
  ThreadId,
} from "./types";

// ---------------------------------------------------------------------------------------------------- reads

export interface DeliverableList {
  deliverables: DeliverableRecord[];
  count: number;
  more: boolean;
  /** Where the next page starts, when there is one, on a hub that pages the list (`deliverablesPaged`). */
  next_cursor?: string;
  /** With `include_pages`: the pages agents wrote that this page of the list holds. */
  pages?: DeliveredPage[];
  /** By thread only: what that thread wrote of each file listed, by the file's id (none for one it never wrote). */
  thread_revisions?: Record<string, ThreadDeliverableRevision>;
}

/** What only a hub that said `deliverables_paged` reads of a list (`deliverablesPaged`): any other passes over them. */
export interface DeliverablePaging {
  query?: string;
  kind?: Kind;
  include_pages?: boolean;
  cursor?: string;
}

/**
 * `deliverables.list`. By thread, each file that thread wrote carries what it wrote (`thread_revision`), so its card
 * stands, and stays, on that thread's own revision; an older hub's list says nothing of it and reads as before.
 * Working assets are left out unless asked for (`include_working_assets`, a `role`, or a `parent_deliverable` whose
 * working assets are wanted): the Deliverables menu and a thread's cards never show them.
 */
export async function listDeliverables(args: {
  project?: string;
  thread?: ThreadId;
  outcome?: string;
  include_archived?: boolean;
  limit?: number;
  role?: DeliverableRole;
  include_working_assets?: boolean;
  parent_deliverable?: DeliverableId;
  node?: string;
  path?: string;
} & DeliverablePaging): Promise<DeliverableList> {
  const res = await read<DeliverableList>("deliverables.list", args as Record<string, unknown>);
  const by = res?.thread_revisions;
  if (!by || !Array.isArray(res.deliverables)) return res;
  return { ...res, deliverables: res.deliverables.map((d) => (by[d.id] ? { ...d, thread_revision: by[d.id] } : d)) };
}

/**
 * The deliverable a machine's file is (`deliverables.list` by `node` and `path`), not archived, or null: the Files
 * reader opens it as that deliverable, with its thread. Each found one is checked here too, so a hub that predates the
 * filter (and answers its whole list) never passes another file off as this one.
 */
export async function findNodeDeliverable(node: string, path: string): Promise<DeliverableRecord | null> {
  const want = path.trim();
  const listed = await listDeliverables({ node, path: want, limit: 10 });
  return (
    listed.deliverables.find((d) => !d.archived && d.source.kind === "node" && d.source.node === node && d.source.path.trim() === want) ?? null
  );
}

export function getDeliverable(deliverable: DeliverableId): Promise<DeliverableDetail> {
  return read<DeliverableDetail>("deliverables.get", { deliverable });
}

export interface RevisionList {
  deliverable: DeliverableId;
  head_revision?: DeliverableRevisionId;
  revisions: DeliverableRevisionRecord[];
}

export function listRevisions(deliverable: DeliverableId, args: { state?: string; limit?: number; include_inline_patch?: boolean } = {}): Promise<RevisionList> {
  return read<RevisionList>("deliverables.revisions", { deliverable, ...args });
}

export interface ListNotesArgs {
  revision?: DeliverableRevisionId;
  status?: string;
  batch_state?: string;
  limit?: number;
  /** The page after this note: a page's `next_after`. */
  after?: DeliverableNoteId;
  /** One note alone, with every reply it holds (a hub that predates it reads the list as if it were not said). */
  note?: DeliverableNoteId;
  /**
   * Every note read comes with its replies' bodies, past the short list's 10 (up to `NOTES_WITH_REPLIES_MOST` a page):
   * notes 11 and on show their whole threads too.
   */
  include_replies?: boolean;
}

/** The most notes a page read `include_replies` holds (`DELIVERABLE_NOTES_WITH_REPLIES_MOST`). */
export const NOTES_WITH_REPLIES_MOST = 50;

export interface NotesListResponse {
  deliverable: DeliverableId;
  notes: DeliverableNoteRecord[];
  /** There are more after this page (a hub that predates pages says nothing). */
  more?: boolean;
  next_after?: DeliverableNoteId | null;
  /** Said back by a hub that honoured `include_replies` (an older one ignores the field and says nothing). */
  include_replies?: boolean;
}

/** Whether the hub on the line reads notes whole (`include_replies`): one state per line, as `hubHolds`. */
let threading: { line: unknown; state: ThreadingState } | null = null;
function hubThreadsNotesState(): ThreadingState {
  const l = link();
  if (!threading || threading.line !== l) threading = { line: l, state: threadingState() };
  return threading.state;
}

/**
 * Whether the hub on the line reads notes with their replies (`include_replies`): null until a read says, from the page
 * itself (`holdCompat.ts::pageThreaded`), never from a refusal an older hub never makes. Until true, a host keeps its
 * short reads for reply bodies.
 */
export function hubThreadsNotes(): boolean | null {
  return hubThreadsNotesState().takes();
}

/**
 * Reads a deliverable's notes. With `include_replies` or `note`, the page says whether the hub honoured them
 * (`readNotesThreadAware`); a hub that did not is never asked with them again on this line.
 */
export function listNotes(deliverable: DeliverableId, args: ListNotesArgs = {}): Promise<NotesListResponse> {
  return readNotesThreadAware({ deliverable, ...args }, (a) => read<NotesListResponse>("deliverables.notes", a), hubThreadsNotesState());
}

/** The most pages `listAllNotes` reads: 1,000 notes at 100 a page. */
export const NOTES_PAGES_MOST = 10;

/**
 * Every note a read names, a page at a time (`after` the last page's `next_after`), to `NOTES_PAGES_MOST` pages; each
 * note once. A hub that predates pages answers one page and no `more`: that is all of it. A page that moves on to
 * nothing new ends it too, so a hub that ignores `after` is never read round in circles.
 */
export async function listAllNotes(deliverable: DeliverableId, args: Omit<ListNotesArgs, "after"> = {}, read: (deliverable: DeliverableId, args: ListNotesArgs) => Promise<NotesListResponse> = listNotes): Promise<NotesListResponse> {
  const seen = new Set<string>();
  const notes: DeliverableNoteRecord[] = [];
  let after: DeliverableNoteId | undefined;
  let more = false;
  for (let page = 0; page < NOTES_PAGES_MOST; page++) {
    const got = await read(deliverable, after ? { ...args, after } : { ...args });
    let fresh = 0;
    for (const n of got.notes ?? []) {
      if (seen.has(n.id)) continue;
      seen.add(n.id);
      notes.push(n);
      fresh++;
    }
    const next = got.more === true ? (got.next_after ?? got.notes?.at(-1)?.id ?? null) : null;
    more = !!next && fresh > 0;
    if (!more || next === after) break;
    after = next!;
  }
  return { deliverable, notes, more };
}

/** What a notice or an ask pins (`deliverables.pins`), each against the head as it is now. */
export interface PinsRead {
  subject?: { kind: "notice"; notice: string } | { kind: "ask"; ask: string };
  project?: string;
  deliverables: DeliverablePinRecord[];
  stale: boolean;
  /** Whether a notice's words name its file so it opens Notice Focus. */
  opens_focus?: boolean | null;
}

export function readPins(subject: { notice: string } | { ask: string }): Promise<PinsRead> {
  return read<PinsRead>("deliverables.pins", subject);
}

/** Many subjects' pins at once (at most 50), as the Inbox's list reads them. */
export function readManyPins(subjects: { notices?: string[]; asks?: string[] }): Promise<{ pins: PinsRead[] }> {
  return read<{ pins: PinsRead[] }>("deliverables.pins", subjects);
}

// --------------------------------------------------------------------------------------------------- commands

/** A command the hub refused: its own words, and why in a word (`rejected.why`) when it said one. */
export class DeliverableRefusal extends Error {
  readonly why: string | null;
  constructor(message: string, why: string | null) {
    super(message);
    this.name = "DeliverableRefusal";
    this.why = why;
  }
}

/** Whether the hub on the line now holds edits (`holdCompat.ts`): one state per line, so another hub is asked afresh. */
let holding: { line: unknown; state: HoldState } | null = null;
export function hubHolds(): HoldState {
  const l = link();
  if (!holding || holding.line !== l) holding = { line: l, state: holdState() };
  return holding.state;
}
/** Whether the hub on the line holds edits for one send (not known yet counts as yes); reactive. */
export function hubHoldsEdits(): boolean {
  return hubHolds().holds() !== false;
}

/**
 * Sends a `deliverable.*` command and resolves with its output; rejects with the hub's own words (and its `why`). A
 * hub that predates held edits, a batch's `text` or a note's `voice`, is sent it again without those fields
 * (`holdCompat.ts`), once.
 */
export async function sendDeliverableCommand(name: DeliverableCommandName | `deliverable.${string}`, args: unknown): Promise<unknown> {
  const rest = (n: string, a: unknown) => sendTextAware(n, a, (k, c) => sendVoiceAware(k, c, (m, b) => sendHoldAware(m, b, sendDeliverableCommandAsIs, hubHolds()), hubTakesVoice()), hubTakesText());
  const out = await sendRepliesAware(name, args, rest, hubTakesReplies());
  // Every surface showing the file reads it again at once (`deliverableBus.ts`): a note's own commands name no file, so
  // their host says it (`DeliverableView`'s `sendCommand`).
  notifyDeliverableChanged(commandDeliverable(args));
  return out;
}

/** Whether the hub on the line takes a batch's `replies` (`holdCompat.ts`): one state per line, as `hubHolds`. */
let replying: { line: unknown; state: RepliesState } | null = null;
function hubTakesReplies(): RepliesState {
  const l = link();
  if (!replying || replying.line !== l) replying = { line: l, state: repliesState() };
  return replying.state;
}

/** Whether the hub on the line takes a note's `voice` (`holdCompat.ts`): one state per line, as `hubHolds`. */
let voicing: { line: unknown; state: VoiceState } | null = null;
function hubTakesVoice(): VoiceState {
  const l = link();
  if (!voicing || voicing.line !== l) voicing = { line: l, state: voiceState() };
  return voicing.state;
}

/** Whether the hub on the line takes a batch's `text` (`holdCompat.ts`): one state per line, as `hubHolds`. */
let texting: { line: unknown; state: TextState } | null = null;
function hubTakesText(): TextState {
  const l = link();
  if (!texting || texting.line !== l) texting = { line: l, state: textState() };
  return texting.state;
}

async function sendDeliverableCommandAsIs(name: string, args: unknown): Promise<unknown> {
  const sent = send(name, args as Record<string, unknown>);
  const a = await sent.answer;
  if (!a.ok) {
    // The wake a batch of notes (or a note sent at once) drew ahead of the hub goes at once, never held for a copy.
    droppedHere(sent.id);
    const r = a as { reason?: unknown; rejected?: { why?: unknown } | null };
    const why = typeof r.rejected?.why === "string" ? r.rejected.why : null;
    throw new DeliverableRefusal(deliverableRefusalWords(String(r.reason ?? "")) || "Refused", why);
  }
  return a.output;
}

/** Brings an archived deliverable back (`deliverable.archive { archived: false }`). */
export function restoreDeliverable(deliverable: DeliverableId): Promise<unknown> {
  return sendDeliverableCommand("deliverable.archive", { deliverable, archived: false });
}

// --------------------------------------------------------------------------------------------- stream tickets

export type StreamTarget =
  | { kind: "deliverable_revision"; deliverable: DeliverableId; revision?: DeliverableRevisionId }
  | { kind: "node"; node?: string; place?: string; project?: string; thread?: string; path: string }
  | { kind: "attachment"; attachment: string; thread?: string };

export interface StreamTicket {
  url_path: string;
  ticket: string;
  expires_at: number;
  size: number;
  media_type: string;
  name: string;
  etag?: string | null;
}

export function streamTicket(target: StreamTarget, disposition?: "inline" | "attachment"): Promise<StreamTicket> {
  return read<StreamTicket>("files.stream_ticket", { target, ...(disposition ? { disposition } : {}) });
}

type RouteInfo =
  | {
      activeRouteKind?: string | null;
      activeRouteId?: string | null;
      routes?: ReadonlyArray<{ id: string; kind: string; url: string; state?: string }>;
      /** The hub's own `http(s)` address while one line is open straight to it (`Status.directHttpOrigin`). */
      directHttpOrigin?: string | null;
      /** The line's progress (`Status.sync`): `viaRelay` says a single line (no ways raced) is on a pill.link relay. */
      sync?: { viaRelay?: boolean } | null;
    }
  | null
  | undefined;

/**
 * The states (`RouteState`) in which a way never vouches for the page's origin as the hub's own: one found to be
 * another hub's (`mismatch`), one that failed, or one whose hub was never confirmed (`unverified`). A way the page
 * blocks (`blocked`: plain `http` under `https`, say) is still the hub's address, as is one idle, trying, ok, or with no
 * state yet.
 */
const DISOWNED_ROUTE_STATES: ReadonlySet<string> = new Set(["mismatch", "failed", "unverified"]);

/** Whether a host name is this machine: the hub answers a stream address from it. */
export function isLoopbackHost(hostname: string): boolean {
  const h = hostname.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.$/, "");
  return h === "localhost" || h.endsWith(".localhost") || h === "::1" || /^127(?:\.\d{1,3}){3}$/.test(h);
}

/**
 * Whether a host name is on the tailnet, the only other peers the hub answers a stream address from (`file_stream.rs`
 * `allowed_peer`): a MagicDNS name (`*.ts.net`), a `.tail` name, an address in `100.64.0.0/10`, or Tailscale's IPv6
 * range (`fd7a:115c:a1e0::/48`).
 */
export function isTailnetHost(hostname: string): boolean {
  const h = hostname.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.$/, "");
  if (h.endsWith(".ts.net") || h.endsWith(".tail")) return true;
  const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(h);
  if (v4) {
    const [a, b, c, d] = v4.slice(1).map(Number) as [number, number, number, number];
    return a === 100 && b >= 64 && b <= 127 && c <= 255 && d <= 255;
  }
  return /^fd7a:115c:a1e0(?::|$)/.test(h);
}

/**
 * The hub's HTTP origin for `/files/stream/<ticket>`, from the way the line is on, or null when its bytes are read
 * over the line instead. The hub answers a stream address only from this machine and the tailnet (`file_stream.rs`:
 * any other peer is told 404), so only an address `validStreamOrigin` allows names one.
 *
 *   - One line straight to the hub (no `activeRouteKind`): its `directHttpOrigin`, checked the same way (a direct line to
 *     `https://hub.tail` streams; one to an owner's TLS name off the tailnet does not).
 *   - A way chosen among several: that way's own address; a relay has none.
 *   - A line that raced onto a local network way or a plain `ws://` tailnet way still has the page's own origin when the
 *     hub serves that page: a loopback page, or a tailnet page over TLS (`https://hub.tail`), whose origin is one of the
 *     hub's own ways (`routes`, its `ws(s)` turned `http(s)`, in no state `DISOWNED_ROUTE_STATES` names). Never a
 *     relay, a plain `http://` page on the local network, or a page another host serves (`capacitor://localhost`,
 *     `app.pill.link`): those read over the line.
 */
export function streamOrigin(s: RouteInfo, pageOrigin?: string | null): string | null {
  const kind = s?.activeRouteKind ?? null;
  if (!kind) return validStreamOrigin(s?.directHttpOrigin ?? null, pageOrigin);
  if (kind === "relay") return null;
  return (kind === "lan" ? null : activeOrigin(s, kind, pageOrigin)) ?? ownPageOrigin(s, pageOrigin);
}

/** The active way's own origin, when it is one the hub answers a stream address from. */
function activeOrigin(s: RouteInfo, kind: string, pageOrigin?: string | null): string | null {
  const active = s?.routes?.find((r) => r.id === s?.activeRouteId) ?? s?.routes?.find((r) => r.kind === kind);
  return active ? validStreamOrigin(active.url, pageOrigin) : null;
}

/**
 * A stream origin from an address, as the hub allows it (`file_stream.rs` `allowed_peer`): a loopback host over any
 * scheme, or a tailnet host over TLS (`wss:`, `https:`), its `ws(s)` turned `http(s)`; anything else (a local network
 * address, a plain `ws://` to another machine, a custom address off the tailnet behind a proxy, one carrying
 * credentials) is null. A page the hub itself serves (`pageOrigin`, on the same host) is that origin. Only the origin is
 * taken, never a path: the hub answers `/files/stream/…` at its root, and a path the address carries is the feed's own
 * (`/feed` behind the demo's server), never a base the stream sits under.
 */
export function validStreamOrigin(rawUrl: string | null | undefined, pageOrigin?: string | null): string | null {
  if (!rawUrl) return null;
  try {
    const u = new URL(rawUrl);
    if (u.protocol !== "ws:" && u.protocol !== "wss:" && u.protocol !== "http:" && u.protocol !== "https:") return null;
    if (u.username || u.password) return null;
    const secure = u.protocol === "wss:" || u.protocol === "https:";
    if (!isLoopbackHost(u.hostname) && !(secure && isTailnetHost(u.hostname))) return null;
    if (pageOrigin) {
      const p = new URL(pageOrigin);
      if (p.host === u.host) return p.origin;
    }
    return `${secure ? "https:" : "http:"}//${u.host}`;
  } catch {
    return null;
  }
}

/** The page's own origin, when the hub serves it there: loopback, or the tailnet over TLS, at the origin of a way of its own. */
function ownPageOrigin(s: RouteInfo, pageOrigin?: string | null): string | null {
  if (!pageOrigin) return null;
  try {
    const p = new URL(pageOrigin);
    const web = p.protocol === "http:" || p.protocol === "https:";
    if (!p.host || !web || !(isLoopbackHost(p.hostname) || (p.protocol === "https:" && isTailnetHost(p.hostname)))) return null;
    const owned = s?.routes?.some(
      (r) => r.kind !== "relay" && !DISOWNED_ROUTE_STATES.has(r.state ?? "") && webOrigin(r.url) === p.origin,
    );
    return owned ? p.origin : null;
  } catch {
    return null;
  }
}

/** A way's address as the web origin it is served at (`ws:` as `http:`, `wss:` as `https:`), or null. */
function webOrigin(url: string): string | null {
  try {
    const u = new URL(url);
    const scheme = u.protocol === "ws:" || u.protocol === "http:" ? "http:" : u.protocol === "wss:" || u.protocol === "https:" ? "https:" : null;
    return scheme && u.host ? new URL(`${scheme}//${u.host}`).origin : null;
  } catch {
    return null;
  }
}

/** The address of a ticket's bytes: its path on the hub's origin. */
export function streamUrl(urlPath: string, origin: string): string {
  return `${origin.replace(/\/+$/, "")}${urlPath.startsWith("/") ? urlPath : `/${urlPath}`}`;
}

// ------------------------------------------------------------------------------- a way tried besides the line's

/**
 * The kinds of way tried, in this order, when the line's own gives no stream address: this machine, the tailnet, and
 * the owner's own address (`https://hub.tail` is a `custom` way on the tailnet). `validStreamOrigin` keeps only those
 * the hub answers a stream address from (loopback, or a tailnet host over TLS), whatever their kind.
 */
const FALLBACK_KINDS: readonly string[] = ["local", "tailscale", "custom"];
/** How long a way tried besides the line's may take to answer before the line's reads are used instead. */
export const FALLBACK_PROBE_MS = 2_500;
/** How long a way that did not answer is passed over, for the same line: opening one file after another never waits on it. */
export const FALLBACK_MISS_MS = 15_000;
/** The ways that did not answer, as `origin|line`, to when they are tried again. */
const missed = new Map<string, number>();

/** Forgets every way that did not answer (tests). */
export function clearFallbackMisses(): void {
  missed.clear();
}

/**
 * Whether the line is on a pill.link relay: the way it is on when ways are raced (`activeRouteKind`), else what the
 * single line the app runs says of itself (`sync.viaRelay`), as a phone paired through pill.link has.
 */
export function throughRelay(s: RouteInfo): boolean {
  if (s?.activeRouteKind) return s.activeRouteKind === "relay";
  return s?.sync?.viaRelay === true;
}

/** The page's own origin, where there is a page. */
function pageOrigin(): string | null {
  return typeof location === "undefined" ? null : location.origin;
}

/** The hub's line count (`sync.ts`), or 0 before the app has one. */
function lineCount(): number {
  try {
    return link();
  } catch {
    return 0;
  }
}

/**
 * The stream origins worth trying when the line's own way gives none (`streamOrigin` null) and is no relay: the hub's
 * other ways in `FALLBACK_KINDS`' order, in no state `DISOWNED_ROUTE_STATES` names, each as `validStreamOrigin` allows it.
 * On home Wi-Fi the line runs end to end over the local network (`lan`) and the phone's app (`capacitor://localhost`) has
 * no origin of the hub's own, while the tailnet way over TLS still reaches the hub: its bytes stream from there rather
 * than come over the line. Through a relay none is tried: the page has no direct way.
 */
export function fallbackStreamOrigins(s: RouteInfo, pageOrigin?: string | null): string[] {
  if (throughRelay(s)) return [];
  const out: string[] = [];
  for (const kind of FALLBACK_KINDS) {
    for (const r of s?.routes ?? []) {
      if (r.kind !== kind || DISOWNED_ROUTE_STATES.has(r.state ?? "")) continue;
      const o = validStreamOrigin(r.url, pageOrigin);
      if (o && !out.includes(o)) out.push(o);
    }
  }
  return out;
}

/**
 * A stream address on a way besides the line's (`fallbackStreamOrigins`), once it answered: a ticket is minted and its
 * address asked (`HEAD`, `FALLBACK_PROBE_MS` at most, the hub's file and not another server's page: `isFileAnswer`) on
 * every way at once. The first in order that answers is taken as soon as every way before it has failed (never waiting
 * on one after it), and the asks still out are let go then. Null when none is worth trying, the ticket could not be
 * had, or none answered: the caller reads over the line, as it did before. A way that did not answer is passed over for
 * `FALLBACK_MISS_MS` on the same line, so opening one file after another with the tailnet off never waits on it again;
 * one let go unanswered is not counted against.
 */
export async function probedStream(target: StreamTarget, disposition?: "inline" | "attachment", s: RouteInfo = status() as RouteInfo, page: string | null = pageOrigin()): Promise<FileAddress | null> {
  if (streamOrigin(s, page)) return null;
  const line = lineCount();
  const now = Date.now();
  for (const [k, until] of missed) if (until <= now) missed.delete(k);
  const origins = fallbackStreamOrigins(s, page).filter((o) => !missed.has(`${o}|${line}`));
  if (!origins.length) return null;
  let t: StreamTicket;
  try {
    t = await streamTicket(target, disposition);
  } catch {
    return null;
  }
  const urls = origins.map((o) => streamUrl(t.url_path, o));
  const done: Array<boolean | undefined> = urls.map(() => undefined);
  const letGo = typeof AbortController === "function" ? new AbortController() : null;
  const i = await new Promise<number>((settle) => {
    /** The first in order that answered once none before it is still out; -1 once all failed. */
    const decide = () => {
      for (let k = 0; k < done.length; k++) {
        if (done[k] === undefined) return;
        if (done[k]) return settle(k);
      }
      settle(-1);
    };
    urls.forEach((u, k) => {
      void answers(u, FALLBACK_PROBE_MS, letGo?.signal).then((ok) => {
        if (done[k] !== undefined) return;
        done[k] = ok;
        decide();
      });
    });
  });
  // Only a way that said no (or ran out of time) is passed over; one let go still asking is not.
  const until = Date.now() + FALLBACK_MISS_MS;
  done.forEach((ok, k) => void (ok === false && missed.set(`${origins[k]}|${line}`, until)));
  letGo?.abort();
  return i < 0 ? null : { url: urls[i]!, local: false, crossOrigin: isCrossOrigin(origins[i]!) };
}

/**
 * Whether media on another origin plays from its stream address itself, never read into this device first
 * (`localCopy`): only in the phone's app (`capacitor:`, whose page sets no `media-src` for it to refuse), for a video or
 * a recording, from an `https` address (or this machine's). The player then reads it by HTTP Range a part at a time,
 * where a copy would hold the whole file in the app's memory first and play from a `blob:` address WebKit's player
 * does not read reliably there. Anywhere else (`app.pill.link`, the desktop app, a page the hub serves), any other
 * file, or a download: read into this device, as before.
 */
export function canStreamCrossOriginMedia(mediaType: string | null | undefined, url: string, pageProtocol: string | null = typeof location === "undefined" ? null : location.protocol): boolean {
  if (pageProtocol !== "capacitor:") return false;
  if (!/^(video|audio)\//i.test(mediaType ?? "")) return false;
  try {
    const u = new URL(url);
    return u.protocol === "https:" || (u.protocol === "http:" && isLoopbackHost(u.hostname));
  } catch {
    return false;
  }
}

/**
 * Whether a PDF on another origin is read from its stream address itself, never read into this device first
 * (`localCopy`): anywhere the page reaches it by `fetch` (`connect-src` takes any `https` address, and this machine's
 * own), for a PDF from an `https` address (or this machine's). pdf.js then reads it by HTTP Range a part at a time
 * (`PdfAdapter`'s range transport), the hub's stream answering `206 Partial Content` with the CORS headers that let
 * the page read it (`file_stream.rs`), where a copy would hold every page in memory before the first is drawn. In the
 * phone's app (`capacitor:`) as on the web. A download is still read into this device, as before.
 */
export function canStreamCrossOriginPdf(mediaType: string | null | undefined, url: string): boolean {
  if (!/^application\/(x-)?pdf\b/i.test((mediaType ?? "").trim())) return false;
  try {
    const u = new URL(url);
    return u.protocol === "https:" || (u.protocol === "http:" && isLoopbackHost(u.hostname));
  } catch {
    return false;
  }
}

/** Whether the surface plays a file (a video, a recording), told as its viewer is chosen. */
const isPlayed = (file: { name?: string | null; media_type?: string | null }): boolean => {
  const kind = kindFor(mimeOf(file.media_type ?? ""), extOf(file.name ?? ""));
  return kind === "video" || kind === "audio";
};

/**
 * Whether a file more than a card reads (`CARD_MOST`) has an address no player here takes: a video or a recording on
 * another origin, which the page's `media-src` refuses (`canStreamCrossOriginMedia`). Copied into this device it would
 * play, but a card copies nothing that large: it says what the file is and how large, and nothing of its format.
 */
export function cardCannotPlay(a: Pick<FileAddress, "url" | "crossOrigin">, file: { name?: string | null; media_type?: string | null }): boolean {
  return !!a.crossOrigin && isPlayed(file) && !canStreamCrossOriginMedia(file.media_type, a.url);
}

/**
 * How this screen reaches the hub's files: from the page's own origin (or one its tags load from), another, or over the
 * line alone. With no origin of the line's own (the phone's app on home Wi-Fi), as the ways its files stream from instead
 * are loaded from (`fallbackStreamOrigins`).
 */
export type FileReach = "page" | "elsewhere" | "line";
export function fileReach(s: RouteInfo = status() as RouteInfo, page: string | null = pageOrigin()): FileReach {
  const origin = streamOrigin(s, page);
  if (origin === null) {
    const ways = fallbackStreamOrigins(s, page);
    return !ways.length ? "line" : ways.some((o) => canStreamCrossOriginMedia("video/mp4", o)) ? "page" : "elsewhere";
  }
  return !isCrossOrigin(origin) || canStreamCrossOriginMedia("video/mp4", origin) ? "page" : "elsewhere";
}

const FIRST_ROWS = /^(?:csv|tsv|jsonl|ndjson)$/;
/**
 * Whether a thread's card says only what a file is and how large, for its size: told from its name, its type and its
 * bytes, once the hub has said those, so the card is as tall as those words before its file opens. As each viewer decides it for a
 * card: a text, a document and a table show their first part whatever their size, a picture the page loads is drawn.
 */
export function cardSaysSize(file: { name?: string | null; media_type?: string | null }, size: number | null | undefined, reach: FileReach = fileReach()): boolean {
  if (!size || size <= 0) return false;
  const ext = extOf(file.name ?? "");
  const mime = mimeOf(file.media_type ?? "");
  const past = size > (reach === "line" ? Math.min(CARD_MOST, overLineCap(file.name, file.media_type)) : CARD_MOST);
  if (SVG_EXT.has(ext) || mime === "image/svg+xml" || OFFICE_EXT.has(ext) || OFFICE_MIME.test(mime)) return past;
  switch (kindFor(mime, ext)) {
    case "html":
      return past || size > TEXT_MOST;
    case "image":
      return past && reach !== "page";
    case "audio":
    case "video":
      return past && reach === "elsewhere";
    case "data":
      return past && !FIRST_ROWS.test(ext) && !/csv|tab-separated|ndjson|jsonl/.test(mime);
    case "model3d":
      return past;
    default:
      return false;
  }
}

/** A file's address and how to let it go: a stream address, or bytes held here (`localBytes.ts`). */
export interface FileAddress {
  url: string;
  local: boolean;
  /**
   * Read by range over the line as it is shown, never held whole (`rangedAddress`): a player's stream address (this
   * machine's media proxy, the page's stream worker) or a range read (`localRangeOf`: a PDF, or a file past what is
   * read whole over the line, `shownOverLine`). There are no bytes here to
   * save: a download reads the file again (`disposition: "attachment"`). Let go with `dropLocalFile`, as any held one.
   */
  stream?: boolean;
  /**
   * A stream address on another origin than the page's (the Pages app; a hub page whose line runs to another host):
   * pictures and media can't load it under the page's `img-src`/`media-src 'self'`, and a link to it would take the
   * tab away. The host reads such bytes into this device first (`localCopy`).
   */
  crossOrigin?: boolean;
}

/** Whether a stream origin is another than the page's own. */
export function isCrossOrigin(origin: string): boolean {
  if (typeof location === "undefined") return false;
  try {
    return new URL(origin).origin !== location.origin;
  } catch {
    return true;
  }
}

/**
 * Reads a stream address's bytes into this device, as a held local address (`localBytes.ts`), said as they come in
 * (`onProgress`), let go at once by `signal` (a request that stalled too) and at the next piece once `stopped`.
 */
export async function localCopy(url: string, type?: string, opts: Pick<ReadOpts, "onProgress" | "stopped" | "signal"> = {}): Promise<FileAddress> {
  const res = await fetch(url, { credentials: "omit", ...(opts.signal ? { signal: opts.signal } : {}) });
  if (!res.ok) throw new Error(res.status === 404 || res.status === 410 ? "The file's address ran out. Try again." : `The file did not load (${res.status})`);
  const blob = await readBody(res, opts);
  return { url: holdLocalFile(type && !blob.type ? new Blob([blob], { type }) : blob, { type }), local: true };
}

/** The words for a revision this screen cannot read: no direct way to the hub, and the hub keeps no copy the line reads. */
export const OVER_LINE_REFUSAL = "This file can only be read where the hub is reached directly";

/**
 * The address of what a deliverable shows at `revision` (the head when null, which a host passes as the head's record
 * when it has it). A deliverable with no revisions (a file still on its machine) streams the source's live
 * bytes. Where there is no stream address (`streamOrigin`: a relay, or the local network from a page the hub does not
 * serve), a revision's own bytes are read from what it names (`content_ref`): a file the hub keeps through
 * `attachment.file`. A revision with no such copy is refused
 * with `OVER_LINE_REFUSAL`, never drawn from the source as it is now under that revision's name.
 */
export async function fileAddressOf(
  deliverable: Pick<DeliverableRecord, "id" | "source" | "head_revision" | "thread" | "project"> & Partial<Pick<DeliverableRecord, "name" | "media_type">>,
  revision: DeliverableRevisionRecord | DeliverableRevisionId | null,
  disposition?: "inline" | "attachment",
  opts: ReadOpts = {},
): Promise<FileAddress> {
  const origin = streamOrigin(status() as RouteInfo, pageOrigin());
  const revId = typeof revision === "string" ? revision : (revision?.id ?? null);
  const live = !revId && !deliverable.head_revision;
  const target: StreamTarget = live ? sourceTarget(deliverable.source, deliverable.thread, deliverable.project) ?? { kind: "deliverable_revision", deliverable: deliverable.id } : { kind: "deliverable_revision", deliverable: deliverable.id, ...(revId ? { revision: revId } : {}) };
  if (origin) {
    const t = await streamTicket(target, disposition);
    return { url: streamUrl(t.url_path, origin), local: false, crossOrigin: isCrossOrigin(origin) };
  }
  if (!opts.noProbe) {
    const probed = await probedStream(target, disposition);
    if (probed) return probed;
  }
  const record = typeof revision === "object" ? revision : null;
  const ranged = await rangedAddress(() => overLineSource(target, record, deliverable), opts.mediaType ?? deliverable.media_type, disposition, opts);
  if (ranged) return ranged;
  // Read whole over the line: a preview held to its most (`overLineCap`), past it by range; a download any size.
  // An explicit most (a drag out's staging, Wave N4) holds a download too: never a whole file read for nothing.
  const most = opts.most !== undefined ? { most: opts.most } : disposition === "attachment" ? {} : { most: overLineCap(deliverable.name, deliverable.media_type) };
  return shownOverLine(
    async (whole) => holdLocalFile(await readOverLine(target, record, deliverable, { ...opts, ...(whole ? {} : most) }), { name: deliverable.name, type: deliverable.media_type }),
    () => overLineSource(target, record, deliverable),
    { name: deliverable.name, mediaType: opts.mediaType ?? deliverable.media_type },
    disposition,
    opts,
  );
}

/**
 * Whether a file the hub reads can be staged for a drag out on this line (Wave N4): its stream address is the desktop
 * app's own loopback origin (the shell fetches it itself, matching `pageOrigin()` when present), or there is none and
 * its bytes are read over the line, capped (skipping `probedStream` via `noProbe`).
 */
export function stagesForDrag(route: RouteInfo = status() as RouteInfo, page: string | null = pageOrigin()): boolean {
  const origin = streamOrigin(route, page);
  if (origin === null) return true;
  return /^http:\/\/127\.0\.0\.1:\d+$/.test(origin) && (!page || origin === page);
}

/** A node file's address, for the Files reader and a file a thread names. `disposition`: `attachment` for a ticket to save by (left out, the hub's own, `inline`). */
export async function nodeFileAddress(node: string | null, path: string, thread?: string | null, opts: ReadOpts = {}, disposition?: "inline" | "attachment"): Promise<FileAddress> {
  const origin = streamOrigin(status() as RouteInfo, pageOrigin());
  const target: StreamTarget = { kind: "node", path, ...(node ? { node } : {}), ...(thread ? { thread } : {}) };
  if (origin) {
    const t = await streamTicket(target, disposition);
    return { url: streamUrl(t.url_path, origin), local: false, crossOrigin: isCrossOrigin(origin) };
  }
  if (!opts.noProbe) {
    const probed = await probedStream(target, disposition);
    if (probed) return probed;
  }
  const ranged = await rangedAddress(() => ({ kind: "node", path, node: node ?? null, thread: thread ?? null }), opts.mediaType, disposition, opts);
  if (ranged) return ranged;
  const most = opts.most !== undefined ? { most: opts.most } : disposition === "attachment" ? {} : { most: overLineCap(path, opts.mediaType ?? null) };
  return shownOverLine(
    async (whole) => holdLocalFile((await readWholeBlob(thread ?? null, path, { node, ...(whole ? {} : most), ...stopOf(opts) })).blob, { name: path }),
    () => ({ kind: "node", path, node: node ?? null, thread: thread ?? null }),
    { name: path, mediaType: opts.mediaType },
    disposition,
    opts,
  );
}

/** A file the hub keeps (`att_…`), as `attachment.file` gives it. `disposition`: as `nodeFileAddress`'s. */
export async function keptFileAddress(attachment: string, thread?: string | null, name?: string | null, opts: ReadOpts = {}, disposition?: "inline" | "attachment"): Promise<FileAddress> {
  const origin = streamOrigin(status() as RouteInfo, pageOrigin());
  const target: StreamTarget = { kind: "attachment", attachment, ...(thread ? { thread } : {}) };
  if (origin) {
    const t = await streamTicket(target, disposition);
    return { url: streamUrl(t.url_path, origin), local: false, crossOrigin: isCrossOrigin(origin) };
  }
  if (!opts.noProbe) {
    const probed = await probedStream(target, disposition);
    if (probed) return probed;
  }
  const ranged = await rangedAddress(() => ({ kind: "kept", attachment, thread: thread ?? null }), opts.mediaType, disposition, opts);
  if (ranged) return ranged;
  const most = opts.most !== undefined ? opts.most : disposition === "attachment" ? undefined : (h: KeptHeadLike) => overLineCap(name ?? h.name, h.mime);
  return shownOverLine(
    async (whole) => holdLocalFile(await keptBlob(thread ?? null, attachment, stopOf(opts), whole ? undefined : most), { name }),
    () => ({ kind: "kept", attachment, thread: thread ?? null }),
    { name, mediaType: opts.mediaType },
    disposition,
    opts,
  );
}

function sourceTarget(source: DeliverableSource, thread?: string, project?: string): StreamTarget | null {
  if (source.kind === "node") return { kind: "node", node: source.node, path: source.path, ...(source.place ? { place: source.place } : {}), ...(thread ? { thread } : {}), ...(project ? { project } : {}) };
  if (source.kind === "artifact") return { kind: "attachment", attachment: source.attachment, ...(thread ? { thread } : {}) };
  return null;
}

/**
 * How a read over the line may be stopped: `stopped`, asked before each piece, true once its view is gone or re-minted.
 * `mediaType`: what the file is, as its record says (a video, a recording or a PDF is read by range over the line,
 * `rangedAddress`, never whole).
 */
export interface ReadOpts {
  stopped?: () => boolean;
  /** Stops a copy read from an address (`localCopy`) at once, whether or not a piece of it ever comes. */
  signal?: AbortSignal | null;
  mediaType?: string | null;
  /** The most bytes read whole before a range read stands in (`shownOverLine`). Left out (a download): any size. */
  most?: number;
  /** A card's glimpse: what is read by range (`shownOverLine`) is never read whole past `overLineCap`. */
  card?: boolean;
  /** How far a read of the whole file has got (over the line, or a copy read into this device). */
  onProgress?: OnProgress;
  /** Skip `probedStream` when `streamOrigin` is null (drag-out staging: always take the capped over-the-line read). */
  noProbe?: boolean;
}

/** A file read over the line: a kept one (`attachment.file`), or one on a machine (`Wanted::File`). */
export type OverLineSource = { kind: "kept"; attachment: string; thread: string | null } | { kind: "node"; path: string; node: string | null; thread: string | null };

/** How a file is read by range over the line, by its type: a player's stream (video, recording), a PDF's range reads, or none. */
export function rangeKindOf(mediaType: string | null | undefined): "media" | "pdf" | null {
  const t = (mediaType ?? "").trim().toLowerCase();
  if (/^(video|audio)\//.test(t)) return "media";
  if (/^application\/(x-)?pdf\b/.test(t)) return "pdf";
  return null;
}

/** A file over the line as a range source (`files/relayRange.ts`): read a 510 KiB block at a time, kept a while. */
export function rangeSourceOf(src: OverLineSource, mediaType?: string | null): RelayRangeSource {
  const backend =
    src.kind === "kept"
      ? keptBackend((args) => read("attachment.file", args), { attachment: src.attachment, thread: src.thread })
      : nodeBackend((ask) => the().files(ask as never) as Promise<{ piece?: unknown }>, { path: src.path, node: src.node, thread: src.thread });
  return new RelayRangeSource(backend, { mime: mediaType ?? null });
}

/**
 * The address of a file read by range over the line as it is shown, instead of whole first: a video or a
 * recording plays from a stream address (`files/relayStream.ts`: this machine's media proxy, else the page's stream
 * worker), its first block read first so the player's first asks cost nothing more; a PDF is read by pdf.js a part at
 * a time (`localRangeOf`). Null for anything else, a download (`attachment`), or where no stream can be opened (an
 * older app shell, a browser with no service worker): the caller then reads it whole, as before. `source`: what it
 * reads (asked only when it is one of these; it may refuse, `OVER_LINE_REFUSAL`).
 */
export async function rangedAddress(source: () => OverLineSource, mediaType: string | null | undefined, disposition: "inline" | "attachment" | undefined, opts: ReadOpts = {}): Promise<FileAddress | null> {
  if (disposition === "attachment") return null;
  const kind = rangeKindOf(mediaType);
  if (!kind) return null;
  // Stopped (the view gone, or minted again) before or while it opens: it says so (`ReadStopped`), as a read over the
  // line stopped does, never null, which would read the file whole for nothing.
  if (opts.stopped?.()) throw new ReadStopped();
  const range = rangeSourceOf(source(), mediaType);
  if (kind === "pdf") return heldRange(range, opts);
  const stream = await openRelayStream(range, { mime: mediaType ?? null });
  if (!stream) {
    if (opts.stopped?.()) throw new ReadStopped();
    return null;
  }
  if (opts.stopped?.()) {
    stream.close();
    throw new ReadStopped();
  }
  // Its source held with it: the page's own readers (a recording's waveform) read it from here, never fetched.
  holdLocalStream(stream.url, stream.close, range);
  return { url: stream.url, local: true, stream: true };
}

/** A range source held as an address (`localRangeOf`) once its first block is in: it says the size, or why it can't be read. */
async function heldRange(range: RelayRangeSource, opts: ReadOpts, wholeMost?: number): Promise<FileAddress> {
  try {
    await range.probe();
    if (opts.stopped?.()) throw new ReadStopped();
  } catch (e) {
    range.close();
    throw e;
  }
  return { url: holdLocalRange(range, () => range.close(), wholeMost), local: true, stream: true };
}

/**
 * A file over the line to be shown: read whole (`read`) and held, or, past the most that is read before the surface
 * mounts (`overLineCap`), held as a range read its adapter reads from as it does from a stream address, saying how far it
 * has got: a long text a window at a time, a large table's first rows, anything else whole. So the surface always mounts
 * at once, with the file's name and Download, however large it is. A card's is never read whole past that most: it says
 * what it is and how large. A video or a recording has no player that reads a range here (`rangedAddress` is its way):
 * opened, it is read whole (`read(true)`), of any size; in a card it is refused, as a download with a most of its own (a
 * drag out) is.
 */
async function shownOverLine(read: (whole?: boolean) => Promise<string>, source: () => OverLineSource, file: { name?: string | null; mediaType?: string | null }, disposition: "inline" | "attachment" | undefined, opts: ReadOpts): Promise<FileAddress> {
  try {
    return { url: await read(), local: true };
  } catch (e) {
    const played = isPlayed({ name: file.name, media_type: file.mediaType });
    if (disposition === "attachment" || opts.most !== undefined || (played && opts.card) || !(e instanceof Error) || e.message !== TOO_LARGE_TO_SHOW) throw e;
    if (opts.stopped?.()) throw new ReadStopped();
    if (played) return { url: await read(true), local: true };
    return heldRange(rangeSourceOf(source(), file.mediaType), opts, opts.card ? overLineCap(file.name, file.mediaType) : undefined);
  }
}

/**
 * What a target's bytes are read from over the line (`readOverLine`): a source's live file is its own read; a
 * revision's bytes are only ever the revision's own (`content_ref`, as `readOverLine` says). Throws
 * `OVER_LINE_REFUSAL` for anything else.
 */
export function overLineSource(target: StreamTarget, revision: Pick<DeliverableRevisionRecord, "id" | "content_ref"> | null, of: OverLineOf | string | null = null): OverLineSource {
  if (target.kind === "attachment") return { kind: "kept", attachment: target.attachment, thread: target.thread ?? null };
  if (target.kind === "node") return { kind: "node", path: target.path, node: target.node ?? null, thread: target.thread ?? null };
  const deliverable: OverLineOf = typeof of === "string" ? { thread: of } : (of ?? {});
  const thread = deliverable.thread ?? null;
  const ref = revision && (!target.revision || target.revision === revision.id) ? revision.content_ref : null;
  if (ref?.kind === "attachment" && ref.attachment) return { kind: "kept", attachment: ref.attachment, thread };
  const source = deliverable.source;
  if (
    ref?.kind === "node_snapshot" &&
    !ref.snapshot_id &&
    !!revision &&
    !!deliverable.head_revision &&
    revision.id === deliverable.head_revision &&
    source?.kind === "node" &&
    ref.node === source.node &&
    ref.path.trim() === source.path.trim()
  ) {
    return { kind: "node", path: source.path, node: source.node, thread: null };
  }
  throw new Error(OVER_LINE_REFUSAL);
}

/** What is read whole over the line before a surface mounts: text and code; structured data, pictures, Office files and PDFs; anything else. */
export const OVER_LINE_TEXT_MOST = 1 << 20;
export const OVER_LINE_DOCUMENT_MOST = 8 << 20;
export const OVER_LINE_MEDIA_MOST = 32 << 20;

/**
 * How a read past its most is refused between here and its caller (`shownOverLine`, a drag out's staging): never words
 * for the screen, where a card says the file's kind and size and `loadReason` says its own.
 */
export const TOO_LARGE_TO_SHOW = "Too large to show";

const OFFICE_EXT = new Set(["docx", "docm", "doc", "xlsx", "xlsm", "xls", "pptx", "pptm", "ppt", "odt", "ods", "odp", "rtf"]);
const OFFICE_MIME = /officedocument|opendocument|msword|ms-excel|ms-powerpoint|^application\/rtf$/;

/**
 * The most bytes read whole over the line before the surface mounts, by the file's name and type, and the most a card
 * reads at all (never a most for what is shown opened, nor a download: past it the surface reads the file by range): an
 * SVG to `SVG_MOST`; 1 MiB of text, code, Markdown, a diff or HTML; 8 MiB of
 * structured data (CSV, TSV, JSON, NDJSON, SARIF), another picture, a 3D model, an Office file or a PDF; 32 MiB of a
 * recording, a video or any other bytes.
 */
export function overLineCap(name?: string | null, mediaType?: string | null): number {
  const ext = extOf(name ?? "");
  const mime = mimeOf(mediaType ?? "");
  if (SVG_EXT.has(ext) || mime === "image/svg+xml") return SVG_MOST;
  if (OFFICE_EXT.has(ext) || OFFICE_MIME.test(mime)) return OVER_LINE_DOCUMENT_MOST;
  switch (kindFor(mime, ext)) {
    case "image":
    case "model3d":
    case "pdf":
      return OVER_LINE_DOCUMENT_MOST;
    case "data":
      return BINARY_DATA_EXT.has(ext) || /parquet|sqlite/.test(mime) ? OVER_LINE_MEDIA_MOST : OVER_LINE_DOCUMENT_MOST;
    case "markdown":
    case "diff":
    case "html":
    case "code":
      return OVER_LINE_TEXT_MOST;
    default:
      return OVER_LINE_MEDIA_MOST;
  }
}

/** What a kept file's first piece says of it. */
type KeptHeadLike = { name: string; mime: string; size: number | null };

/**
 * A kept file's bytes. `most(head)`: a preview's most for what its first piece says it is; past it, refused before the
 * rest is read (or once it is in, where its size was not said).
 */
async function keptBlob(thread: string | null, attachment: string, stop: Following, most?: number | ((head: KeptHeadLike) => number)): Promise<Blob> {
  if (most === undefined) return (await readKept(thread, attachment, ...keptOpts(stop))).blob;
  let cap = Infinity;
  const capOf = (h: KeptHeadLike) => (cap = typeof most === "number" ? most : most(h));
  const got = await readKept(thread, attachment, { ...stop, more: (h) => h.size === null || h.size <= capOf(h) });
  if (got.complete === false || got.blob.size > (cap === Infinity ? capOf(got) : cap)) throw new Error(TOO_LARGE_TO_SHOW);
  return got.blob;
}

/** How a read is stopped and followed (`stopped`, `onProgress`), as its options: only those there are. */
type Following = Pick<ReadOpts, "stopped" | "onProgress">;
function stopOf(opts: ReadOpts): Following {
  return { ...(opts.stopped ? { stopped: opts.stopped } : {}), ...(opts.onProgress ? { onProgress: opts.onProgress } : {}) };
}

/** `readKept`'s options, only when there is one to give. */
function keptOpts(stop: Following): [] | [Following] {
  return stop.stopped || stop.onProgress ? [stop] : [];
}


/** What `readOverLine` needs of a deliverable: its thread, and its source and head to read a node file's head by. */
export type OverLineOf = Partial<Pick<DeliverableRecord, "thread" | "source" | "head_revision">>;

/**
 * The bytes over the line, for a screen with no direct way. A source's live file is its own read; a revision's bytes
 * are only ever the revision's own (`content_ref`): a copy the hub keeps (`attachment.file`), or, for the head of a
 * deliverable whose source is a file on a machine, that file now, read from the machine as `file_stream.rs`
 * `deliverable_read` streams it: only when the head names the deliverable's own file, with no snapshot, and as the
 * member's own read with no thread (a thread's read of a path it keeps gives the hub's upload, not the file as saved).
 * Anything else (an older revision on its machine, a snapshot, another file, an inline patch) is refused, so no
 * revision, proposal or pin is ever drawn with another revision's bytes. `of`: the deliverable, or (as
 * before) its thread.
 */
export async function readOverLine(
  target: StreamTarget,
  revision: (Pick<DeliverableRevisionRecord, "id" | "content_ref"> & Partial<Pick<DeliverableRevisionRecord, "byte_size">>) | null,
  of: OverLineOf | string | null = null,
  opts: ReadOpts = {},
): Promise<Blob> {
  const stop = stopOf(opts);
  const most = opts.most;
  const capped = most === undefined ? {} : { most };
  // Said too large by its own record: refused before a byte of it crosses the line.
  if (most !== undefined && target.kind === "deliverable_revision" && revision && (!target.revision || target.revision === revision.id) && typeof revision.byte_size === "number" && revision.byte_size > most) throw new Error(TOO_LARGE_TO_SHOW);
  const src = overLineSource(target, revision, of);
  if (src.kind === "kept") return keptBlob(src.thread, src.attachment, stop, most);
  return (await readWholeBlob(src.thread, src.path, { node: src.node, ...capped, ...stop })).blob;
}

// ---------------------------------------------------------------------------------------------- load failures

/**
 * Why a file did not load, in words fit for the screen, or null when nothing more than the connection can be said: only
 * reasons this app knows (the refusal over the line, an address that ran out, its machine away, a snapshot, another
 * file, a synced copy gone, a file kept elsewhere, past a hub's size limit, gone, refused). Any other words (an exception, a store's
 * error, a path) are never shown.
 */
export function loadReason(why: string | null | undefined): string | null {
  const r = (why ?? "").replace(/\s+/g, " ").trim();
  if (!r) return null;
  if (r === OVER_LINE_REFUSAL) return "This version can only be opened where the hub is reached directly.";
  if (/address ran out/i.test(r)) return "Its address ran out. Try again.";
  if (machineAway(r)) return "Its machine is offline. It shows again once the machine is back.";
  if (/snapshot kept on its machine/i.test(r)) return "This version is a snapshot kept on its machine.";
  if (/names a file other than the deliverable's own/i.test(r)) return "This version names another file, so it is not shown.";
  if (/synced copy (?:was removed|(?:is|was) purged)/i.test(r)) return "Its synced copy is no longer kept here.";
  if (/kept on another machine/i.test(r)) return "This file is kept on another machine.";
  if (tooLargeHere(r)) return "It is past the hub's size limit.";
  if (/has no revision|no such file|not found|does not exist|enoent|no file is kept under that id|is no longer kept$/i.test(r)) return "It may have been moved or removed.";
  if (/permission denied|operation not permitted|eacces|eperm/i.test(r)) return "Its machine refused to read it.";
  return null;
}

/**
 * A reason only a deliverable has, for the reader's trouble (`ReaderTrouble`'s `reason`): said where its own words would
 * only say the connection ("Can't read this here"). A machine away, a file gone or the line it says itself.
 */
export function deliverableReason(why: string | null | undefined): string | null {
  return why && readError(why) === "Can't read this here" ? loadReason(why) : null;
}

/**
 * Whether a file that did not open is still worth a Download (`ReaderTrouble`'s `file`): one past a size limit, or one
 * whose reason is not known here to stop a download too (its machine away, this device offline, gone, refused, or a
 * version kept where this screen can't read it).
 */
export function troubleDownloads(why: string | null | undefined): boolean {
  if (!why) return false;
  if (tooLargeHere(why)) return true;
  return readError(why) === "Can't read this here" && (loadReason(why) === null || /address ran out/i.test(why));
}

/** A file that did not load, as one line: its name, and why when that says more than the connection. */
export function loadErrorMessage(name: string | null | undefined, why: string | null | undefined): string {
  return `${name?.trim() || "This file"} did not load. ${loadReason(why) ?? "Check the connection and try again."}`;
}

// ----------------------------------------------------------------------------------------------- Office saves

/** The bytes' SHA-256 in lowercase hex. */
export async function sha256Hex(blob: Blob): Promise<string> {
  return sha256OfBlob(blob);
}

/**
 * Whether the hub's refusal of a commit says the file moved on (`expect_head` no longer the head): its own words, "the
 * head is rev_…, not rev_…: read it again…" or "the head is rev_…: read it…" (`record/src/reduce/deliverable.rs`),
 * or a `why` that says conflict.
 */
export function isConflictRefusal(reason: string, why?: string | null): boolean {
  if (why && /conflict|stale|head/i.test(why)) return true;
  return /\bthe head is rev_|read it again|expect_head|not the head|head (moved|is now|has moved)|changed since|stale|conflict/i.test(reason);
}

/**
 * The editors' save sink: the edited bytes uploaded (`attachment.upload`), hashed, and committed as the
 * new head with `expect_head`. A commit refused because the head moved is a `DeliverableSaveConflict`: the surface says
 * Conflict, and the member keeps a copy (Download) or closes; nothing is written over the other change. Every save is
 * held (`hold_wake`): the thread hears of the member's edits once, with their notes, when they press "Send
 * updates to thread", never once per autosave.
 */
export function deliverableSaveSink(
  deliverable: DeliverableId,
  deps: { upload?: typeof uploadFile; commit?: (args: Record<string, unknown>) => Promise<unknown>; hold?: boolean } = {},
): DeliverableSaveSink {
  const upload = deps.upload ?? uploadFile;
  const commit = deps.commit ?? ((args: Record<string, unknown>) => sendDeliverableCommand("deliverable.commit_revision", args));
  // Held for the one send, except where the surface has no send to return them with.
  const hold = deps.hold !== false;
  return {
    async save(bytes: Blob, info: DeliverableSaveInfo) {
      // Uploaded (nine tenths of the way), then hashed a slice at a time: a large file is never read whole.
      const kept = await upload((n, a) => send(n, a).answer, bytes, info.name, info.mediaType || bytes.type || "application/octet-stream", {
        onProgress: (sent) => info.onProgress?.(bytes.size > 0 ? 0.9 * (sent / bytes.size) : 0.9),
        // As the composer's uploads: relay pieces where it may cross one, bytes as they are, pipelined, or straight.
        relay: mayCrossRelay,
        binary: lineTakesBytes,
        pipelined: hubPipelinesUploads,
        direct: directUpload(),
        fragment: relayFragment,
      });
      // Hashed by the caller already (an editor's save): not read again.
      const sha256 = info.sha256 ?? (await sha256OfBlob(bytes, (done) => info.onProgress?.(0.9 + 0.1 * done)));
      try {
        const out = (await commit({
          deliverable,
          content_ref: { kind: "attachment", attachment: kept.id },
          sha256,
          byte_size: bytes.size,
          summary: info.summary?.trim() || "Edited in Pill",
          ...(hold ? { hold_wake: true } : {}),
          ...(info.expectHead ? { expect_head: info.expectHead } : {}),
        })) as { deliverable?: { op?: string; revision?: string } } | null;
        return { version: typeof out?.deliverable?.revision === "string" ? out.deliverable.revision : null, sha256 };
      } catch (e) {
        const reason = e instanceof Error ? e.message : String(e);
        if (isConflictRefusal(reason, e instanceof DeliverableRefusal ? e.why : null)) throw new DeliverableSaveConflict();
        throw e;
      }
    },
  };
}

// ---------------------------------------------------------------------------------------------------- threads

/** Sends words to a thread (the foot's steer, Ask again's line): queued if it runs, which wakes it once. */
export async function sendToThread(thread: ThreadId, text: string): Promise<void> {
  const a = await send("thread.send", { thread, text }).answer;
  if (!a.ok) throw new Error(String((a as { reason?: unknown }).reason ?? "") || "The message was not sent");
}
