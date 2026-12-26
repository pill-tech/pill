// A file going up to the hub (`attachment.upload`) and a kept file read back (`attachment.file`), of any size: a small
// one in one call, a large one a piece at a time, so no file is ever held whole as base64 in the page; a few uploads at
// once, the rest waiting their turn. Through a pill.link relay the pieces are smaller, so one fits what the relay
// may hold of a stream; how many bytes go up unanswered at once is the engine's to pace, for every command and read
// on the line alike (`@pill/sync`, `pace.ts`).

import { WIDEST_FRAGMENT, base64Cost } from "../../../sync/src/pace.js";
import type { OnProgress } from "../files/progress";

/** The size of one piece: a file at most this is sent whole, one larger in pieces of this; also what a read asks. */
export const CHUNK_BYTES = 4 * 1024 * 1024;

/**
 * The size of one piece going up through a pill.link relay. The Cloudflare relay holds what a device sends past the
 * hub's credit in memory, at most 1 MiB a stream, and drops the device's whole line (4029) past that: a device never
 * sees that credit. A piece of this size costs the relay about 690 KiB (`relayCost`), under the engine's 768 KiB in
 * flight (`RELAY_IN_FLIGHT`), so one piece fits and a second waits for the first's answer.
 */
export const RELAY_CHUNK_BYTES = 512 * 1024;

/**
 * The most of a file one read over the line asks for through a pill.link relay. The relay carries a message in sealed
 * fragments of 16 KiB with a 64 KiB window a stream: a 4 MiB piece (5.33 MiB as base64) is hundreds of fragments, tens
 * of seconds on a phone, with the hub's answer to a ping behind it. 256 KiB, as the hub's own feed sends a chunk through
 * one (`feed.rs` `chunk_bytes`), comes in well inside its stall time.
 */
export const RELAY_READ_BYTES = 256 * 1024;

/**
 * How many pieces of one upload are on their way at once, after the first (which goes alone, so a hub that cannot
 * take pieces is found before any more are sent, unless its welcome said `pipelined_upload`). The hub applies them one at a time in the order sent (one command
 * lane per line), so each is still where the last ended; through a relay the engine paces their bytes as ever.
 * Pipelined, a long or far line carries several pieces per round trip instead of one.
 */
export const UPLOAD_PIECES_AHEAD = 3;
/**
 * Through a relay, where each round trip is long and the pieces small (`RELAY_CHUNK_BYTES`): five on their way, about
 * 3.4 MiB as the relay counts them, what a new pill.link lets a line have in flight (`pace.ts` `RELAY_IN_FLIGHT_WIDE`).
 * An older relay's line holds less: the engine's pacer keeps the rest back until there is room.
 */
export const RELAY_UPLOAD_PIECES_AHEAD = 5;

/**
 * What a piece leaves for its command (or a read's answer for its JSON) when the line carries a file's bytes as they
 * are (`binary`: the welcome said `binary_bytes`): a piece of `RELAY_CHUNK_BYTES - BINARY_ENVELOPE` and its command are
 * exactly two of a pill.link relay's 256 KiB sealed fragments, never two and a sliver (each fragment is a message the
 * relay is billed for), and the same holds for `CHUNK_BYTES` and the sliver past it straight to the hub.
 */
export const BINARY_ENVELOPE = 2 * 1024;

/**
 * Through a relay on a line that carries bytes as they are, six pieces on their way: 3 MiB, what a new pill.link lets
 * a line have in flight (`pace.ts` `RELAY_IN_FLIGHT_WIDE`), where five in base64 were.
 */
export const RELAY_UPLOAD_PIECES_AHEAD_BINARY = 6;

/**
 * Through a relay that agreed 512 KiB fragments (`fragment`: `pace.ts` `WIDEST_FRAGMENT`) on a line that carries bytes
 * as they are, a piece and its command are one sealed fragment (`pieceBytes`): eight on their way at first, one more
 * as each is answered, at most twelve, about what such a relay lets a line have in flight (`RELAY_IN_FLIGHT_512`, 6
 * MiB; the engine's pacer holds back any past it).
 */
export const RELAY_UPLOAD_PIECES_AHEAD_512 = 8;
export const RELAY_UPLOAD_PIECES_AHEAD_512_MOST = 12;

/**
 * How many reads of one kept file are on their way at once, after the first (which says the file's size): through a
 * relay, `RELAY_READ_BYTES` each (4 MiB in flight: a new pill.link's window); else `CHUNK_BYTES` each. The hub
 * answers up to 8 reads of a line at once (the rest wait their turn there), in any order; they are put back in order.
 */
export const RELAY_READS_AHEAD = 16;
export const READS_AHEAD = 3;
/**
 * Through a relay that holds little (pill.link before its 256 KiB frames, the Rust relay: `Status.relayWide` false),
 * where every hub → device message waits behind what is ahead of it: two reads ahead, never seconds of a file in front
 * of the chat.
 */
export const NARROW_RELAY_READS_AHEAD = 2;

/**
 * Through a relay on a line that carries bytes as they are: reads of `2 * RELAY_READ_BYTES - BINARY_ENVELOPE` (each
 * answer two whole 256 KiB fragments), eight on their way: 4 MiB, a new pill.link's window, half the reads (and the
 * relay's messages) for the same bytes.
 */
export const RELAY_READ_BYTES_BINARY = 2 * RELAY_READ_BYTES - BINARY_ENVELOPE;
export const RELAY_READS_AHEAD_BINARY = 8;

/**
 * Through a relay that agreed 512 KiB fragments on a line that carries bytes as they are: the same reads (each answer
 * one whole fragment), eight on their way at first, one more as each is taken, at most twelve: 6 MiB of the 8 MiB
 * such a relay holds a stream on its way to the device.
 */
export const RELAY_READS_AHEAD_512 = 8;
export const RELAY_READS_AHEAD_512_MOST = 12;

/**
 * The smallest file sent by plain HTTP when there is a way (`DirectUpload`): a ticket, the PUT and the command that keeps
 * it are three round trips, where a file this small goes whole in one command.
 */
export const DIRECT_UPLOAD_MIN = 1024 * 1024;

/** Where an upload ticket sends a file (`file_stream.rs` `UPLOAD_PREFIX`). */
export const UPLOAD_PATH_PREFIX = "/files/upload/";

/**
 * The hub's own address for plain HTTP, while the line is straight to it (Tailscale, this machine), and how to ask it
 * for an upload ticket (`files.upload_ticket`): a file then goes up whole as its own bytes (`PUT
 * /files/upload/<ticket>`, no base64, no line), and one `attachment.upload` with no bytes keeps it.
 */
export interface DirectUpload {
  origin: string | null | (() => string | null);
  ticket: (uploadId: string) => Promise<unknown>;
  /** The fetch to send it with (tests, Node). */
  fetch?: typeof fetch;
}

/**
 * Sends `file` whole to the hub by plain HTTP under `upload_id` (`DirectUpload`): true once the hub holds all of it,
 * false when this way cannot be used (no address, a hub that makes no upload tickets, an answer that is not 201): the
 * caller then sends it over the line. `stopped` is asked as it goes; once true it fails with `UploadStopped`.
 */
async function putWhole(direct: DirectUpload, file: Blob, uploadId: string, name: string, stopped?: () => boolean): Promise<boolean> {
  const origin = typeof direct.origin === "function" ? direct.origin() : direct.origin;
  if (!origin) return false;
  let got: unknown;
  try {
    got = await direct.ticket(uploadId);
  } catch {
    return false;
  }
  const path = (got as { url_path?: unknown } | null | undefined)?.url_path;
  if (typeof path !== "string" || !path.startsWith(UPLOAD_PATH_PREFIX) || !/^[0-9a-f]+$/.test(path.slice(UPLOAD_PATH_PREFIX.length))) return false;
  const stop = new AbortController();
  const watch = stopped ? setInterval(() => stopped() && stop.abort(), 200) : null;
  try {
    const res = await (direct.fetch ?? fetch)(origin + path, { method: "PUT", body: file, headers: { "content-type": "application/octet-stream" }, signal: stop.signal, cache: "no-store" });
    await res.arrayBuffer().catch(() => null);
    return res.status === 201;
  } catch (e) {
    if (stopped?.()) throw new UploadStopped(name);
    void e;
    return false;
  } finally {
    if (watch) clearInterval(watch);
  }
}

/**
 * The size of one piece going up: `RELAY_CHUNK_BYTES` when it may cross a relay, else `CHUNK_BYTES`; on a line that
 * carries bytes as they are (`binary`), less `BINARY_ENVELOPE`, so a piece and its command fill whole fragments: two
 * of a 256 KiB relay's, one of a 512 KiB relay's (`WIDEST_FRAGMENT`).
 */
export function pieceBytes(relay: boolean, binary = false): number {
  return (relay ? RELAY_CHUNK_BYTES : CHUNK_BYTES) - (binary ? BINARY_ENVELOPE : 0);
}

/**
 * What sending `bytes` of a file as one `attachment.upload` costs the relay's buffer for the stream, at most: its
 * base64 and the command around it (name, id, offset, done, the file's name and type), as the engine counts it.
 */
export function relayCost(bytes: number): number {
  return base64Cost(bytes);
}

/** A piece's size in words, as a person reads it: `4 MB`, `512 KB`. */
function sizeWords(bytes: number): string {
  return bytes >= 1024 * 1024 ? `${Math.round(bytes / (1024 * 1024))} MB` : `${Math.round(bytes / 1024)} KB`;
}

/** How many uploads run at once; the rest wait, their chips loading. */
export const UPLOADS_AT_ONCE = 3;

/** An answer the hub gives a command: `ok` with its output, or a reason. */
export type Answer = { ok: boolean; output?: unknown; reason?: unknown };
export type Send = (name: string, args: Record<string, unknown>) => Promise<Answer>;

/** What the hub keeps an upload as. */
export interface Kept {
  id: string;
  name: string;
  mime: string;
}

/** An upload stopped on purpose (its chip taken off, the composer gone): said to no one. */
export class UploadStopped extends Error {
  constructor(name: string) {
    super(`Stopped uploading ${name}`);
    this.name = "UploadStopped";
  }
}

/** A kept file's read stopped on purpose (its sheet closed). */
export class ReadStopped extends Error {
  constructor() {
    super("Stopped reading");
    this.name = "ReadStopped";
  }
}

type Base64Bytes = Uint8Array & { toBase64?: () => string };
type FromBase64 = { fromBase64?: (s: string) => Uint8Array };

/** Bytes as base64: the browser's own where it has one, else a piece at a time (one call over all would overflow). */
export function base64OfBytes(bytes: Uint8Array): string {
  const own = (bytes as Base64Bytes).toBase64;
  if (typeof own === "function") return own.call(bytes);
  let bin = "";
  const STEP = 0x8000;
  for (let i = 0; i < bytes.length; i += STEP) bin += String.fromCharCode(...bytes.subarray(i, i + STEP));
  return btoa(bin);
}

/** Base64 as bytes: the browser's own where it has one. */
export function bytesOfBase64(b64: string): Uint8Array {
  const own = (Uint8Array as unknown as FromBase64).fromBase64;
  if (typeof own === "function") return own(b64);
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** A Blob's bytes as base64: read natively by the page (`readAsDataURL`) where it can, never decoded in a loop. */
export function base64OfBlob(blob: Blob): Promise<string> {
  if (typeof FileReader === "function") {
    return new Promise((done, fail) => {
      const r = new FileReader();
      // An empty Blob reads as `data:` with no comma: nothing.
      r.onload = () => done(String(r.result).replace(/^data:[^,]*,?/, ""));
      r.onerror = () => fail(r.error);
      r.readAsDataURL(blob);
    });
  }
  return blob.arrayBuffer().then((b) => base64OfBytes(new Uint8Array(b)));
}

/** A new upload's id: `ul_` and 32 random hex digits (crypto's, also over plain http where `randomUUID` is missing). */
export function newUploadId(): string {
  const c = typeof crypto !== "undefined" ? crypto : undefined;
  let hex: string;
  if (typeof c?.randomUUID === "function") hex = c.randomUUID().replace(/-/g, "");
  else if (typeof c?.getRandomValues === "function") hex = Array.from(c.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
  else hex = Array.from({ length: 32 }, () => Math.floor(Math.random() * 16).toString(16)).join("");
  return `ul_${hex}`;
}

/** A queue that runs at most `most` tasks at once, the rest in the order they came. */
export function queue(most: number): <T>(task: () => Promise<T>) => Promise<T> {
  let running = 0;
  const waiting: Array<() => void> = [];
  const next = () => {
    while (running < most && waiting.length) waiting.shift()!();
  };
  return <T>(task: () => Promise<T>) =>
    new Promise<T>((done, fail) => {
      waiting.push(() => {
        running++;
        let p: Promise<T>;
        try {
          p = task();
        } catch (e) {
          p = Promise.reject(e);
        }
        p.then(done, fail).finally(() => {
          running--;
          next();
        });
      });
      next();
    });
}

/** Every upload on this page: `UPLOADS_AT_ONCE` at a time. */
export const inTurn = queue(UPLOADS_AT_ONCE);

/**
 * Uploads `file`, as `name` of type `mime`: whole when it is at most its piece size (`pieceBytes`), else in pieces sent
 * one after another under one `upload_id`, the last carrying its name and type, each read only once the one before
 * is answered. `relay`: it may cross a pill.link relay, so its pieces are `RELAY_CHUNK_BYTES` (the engine paces them
 * beside everything else on the line); a function is asked again before each piece, so a line that moves onto a
 * relay mid-upload sends the rest in relay pieces (the hub takes a piece of any size where the last one ended).
 * `onProgress`: bytes sent so far, after each piece. `stopped`: asked before anything is sent and before each piece;
 * once true, nothing more is sent and it fails with `UploadStopped`. `fail(reason)` makes the error a refusal throws,
 * in the app's words. A file the page cannot read (a folder, one moved or changed since it was picked) fails as
 * `Couldn't read <name>`.
 */
export async function uploadFile(
  send: Send,
  file: Blob,
  name: string,
  mime: string,
  opts: {
    fail?: (reason: unknown) => string;
    onProgress?: (sent: number) => void;
    stopped?: () => boolean;
    uploadId?: string;
    relay?: boolean | (() => boolean);
    /**
     * Whether the hub takes pieces pipelined (its welcome's `pipelined_upload`: a piece told again after a line drop is
     * taken where its bytes are). Asked before each piece; false (or left out): one piece at a time, answered before the
     * next, as every hub takes them.
     */
    pipelined?: boolean | (() => boolean);
    /**
     * The line carries a file's bytes as they are (its welcome said `binary_bytes`): each piece is sent as its bytes
     * (`data` a Uint8Array, never read as base64 in the page), and the engine sends them after the command, or in base64
     * on a line that turns out not to take them. Asked again before each piece. Only for a `send` that is the engine's.
     */
    binary?: boolean | (() => boolean);
    /**
     * What one sealed frame carries on the line now: the fragment its relay agreed (0 or left out: not known, as
     * before). Through a relay of `WIDEST_FRAGMENT` on a `binary` line, more pieces are on their way at once
     * (`RELAY_UPLOAD_PIECES_AHEAD_512`). Asked again before each piece.
     */
    fragment?: number | (() => number);
    /** Plain HTTP straight to the hub, when there is a way (`DirectUpload`): tried first, the line after. */
    direct?: DirectUpload;
  } = {},
): Promise<Kept> {
  const fail = (reason: unknown) => new Error(opts.fail ? opts.fail(reason) : `Couldn't upload ${name}`);
  const halt = () => {
    if (opts.stopped?.()) throw new UploadStopped(name);
  };
  const encode = async (blob: Blob) => {
    try {
      return await base64OfBlob(blob);
    } catch {
      throw new Error(`Couldn't read ${name}`);
    }
  };
  const kept = (a: Answer): Kept => {
    if (!a.ok) throw fail(a.reason);
    const o = (a.output ?? {}) as { id?: unknown; name?: unknown; mime?: unknown };
    if (typeof o.id !== "string" || !o.id) throw fail(undefined);
    return { id: o.id, name: typeof o.name === "string" && o.name ? o.name : name, mime: typeof o.mime === "string" && o.mime ? o.mime : mime };
  };
  const isRelay = () => (typeof opts.relay === "function" ? opts.relay() : opts.relay === true);
  const isBinary = () => (typeof opts.binary === "function" ? opts.binary() : opts.binary === true);
  const isPipelined = () => (typeof opts.pipelined === "function" ? opts.pipelined() : opts.pipelined === true);
  const fragmentNow = () => (typeof opts.fragment === "function" ? opts.fragment() : (opts.fragment ?? 0));
  /** A piece's bytes as they are: the page never makes base64 of them. */
  const bytesOfBlob = async (blob: Blob) => {
    try {
      return new Uint8Array(await blob.arrayBuffer());
    } catch {
      throw new Error(`Couldn't read ${name}`);
    }
  };
  // One piece (or the whole file) read and sent, as bytes or base64 as `binary` says (asked once, by the caller).
  // Pieces are read (and encoded) at once, side by side, but sent strictly in the order they were asked for: a later
  // piece read sooner (a small last one) waits its turn, so the hub never keeps a piece before the one before it.
  // A turn ends once its command is sent, not answered, so pieces stay pipelined.
  // `poisoned`: a piece failed in its turn (unread, or stopped) before it was sent. No piece after it is sent: the hub
  // would hold a gap where it should be and refuse them (`keep_piece`), and the upload fails with that piece's error.
  let sendTurn: Promise<unknown> = Promise.resolve();
  let poisoned = false;
  const up = (blob: Blob, args: Record<string, unknown>, binary: boolean = isBinary()): Promise<Answer> => {
    try {
      halt();
    } catch (e) {
      return Promise.reject(e);
    }
    const data = binary ? bytesOfBlob(blob) : encode(blob);
    data.catch(() => {});
    const turn = sendTurn.then(async () => {
      if (poisoned) throw fail(undefined);
      let bytes: Uint8Array | string;
      try {
        bytes = await data;
        halt();
      } catch (e) {
        poisoned = true;
        throw e;
      }
      return { answer: send("attachment.upload", { ...args, data: bytes }) };
    });
    sendTurn = turn.then(
      () => {},
      () => {},
    );
    return turn.then((t) => t.answer);
  };
  halt();
  // Straight to the hub by plain HTTP, its own bytes: then one `attachment.upload` with none keeps it.
  if (opts.direct && file.size > DIRECT_UPLOAD_MIN && !isRelay()) {
    const upload_id = opts.uploadId ?? newUploadId();
    if (await putWhole(opts.direct, file, upload_id, name, opts.stopped)) {
      halt();
      const got = kept(await send("attachment.upload", { upload_id, offset: file.size, done: true, data: "", name, mime }));
      opts.onProgress?.(file.size);
      return got;
    }
  }
  if (file.size <= pieceBytes(isRelay(), isBinary())) {
    const got = kept(await up(file, { name, mime }));
    opts.onProgress?.(file.size);
    return got;
  }
  const upload_id = opts.uploadId ?? newUploadId();
  // The first piece alone: a hub that keeps it as a file of its own (no `done`) is found before more go. A hub whose
  // welcome said `pipelined_upload` takes pieces: they go pipelined from the first, a round trip sooner.
  let offset = 0;
  let a: Answer;
  if (!isPipelined()) {
    const piece = pieceBytes(isRelay(), isBinary());
    const slice = file.slice(0, Math.min(piece, file.size));
    const done = slice.size >= file.size;
    a = await up(slice, { upload_id, offset: 0, done, ...(done ? { name, mime } : {}) }, isBinary());
    if (!a.ok) throw fail(a.reason);
    offset = slice.size;
    opts.onProgress?.(offset);
    if (done) return kept(a);
    if ((a.output as { kind?: unknown } | undefined)?.kind !== "done") {
      throw new Error(`Couldn't upload ${name}: update the hub to send files over ${sizeWords(piece)}`);
    }
  }
  // The rest: up to UPLOAD_PIECES_AHEAD (RELAY_UPLOAD_PIECES_AHEAD) sent before the oldest is answered where the hub takes
  // them pipelined, else one at a time; answers taken in order.
  type Out = { end: number; done: boolean; answer: Promise<Answer> };
  const out: Out[] = [];
  let sent = offset;
  // Pieces answered so far: on a 512 KiB relay, one more on its way for each, up to its most.
  let answeredN = 0;
  const piecesAhead = (relay: boolean, binary: boolean) => {
    if (!relay) return UPLOAD_PIECES_AHEAD;
    if (!binary) return RELAY_UPLOAD_PIECES_AHEAD;
    if (fragmentNow() >= WIDEST_FRAGMENT) return Math.min(RELAY_UPLOAD_PIECES_AHEAD_512_MOST, RELAY_UPLOAD_PIECES_AHEAD_512 + answeredN);
    return RELAY_UPLOAD_PIECES_AHEAD_BINARY;
  };

  try {
    while (offset < file.size) {
      while (sent < file.size && !poisoned) {
        const pipelined = isPipelined();
        if (!pipelined && out.length >= 1) break;
        // Asked again, once, for each piece: the line may have moved onto a relay (or off one) since the last.
        const relayNow = isRelay();
        const binaryNow = isBinary();
        if (pipelined && out.length >= piecesAhead(relayNow, binaryNow)) break;
        halt();
        const piece = pieceBytes(relayNow, binaryNow);
        const slice = file.slice(sent, Math.min(sent + piece, file.size));
        const done = sent + slice.size >= file.size;
        const answer = up(slice, { upload_id, offset: sent, done, ...(done ? { name, mime } : {}) }, binaryNow);
        answer.catch(() => {});
        out.push({ end: sent + slice.size, done, answer });
        sent += slice.size;
      }
      const o = out.shift()!;
      a = await o.answer;
      if (!a.ok) throw fail(a.reason);
      offset = o.end;
      answeredN++;
      opts.onProgress?.(offset);
      if (o.done) return kept(a);
      if ((a.output as { kind?: unknown } | undefined)?.kind !== "done") throw fail(undefined);
    }
  } finally {
    // Ended early (refused, stopped, failed): the pieces already on their way are answered before it says so, so
    // nothing of this upload is still held on the line once it has.
    await Promise.allSettled(out.map((o) => o.answer));
  }
  throw fail(undefined);
}

/** How many pieces are held as bytes before they are folded into the Blob read so far (which the browser may keep on disk). */
export const BLOB_BATCH = 16;

/**
 * What `attachment.file` gives: a kept file's bytes, whole or one piece of them: in base64 (`bytes_b64`), or as they
 * came after the answer on a line that carries bytes as they are (`bytes`, `@pill/sync` `wire.ts`).
 */
interface FilePiece {
  bytes_b64?: unknown;
  bytes?: unknown;
  media_type?: unknown;
  name?: unknown;
  size?: unknown;
  offset?: unknown;
  eof?: unknown;
}

/** What the first piece of a kept file says of it: its type, its name and its whole size (null when not said). */
export interface KeptHead {
  mime: string;
  name: string;
  size: number | null;
}

/** A kept file read: its bytes as a Blob (never one long copy), and whether that is all of it. */
export interface KeptRead extends KeptHead {
  blob: Blob;
  complete: boolean;
}

/**
 * A kept file, read a piece of `CHUNK_BYTES` at a time while the hub says there is more (`eof: false`); a hub that
 * gives the file whole (no `eof`) is read in one call. `more(head)`: asked once the first piece is in, with what it
 * says of the file; false stops there (`complete: false`), so a file that cannot be shown is never read whole.
 * `stopped`: asked before each further piece; true fails with `ReadStopped`. Ends at `eof`, or once its whole size is
 * in; a piece that says more is coming but holds nothing fails. `probeLength`: the first piece asks for only this many
 * bytes (at least 1, at most `CHUNK_BYTES`), enough to learn what the file is; the rest, when `more` wants it, comes
 * `CHUNK_BYTES` at a time from where that piece ended. A file that will not be shown then costs one small read.
 * `relay`: whether the line runs through a pill.link relay (asked before each piece, so a line that moves onto one or
 * off it mid-read is followed): every piece, the first too, is then at most `RELAY_READ_BYTES`, so each answer comes
 * through the relay's fragments quickly, never a 4 MiB one a phone waits on for tens of seconds.
 */
export async function readKeptPieces(
  read: (args: Record<string, unknown>) => Promise<FilePiece | null | undefined>,
  args: Record<string, unknown>,
  opts: {
    more?: (head: KeptHead) => boolean;
    stopped?: () => boolean;
    onHeld?: (pieces: number) => void;
    /** How far the read has got, as each piece is taken; the whole's size once the first piece said it. */
    onProgress?: OnProgress;
    probeLength?: number;
    relay?: boolean | (() => boolean);
    /** Through a relay, whether it holds 4 MiB a stream (`Status.relayWide`): RELAY_READS_AHEAD on it, else NARROW_RELAY_READS_AHEAD. */
    wide?: boolean | (() => boolean);
    /**
     * The line carries a file's bytes as they are (`binary_bytes`): through a wide relay, reads of
     * `RELAY_READ_BYTES_BINARY`, `RELAY_READS_AHEAD_BINARY` at once (the same 4 MiB in half the reads); straight to the
     * hub, `CHUNK_BYTES - BINARY_ENVELOPE`, so each answer fills whole fragments.
     */
    binary?: boolean | (() => boolean);
    /**
     * What one sealed frame carries on the line now: the fragment its relay agreed (0 or left out: not known, as before).
     * Through a relay of `WIDEST_FRAGMENT` on a `binary` line, more reads are on their way at once
     * (`RELAY_READS_AHEAD_512`); it is wide whatever `wide` says.
     */
    fragment?: number | (() => number);
  } = {},
): Promise<KeptRead> {
  const onRelay = () => (typeof opts.relay === "function" ? opts.relay() : !!opts.relay);
  const isBinary = () => (typeof opts.binary === "function" ? opts.binary() : opts.binary === true);
  /** A binary line through a relay that agreed 512 KiB fragments (asked only once the line is known to be on a relay). */
  const onWidest = () => isBinary() && (typeof opts.fragment === "function" ? opts.fragment() : (opts.fragment ?? 0)) >= WIDEST_FRAGMENT;
  const onWide = () => (typeof opts.wide === "function" ? opts.wide() : opts.wide === true) || onWidest();
  /**
   * One piece's most now: `RELAY_READ_BYTES` through a relay (`RELAY_READ_BYTES_BINARY` through a wide one on a line
   * that carries bytes as they are), else `CHUNK_BYTES` (less `BINARY_ENVELOPE` on such a line).
   */
  const most = () => {
    const binary = isBinary();
    if (onRelay()) return binary && onWide() ? RELAY_READ_BYTES_BINARY : RELAY_READ_BYTES;
    return binary ? CHUNK_BYTES - BINARY_ENVELOPE : CHUNK_BYTES;
  };
  /** Pieces taken once the size is known: on a 512 KiB relay, one more read on its way for each, up to its most. */
  let takenN = 0;
  /**
   * How many reads are on their way at once: through a wide relay RELAY_READS_AHEAD (RELAY_READS_AHEAD_BINARY of the
   * larger reads a binary line asks, RELAY_READS_AHEAD_512 up to RELAY_READS_AHEAD_512_MOST through a 512 KiB one), a
   * narrow one NARROW_RELAY_READS_AHEAD, straight to the hub READS_AHEAD; one at a time for a caller that does not say
   * which way its line goes (it may cross a relay in 4 MiB pieces).
   */
  const readsAhead = () => {
    if (opts.relay === undefined) return 1;
    if (!onRelay()) return READS_AHEAD;
    if (onWidest()) return Math.min(RELAY_READS_AHEAD_512_MOST, RELAY_READS_AHEAD_512 + takenN);
    if (!onWide()) return NARROW_RELAY_READS_AHEAD;
    return isBinary() ? RELAY_READS_AHEAD_BINARY : RELAY_READS_AHEAD;
  };
  const probe = opts.probeLength === undefined || !Number.isFinite(opts.probeLength) ? CHUNK_BYTES : Math.min(CHUNK_BYTES, Math.max(1, Math.floor(opts.probeLength)));
  let head: KeptHead = { mime: "application/octet-stream", name: "", size: null };
  // The pieces not yet folded into `acc`: never more than `BLOB_BATCH`, so a large file is never all in the page's
  // memory as bytes at once.
  const parts: Uint8Array[] = [];
  let acc: Blob | null = null;
  const fold = () => {
    if (!parts.length) return;
    acc = new Blob(acc ? [acc, ...(parts as BlobPart[])] : (parts as BlobPart[]), { type: head.mime });
    parts.length = 0;
  };
  let total = 0;
  let complete = false;
  /** One piece in: held, counted, and whether it says the file ends here. */
  const take = (got: FilePiece | null | undefined, offset: number): { bytes: Uint8Array; end: boolean } => {
    let bytes: Uint8Array;
    if (got?.bytes instanceof Uint8Array) bytes = got.bytes;
    else if (typeof got?.bytes_b64 === "string") bytes = bytesOfBase64(got.bytes_b64);
    else throw new Error("File unavailable");
    parts.push(bytes);
    total += bytes.length;
    opts.onHeld?.(parts.length);
    const pieces = got.eof === true || got.eof === false;
    if (offset === 0) {
      const size = typeof got.size === "number" && Number.isFinite(got.size) && got.size >= 0 ? got.size : pieces ? null : bytes.length;
      head = { mime: typeof got.media_type === "string" && got.media_type ? got.media_type : head.mime, name: typeof got.name === "string" ? got.name : "", size };
    }
    opts.onProgress?.({ loaded: total, total: head.size });
    // Whole (an older hub), the last piece, or all its size in: done.
    return { bytes, end: got.eof !== false || (head.size !== null && total >= head.size) };
  };
  // The first piece alone: it says what the file is, and whether more is wanted.
  const first = take(await read({ ...args, offset: 0, length: Math.min(probe, most()) }), 0);
  if (first.end) complete = true;
  else if (first.bytes.length === 0) throw new Error("File ended early");
  else if (!opts.more || opts.more(head)) {
    if (parts.length >= BLOB_BATCH) fold();
    let offset = first.bytes.length;
    if (head.size === null) {
      // No size said: one piece after another until one says it ends.
      for (;;) {
        if (opts.stopped?.()) throw new ReadStopped();
        const got = take(await read({ ...args, offset, length: Math.min(CHUNK_BYTES, most()) }), offset);
        if (got.end) {
          complete = true;
          break;
        }
        if (got.bytes.length === 0) throw new Error("File ended early");
        if (parts.length >= BLOB_BATCH) fold();
        offset += got.bytes.length;
      }
    } else {
      // The size known: several reads on their way at once (`readsAhead()` not yet in), each of `most()` from where the
      // last asked ended. The hub answers them in any order: as soon as any one is in, the next is asked, so a slow one
      // never holds the rest back. Each answer is kept with its read until every one before it is taken, then taken in
      // order; never more than twice `readsAhead()` asked past what is taken through a relay (small pieces), and one more
      // than `readsAhead()` straight to the hub, whose 4 MiB pieces would hold too much on a phone. A piece shorter than asked (a hub that
      // gives less) is followed by a read of the rest: the reads after it are let go, their answers never used. A read
      // that failed fails it once every read before it is taken.
      const size = head.size;
      type Ask = { offset: number; length: number; got?: { piece: FilePiece | null | undefined } | { error: unknown } };
      let out: Ask[] = [];
      let asked = offset;
      /** Told as any read is in (a let-go one too): the loop looks again. */
      let wake: (() => void) | null = null;
      const ask = (at: number, length: number): Ask => {
        const a: Ask = { offset: at, length };
        read({ ...args, offset: at, length }).then(
          (piece) => {
            a.got = { piece };
            wake?.();
          },
          (error: unknown) => {
            a.got = { error };
            wake?.();
          },
        );
        return a;
      };
      while (!complete) {
        // What is in, in order.
        while (out.length && out[0]!.got) {
          const a = out.shift()!;
          if (a.offset !== offset) {
            // An earlier piece came short: what this one holds is read again from where the file got to.
            out = [];
            asked = offset;
            break;
          }
          const result = a.got!;
          if ("error" in result) throw result.error;
          const got = take(result.piece, a.offset);
          takenN++;
          if (got.end) complete = true;
          else if (got.bytes.length === 0) throw new Error("File ended early");
          if (parts.length >= BLOB_BATCH) fold();
          offset += got.bytes.length;
          if (complete) break;
          if (got.bytes.length < a.length) {
            out = [];
            asked = offset;
            break;
          }
        }
        if (complete) break;
        const ahead = readsAhead();
        const held = onRelay() ? 2 * ahead : ahead + 1;
        while (asked < size && out.filter((o) => !o.got).length < ahead && out.length < held) {
          if (opts.stopped?.()) throw new ReadStopped();
          // As much as a piece holds, past the end too: the hub stops at it.
          const length = Math.min(CHUNK_BYTES, most());
          out.push(ask(asked, length));
          asked += length;
        }
        if (!out.length) throw new Error("File ended early");
        if (!out[0]!.got) await new Promise<void>((resolve) => (wake = () => resolve()));
        wake = null;
      }
    }
  }
  fold();
  return { ...head, blob: acc ?? new Blob([], { type: head.mime }), complete };
}
