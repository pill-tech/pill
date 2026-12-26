// A file read by byte range over the line, for a screen whose only way to the hub is a pill.link relay (no
// `/files/stream/<ticket>` address to hand a player): a kept file's pieces (`attachment.file`) or a machine's
// (`Wanted::File`), each read in aligned blocks of `RELAY_BLOCK` (one whole answer through the relay's sealed fragments,
// `attach/transfer.ts` `RELAY_READ_BYTES_BINARY`). Blocks are kept a while (`CACHE_BLOCKS`, the first always), so a
// player's many small reads (AVPlayer's `bytes=0-1` probe, a faststart header, a `moov` at the end, a seek back) cost
// no round trip; a block wanted twice at once is read once; a stream read on (`chunks`) asks the next blocks before
// they are wanted (`LOOKAHEAD`), never more than `READS_MOST` on their way. An `AbortSignal` lets go of a read at once:
// what was asked of the line lands in the cache, and nothing waits on it.
//
// No page, no sync: the line is a `BlockBackend` (`keptBackend`, `nodeBackend`), so this is tested as it is.

import { bytesOfBase64 } from "../attach/transfer";
import type { OnProgress } from "./progress";

/** One block: 510 KiB, the most one answer carries in whole fragments through a pill.link relay. */
export const RELAY_BLOCK = 510 * 1024;
/** Blocks kept per stream: 16, about 8 MiB. The first is kept beside them, never let go while the stream is open. */
export const CACHE_BLOCKS = 16;
/**
 * Blocks asked ahead of a stream read on, at most: what a relay carries in flight while the player takes the last. None
 * for a first block (a card's `preload="metadata"` costs its first 510 KiB alone), two once a second follows it, then
 * more as the reads go on in order (`aheadFor`), across a player's ranges (AVPlayer asks one bounded range after another).
 */
export const LOOKAHEAD = 6;
/**
 * Reads on their way at once, a stream's own: six of the eight the hub answers a line at once (`reads_at_once`), so a
 * chat's or a screen's own reads always find room beside a playing video.
 */
export const READS_MOST = 6;

/** How many blocks ahead a stream asks once `run` blocks in a row were read in order: 0, 2, 4, then up to `most`. */
export function aheadFor(run: number, most = LOOKAHEAD): number {
  if (run <= 0) return 0;
  return Math.min(most, 2 * run);
}

/** A read waiting its turn past `readsMost`: a block a reader waits on (`demand`), or one read ahead of it. */
interface Waiting {
  block: number;
  demand: boolean;
  /** A read ahead is let go when its stream is (a seek, a cancel) before it starts. */
  signal: AbortSignal | null;
  onAbort: (() => void) | null;
  run: () => void;
  fail: (e: unknown) => void;
}

/** What one read of the line gave: the bytes from where it was asked, and what it says of the file. */
export interface BlockRead {
  bytes: Uint8Array;
  /** The whole file's size, when said. */
  size: number | null;
  /** Its type, when said (a kept file's sniffed type). */
  mime?: string | null;
}

/** Reads `length` bytes at `offset` over the line. Fails with the hub's or the machine's words. */
export type BlockBackend = (offset: number, length: number) => Promise<BlockRead>;

/** A read let go (`AbortSignal`), or of a source closed. */
export class RangeAborted extends Error {
  constructor() {
    super("The read was stopped");
    this.name = "AbortError";
  }
}

/** What `probe` learns from the first block: the file's size and type, and the block itself. */
export interface Probed {
  size: number;
  mime: string;
  block0: Uint8Array;
}

/** `promise`, or `RangeAborted` as soon as `signal` is aborted (the promise itself is let run). */
function raced<T>(promise: Promise<T>, signal?: AbortSignal | null): Promise<T> {
  if (!signal) return promise;
  if (signal.aborted) return Promise.reject(new RangeAborted());
  return new Promise<T>((resolve, reject) => {
    const stop = () => reject(new RangeAborted());
    signal.addEventListener("abort", stop, { once: true });
    promise.then(
      (v) => {
        signal.removeEventListener("abort", stop);
        resolve(v);
      },
      (e: unknown) => {
        signal.removeEventListener("abort", stop);
        reject(e);
      },
    );
  });
}

export interface RelayRangeOptions {
  /** The type when the line does not say it (a machine's file: as its name or its deliverable says). */
  mime?: string | null;
  block?: number;
  cacheBlocks?: number;
  lookahead?: number;
  readsMost?: number;
}

/**
 * A file read by byte range in aligned blocks over the line (see the top of this file). `probe` first: it reads the
 * first block and learns the size; every other read waits on it.
 */
export class RelayRangeSource {
  readonly block: number;
  private readonly cacheBlocks: number;
  private readonly lookahead: number;
  private readonly readsMost: number;
  private readonly backend: BlockBackend;
  private sizeKnown: number | null = null;
  private mimeKnown: string;
  private probing: Promise<Probed> | null = null;
  private block0: Uint8Array | null = null;
  /** Blocks in, least lately used first (the first block is never here: `block0`). */
  private readonly cache = new Map<number, Uint8Array>();
  /** Blocks on their way, each read once whoever waits on it. */
  private readonly inFlight = new Map<number, Promise<Uint8Array>>();
  /** Reads waiting their turn past `readsMost`: every one a reader waits on before any read ahead. */
  private readonly demandQueue: Waiting[] = [];
  private readonly aheadQueue: Waiting[] = [];
  /** The waiting read of a block, to be put first once a reader waits on it. */
  private readonly waiting = new Map<number, Waiting>();
  private running = 0;
  /** The last block a stream gave, and how many in a row before it came in order (`aheadFor`). */
  private lastGiven = -2;
  private run = 0;
  private closed = false;
  /** How many reads went to the line (tests; a measure of what the cache saved). */
  reads = 0;

  constructor(backend: BlockBackend, opts: RelayRangeOptions = {}) {
    this.backend = backend;
    this.block = Math.max(1, Math.floor(opts.block ?? RELAY_BLOCK));
    this.cacheBlocks = Math.max(1, Math.floor(opts.cacheBlocks ?? CACHE_BLOCKS));
    this.lookahead = Math.max(0, Math.min(Math.floor(opts.lookahead ?? LOOKAHEAD), this.cacheBlocks - 1));
    this.readsMost = Math.max(1, Math.floor(opts.readsMost ?? READS_MOST));
    this.mimeKnown = opts.mime || "application/octet-stream";
  }

  /** The file's size, once `probe` has it. */
  get size(): number | null {
    return this.sizeKnown;
  }

  get mime(): string {
    return this.mimeKnown;
  }

  get isClosed(): boolean {
    return this.closed;
  }

  /**
   * The first block in one read, and what it says of the file: its size and type. Asked once; a later call (a player's
   * `bytes=0-1`, a header read) is answered from it with no read of the line. A probe that failed is asked again.
   */
  probe(signal?: AbortSignal | null): Promise<Probed> {
    if (this.closed) return Promise.reject(new RangeAborted());
    if (!this.probing) {
      const p = this.schedule(() => this.readBlockAt(0, this.block, true), { block: -1, demand: true, signal: null }).then((bytes) => {
        if (this.sizeKnown === null) this.sizeKnown = bytes.length;
        this.block0 = bytes;
        return { size: this.sizeKnown, mime: this.mimeKnown, block0: bytes };
      });
      this.probing = p;
      p.catch(() => {
        if (this.probing === p) this.probing = null;
      });
    }
    return raced(this.probing, signal);
  }

  /** The bytes from `start` up to (not with) `end`, clamped to the file. Read from kept blocks where it can be. */
  async readRange(start: number, end: number, signal?: AbortSignal | null, onProgress?: OnProgress): Promise<Uint8Array> {
    const { size } = await this.probe(signal);
    const from = Math.max(0, Math.min(Math.floor(start), size));
    const to = Math.max(from, Math.min(Math.floor(end), size));
    const out = new Uint8Array(to - from);
    let at = from;
    for await (const chunk of this.chunks(from, to, signal, false)) {
      out.set(chunk, at - from);
      at += chunk.length;
      onProgress?.({ loaded: at - from, total: to - from });
    }
    return out;
  }

  /**
   * The bytes from `start` up to (not with) `end`, a block's part at a time, for a stream read on as it is taken (a
   * player's response). With `ahead` (the default), blocks past the one taken are asked as it is, more as the stream
   * goes on in order (`aheadFor`, at most `LOOKAHEAD`): none for a first block, so a card's metadata costs one block.
   * Read ahead within the range asked; once a stream has gone on in order a while, past its end too (the player's next
   * range). Every block a reader waits on is read before any read ahead, and a read ahead not yet started is let go with
   * `signal` (a seek, the player gone). Stopping (`return`, the signal) asks nothing more.
   */
  async *chunks(start: number, end: number, signal?: AbortSignal | null, ahead = true): AsyncGenerator<Uint8Array> {
    const { size } = await this.probe(signal);
    const from = Math.max(0, Math.min(Math.floor(start), size));
    const to = Math.max(from, Math.min(Math.floor(end), size));
    if (from >= to) return;
    const first = Math.floor(from / this.block);
    const last = Math.floor((to - 1) / this.block);
    const lastOfFile = Math.max(0, Math.ceil(size / this.block) - 1);
    for (let i = first; i <= last; i++) {
      if (signal?.aborted || this.closed) throw new RangeAborted();
      const wanted = this.blockOf(i, true, null);
      // In order: the block after the last given, or the same one again (a player's `bytes=0-1`, then `bytes=0-`).
      const run = i === this.lastGiven + 1 ? this.run + 1 : i === this.lastGiven ? this.run : 0;
      if (ahead) {
        const n = aheadFor(run, this.lookahead);
        const until = run >= 2 ? lastOfFile : last;
        for (let k = 1; k <= n && i + k <= until; k++) void this.blockOf(i + k, false, signal ?? null).catch(() => undefined);
      }
      const bytes = await raced(wanted, signal);
      this.lastGiven = i;
      this.run = run;
      const base = i * this.block;
      const lo = Math.max(from, base) - base;
      const hi = Math.min(to, base + bytes.length) - base;
      if (hi <= lo) throw new Error("File ended early");
      yield bytes.subarray(lo, hi);
    }
  }

  /**
   * The whole file as a Blob (a download, an editor), read a block at a time ahead as a stream is, said as each is in
   * (`onProgress`). The blocks are folded into the Blob as they come, so a large file is never held twice in the page.
   */
  async readAll(signal?: AbortSignal | null, onProgress?: OnProgress): Promise<Blob> {
    const { size, mime } = await this.probe(signal);
    let acc: Blob | null = null;
    let parts: Uint8Array[] = [];
    let loaded = 0;
    for await (const chunk of this.chunks(0, size, signal)) {
      parts.push(chunk);
      loaded += chunk.length;
      if (parts.length >= this.cacheBlocks) {
        acc = new Blob(acc ? [acc, ...(parts as BlobPart[])] : (parts as BlobPart[]), { type: mime });
        parts = [];
      }
      onProgress?.({ loaded, total: size });
    }
    return new Blob(acc ? [acc, ...(parts as BlobPart[])] : (parts as BlobPart[]), { type: mime });
  }

  /** Lets go of every kept block; any read still waiting fails, and none starts. */
  close(): void {
    this.closed = true;
    this.cache.clear();
    this.block0 = null;
    const waiting = [...this.demandQueue.splice(0), ...this.aheadQueue.splice(0)];
    this.waiting.clear();
    for (const w of waiting) {
      if (w.onAbort) w.signal?.removeEventListener("abort", w.onAbort);
      w.fail(new RangeAborted());
    }
  }

  /** How many reads wait their turn now, a reader's and ahead (tests). */
  get queued(): { demand: number; ahead: number } {
    return { demand: this.demandQueue.length, ahead: this.aheadQueue.length };
  }

  /**
   * Block `i`: kept, on its way (the same read: one read ahead still waiting is put first once a reader waits on it),
   * or asked now, a reader's (`demand`) or ahead of one (let go with `signal` while it waits). Fails with
   * `RangeAborted` once closed.
   */
  private blockOf(i: number, demand: boolean, signal: AbortSignal | null): Promise<Uint8Array> {
    if (this.closed) return Promise.reject(new RangeAborted());
    if (i === 0 && this.block0) return Promise.resolve(this.block0);
    if (i === 0 && this.probing) return this.probing.then((p) => p.block0);
    const kept = this.cache.get(i);
    if (kept) {
      // Used again: last to go.
      this.cache.delete(i);
      this.cache.set(i, kept);
      return Promise.resolve(kept);
    }
    const going = this.inFlight.get(i);
    if (going) {
      if (demand) this.promote(i);
      return going;
    }
    if (!demand && signal?.aborted) return Promise.reject(new RangeAborted());
    const size = this.sizeKnown;
    const at = i * this.block;
    const length = size === null ? this.block : Math.min(this.block, size - at);
    if (length <= 0) return Promise.resolve(new Uint8Array(0));
    // Only its own entry is let go: a read ahead let go is followed at once by a reader's read of the same block.
    const done = () => {
      if (this.inFlight.get(i) === read) this.inFlight.delete(i);
    };
    const read: Promise<Uint8Array> = this.schedule(() => this.readBlockAt(at, length, false), { block: i, demand, signal: demand ? null : signal }).then(
      (bytes) => {
        done();
        if (!this.closed) this.keep(i, bytes);
        return bytes;
      },
      (e: unknown) => {
        done();
        throw e;
      },
    );
    this.inFlight.set(i, read);
    return read;
  }

  private keep(i: number, bytes: Uint8Array): void {
    this.cache.set(i, bytes);
    while (this.cache.size > this.cacheBlocks) {
      const oldest = this.cache.keys().next().value as number;
      this.cache.delete(oldest);
    }
  }

  /**
   * Runs `read` once fewer than `readsMost` are on their way: a reader's first, in the order asked, then reads ahead.
   * A read ahead still waiting when its `signal` is aborted is let go (`RangeAborted`), never started. None once closed.
   */
  private schedule<T>(read: () => Promise<T>, at: { block: number; demand: boolean; signal: AbortSignal | null }): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const go = () => {
        if (this.closed) return reject(new RangeAborted());
        this.running++;
        read()
          .then(resolve, reject)
          .finally(() => {
            this.running--;
            this.next();
          });
      };
      if (this.running < this.readsMost) return go();
      const w: Waiting = { block: at.block, demand: at.demand, signal: at.signal, onAbort: null, run: go, fail: reject };
      if (w.signal) {
        w.onAbort = () => {
          const k = this.aheadQueue.indexOf(w);
          if (k < 0) return;
          this.aheadQueue.splice(k, 1);
          if (this.waiting.get(w.block) === w) this.waiting.delete(w.block);
          // Gone from what is on its way at once: a reader asking the block next reads it anew.
          if (w.block >= 0) this.inFlight.delete(w.block);
          reject(new RangeAborted());
        };
        w.signal.addEventListener("abort", w.onAbort, { once: true });
      }
      (w.demand ? this.demandQueue : this.aheadQueue).push(w);
      if (w.block >= 0) this.waiting.set(w.block, w);
    });
  }

  /** Starts what waits while there is room: every read a reader waits on before any read ahead. */
  private next(): void {
    while (this.running < this.readsMost) {
      const w = this.demandQueue.shift() ?? this.aheadQueue.shift();
      if (!w) return;
      if (this.waiting.get(w.block) === w) this.waiting.delete(w.block);
      if (w.onAbort) w.signal?.removeEventListener("abort", w.onAbort);
      w.run();
    }
  }

  /** A read ahead still waiting that a reader now waits on: put with the readers', never let go with its stream. */
  private promote(i: number): void {
    const w = this.waiting.get(i);
    if (!w || w.demand) return;
    const k = this.aheadQueue.indexOf(w);
    if (k < 0) return;
    this.aheadQueue.splice(k, 1);
    if (w.onAbort) w.signal?.removeEventListener("abort", w.onAbort);
    w.onAbort = null;
    w.signal = null;
    w.demand = true;
    this.demandQueue.push(w);
  }

  /**
   * `length` bytes at `at`, read again from where a short answer ended (a machine cuts a piece at a character's edge
   * when it reads as text) until they are all in or the file ends. The first read says the size and type.
   */
  private async readBlockAt(at: number, length: number, first: boolean): Promise<Uint8Array> {
    const parts: Uint8Array[] = [];
    let got = 0;
    while (got < length) {
      if (this.closed) throw new RangeAborted();
      this.reads++;
      const r = await this.backend(at + got, length - got);
      if (first && got === 0) {
        if (r.size !== null && Number.isFinite(r.size) && r.size >= 0) this.sizeKnown = r.size;
        if (r.mime) this.mimeKnown = r.mime;
        // A file smaller than a block: all of it is what there is.
        if (this.sizeKnown !== null) length = Math.min(length, this.sizeKnown - at);
      }
      if (!r.bytes.length) break;
      parts.push(r.bytes);
      got += r.bytes.length;
      // A file whose size is not said ends with the first short read.
      if (this.sizeKnown === null && r.bytes.length < length - (got - r.bytes.length)) break;
    }
    if (got > length) return concat(parts, got).subarray(0, length);
    return parts.length === 1 ? parts[0]! : concat(parts, got);
  }
}

function concat(parts: Uint8Array[], total: number): Uint8Array {
  const out = new Uint8Array(total);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** A piece's bytes as it came: as they are (`bytes`, a binary line), its base64, or its words as UTF-8. */
export function pieceBytesOf(p: Record<string, unknown> | null | undefined, b64 = "base64"): Uint8Array {
  if (p?.bytes instanceof Uint8Array) return p.bytes;
  if (typeof p?.[b64] === "string") return bytesOfBase64(p[b64] as string);
  if (typeof p?.text === "string") return new TextEncoder().encode(p.text);
  return new Uint8Array(0);
}

/**
 * A file the hub keeps, block by block (`attachment.file` with `offset` and `length`): its bytes as they are on a
 * binary line (`bytes`), else `bytes_b64`; its size and sniffed type from the hub.
 */
export function keptBackend(read: (args: Record<string, unknown>) => Promise<unknown>, args: { attachment: string; thread?: string | null }): BlockBackend {
  const base = { attachment: args.attachment, ...(args.thread ? { thread: args.thread } : {}) };
  return async (offset, length) => {
    const got = (await read({ ...base, offset, length })) as Record<string, unknown> | null | undefined;
    if (!got || (!(got.bytes instanceof Uint8Array) && typeof got.bytes_b64 !== "string")) throw new Error("File unavailable");
    const size = typeof got.size === "number" && Number.isFinite(got.size) && got.size >= 0 ? got.size : null;
    return { bytes: pieceBytesOf(got, "bytes_b64"), size, mime: typeof got.media_type === "string" && got.media_type ? got.media_type : null };
  };
}

/**
 * A file on a machine, block by block (`files` `what: "file"`): every block after the first from the machine that
 * answered it (a thread's file may be found on another), its bytes as they are on a binary line (`piece.bytes`), else
 * its base64 or its words.
 */
export function nodeBackend(
  files: (ask: Record<string, unknown>) => Promise<{ piece?: unknown } | null | undefined>,
  args: { path: string; thread?: string | null; node?: string | null },
): BlockBackend {
  let node = args.node ?? null;
  return async (offset, length) => {
    const got = await files({ what: "file", path: args.path, offset, length, ...(args.thread ? { thread: args.thread } : {}), ...(node ? { node } : {}) });
    const p = (got?.piece ?? null) as Record<string, unknown> | null;
    if (!p) throw new Error("File unavailable");
    if (p.error) throw new Error(String(p.error));
    if (!node && typeof p.node === "string" && p.node) node = p.node;
    const size = Number(p.size);
    return { bytes: pieceBytesOf(p), size: Number.isFinite(size) && size >= 0 ? size : null };
  };
}
