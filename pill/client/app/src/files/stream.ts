// A file read straight from the hub by plain HTTP, when the screen reaches it directly (this machine, the tailnet over
// `https`, or a Tailscale address over plain `http` from a page that is not secure): a short-lived ticket (`files.stream_ticket`) names one file, and `/files/stream/<ticket>` on the hub's
// own address gives its bytes, whole or by `Range`. A download is then saved by the browser with no copy in the page,
// a video or a recording seeks at once, and a picture or a PDF loads without base64 over the line (saving one is
// `download.ts`'s). Through a pill.link
// relay, on the local network (end to end, `/e2e`) or from a hub too old to make tickets there is no such address
// (`directHttpOrigin` is null, or the read is refused): the line's own reads are used instead, as before.
//
// A video or a recording plays from the hub's address only when that is the page's own origin (the app as the hub
// serves it): the app's policy lets media, pictures and frames come from `'self'`, `data:` and `blob:` alone, so a page
// never fetches what it names from another address. From another origin (app.pill.link) a file is read by `fetch`
// (which the policy's `connect-src` allows) into a `blob:`. A download is a link the browser follows, under no such
// policy.
//
// Also here: a long text read a window at a time, each window cut at a character's edge, so a file of any size shows
// its start at once and more on asking.

import { read, the } from "../sync";
import type { DirectUpload } from "../attach/transfer";
import { readBody } from "./progress";
import type { OnProgress } from "./progress";
import { encodingOf } from "./textEncoding";
import type { TextEncoding } from "./textEncoding";

/** The file a ticket names, as `files.stream_ticket` takes it. */
export type StreamTarget =
  /** A file the hub keeps (`att_…`); with `thread`, only one that thread may send. */
  | { kind: "attachment"; attachment: string; thread?: string }
  /** A file on a machine: read for `thread` (where it runs) or on `node`, as the line's own reads of it. */
  | { kind: "node"; node?: string; thread?: string; path: string };

/** A file's address on the hub, and what the hub says of it. */
export interface StreamUrl {
  url: string;
  size: number;
  media_type: string;
  name: string;
}

/** What the hub's address must start with for a ticket's path to be taken (`file_stream.rs` `PATH_PREFIX`). */
const PATH_PREFIX = "/files/stream/";
/** How long a check that the address answers may take before the line's reads are used instead. */
const PROBE_MOST = 4_000;

/**
 * Whether an answer is the hub's file and not something else at that address: the hub says every file's
 * `Content-Disposition` (`file_stream.rs`, exposed to other origins too), and a server in front of the hub that passes
 * on the line alone (a proxy, a static host) answers the path with a page of its own (its `index.html`), which must
 * never be shown or saved as the file.
 */
export const isFileAnswer = (res: Response): boolean => res.ok && !!res.headers.get("content-disposition");

/**
 * How an upload goes to the hub by plain HTTP while the line is straight to it (`attach/transfer.ts` `DirectUpload`):
 * its address, asked as the upload starts, and its upload ticket.
 */
export function directUpload(): DirectUpload {
  return { origin: directOrigin, ticket: (upload_id) => read("files.upload_ticket", { upload_id }) };
}

/** Whether the hub takes an upload's pieces pipelined (its welcome's `pipelined_upload`): else one at a time. */
export function hubPipelinesUploads(): boolean {
  try {
    return !!the().status?.features?.includes("pipelined_upload");
  } catch {
    return false;
  }
}

/** The fragment the line's relay agreed (`Status.relayFragment`), 0 when not through such a relay or not known. */
export function relayFragment(): number {
  try {
    const fragment: unknown = the().status?.relayFragment;
    return typeof fragment === "number" && Number.isFinite(fragment) && fragment > 0 ? fragment : 0;
  } catch {
    return 0;
  }
}

/** The hub's own address while the line is open straight to it (`Status.directHttpOrigin`), else null. */
export function directOrigin(): string | null {
  try {
    const origin: unknown = the().status?.directHttpOrigin;
    return typeof origin === "string" && /^https?:\/\//.test(origin) ? origin : null;
  } catch {
    return null;
  }
}

/**
 * Whether a `<video>` or `<audio>` may play from the hub's address itself: only when it is the page's own origin (the
 * app as the hub serves it). The app's policy lets media come from `'self'`, `data:` and `blob:` alone (`front.rs`
 * `APP_CSP`, `public/_headers`), so a page never fetches what it names from another address; from another origin
 * (app.pill.link) a file is read into a `blob:` instead (`streamBlob`).
 */
export function playsFrom(origin: string | null, page: string | null = pageOrigin()): boolean {
  if (!origin || !page) return false;
  try {
    return new URL(origin).origin === new URL(page).origin;
  } catch {
    return false;
  }
}

/** The page's own origin, where there is a page. */
function pageOrigin(): string | null {
  const loc = (globalThis as { location?: { origin?: unknown } }).location;
  return typeof loc?.origin === "string" && loc.origin !== "null" ? loc.origin : null;
}

/** A `StreamTarget` with no empty part (the hub reads a missing one as none). */
function cleanTarget(target: StreamTarget): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(target)) if (v !== undefined && v !== null && v !== "") out[k] = v;
  return out;
}

/**
 * A file's address on the hub, to be read by plain HTTP: `inline` to be shown, `attachment` to be saved. Null when
 * there is none to use (through a relay, end to end on the local network, offline, or a hub that makes no tickets or
 * refuses this one): the caller then reads it over the line.
 */
export async function mintStreamUrl(target: StreamTarget, disposition: "inline" | "attachment" = "inline"): Promise<StreamUrl | null> {
  const origin = directOrigin();
  if (!origin) return null;
  let got: Record<string, unknown> | null | undefined;
  try {
    got = await read<Record<string, unknown>>("files.stream_ticket", { target: cleanTarget(target), disposition });
  } catch {
    return null;
  }
  const path = got?.url_path;
  if (typeof path !== "string" || !path.startsWith(PATH_PREFIX) || !/^[0-9a-f]+$/.test(path.slice(PATH_PREFIX.length))) return null;
  const size = Number(got?.size);
  return {
    url: origin + path,
    size: Number.isFinite(size) && size >= 0 ? size : 0,
    media_type: typeof got?.media_type === "string" ? got.media_type : "application/octet-stream",
    name: typeof got?.name === "string" ? got.name : "",
  };
}

/**
 * Whether the hub answers at `url` (a `HEAD`, which also keeps its ticket alive): a ticket's address can still fail
 * where a page cannot reach it (a browser that keeps an `https` page from this machine's plain address, a proxy that
 * does not pass the path). Never true for an answer that is not the file. `signal`: the asker no longer needs the answer
 * (another address answered first): the request is let go at once, and the answer is false.
 */
export async function answers(url: string, most = PROBE_MOST, signal?: AbortSignal): Promise<boolean> {
  if (typeof fetch !== "function" || signal?.aborted) return false;
  const stop = typeof AbortController === "function" ? new AbortController() : null;
  const timer = stop ? setTimeout(() => stop.abort(), most) : null;
  const giveUp = () => stop?.abort();
  signal?.addEventListener("abort", giveUp, { once: true });
  try {
    const res = await fetch(url, { method: "HEAD", cache: "no-store", credentials: "omit", referrerPolicy: "no-referrer", ...(stop ? { signal: stop.signal } : {}) });
    return isFileAnswer(res);
  } catch {
    return false;
  } finally {
    if (timer) clearTimeout(timer);
    signal?.removeEventListener("abort", giveUp);
  }
}

// Saving a file from the hub's address (a ticket that says `attachment`) is `download.ts`'s: one way for the browser,
// the installed PWA on an iPhone or iPad, and the iOS and Android apps.

/** A file over what is read into the page to be shown (`streamBlob`'s `most`): its size, as the hub said it. */
export class TooLargeToShow extends Error {
  constructor(readonly size: number) {
    super("Too large to show");
    this.name = "TooLargeToShow";
  }
}

/**
 * A file's bytes read from the hub's address into a Blob (a picture, a PDF, or a video from another origin): one plain
 * HTTP read, no base64, no line. Null when there is no such address, it fails, or `signal` stops it (the file closed or
 * another opened); `type` stands in for the hub's when given (a PDF is never sniffed). Over `most` bytes,
 * `TooLargeToShow` before any is read. `onProgress`: how far the read has got.
 */
export async function streamBlob(target: StreamTarget, type?: string, most = Infinity, signal?: AbortSignal, onProgress?: OnProgress): Promise<{ blob: Blob; size: number; mime: string } | null> {
  const got = await mintStreamUrl(target, "inline");
  if (!got || typeof fetch !== "function" || signal?.aborted) return null;
  if (got.size > most) throw new TooLargeToShow(got.size);
  try {
    const res = await fetch(got.url, { cache: "no-store", credentials: "omit", referrerPolicy: "no-referrer", ...(signal ? { signal } : {}) });
    if (!isFileAnswer(res)) return null;
    const mime = type || got.media_type;
    const blob = new Blob([await (onProgress ? readBody(res, { onProgress, signal }) : res.blob())], { type: mime });
    return { blob, size: blob.size, mime };
  } catch {
    return null;
  }
}

/**
 * A video's or a recording's address on the hub, checked to answer, and a way to make it again: a ticket lasts two
 * minutes from its last read (fifteen at most), so one paused longer is made anew where it stopped (`rearm`). Only
 * where it may play from there (`playsFrom`): null elsewhere.
 */
export async function streamMedia(target: StreamTarget): Promise<{ url: string; size: number; mime: string; remint: () => Promise<string | null> } | null> {
  if (!playsFrom(directOrigin())) return null;
  const got = await mintStreamUrl(target, "inline");
  if (!got || !(await answers(got.url))) return null;
  return { url: got.url, size: got.size, mime: got.media_type, remint: async () => (await mintStreamUrl(target, "inline"))?.url ?? null };
}

/** The most times one player's address is made again: a way that keeps failing is let fail. */
const REARM_MOST = 8;

/**
 * A `<video>` or `<audio>` that failed on the hub's address (its ticket ran out while paused, or a seek long after):
 * its address is made again, and it goes on where it was, playing if it was. A second failure before it loads again
 * is `failed`'s, as is one with no way to make it again. `REARM_MOST` counts failures in a row: once it plays again the
 * count starts over, so a long recording outlives any number of tickets (each lasts fifteen minutes at most).
 */
export function rearm(el: HTMLMediaElement, remint: (() => Promise<string | null>) | undefined, failed?: () => void): void {
  const tag = el as HTMLMediaElement & { __rearming?: boolean; __rearmed?: number; __rearmWatch?: boolean };
  if (!remint || tag.__rearming || (tag.__rearmed ?? 0) >= REARM_MOST) return void failed?.();
  if (!tag.__rearmWatch && typeof el.addEventListener === "function") {
    tag.__rearmWatch = true;
    el.addEventListener("playing", () => (tag.__rearmed = 0));
  }
  tag.__rearming = true;
  tag.__rearmed = (tag.__rearmed ?? 0) + 1;
  const at = Number.isFinite(el.currentTime) ? el.currentTime : 0;
  const playing = !el.paused && !el.ended;
  void remint().then(
    (url) => {
      if (!url) {
        tag.__rearming = false;
        return failed?.();
      }
      const back = () => {
        tag.__rearming = false;
        try {
          if (at > 0) el.currentTime = at;
        } catch {
          /* not seekable yet: from the start */
        }
        if (playing) void el.play()?.catch(() => {});
      };
      el.addEventListener("loadedmetadata", back, { once: true });
      el.src = url;
      el.load?.();
    },
    () => {
      tag.__rearming = false;
      failed?.();
    },
  );
}

// ------------------------------------------------------------------ a long text, a window at a time

/** How much of a text is read at once. */
export const TEXT_WINDOW = 256 << 10;

/**
 * How many of `bytes` end on a character's edge: a trailing character cut short by the window (a lead byte whose
 * continuation bytes are past its end) is left for the next window. `final`: these are the file's last bytes, kept
 * whole (a cut character there is the file's own, and decoding says so).
 */
export function utf8Edge(bytes: Uint8Array, final: boolean): number {
  const n = bytes.length;
  if (final || n === 0) return n;
  // Back over at most three continuation bytes (`10xxxxxx`) to the lead byte they belong to.
  let i = n - 1;
  let back = 0;
  while (i >= 0 && back < 3 && (bytes[i]! & 0xc0) === 0x80) i--, back++;
  if (i < 0) return n;
  const lead = bytes[i]!;
  const need = lead >= 0xf0 ? 4 : lead >= 0xe0 ? 3 : lead >= 0xc0 ? 2 : 1;
  return n - i < need ? i : n;
}

/** The UTF-16 code unit at `i`. */
const unitAt = (bytes: Uint8Array, i: number, encoding: TextEncoding): number => (encoding === "utf-16le" ? bytes[i]! | (bytes[i + 1]! << 8) : (bytes[i]! << 8) | bytes[i + 1]!);

/** `utf8Edge` for UTF-16: a lone last byte, and a first surrogate whose second is past the end, are left for the next. */
function utf16Edge(bytes: Uint8Array, final: boolean, encoding: TextEncoding): number {
  if (final) return bytes.length;
  const n = bytes.length & ~1;
  return n > 0 && (unitAt(bytes, n - 2, encoding) & 0xfc00) === 0xd800 ? n - 2 : n;
}

/** How many of the UTF-16 units of `bytes` are `unit`. */
function unitsIn(bytes: Uint8Array, unit: number, encoding: TextEncoding): number {
  let n = 0;
  for (let i = 0; i + 1 < bytes.length; i += 2) if (unitAt(bytes, i, encoding) === unit) n++;
  return n;
}

/** Just past the last line end (`\n`) in the first `end` bytes, 0 with none: in UTF-16 a whole unit, never half of another. */
function afterLastLine(bytes: Uint8Array, end: number, encoding: TextEncoding): number {
  // A UTF-8 newline byte is never part of a longer character.
  if (encoding === "utf-8") return bytes.subarray(0, end).lastIndexOf(0x0a) + 1;
  for (let i = end - 2; i >= 0; i -= 2) if (unitAt(bytes, i, encoding) === 0x0a) return i + 2;
  return 0;
}

/** A window of a text, read: its words, how many bytes they are, how large the file is, and its encoding. */
export interface TextPiece {
  text: string;
  /** Bytes of the file these words are: the next window starts this far on. */
  used: number;
  size: number;
  encoding: TextEncoding;
}

/** At most one broken sequence in this many bytes for a window still to be words (`wordsOf`). */
export const BROKEN_MOST = 64;

/**
 * The fewest bytes a later window's broken sequences are judged against (`wordsOf`): a file's last window can be a few
 * bytes, and one stray byte in it would otherwise be "more than one in 64" and stop Load more for good (R1-M3). The
 * file's start (offset 0) is still judged on its own bytes: that is where a file is told apart from words.
 */
export const BROKEN_FLOOR = 4096;

/** How many times `bytes` hold U+FFFD written as UTF-8 (`EF BF BD`): a text's own replacement characters. */
function replacementsIn(bytes: Uint8Array): number {
  let n = 0;
  for (let i = bytes.indexOf(0xef); i >= 0 && i + 2 < bytes.length; i = bytes.indexOf(0xef, i + 1)) if (bytes[i + 1] === 0xbf && bytes[i + 2] === 0xbd) n++;
  return n;
}

/**
 * Words from a window of a file's bytes at `offset`. A window that is not the file's end stops after its last line
 * (`\n`), so no line is cut in two on screen; one with no line end in it (a minified file) stops at its last
 * character's edge instead, a character the window cut left whole for the next. A window that ends inside its only
 * character (never a whole window's worth) is read whole. Only the file's own start may lose a byte-order mark.
 *
 * `encoding`: what the file's start said it is (its byte-order mark, `encodingOf`), which a later window is read in, as
 * it has no mark of its own. A UTF-16 file's windows all start on a whole unit, as each stops on one.
 *
 * Decoded leniently: a stray byte that is not UTF-8 (one bad line in a long log) shows as U+FFFD and the rest reads on,
 * so Load more is never stopped for good by it. Throws `NotText` when they are not words at all (a binary file named as
 * text): bytes that do not all decode and hold a NUL, or more than one broken sequence in `BROKEN_MOST` bytes, in UTF-16
 * units (of at least `BROKEN_FLOOR` past the file's start, so a short last window with one stray byte still reads on).
 */
export function wordsOf(bytes: Uint8Array, offset: number, size: number, encoding: TextEncoding = offset > 0 ? "utf-8" : encodingOf(bytes)): TextPiece {
  const utf8 = encoding === "utf-8";
  const final = offset + bytes.length >= size;
  let used = utf8 ? utf8Edge(bytes, final) : utf16Edge(bytes, final, encoding);
  if (!final) used = afterLastLine(bytes, used, encoding) || used;
  if (used === 0 && bytes.length) used = bytes.length;
  const chunk = bytes.subarray(0, used);
  try {
    return { text: new TextDecoder(encoding, { fatal: true, ignoreBOM: offset > 0 }).decode(chunk), used, size, encoding };
  } catch {
    // Not all of it decodes: read leniently, unless it looks like no words at all (a NUL, or too much of it broken).
    if (utf8 ? chunk.includes(0) : unitsIn(chunk, 0, encoding) > 0) throw new NotText(size);
    const text = new TextDecoder(encoding, { ignoreBOM: offset > 0 }).decode(chunk);
    let shown = 0;
    for (let i = text.indexOf("\uFFFD"); i >= 0; i = text.indexOf("\uFFFD", i + 1)) shown++;
    const broken = shown - (utf8 ? replacementsIn(chunk) : unitsIn(chunk, 0xfffd, encoding));
    const held = utf8 ? chunk.length : chunk.length / 2;
    if (broken * BROKEN_MOST > (offset > 0 ? Math.max(held, BROKEN_FLOOR) : held)) throw new NotText(size);
    return { text, used, size, encoding };
  }
}

/** A file's bytes that are not words; `size`: how large the file is, when that is known. */
export class NotText extends Error {
  constructor(readonly size?: number) {
    super("Can't show this kind of file");
    this.name = "NotText";
  }
}

/** Reads `length` bytes of a file from `offset`: its bytes (fewer at its end) and its whole size. */
export type RangeRead = (offset: number, length: number) => Promise<{ bytes: Uint8Array; size: number }>;

/** A text on screen, a window at a time: what is shown, how far into the file that is, how large it is, its encoding. */
export interface TextView {
  text: string;
  loaded: number;
  size: number;
  encoding: TextEncoding;
}

/** Whether more of a text can be shown here: some of it is still unread, however much is on screen. */
export const moreToShow = (v: Pick<TextView, "loaded" | "size">) => v.loaded < v.size;

/** The first window of a text (`TEXT_WINDOW`): all of a small file, the start of a large one. */
export async function firstWindow(range: RangeRead): Promise<TextView> {
  const { bytes, size } = await range(0, TEXT_WINDOW);
  const piece = wordsOf(bytes, 0, Math.max(size, bytes.length));
  return { text: piece.text, loaded: piece.used, size: piece.size, encoding: piece.encoding };
}

/**
 * The next window of a text, after what `view` shows: its words added on. One that reads nothing (the file shrank)
 * ends it where it is, so Load more never asks again for nothing.
 */
export async function nextWindow(view: TextView, range: RangeRead): Promise<TextView> {
  if (!moreToShow(view)) return view;
  const { bytes, size } = await range(view.loaded, TEXT_WINDOW);
  if (!bytes.length) return { ...view, size: view.loaded };
  const piece = wordsOf(bytes, view.loaded, Math.max(size, view.loaded + bytes.length), view.encoding);
  return { ...view, text: view.text + piece.text, loaded: view.loaded + piece.used, size: piece.size };
}
