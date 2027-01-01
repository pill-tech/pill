// A file a thread made or names, or a message carries. Read where the thread runs, inside the folder it works in and the
// paths it may read (the hub's `files` read with `thread`). A picture, a PDF, a video or a recording opens at once in
// the Deliverable Overlay (`deliverables/overlayStore.ts`), the surface reading it a part at a time (never read whole
// first), where notes go on the thread's draft or an ask's answer. Anything else opens in the Deliverable Surface, never in a popup
// (DELIVERABLES_UNIFIED_SPEC 2.5): a file on a machine in Files, with the file in the reader; a file a message carries
// beside its thread (19, point 11). Read on the node the thread runs on: the one asked for, else the one its row names
// (a thread can run on any paired machine), else wherever the hub finds it.

import type { Row } from "@pill/sync";
import { isSlowRelay, lineTakesBytes, lineTakesFileBytes, pairedRelay, read, the } from "../sync";
import { threadOrFetched } from "../paging";
import { go, onLeave, place } from "../route";
import { dismissToast, toast } from "../kit/Toast";
import { openBeside } from "../thread/besideStore";
import type { DeliverableTarget } from "../deliverables/DeliverableView";
import type { Sink } from "../review/Review";
import { openDeliverableOverlay, type OverlayContext, type OverlayNav } from "../deliverables/overlayStore";
import { imageNoteLabel } from "../deliverables/imageNoteLabel";
import type { DeliverableImageNotes, DeliverableNoteSink } from "../deliverables/noteSinkBridge";
import { str } from "../ui";
import {
  BLOB_BATCH,
  NARROW_RELAY_READS_AHEAD,
  READS_AHEAD,
  RELAY_READS_AHEAD_512,
  RELAY_READS_AHEAD_512_MOST,
  RELAY_READS_AHEAD_BINARY,
  RELAY_READ_BYTES,
  RELAY_READ_BYTES_BINARY,
  RELAY_SLOW_CONCURRENCY,
  ReadStopped,
  bytesOfBase64,
  pieceBytes,
  readKeptPieces,
} from "../attach/transfer";
import { WIDEST_FRAGMENT } from "../../../sync/src/pace.js";
import type { KeptHead, KeptRead } from "../attach/transfer";
import { saveFileData, transfer } from "./download";
import { isStop } from "./progress";
import { stopAskedLoads } from "../lowBandwidth";
import type { OnProgress } from "./progress";
import { relayFragment } from "./stream";
export { mintStreamUrl } from "./stream";
export { streamDownload } from "./streamSave";

export { FILE_HASH, isFileHref, isPillFileHref, parseFileHash, pathOfHref, fileHref, looksLikePath, nameOf, extOf, kindOf, directives, PICTURE, MEDIA, BINARY, HEIF, capName, previewsBeside, mayDrawHeic, safeMediaType, absoluteIn, filesHashOf, viewIdOf } from "./fileLinks";
export type { Kind, Directive, FileTarget, MediaAs } from "./fileLinks";
import { absoluteIn, entryOf, extOf, kindOf, nameOf, pathOfHref, PICTURE, MEDIA, HEIF, previewsBeside, mayDrawHeic, safeMediaType } from "./fileLinks";
import type { Kind, MediaAs } from "./fileLinks";
import { decodeHeic } from "./heicDecode";
import { markFile } from "./paths";
import { openKey } from "./openKey";
import "../i18n/catalogs/en/files";
import { t, t as tr } from "../i18n/t";
export { openKey } from "./openKey";

/** What is read whole, at most. */
const MOST = 32 << 20;
const TEXT_MOST = 1 << 20;
const PIECE = 1 << 20;

/**
 * Whether the line runs through a pill.link relay now: the way it is on when ways are raced (`activeRouteKind`), which
 * wins when there is one; else the single line the app runs (`Pill.start`, no ways) saying it is on one
 * (`sync.viaRelay`), or this device paired through one (`pairedRelay`). False before the app has a line.
 */
function viaRelay(): boolean {
  try {
    const s = the().status as { activeRouteKind?: unknown; sync?: { viaRelay?: unknown } | null } | null | undefined;
    if (s?.activeRouteKind) return s.activeRouteKind === "relay";
    return s?.sync?.viaRelay === true || pairedRelay();
  } catch {
    return false;
  }
}

/** Whether the line carries a file's bytes as they are (`lineTakesBytes`); false before the app has a line. */
function takesBytes(): boolean {
  try {
    return lineTakesBytes();
  } catch {
    return false;
  }
}

/**
 * Whether a machine's file piece comes as its bytes (`lineTakesFileBytes`: the hub said `binary_files` too); false
 * before the app has a line. A hub from before it sends a piece in base64, a third larger: its pieces are sized so.
 */
function takesFileBytes(): boolean {
  try {
    return lineTakesFileBytes();
  } catch {
    return false;
  }
}

/** Whether it is a slow line through a relay (`isSlowRelay`): small pieces, two at a time; false before the app has a line. */
function slowLine(): boolean {
  try {
    return isSlowRelay();
  } catch {
    return false;
  }
}

/**
 * One piece of a machine's file read through a pill.link relay on a line that carries its pieces as they are (`binary_files`):
 * 510 KiB, one whole answer in the relay's sealed fragments (`attach/transfer.ts` `RELAY_READ_BYTES_BINARY`,
 * `relayRange.ts` `RELAY_BLOCK`), the hub sending the machine's bytes after the frame (`Files::read`), never base64.
 */
export const RELAY_PIECE_BYTES = RELAY_READ_BYTES_BINARY;

/**
 * One piece of a machine's file read over the line: `PIECE` straight to the hub; through a relay `RELAY_PIECE_BYTES`
 * on a `binary_files` line through a wide relay (`relayWide`, or one that agreed 512 KiB fragments), else `RELAY_READ_BYTES`
 * (a piece in base64 is a third larger, and an older relay's 16 KiB fragments carry a large answer slowly to a phone);
 * on a slow line `RELAY_SLOW_CHUNK_BYTES`.
 */
function pieceNow(): number {
  if (!viaRelay()) return PIECE;
  if (slowLine()) return pieceBytes(true, takesFileBytes(), true);
  return takesFileBytes() && (relayWide() || relayFragmentNow() >= WIDEST_FRAGMENT) ? RELAY_PIECE_BYTES : Math.min(PIECE, RELAY_READ_BYTES);
}

/**
 * How many pieces of a machine's file are on their way at once once its size is known, as `readKeptPieces` reads a
 * kept one: through a relay that agreed 512 KiB fragments on a binary line `RELAY_READS_AHEAD_512`, one more as each
 * is taken up to `RELAY_READS_AHEAD_512_MOST`; through another wide one `RELAY_READS_AHEAD_BINARY`; a narrow one
 * `NARROW_RELAY_READS_AHEAD`, a slow line `RELAY_SLOW_CONCURRENCY`; straight to the hub `READS_AHEAD`. `taken`: pieces in so far.
 */
function piecesAhead(taken: number): number {
  if (!viaRelay()) return READS_AHEAD;
  if (slowLine()) return RELAY_SLOW_CONCURRENCY;
  if (takesFileBytes() && relayFragmentNow() >= WIDEST_FRAGMENT) return Math.min(RELAY_READS_AHEAD_512_MOST, RELAY_READS_AHEAD_512 + taken);
  if (!relayWide()) return NARROW_RELAY_READS_AHEAD;
  return RELAY_READS_AHEAD_BINARY;
}

/** The fragment the line's relay agreed (`stream.ts` `relayFragment`), 0 when not known. */
function relayFragmentNow(): number {
  try {
    return relayFragment();
  } catch {
    return 0;
  }
}
/** A JPEG preview, at most: `MOST` (32 MiB), the most `readWhole` reads (one may be kept up to 64 MiB). */
const PREVIEW_MOST = MOST;
/** What the first read of a kept file asks for: enough to learn its type and size, so one not shown costs little. */
export const KEPT_PROBE = 64 * 1024;

interface Piece {
  size: number;
  text?: string;
  base64?: string;
  /** Its bytes as they came, on a line that carries them so (`binary_bytes`): no base64 made or read. */
  bytes?: Uint8Array;
  error?: string;
  /** The node that read it, when the hub says. */
  node?: string;
}

/**
 * The node a thread runs on, as its row says: `row` when the caller read it (`threadOrFetched`), else the copy's row
 * on screen (none when no view watches it).
 */
export function threadNode(thread: string, row?: Row | null): string | null {
  try {
    const r = row ?? the().row("thread", thread);
    return r && typeof r.node === "string" && r.node ? r.node : null;
  } catch {
    return null;
  }
}

/** Whether the copy holds a thread's row on screen now (some view watches it). False before the app has a line. */
function heldThread(thread: string): boolean {
  try {
    return !!the().row("thread", thread);
  } catch {
    return false;
  }
}

/**
 * The node to read a thread's file on: the one named (`null`: none, let the hub say), else the thread's own. With no
 * thread (a new discussion's draft), only the one named.
 */
export function nodeFor(thread: string | null, node?: string | null, row?: Row | null): string | null {
  return node !== undefined ? node : thread ? threadNode(thread, row) : null;
}

/** A file read for a thread, or (none: a new discussion's draft) on the node named alone, as the Files explorer reads one. */
async function piece(thread: string | null, path: string, offset: number, length: number, node: string | null): Promise<Piece> {
  const got = await the().files({ what: "file", ...(thread ? { thread } : {}), path, offset, length, ...(node ? { node } : {}) });
  const p = (got.piece ?? {}) as Record<string, unknown>;
  return {
    size: Number(p.size) || 0,
    ...(typeof p.text === "string" ? { text: p.text } : {}),
    ...(typeof p.base64 === "string" ? { base64: p.base64 } : {}),
    ...(p.bytes instanceof Uint8Array ? { bytes: p.bytes } : {}),
    ...(p.error ? { error: str(p.error) } : {}),
    ...(typeof p.node === "string" && p.node ? { node: p.node } : {}),
  };
}

/** How a read of a machine's file may be stopped: `stopped` (asked before each piece) or `signal`. */
export interface ReadStop {
  stopped?: () => boolean;
  signal?: AbortSignal | null;
}

/**
 * A machine's file from `from` to its `size`, several pieces on their way at once (`piecesAhead`), each `pieceNow()`
 * long, handed to `take` in order. The machine may answer them in any order: each is kept until every one before it is
 * taken. A piece shorter than asked (a machine cuts text at a character's edge) is followed by a read from where it
 * ended; the reads after it are let go, their answers never used. `stop`: true before a piece fails with `ReadStopped`
 * (the reads on their way are let go).
 */
async function readPieces(read: (at: number, length: number) => Promise<Piece>, from: number, size: number, take: (bytes: Uint8Array) => void, stop: ReadStop): Promise<number> {
  const stopped = () => stop.stopped?.() === true || stop.signal?.aborted === true;
  type Ask = { at: number; length: number; got: Promise<Piece> };
  let out: Ask[] = [];
  let at = from;
  let asked = from;
  let taken = 0;
  while (at < size) {
    if (stopped()) throw new ReadStopped();
    while (out.length < piecesAhead(taken) && asked < size) {
      const length = Math.min(pieceNow(), size - asked);
      const a: Ask = { at: asked, length, got: read(asked, length) };
      // Let go of (a stop, an earlier failure): never an unhandled rejection.
      a.got.catch(() => undefined);
      out.push(a);
      asked += length;
    }
    const a = out.shift()!;
    const p = await (stop.signal ? raceStop(a.got, stop.signal) : a.got);
    if (stopped()) throw new ReadStopped();
    if (p.error) throw new Error(p.error);
    const part = bytesOfPiece(p);
    if (!part.length) break;
    const bytes = part.length > size - at ? part.subarray(0, size - at) : part;
    take(bytes);
    taken++;
    at += bytes.length;
    if (bytes.length < a.length && at < size) {
      // Short: the rest of this piece is read again; what was asked after it is let go.
      out = [];
      asked = at;
    }
  }
  return at;
}

/** `p`, or `ReadStopped` as soon as `signal` is aborted. */
function raceStop<T>(p: Promise<T>, signal: AbortSignal): Promise<T> {
  if (signal.aborted) return Promise.reject(new ReadStopped());
  return new Promise<T>((resolve, reject) => {
    const off = () => reject(new ReadStopped());
    signal.addEventListener("abort", off, { once: true });
    p.then(
      (v) => (signal.removeEventListener("abort", off), resolve(v)),
      (e: unknown) => (signal.removeEventListener("abort", off), reject(e)),
    );
  });
}

/**
 * A file's bytes, read a piece at a time (several on their way at once once its size is known, `readPieces`); refused
 * before more is read when it is over `most` bytes. `node`: the node it is read on (left out: the thread's).
 */
export async function readWhole(thread: string | null, path: string, most = MOST, node?: string | null, stop: ReadStop = {}): Promise<{ data: Uint8Array; size: number; node?: string }> {
  thread ||= null;
  const on = nodeFor(thread, node);
  const first = await piece(thread, path, 0, pieceNow(), on);
  if (first.error) throw new Error(first.error);
  if (first.size > Math.min(most, MOST)) throw new Error("Too large to show");
  const out = new Uint8Array(first.size);
  const head = bytesOfPiece(first);
  let at = Math.min(head.length, first.size);
  out.set(head.subarray(0, at), 0);
  // Every later piece from the machine that answered the first (a thread's file may be found on another).
  const from = first.node ?? on;
  if (head.length && at < first.size) {
    at = await readPieces((offset, length) => piece(thread, path, offset, length, from), at, first.size, (bytes) => {
      out.set(bytes, at);
      at += bytes.length;
    }, stop);
  }
  return { data: out.subarray(0, at), size: first.size, ...(from ? { node: from } : {}) };
}

/**
 * How a file starts: how large it is and its first bytes (at most `probe` asked for), and all of it (`all`) where it is no
 * larger than `most`, read on from there. Nothing past the first is read of a larger one. `node`: as `readWhole`.
 */
export async function readStart(thread: string | null, path: string, opts: { probe: number; most: number; node?: string | null } & ReadStop): Promise<{ size: number; head: Uint8Array; all: Uint8Array | null }> {
  thread ||= null;
  const on = nodeFor(thread, opts.node);
  if (opts.signal?.aborted) throw new ReadStopped();
  const ask = piece(thread, path, 0, opts.probe, on);
  const first = await (opts.signal ? raceStop(ask, opts.signal) : ask);
  if (first.error) throw new Error(first.error);
  const got = bytesOfPiece(first);
  const head = got.length > first.size ? got.subarray(0, first.size) : got;
  if (first.size > opts.most) return { size: first.size, head, all: null };
  if (head.length >= first.size) return { size: first.size, head, all: head };
  const all = new Uint8Array(first.size);
  all.set(head, 0);
  let at = head.length;
  const from = first.node ?? on;
  if (head.length) {
    at = await readPieces((offset, length) => piece(thread, path, offset, length, from), at, first.size, (bytes) => {
      all.set(bytes, at);
      at += bytes.length;
    }, opts);
  }
  return { size: first.size, head, all: all.subarray(0, at) };
}

/** A piece's bytes: as they came (`bytes`, a binary line), its words as UTF-8, else its base64 decoded. */
function bytesOfPiece(p: Piece): Uint8Array {
  if (p.bytes) return p.bytes;
  return p.text !== undefined ? new TextEncoder().encode(p.text) : bytesOfBase64(p.base64 ?? "");
}

/**
 * A file's bytes as a Blob, of any size: never one copy of it all in the page (the pieces are folded into the Blob
 * every `BLOB_BATCH`, which the browser may keep on disk), and no most unless asked. Its size is the one the node says
 * with the first piece; every later piece comes from the machine that answered the first, several on their way at once
 * (`readPieces`: through a pill.link relay `RELAY_PIECE_BYTES` a piece, 8 to 12 at once, as a kept file is read). `node`:
 * as `readWhole`. `stopped` (asked before each later piece) or `signal`: fails with `ReadStopped`, the reads on their way
 * let go. `most`: refused, before more is read, when it is over this many bytes. `onProgress`: how far it has got, as
 * each piece is in.
 */
export async function readWholeBlob(thread: string | null, path: string, opts: { node?: string | null; stopped?: () => boolean; signal?: AbortSignal | null; most?: number; onProgress?: OnProgress } = {}): Promise<{ blob: Blob; size: number; node?: string }> {
  thread ||= null;
  const on = nodeFor(thread, opts.node);
  if (opts.signal?.aborted) throw new ReadStopped();
  const first = await piece(thread, path, 0, pieceNow(), on);
  if (first.error) throw new Error(first.error);
  if (opts.most !== undefined && first.size > opts.most) throw new Error("Too large to show");
  const from = first.node ?? on;
  const held: Uint8Array[] = [];
  let acc: Blob | null = null;
  const fold = () => {
    if (!held.length) return;
    acc = new Blob(acc ? [acc, ...(held as BlobPart[])] : (held as BlobPart[]));
    held.length = 0;
  };
  const head = bytesOfPiece(first);
  held.push(head.length > first.size ? head.subarray(0, first.size) : head);
  let loaded = Math.min(head.length, first.size);
  opts.onProgress?.({ loaded, total: first.size });
  if (head.length && head.length < first.size) {
    await readPieces((offset, length) => piece(thread, path, offset, length, from), head.length, first.size, (bytes) => {
      held.push(bytes);
      loaded += bytes.length;
      opts.onProgress?.({ loaded, total: first.size });
      if (held.length >= BLOB_BATCH) fold();
    }, { ...(opts.stopped ? { stopped: opts.stopped } : {}), ...(opts.signal ? { signal: opts.signal } : {}) });
  }
  fold();
  return { blob: acc ?? new Blob([]), size: first.size, ...(from ? { node: from } : {}) };
}

/** A file's words, when it is text and not too long; `node` as `readWhole`. */
export async function readText(thread: string | null, path: string, node?: string | null): Promise<{ text: string | null; size: number; node?: string }> {
  thread ||= null;
  const on = nodeFor(thread, node);
  const p = await piece(thread, path, 0, TEXT_MOST, on);
  if (p.error) throw new Error(p.error);
  return { text: p.size <= TEXT_MOST && p.text !== undefined ? p.text : null, size: p.size, ...((p.node ?? on) ? { node: (p.node ?? on)! } : {}) };
}

/** Saves bytes the page holds as a file (`download.ts`: a link, the share sheet, or the app's own save). */
export function download(name: string, data: Uint8Array | Blob, mime?: string): void {
  void saveFileData({ data, name, ...(mime ? { mime } : {}) });
}

/**
 * The one open in hand: a newer open of another file, `stopOpening`, or leaving the screen (`onLeave`) aborts it, so
 * its reads stop, a decode it waits on is dropped (`decodeHeic`), and nothing it read is shown. The same file asked
 * for again while it opens (a second press on its chip) is the same open, never a second. Not a dialog's state: the
 * file-preview popup is retired (DELIVERABLES_UNIFIED_SPEC 2.5). What is not shown in Review opens in the Deliverable
 * Surface: in Files for a file on a machine, beside its thread for a file a message carries (19, point 11).
 */
interface Opening {
  /** What is opened (`openKey`, or a file's own bytes), compared as it is. */
  key: unknown;
  ctl: AbortController;
  /** Until "Opening…" is shown. */
  timer: ReturnType<typeof setTimeout> | null;
  shown: boolean;
}

/** How long an open runs before "Opening…" is shown: one that is quick never flashes it. */
export const OPENING_SHOW_MS = 400;
/** The toast that says a file is opening (one at a time, as opens are). */
export const OPENING_TOAST = "file-opening";

let opening: Opening | null = null;

/** What an open holds: whether it is still the one in hand, its signal, and what it calls once it has ended. */
interface Open {
  still: () => boolean;
  signal: AbortSignal;
  done: () => void;
  /** The files it was opened among, for the overlay's steps. */
  nav?: OverlayNav | null;
}

/**
 * Starts opening `key` (named `name`), stopping any other open. Null when `key` is already being opened: nothing
 * more is done. A calm "Opening…" (the shared toast, with a spinner and Cancel) is shown once it runs past
 * `OPENING_SHOW_MS`, and taken down as it ends.
 */
function begin(key: unknown, name: string): Open | null {
  if (opening && opening.key === key && !opening.ctl.signal.aborted) return null;
  if (opening) end(opening, true);
  const open: Opening = { key, ctl: new AbortController(), timer: null, shown: false };
  open.timer = setTimeout(() => {
    open.timer = null;
    if (opening !== open || open.ctl.signal.aborted) return;
    open.shown = true;
    const cancel = () => stopOpening(key);
    toast({ id: OPENING_TOAST, text: t("files.open.openingName", { name: nameOf(name) }), loading: true, duration: 0, actions: [{ label: t("files.save.cancel"), run: cancel }], onDismiss: cancel });
  }, OPENING_SHOW_MS);
  opening = open;
  const { signal } = open.ctl;
  return { still: () => !signal.aborted, signal, done: () => end(open, false) };
}

/** Ends an open: aborted when it is stopped; its "Opening…" taken down. */
function end(open: Opening, abort: boolean): void {
  if (abort) open.ctl.abort();
  if (open.timer !== null) clearTimeout(open.timer);
  open.timer = null;
  if (open.shown) dismissToast(OPENING_TOAST);
  open.shown = false;
  if (opening === open) opening = null;
}

/**
 * Stops what is being opened: its reads stop, a decode it waits on is dropped, and nothing it read is shown. `key`
 * (`openKey`, or a file's own bytes): only when that is what is being opened (a chip taken off).
 */
export function stopOpening(key?: unknown): void {
  if (opening && (key === undefined || opening.key === key)) end(opening, true);
}

/** Whether `key` (as `stopOpening` takes it), or with none anything, is being opened now. */
export function isOpening(key?: unknown): boolean {
  return !!opening && (key === undefined || opening.key === key);
}

// Leaving the screen for another stops what was being opened: a slow open never pops up over where the member went.
onLeave(() => stopOpening());
// So does what a person asked to load while pictures are held (`lowBandwidth.ts`), once the thread it is in is left: a file
// opened beside that thread is still that thread.
onLeave((next) => {
  const [was, to] = [place().screen, next.screen];
  if (was.kind === "thread" && to.kind === "thread" && was.id === to.id) return;
  stopAskedLoads();
});

/**
 * Where notes on a picture, a PDF or a video a thread named go: `true`, on that thread's draft (sent with its next
 * message); a thread's id, on its draft; a `Sink`, there (an open ask's answer); `false` or `null`, nowhere, only shown
 * (a thread that takes no messages).
 */
export type NotesTo = boolean | string | Sink | null;

/** Where `to` sends notes on a file `thread` named: a thread's draft by its id, an ask's answer, or nowhere. */
const notesFor = (thread: string, to: NotesTo): string | Sink | null => (to === true ? thread : to === false ? null : to);

/** Whether notes go with an open ask's answer: then any file it brings (an Office file, data, code, words) opens over
 * the ask in the overlay, its notes going with the answer, never in Files or beside a thread (`#26567` P2-1). */
const toAsk = (to: string | Sink | null | undefined): to is Extract<Sink, { kind: "ask" }> => !!to && typeof to === "object" && to.kind === "ask";

/**
 * Where notes on a file shown in the overlay go (`noteSinkBridge.ts`): a thread's draft, or an ask's answer; a page's
 * notes are the page's own and never on a file it names. `name`: what the notes are on (a path, a kept file's name).
 */
/** `label`: a picture's own name in the document it is in (`Image 2`), which a deliverable's notes call it by. */
export function noteSinkOf(to: string | Sink | DeliverableImageNotes | null, name: string, title?: string, label?: string): DeliverableNoteSink | null {
  if (!to) return null;
  const t = title && title !== name ? { title } : {};
  if (typeof to === "string") return { kind: "draft", thread: to, subjectName: name, ...t };
  switch (to.kind) {
    // Named as the ask's list of what it brings names it (`Picture #39`), so the asker knows which one a note is on.
    case "ask":
      return { kind: "ask", ask: to.ask, part: to.part, subjectName: name, ...(to.noteAs ? { title: to.noteAs } : t) };
    // A picture in a page, opened from it: its notes are the page's own, on that picture.
    case "page":
      return { kind: "page", page: to.page, version: to.version, ...(to.onChanged ? { onChanged: to.onChanged } : {}), subjectName: name, ...t };
    // A picture in a Markdown deliverable: its notes are the deliverable's, named by the picture.
    case "deliverable":
      return { ...to, label: label?.trim() || imageNoteLabel(title, name), subjectName: name, ...t };
  }
}

/** Where notes on a picture shown from words go: a thread's draft, an ask's answer, a page's or a deliverable's notes. */
export type PictureNotesTo = string | Sink | DeliverableImageNotes | null;

/**
 * Shows a file in the Deliverable Overlay over the screen it was opened from, at once: the surface reads it by its own
 * way (a PDF by range, a recording from its address), never read whole here first. Notes go where `to` says. `nav`: the
 * files it stands among, where its opener lists them.
 */
export function showFile(target: DeliverableTarget, to: PictureNotesTo, name: string, opts: { title?: string; label?: string; mime?: string | null; onClosed?: () => void; context?: OverlayContext; nav?: OverlayNav | null } = {}): void {
  const sink = noteSinkOf(to, name, opts.title, opts.label);
  const ask = sink?.kind === "ask";
  openDeliverableOverlay({
    target,
    noteSink: sink,
    context: ask ? "ask" : (opts.context ?? "thread"),
    ...(opts.title ? { title: opts.title } : {}),
    ...(opts.mime ? { mime: opts.mime } : {}),
    ...(opts.onClosed ? { onClosed: opts.onClosed } : {}),
    ...(opts.nav ? { nav: opts.nav } : {}),
  });
}

/**
 * The folder a thread works in, as its row says (`row` when the caller read it, else the copy's row on screen): none
 * when it is not held, or the node chose one.
 */
export function threadFolder(thread: string | null, row?: Row | null): string | null {
  if (!thread) return null;
  try {
    const r = row ?? the().row("thread", thread);
    return r && typeof r.folder === "string" && r.folder ? r.folder : null;
  } catch {
    return null;
  }
}

/**
 * The Files address of a file a thread names (2.5): the machine its link names, else the thread's; the path made
 * absolute under the thread's folder. Null when either is not known.
 */
export function filesPlaceOf(thread: string | null, path: string, node?: string | null, row?: Row | null): { node: string; path: string } | null {
  return filesPlaceAt(thread, pathOfHref(path), node, row);
}

/** As `filesPlaceOf`, for a path as it is (a file beside a thread, a deliverable's source), never a link's: a `%` in it is its own. */
export function filesPlaceAt(thread: string | null, path: string, node?: string | null, row?: Row | null): { node: string; path: string } | null {
  const on = nodeFor(thread, node, row);
  const abs = absoluteIn(threadFolder(thread, row), path);
  return on && abs ? { node: on, path: abs } : null;
}

/**
 * Opens a file on a machine in Files, with the file in the reader (2.5): one pushed entry, Back returns. A path only a
 * file has (a web page, a photo) opens there at once; any other may be a folder a reply links to (`src`), so Files
 * reads which it is, as it does an address.
 */
export function openInFiles(node: string, path: string): void {
  if (kindOf(path) !== "text") markFile(node, path);
  go({ project: null, screen: { kind: "files", node, path } });
}

/**
 * Opens a file in the Deliverable Surface: beside `thread` (the thread is shown if it is not), or with no thread, in
 * Files when it is on a machine, else saved (a file only the hub keeps, opened from a new discussion's draft).
 */
function openInSurface(thread: string | null, target: DeliverableTarget, fallback?: () => void): void {
  if (thread) {
    // The file beside the thread now runs its close steps first (an Office save, R-5): only then is this one shown.
    void Promise.resolve(openBeside(thread, { target })).then((ok) => {
      if (!ok) return;
      const s = place().screen;
      if (s.kind !== "thread" || s.id !== thread) go({ project: place().project, screen: { kind: "thread", id: thread } });
    });
    return;
  }
  // A path that can't be made whole has no Files address: never sent there as it is.
  const at = target.kind === "node" ? filesPlaceAt(null, target.path, target.node) : null;
  if (at) return openInFiles(at.node, at.path);
  fallback?.();
}

/**
 * Opens a file a thread named; notes on it go where `to` says (`NotesTo`). A picture, a PDF, a video or a recording
 * opens at once in the Deliverable Overlay, read there a part at a time. Anything else opens in the Deliverable Surface: in Files where the
 * file's machine and absolute path are known, else beside the thread (read there by the thread's own paths). With no
 * thread (`null`: a file named in a new discussion's draft), it is read on the node named and only shown. `as`: what a
 * file whose name has no ending is, and its type, as its asker said (`safeMediaType`); a name's own ending always wins.
 */
export async function openThreadFile(threadOrNone: string | null, path: string, to: NotesTo = true, opts: { wide?: boolean; node?: string | null; as?: { media: MediaAs; mime: string } | null; title?: string; nav?: OverlayNav | null } = {}): Promise<void> {
  const thread = threadOrNone || "";
  if (!thread) to = null;
  // Checked again here: never a page or an SVG by what an asker says.
  const said = !extOf(path) && opts.as ? safeMediaType(opts.as.mime) : null;
  const kind: Kind = said ? (said.media === "image" ? "picture" : said.media) : kindOf(path);
  const name = nameOf(path);
  const open = begin(openKey.path(thread || null, path, opts.node), name);
  if (!open) return;
  open.nav = opts.nav;
  try {
    // A thread no view watches (a link opened from an ask, a notice or a deliverable): its row read from the copy, or
    // the hub by id, so its node and folder still place the file in Files. Only when the open reads it: a picture, a
    // PDF, a video or a recording reads the node alone, which the link's own `node` already says.
    let threadRow: Row | null = null;
    if (thread && needsThreadRow(path, kind, opts.node) && !heldThread(thread)) {
      try {
        threadRow = await threadOrFetched(the(), thread);
      } catch {
        // Not started: placed by what is known, as before.
      }
      if (!open.still()) return;
    }
    const on = nodeFor(thread || null, opts.node, threadRow);
    await openThread(thread, path, to, kind, said, on, open, opts.title, threadRow);
  } finally {
    open.done();
  }
}

/**
 * Whether opening this file reads its thread's row: its folder places a text, a page, a binary or a phone's photo in
 * Files (`filesPlaceOf`), and its node is the one read on unless the link names one (`nodeFor`).
 */
export function needsThreadRow(path: string, kind: Kind, node: string | null | undefined): boolean {
  return node === undefined || kind === "text" || kind === "html" || kind === "binary" || !!entryOf(HEIF, extOf(path));
}

async function openThread(thread: string, path: string, to: NotesTo, kind: Kind, said: { media: MediaAs; mime: string } | null, on: string | null, open: Open, title?: string, threadRow?: Row | null): Promise<void> {
  const { still } = open;
  const name = nameOf(path);
  // A phone's photo: drawn where the browser can, else its JPEG preview; failing both, as any other below.
  if (entryOf(HEIF, extOf(path))) return openHeif(thread, path, notesFor(thread, to), on, open, threadRow);
  if (kind === "text" || kind === "html" || kind === "binary") {
    const notes = notesFor(thread, to);
    if (toAsk(notes)) return void (still() && showFile({ kind: "node", node: on, path, thread: thread || null }, notes, path, { title: title || name, nav: open.nav, ...(said ? { mime: said.mime } : {}) }));
    const at = filesPlaceOf(thread || null, path, on, threadRow);
    if (at) return openInFiles(at.node, at.path);
    return openInSurface(thread || null, { kind: "node", node: on, path, thread: thread || null });
  }
  if (!still()) return;
  // Shown at once over the screen: the surface reads it (a PDF by range, a recording from its address), and says why
  // it can't when it can't. Its notes are on its path, as they always were.
  showFile({ kind: "node", node: on, path, thread: thread || null }, notesFor(thread, to), path, { title: title || name, nav: open.nav, ...(said ? { mime: said.mime } : {}) });
}

/** Whether this browser draws a picture of these bytes as `mime` (a HEIC: Safari does, Chrome and Firefox don't). */
export async function draws(data: Uint8Array | Blob, mime: string): Promise<boolean> {
  if (typeof createImageBitmap !== "function") return false;
  try {
    (await createImageBitmap(new Blob([data as BlobPart], { type: mime }))).close();
    return true;
  } catch {
    return false;
  }
}

/**
 * Shows a picture's bytes (a phone's photo drawn, its preview, or decoded here) in the overlay, under `name`: notes on
 * it go to `to` (a thread's draft, or a `Sink`), else nowhere.
 */
function showPicture(name: string, data: Uint8Array | Blob, mime: string, to: string | Sink | null, nav?: OverlayNav | null): void {
  const blob = data instanceof Blob ? (data.type === mime ? data : new Blob([data], { type: mime })) : new Blob([data as BlobPart], { type: mime });
  showFile({ kind: "local", blob, name: nameOf(name) }, to, name, { title: nameOf(name), nav });
}

/**
 * A HEIC or HEIF a thread names, in the overlay: the photo itself where this browser draws it (`mayDrawHeic`, then `draws`),
 * else the JPEG preview beside it (`previewsBeside`), named as the photo, else the photo decoded here (`decodeHeic`).
 * With none, the Deliverable Surface names it, with Download.
 */
async function openHeif(thread: string, path: string, to: string | Sink | null, on: string | null, open: Open, threadRow?: Row | null): Promise<void> {
  const { still, signal } = open;
  const own = entryOf(HEIF, extOf(path));
  const tries: Array<[string, string, number | undefined]> = [];
  if (own && mayDrawHeic()) tries.push([path, own, undefined]);
  for (const preview of previewsBeside(path)) tries.push([preview, "image/jpeg", PREVIEW_MOST]);
  // The photo's own bytes, once read: decoded here when nothing else draws.
  let photo: Uint8Array | null = null;
  for (const [file, mime, most] of tries) {
    try {
      const { data } = await readWhole(thread, file, most, on);
      if (!still()) return;
      if (file === path) photo = data;
      if (await draws(data, mime)) {
        if (!still()) return;
        return showPicture(path, data, mime, to, open.nav);
      }
    } catch {
      // Not there, or not drawn: the next.
    }
    if (!still()) return;
  }
  try {
    photo ??= (await readWhole(thread, path, MOST, on)).data;
    if (!still()) return;
    const decoded = await decodeHeic(photo, { signal });
    if (!still()) return;
    if (decoded) return showPicture(path, decoded, decoded.type, to, open.nav);
  } catch {
    // Not there, or too large: the surface names it, with Download.
  }
  if (!still()) return;
  // None: the surface names it, with Download.
  const at = filesPlaceOf(thread || null, path, on, threadRow);
  if (at) return openInFiles(at.node, at.path);
  openInSurface(thread || null, { kind: "node", node: on, path, thread: thread || null });
}

// ------------------------------------------------------------------ files the hub keeps

/** Types a kept file is shown as in the overlay, by what its bytes are (the hub's sniff), never by its name. */
const KEPT_REVIEW: Record<string, "image" | "pdf" | "video" | "audio"> = {
  "image/png": "image",
  "image/jpeg": "image",
  "image/gif": "image",
  "image/webp": "image",
  "application/pdf": "pdf",
  "video/mp4": "video",
  "video/webm": "video",
  "video/quicktime": "video",
  "audio/mpeg": "audio",
  "audio/mp4": "audio",
  "audio/x-m4a": "audio",
  "audio/m4a": "audio",
  "audio/wav": "audio",
  "audio/x-wav": "audio",
  "audio/wave": "audio",
  "audio/ogg": "audio",
  "audio/webm": "audio",
  "audio/aac": "audio",
  "audio/flac": "audio",
  "audio/x-flac": "audio",
};

/** A phone's photo the hub keeps: drawn by the browser where it can, else its JPEG preview. */
const KEPT_HEIF = new Set(["image/heic", "image/heif", "image/avif"]);

/**
 * Whether a photo of this type, named so, is one the page's decoder may read (`decodeHeic`): HEIC and HEIF, never
 * AVIF, which it has no AV1 decoder for, so is never read whole to be decoded.
 */
const decodable = (mime: string, name: string) => mime !== "image/avif" && extOf(name) !== "avif";

/** Whether the line is through a relay that holds 4 MiB a stream (`Status.relayWide`): more reads may be ahead on it. */
function relayWide(): boolean {
  try {
    return !!the().status?.relayWide;
  } catch {
    return false;
  }
}

/**
 * A file the hub keeps, of any size: its bytes as a Blob and the type its bytes say (`attachment.file`), shown in
 * `thread`, read 4 MiB at a time where the hub gives it in pieces. `more`, `stopped` and `onProgress`: as
 * `readKeptPieces` takes them.
 */
export function readKept(thread: string | null, id: string, opts: { more?: (head: KeptHead) => boolean; stopped?: () => boolean; probeLength?: number; onProgress?: OnProgress } = {}): Promise<KeptRead> {
  return readKeptPieces((args) => read("attachment.file", args), { attachment: id, ...(thread ? { thread } : {}) }, { ...opts, relay: viaRelay, wide: relayWide, binary: takesBytes, fragment: relayFragment, slow: slowLine });
}

/**
 * The JPEG preview the hub made of a phone's photo it keeps (`attachment.picture`), where it made one and this browser
 * draws it: its bytes and type. Null otherwise (none kept, as on a hub with no converter).
 */
async function keptPreview(thread: string | null, id: string): Promise<{ bytes: Uint8Array; type: string } | null> {
  try {
    const preview = await read<{ bytes_b64?: unknown; media_type?: unknown }>("attachment.picture", { attachment: id, ...(thread ? { thread } : {}) });
    if (typeof preview?.bytes_b64 !== "string") return null;
    const bytes = bytesOfBase64(preview.bytes_b64);
    const type = typeof preview.media_type === "string" ? preview.media_type : "image/jpeg";
    return entryOf(KEPT_REVIEW, type) === "image" && (await draws(bytes, type)) ? { bytes, type } : null;
  } catch {
    return null;
  }
}


/**
 * Opens a file a message carried (uploaded to the hub, `att_…`): a picture, a PDF, a video or a recording at once in
 * the Deliverable Overlay, where notes go on the thread's draft (or `to`, an ask's answer); anything else in the
 * Deliverable Surface beside the thread, as the deliverable it is (`Artifact { attachment }`; DELIVERABLES_UNIFIED_SPEC
 * 19, point 11), read-only, with Download. Its first piece (`KEPT_PROBE` bytes) says what it is and how large: it is
 * read no further here (the surface reads it by its own way, a PDF by range), but a phone's photo this browser draws.
 * A newer open stops the reading (`stopOpening`).
 */
export async function openKeptFile(thread: string | null, id: string, name: string, messageable = true, to?: Sink | null, nav?: OverlayNav | null): Promise<void> {
  // With no thread (a new discussion's draft), only the member's own uploads are read, and comments go nowhere.
  const notes: string | Sink | null = to ?? (messageable && thread ? thread : null);
  const open = begin(openKey.kept(id), name);
  if (!open) return;
  open.nav = nav;
  try {
    await openKept(thread, id, name, notes, open);
  } finally {
    open.done();
  }
}

async function openKept(thread: string | null, id: string, name: string, notes: string | Sink | null, open: Open): Promise<void> {
  const { still, signal } = open;
  const beside = (mime?: string) =>
    toAsk(notes)
      ? showFile({ kind: "artifact", attachment: id, name, ...(mime ? { mime } : {}), thread }, notes, name, { nav: open.nav })
      : openInSurface(thread, { kind: "artifact", attachment: id, name, thread }, () => void saveKept(thread, id, name));
  // A phone's photo is read whole only where the browser may draw it: elsewhere its preview stands in. Anything shown
  // in the overlay is read no further than its first piece here: the surface reads the rest by its own way.
  const shown = (h: KeptHead) => (KEPT_HEIF.has(h.mime) ? mayDrawHeic() && (h.size === null || h.size <= MOST) : false);
  try {
    const got = await readKept(thread, id, { more: shown, stopped: () => !still(), probeLength: KEPT_PROBE });
    if (!still()) return;
    const size = got.complete ? got.blob.size : (got.size ?? got.blob.size);
    if (entryOf(KEPT_REVIEW, got.mime)) {
      // Typed as its bytes say (the hub's sniff), never as its name says.
      return showFile({ kind: "artifact", attachment: id, name, mime: got.mime, thread }, notes, name, { nav: open.nav });
    }
    // A phone's photo: drawn where the browser can, else the JPEG preview the hub made of it (`attachment.picture`),
    // else, where the hub made none (no converter where it runs), decoded here from the photo, read whole only now.
    if (KEPT_HEIF.has(got.mime)) {
      if (got.complete && size <= MOST && (await draws(got.blob, got.mime))) return void (still() && showPicture(name, got.blob, got.mime, notes, open.nav));
      if (!still()) return;
      const preview = await keptPreview(thread, id);
      if (!still()) return;
      if (preview) return showPicture(name, preview.bytes, preview.type, notes, open.nav);
      if (size <= MOST && decodable(got.mime, name)) {
        try {
          const whole = got.complete ? got.blob : (await readKept(thread, id, { stopped: () => !still() })).blob;
          if (!still()) return;
          const decoded = await decodeHeic(whole, { signal });
          if (!still()) return;
          if (decoded) return showPicture(name, decoded, decoded.type, notes, open.nav);
        } catch {
          // Not read whole after all: named in the surface, with Download.
        }
        if (!still()) return;
      }
    }
    beside(got.mime);
  } catch (err) {
    if (err instanceof ReadStopped || !still()) return;
    beside();
  }
}

/** Saves a kept file as it is, of any size: what a file the hub keeps does when there is no thread to show it beside. */
async function saveKept(thread: string | null, id: string, name: string): Promise<void> {
  const t = transfer(name);
  try {
    const got = await readKept(thread, id, { stopped: t.stopped, onProgress: t.onProgress });
    t.done();
    if (!t.stopped()) download(name, got.blob, got.mime);
  } catch (err) {
    t.done();
    if (isStop(err) || t.stopped()) return;
    toast({ text: tr("files.save.failedWhy", { name, why: String((err as Error).message ?? err) }), tone: "fault" });
  }
}

/** The type a file still on this device is shown as: what the browser says of it, else what its name says. */
function localType(file: Blob, name: string): string {
  if (file.type) return file.type.toLowerCase();
  const e = extOf(name);
  return entryOf(PICTURE, e) ?? entryOf(MEDIA, e)?.mime ?? entryOf(HEIF, e) ?? "application/octet-stream";
}

/**
 * Opens a file still on this device: a composer's chip, uploading or waiting to be sent, shown at once from its own
 * bytes, as a sent one is from the hub's (`openKeptFile`): Review for a picture, a PDF, a video or a recording; the
 * Deliverable Surface beside the thread for anything else. A phone's photo this browser cannot draw is shown by the
 * hub's preview once the hub keeps it (`attId`) and made one, else decoded here from its own bytes (`decodeHeic`),
 * never read back from the hub; with neither, it opens in the surface. `thread`: the draft comments go on, when it
 * takes messages (`messageable`); none (a new discussion), it is only shown, or saved where there is no thread to show
 * it beside.
 */
export async function openLocalFile(file: Blob, opts: { name: string; attId?: string | null; thread?: string | null; messageable?: boolean; to?: Sink | null }): Promise<void> {
  const { name } = opts;
  const thread = opts.thread ?? null;
  const notes: string | Sink | null = opts.to ?? (opts.messageable !== false && thread ? thread : null);
  const open = begin(file, name);
  if (!open) return;
  try {
    await openLocal(file, name, opts.attId ?? null, thread, notes, open);
  } finally {
    open.done();
  }
}

async function openLocal(file: Blob, name: string, attId: string | null, thread: string | null, notes: string | Sink | null, open: Open): Promise<void> {
  const { still, signal } = open;
  const mime = localType(file, name);
  const local = (): DeliverableTarget => ({ kind: "local", blob: file.type === mime ? file : new Blob([file], { type: mime }), name });
  const beside = () => (toAsk(notes) ? showFile(local(), notes, name) : openInSurface(thread, local(), () => download(name, file, mime)));
  if (entryOf(KEPT_REVIEW, mime)) {
    // Typed as worked out, never as the File says (often nothing): Safari plays no untyped recording, and a PDF is
    // never left to sniffing. Shown from its own bytes, of any size: they are on this device already.
    return showFile({ kind: "local", blob: file.type === mime ? file : new Blob([file], { type: mime }), name }, notes, name);
  }
  if (KEPT_HEIF.has(mime) || entryOf(HEIF, extOf(name))) {
    if (file.size <= MOST && (await draws(file, mime))) return void (still() && showPicture(name, file, mime, notes));
    if (!still()) return;
    // The hub's JPEG preview, once it keeps the photo and made one: shown as a sent one is.
    if (attId) {
      const preview = await keptPreview(thread, attId);
      if (!still()) return;
      if (preview) return showPicture(name, preview.bytes, preview.type, notes);
    }
    // Else decoded here, from the bytes this device already holds (never an AVIF: there is no decoder here for it).
    const decoded = file.size <= MOST && decodable(mime, name) ? await decodeHeic(file, { signal }) : null;
    if (!still()) return;
    if (decoded) return showPicture(name, decoded, decoded.type, notes);
  }
  beside();
}
