// What the mic hears, streamed to the hub while the member speaks: 16 kHz,
// 16-bit, mono, little-endian PCM, in half-second pieces, so once they stop
// only the last piece is left to send and the hub has the whole recording.
// The hub makes the WAV itself (a 44-byte header before the samples), so a
// recording of minutes goes through a pill.link relay, and no converter is
// needed on the hub's machine.
//
// Every sample is kept here until the hub has written the recording down
// (of one past half an hour, those the hub has not taken yet and the last
// half hour): if a piece is refused or the line drops, the hub is told to
// forget what it has, and what it said it had taken counts for nothing: all
// of it stays here. While the member still speaks it is streamed again from
// its start once the line is back; once they stop, what is not streaming
// goes from its start, in pieces as large as a relay takes well
// (`sendInPieces`). Never in one message, unless the hub takes no other: a
// relay holds 18 seconds of it. Only a stream that fails once its start was
// let go cannot be saved, and it says so at once (`ended`).
//
// Pure, importing only the numbers the hub holds to (`@pill/sync`'s
// `dictation.ts`, which imports nothing): the audio worklet
// (`pcm-worklet.ts`) bundles the resampler, and tests drive the upload with
// a hub of their own.

import { DICTATION_CHUNK_MOST, DICTATION_PCM_RATE, DICTATION_STREAM_SECONDS } from "../../../sync/src/dictation.js";

/** The rate speech models take, and the one a streamed recording is in. */
export const PCM_RATE = DICTATION_PCM_RATE;
/** Half a second of PCM: what one piece carries while the member speaks. */
export const PIECE_BYTES = PCM_RATE; // 8,000 samples, 2 bytes each
/** The most one piece carries, as the hub says (`DICTATION_CHUNK_MOST`): pieces that waited go together, up to this. */
export const PIECE_MOST = DICTATION_CHUNK_MOST;
/** The most PCM one recording streams: four hours, as the hub takes (`PCM_STREAM_SECONDS`). */
export const PCM_MOST = DICTATION_STREAM_SECONDS * PCM_RATE * 2;
/**
 * How much of a recording stays here once the hub has taken it: half an hour (57.6 MB). Past it, the oldest the hub has
 * is let go, so a phone's page never holds hours, and such a recording cannot be sent again from here.
 */
export const RETRY_MOST = 1_800 * PCM_RATE * 2;
/** How long after streaming failed it begins again, doubled at each try in a row up to `RESTART_MOST_MS`. */
export const RESTART_MS = 2_000;
export const RESTART_MOST_MS = 30_000;
/** How many tries in a row it is given: after them, the recording waits here for the member to stop. */
export const RESTARTS_MOST = 8;
/** How much is streamed past where a try began before the next failure is a first one again: a minute. */
const RESTART_GOOD = 60 * PCM_RATE * 2;

/** What is said when no hub is there to take a recording: it is kept, and goes on a retry (`plainError`). */
export const NOT_CONNECTED = "not connected to the hub";
/** What is said of a recording that cannot be sent again, its start let go (`plainError`). */
export const START_GONE = "the connection was lost during a long recording: its start is no longer kept here, so it cannot be sent again";

/**
 * `x` at `from` Hz, a block at a time, at `to` Hz: each new sample the mean of the old ones it stands for when there
 * are fewer (a box filter, as `wav.ts`'s `resample` and the hub's own), else read between its two nearest. What a
 * block cannot finish yet waits for the next; `flush` finishes the rest at the end, so the samples given out over a
 * recording are the ones `resample` gives of it whole.
 */
export class Downsampler {
  readonly ratio: number;
  /** Samples kept from earlier blocks: the next output reads from them. */
  private carry = new Float32Array(0);
  /** Where `carry[0]` is in the whole recording. */
  private start = 0;
  /** The next output sample's place. */
  private next = 0;

  constructor(
    readonly from: number,
    readonly to = PCM_RATE,
  ) {
    this.ratio = from > 0 && to > 0 ? from / to : 1;
  }

  /** One block in; the samples it completes out, as 16-bit. */
  push(block: Float32Array): Int16Array {
    return this.run(block, false);
  }

  /** The end: the samples still owed, their windows cut where the recording ends. */
  flush(): Int16Array {
    return this.run(new Float32Array(0), true);
  }

  private run(block: Float32Array, end: boolean): Int16Array {
    const x = this.carry.length ? concat(this.carry, block) : block;
    const base = this.start;
    const size = base + x.length;
    const r = this.ratio;
    const out: number[] = [];
    if (r === 1) {
      for (const s of block) out.push(s);
      this.next = size;
      this.start = size;
      this.carry = new Float32Array(0);
      return toInt16(out);
    }
    // At the end, as many as `resample` gives of the whole: floor(length / ratio).
    const owed = end ? Math.floor(size / r) : Infinity;
    const last = size - 1;
    while (this.next < owed) {
      const at = this.next * r;
      let v: number;
      if (r > 1) {
        const lo = Math.min(Math.max(0, Math.ceil(at - r / 2)), Math.max(0, last));
        let hi = Math.ceil(at + r / 2);
        if (hi > size) {
          if (!end) break;
          hi = size;
        }
        hi = Math.max(lo + 1, hi);
        if (lo >= size) break;
        let sum = 0;
        for (let j = lo; j < hi; j++) sum += x[j - base]!;
        v = sum / (hi - lo);
      } else {
        const lo = Math.floor(at);
        let hi = lo + 1;
        if (hi >= size) {
          if (!end) break;
          hi = last;
        }
        if (lo > last) break;
        v = x[lo - base]! + (x[hi - base]! - x[lo - base]!) * (at - lo);
      }
      out.push(v);
      this.next++;
    }
    // Kept: from where the next sample reads.
    const at = this.next * r;
    const from = r > 1 ? Math.max(0, Math.ceil(at - r / 2)) : Math.floor(at);
    const drop = Math.min(Math.max(0, from - base), x.length);
    this.carry = x.slice(drop);
    this.start = base + drop;
    return toInt16(out);
  }
}

function concat(a: Float32Array, b: Float32Array): Float32Array {
  const out = new Float32Array(a.length + b.length);
  out.set(a);
  out.set(b, a.length);
  return out;
}

/** Samples in -1..1 as 16-bit, as `encodeWav` writes them. */
export function toInt16(samples: ArrayLike<number>): Int16Array {
  const out = new Int16Array(samples.length);
  for (let i = 0; i < samples.length; i++) {
    const s = samples[i]!;
    out[i] = Number.isFinite(s) ? Math.round(Math.max(-1, Math.min(1, s)) * 32767) : 0;
  }
  return out;
}

/** The channels averaged into one, over the shortest. */
export function downmix(channels: ArrayLike<Float32Array>): Float32Array {
  if (channels.length === 1) return channels[0]!;
  let n = Infinity;
  for (let c = 0; c < channels.length; c++) n = Math.min(n, channels[c]!.length);
  const out = new Float32Array(Number.isFinite(n) ? n : 0);
  for (let c = 0; c < channels.length; c++) for (let i = 0; i < out.length; i++) out[i] = out[i]! + channels[c]![i]! / channels.length;
  return out;
}

const LITTLE = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;

/** 16-bit samples as their little-endian bytes, as a WAV holds them, on any machine. */
export function leBytes(samples: Int16Array): Uint8Array {
  if (LITTLE) return new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength);
  const out = new Uint8Array(samples.length * 2);
  const v = new DataView(out.buffer);
  for (let i = 0; i < samples.length; i++) v.setInt16(i * 2, samples[i]!, true);
  return out;
}

/** Bytes as base64, a piece at a time, so a long one never overflows the call stack. */
export function toBase64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** What the hub heard. */
export interface Heard {
  ok: boolean;
  text?: string;
  error?: string | null;
  needs_setup?: boolean;
  cleanup_warning?: string | null;
}

/** What a recording that goes as the browser recorded it is: its type and name (left out: 16 kHz PCM). */
export interface Recorded {
  mime: string;
  filename: string;
}

/** The hub, as a recording sent in pieces needs it. */
export interface PieceHub {
  begin(id: string, recorded?: Recorded): Promise<void>;
  /** One piece; the next is sent only once this one is answered. */
  chunk(id: string, seq: number, base64: string): Promise<void>;
  end(id: string): Promise<Heard>;
  /** Fire and forget: it never throws. */
  abort(id: string): void;
}

/** The hub, as a streamed recording needs it. */
export interface StreamHub extends PieceHub {
  /**
   * Whether the hub on the line takes PCM in pieces, asked before a recording goes again; null where none has said (no
   * line, no welcome yet, no answer): never taken for a hub that takes none.
   */
  takesPieces(): Promise<boolean | null>;
  /** The whole recording in one message: only for a hub that takes no pieces. */
  whole(pcm: Uint8Array): Promise<Heard>;
}

/** Lets `most` in at once, the rest in the order they came. */
class Gate {
  private inside = 0;
  private readonly waiting: Array<() => void> = [];

  constructor(private readonly most: number) {}

  /** In, once there is room: the call that lets it out again, which counts once. */
  async enter(): Promise<() => void> {
    if (this.inside < this.most) this.inside++;
    else await new Promise<void>((go) => this.waiting.push(go));
    let left = false;
    return () => {
      if (left) return;
      left = true;
      const next = this.waiting.shift();
      // Its place is handed on, never free in between.
      if (next) next();
      else this.inside--;
    };
  }
}

/**
 * The hub holds two recordings coming in from one screen (`STREAMS_PER_LINE`). One is left for what the mic hears now:
 * recordings sent in pieces go up one at a time, and at most two are sent and not yet written down, so voice messages
 * sent one after another wait their turn here and never meet that bound.
 */
const goingUp = new Gate(1);
const notWritten = new Gate(2);

/** How long a hub with no room for one more recording just now is asked again, and how often. */
const FULL_WAIT_MS = 60_000;
const FULL_AGAIN_MS = 2_000;

/** Whether a hub refused a recording only for how many it holds now. */
export function hubFull(err: unknown): boolean {
  const said = err instanceof Error ? err.message : String(err);
  return said.includes("at once from one screen") || said.includes("as many streamed recordings");
}

/**
 * Whether a recording failed only for its line: it dropped or was not there (the engine's own words, `engine.ts`
 * `notAnswered`), the hub was stopping, or a piece came by a new line to a hub that held the recording on the one before
 * (`dictation.rs` `NO_SUCH_STREAM`). Anything else is the hub's answer, the same however often it is asked.
 */
export function lineLost(err: unknown): boolean {
  const said = err instanceof Error ? err.message : String(err);
  return said === "offline" || said === NOT_CONNECTED || said === "the line dropped" || said === "the hub is stopping" || said === "no such recording is streaming on this line";
}

const pause = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

export interface PieceOptions {
  /** What it is, where it goes as the browser recorded it. */
  recorded?: Recorded;
  /** The most one piece carries (`PIECE_MOST`, and never more). */
  pieceMost?: number;
  /** Whether it was called off: asked before anything more goes. */
  stopped?: () => boolean;
  /** Called off once aborted: as `stopped`, and a hub writing it down already is told to stop. */
  signal?: AbortSignal;
  /** Waits (`setTimeout`). */
  pause?: (ms: number) => Promise<void>;
}

/**
 * `size` bytes of audio, read a piece at a time by `read`, sent as recording `id` in pieces of at most `pieceMost`,
 * each once the last is taken, and written down. A piece that fails calls the recording off on the hub and throws. Once
 * it is called off, nothing more goes and nothing is heard. In turn with the others sent so (`goingUp`).
 */
export async function sendInPieces(hub: PieceHub, id: string, size: number, read: (from: number, to: number) => Uint8Array | Promise<Uint8Array>, opts: PieceOptions = {}): Promise<Heard> {
  const none: Heard = { ok: true, text: "" };
  const most = Math.min(PIECE_MOST, Math.max(1, Math.floor(opts.pieceMost ?? PIECE_MOST)));
  const stopped = () => opts.signal?.aborted === true || opts.stopped?.() === true;
  const written = await notWritten.enter();
  try {
    const up = await goingUp.enter();
    try {
      if (stopped()) return none;
      if (!(await beginOnce(hub, id, opts, stopped))) return none;
      try {
        for (let seq = 0, at = 0; at < size; seq++, at += most) {
          // Before it is read, as what is read may be gone; and after, as reading takes a while.
          if (stopped()) break;
          const piece = await read(at, Math.min(size, at + most));
          if (stopped()) break;
          await hub.chunk(id, seq, toBase64(piece));
        }
      } catch (err) {
        hub.abort(id);
        throw err;
      }
      if (stopped()) {
        hub.abort(id);
        return none;
      }
    } finally {
      up();
    }
    return await endUnlessOff(hub, id, opts.signal);
  } finally {
    written();
  }
}

/** `id` begun, a hub with no room just now asked again for a while; false where it was called off as it waited. */
async function beginOnce(hub: PieceHub, id: string, opts: PieceOptions, stopped: () => boolean): Promise<boolean> {
  for (let waited = 0; ; waited += FULL_AGAIN_MS) {
    try {
      await hub.begin(id, opts.recorded);
      return true;
    } catch (err) {
      if (!hubFull(err) || waited >= FULL_WAIT_MS) throw err;
    }
    await (opts.pause ?? pause)(FULL_AGAIN_MS);
    if (stopped()) return false;
  }
}

/** `id` ended and written down. Called off meanwhile, the hub is told at once, so it asks no more of a model. */
async function endUnlessOff(hub: PieceHub, id: string, signal: AbortSignal | undefined): Promise<Heard> {
  const heard = hub.end(id);
  if (!signal) return heard;
  let off = () => {};
  const called = new Promise<Heard>((none) => {
    off = () => {
      hub.abort(id);
      none({ ok: true, text: "" });
    };
    signal.addEventListener("abort", off, { once: true });
  });
  try {
    return await Promise.race([heard, called]);
  } finally {
    signal.removeEventListener("abort", off);
  }
}

/** Why a recording ends though nobody stopped it: it is as long as the hub takes, or it can no longer be saved. */
export type EndedBy = "full" | "lost";

export interface UploadOptions {
  /** How much PCM waits before a piece goes (`PIECE_BYTES`). */
  pieceBytes?: number;
  /** The most one piece carries (`PIECE_MOST`). */
  pieceMost?: number;
  /** The most PCM one recording streams (`PCM_MOST`; less for an older hub): once it is heard, `ended` is told. */
  most?: number;
  /** How much stays here once the hub has taken it (`RETRY_MOST`). */
  retryMost?: number;
  /**
   * Told once that nothing more is taken: `full`, all that fits was heard (`finish` has it written down); `lost`, the
   * stream failed once the start was let go, so none of it can be written down.
   */
  ended?: (by: EndedBy) => void;
  /** `fn` run once, `ms` from now, unless what it answers is called first (`setTimeout`). */
  after?: (ms: number, fn: () => void) => () => void;
}

/** How a recording went up: streamed, again from its start in pieces or whole when streaming failed, or nothing. */
export type Went = "streamed" | "again" | "whole" | "nothing";

/** PCM is kept in blocks of this size: a long recording grows by one more, and is never copied to make room. */
const BLOCK = PIECE_MOST;

/**
 * One recording streamed as it is heard: `push` what the mic gave, `finish` when the member stops. One piece is in
 * flight at a time, so they reach the hub in turn; what waited meanwhile goes in the next, up to `pieceMost`. Every
 * sample is kept until the hub has written it down (`retryMost`: of a long one, what the hub has taken is let go,
 * oldest first). A begin or a piece that fails ends that stream (the hub is told to forget it, and nothing is let go on
 * its word): a new one begins from the recording's start a while later, and `finish` sends what is not streaming then
 * from its start. So does an end the hub never answers.
 */
export class PcmUpload {
  /** The samples kept, from `base` on. */
  private blocks: Uint8Array[] = [];
  /** How much was let go from the start: whole blocks. */
  private base = 0;
  /** How much was heard. */
  private len = 0;
  /** How much the hub has taken of the stream now. */
  private sent = 0;
  private seq = 0;
  private tries = 0;
  /** What the stream now is called on the hub: `id`, then one of its own at each try. */
  private stream: string;
  /** Tries to stream again, in a row; and how much was heard as the last began. */
  private restarts = 0;
  private restartedAt = 0;
  /** The next try, waited for: called, it never comes. */
  private unwait: (() => void) | null = null;
  private told = false;
  /** Aborted once cancelled: a recording being sent again is called off with it. */
  private readonly off = new AbortController();
  private ready = false;
  private failed = false;
  private cancelled = false;
  private ending = false;
  private settled = false;
  private inflight: Promise<void> | null = null;
  private begun: Promise<void>;
  private readonly pieceBytes: number;
  private readonly pieceMost: number;
  private readonly most: number;
  private readonly retryMost: number;
  /** How it went, once `finish` is done. */
  went: Went | null = null;

  constructor(
    private readonly hub: StreamHub,
    readonly id: string,
    private readonly opts: UploadOptions = {},
  ) {
    this.pieceBytes = even(Math.max(2, opts.pieceBytes ?? PIECE_BYTES));
    this.pieceMost = even(Math.max(this.pieceBytes, opts.pieceMost ?? PIECE_MOST));
    this.most = even(opts.most ?? PCM_MOST);
    this.retryMost = opts.retryMost ?? RETRY_MOST;
    this.stream = id;
    this.begun = this.open();
  }

  /** The stream begun on the hub; never rejects. */
  private open(): Promise<void> {
    let begun: Promise<void>;
    try {
      begun = this.hub.begin(this.stream);
    } catch (err) {
      begun = Promise.reject(err);
    }
    return begun.then(
      () => {
        this.ready = true;
        this.pump();
      },
      () => this.fail(),
    );
  }

  /** Whether pieces still go to the hub as they are heard. */
  get streaming(): boolean {
    return !this.failed && !this.cancelled;
  }

  /** How much PCM is kept now. */
  get kept(): number {
    return this.len - this.base;
  }

  /** What the mic gave, little-endian 16-bit: kept, and streamed as pieces fill. */
  push(pcm: Uint8Array) {
    if (this.cancelled || this.settled || this.lost || !pcm.length) return;
    const n = even(Math.min(this.most - this.len, pcm.length));
    if (n <= 0) return;
    for (let at = 0; at < n; ) {
      const into = this.len % BLOCK;
      if (into === 0) this.blocks.push(new Uint8Array(BLOCK));
      const part = pcm.subarray(at, Math.min(n, at + BLOCK - into));
      this.blocks[this.blocks.length - 1]!.set(part, into);
      this.len += part.length;
      at += part.length;
    }
    this.letGo();
    this.pump();
    if (this.len >= this.most) this.tell("full");
  }

  /** Whether it can no longer be saved: its stream failed with its start let go. */
  private get lost(): boolean {
    return this.failed && this.base > 0;
  }

  private tell(by: EndedBy) {
    if (this.told || this.ending || this.cancelled) return;
    this.told = true;
    this.opts.ended?.(by);
  }

  /** The samples from `from` to `to`, both still kept: a copy. */
  private read(from: number, to: number): Uint8Array {
    const out = new Uint8Array(to - from);
    for (let at = from; at < to; ) {
      const into = at % BLOCK;
      const part = this.blocks[(at - into - this.base) / BLOCK]!.subarray(into, Math.min(BLOCK, into + to - at));
      out.set(part, at - from);
      at += part.length;
    }
    return out;
  }

  /**
   * Past `retryMost`, the oldest blocks the hub has taken whole go. What it has not is always kept, and so is all of it
   * once its stream failed: the hub dropped what it had taken. A stream begun again lets go of nothing until it has
   * caught up with where it began, on a line that has just come back; nor does any once the member stopped, when what
   * is kept grows no more and is what a retry sends.
   */
  private letGo() {
    if (this.ending || this.sent < this.restartedAt) return;
    while (!this.failed && this.len - this.base > this.retryMost && this.base + BLOCK <= this.sent) {
      this.blocks.shift();
      this.base += BLOCK;
    }
  }

  /** Sends the next piece, if one is due and none is in flight. */
  private pump() {
    if (!this.ready || this.failed || this.cancelled || this.inflight) return;
    const n = even(Math.min(this.len - this.sent, this.pieceMost));
    if (n <= 0 || (n < this.pieceBytes && !this.ending)) return;
    const seq = this.seq++;
    const piece = toBase64(this.read(this.sent, this.sent + n));
    let going: Promise<void>;
    try {
      going = this.hub.chunk(this.stream, seq, piece);
    } catch (err) {
      going = Promise.reject(err);
    }
    this.inflight = going.then(
      () => {
        // Cancelled or let go meanwhile: nothing is kept to count.
        if (!this.len) return;
        this.sent += n;
        if (this.sent >= this.restartedAt + RESTART_GOOD) this.restarts = 0;
        this.letGo();
      },
      () => this.fail(),
    );
    void this.inflight.then(() => {
      this.inflight = null;
      this.pump();
    });
  }

  /** The stream failed: the hub forgets what it has, so nothing it took counts. What is kept here stays. */
  private fail() {
    if (this.failed) return;
    this.failed = true;
    if (this.cancelled) return;
    this.hub.abort(this.stream);
    this.sent = 0;
    if (this.lost) this.tell("lost");
    else this.streamAgainLater();
  }

  /** Streaming begins again in a while, longer at each try in a row; after the last, it waits for `finish`. */
  private streamAgainLater() {
    if (this.ending || this.settled || this.restarts >= RESTARTS_MOST) return;
    const after = this.opts.after ?? later;
    this.unwait = after(Math.min(RESTART_MS * 2 ** this.restarts, RESTART_MOST_MS), () => {
      this.unwait = null;
      void this.streamAgain();
    });
  }

  /** A stream of its own from the recording's start, while the member still speaks. */
  private async streamAgain() {
    const takes = await this.hub.takesPieces().catch(() => null);
    if (this.ending || this.cancelled || this.settled) return;
    // No line yet: nothing was tried.
    if (takes === null) return this.streamAgainLater();
    // It moved to a hub that takes none: it goes whole once they stop.
    if (!takes) return;
    this.restarts++;
    this.restartedAt = this.len;
    this.stream = this.nextId();
    this.seq = 0;
    this.ready = false;
    this.failed = false;
    this.begun = this.open();
  }

  /** An id for this recording sent once more. */
  private nextId(): string {
    return `${this.id.slice(0, 56)}-${++this.tries}`;
  }

  /** The member stopped: the rest goes, and the hub writes it down; sent again from its start if streaming failed. */
  async finish(): Promise<Heard> {
    this.ending = true;
    this.unwait?.();
    this.unwait = null;
    await this.begun;
    while (this.streaming && (this.inflight || this.sent < this.len)) {
      this.pump();
      const waiting = this.inflight;
      if (!waiting) break;
      // Its own `then` runs first: it clears it and sends the next, if any.
      await waiting;
    }
    if (this.cancelled) return this.done("nothing", { ok: true, text: "" });
    if (!this.len) {
      if (!this.failed) this.hub.abort(this.stream);
      return this.done("nothing", { ok: true, text: "" });
    }
    if (!this.failed && this.sent === this.len) {
      try {
        const heard = await this.hub.end(this.stream);
        if (this.cancelled) return this.done("nothing", { ok: true, text: "" });
        return this.done("streamed", heard);
      } catch {
        // No answer (the line dropped, the hub forgot it): sent again.
        this.failed = true;
      }
    }
    if (this.cancelled) return this.done("nothing", { ok: true, text: "" });
    return this.sendAgain();
  }

  /**
   * The recording sent again from its start, from what is still kept: a finish that failed (the provider busy, a
   * timeout, the line dropped) keeps every sample here until it is written down, cancelled, or `release`d.
   */
  async retryWhole(): Promise<Heard> {
    if (this.cancelled || !this.len) return this.done("nothing", { ok: true, text: "" });
    return this.sendAgain();
  }

  /** Whether the whole recording is still kept for `retryWhole`: never of one whose start was let go. */
  get retained(): boolean {
    return !this.cancelled && this.len > 0 && this.base === 0;
  }

  /**
   * In pieces, as a recording of its own; in one message only to a hub that said it takes no pieces. Never in part, and
   * with no hub there to say, it stays here for a retry.
   */
  private async sendAgain(): Promise<Heard> {
    let went: Went = "again";
    let heard: Heard;
    try {
      if (!this.retained) throw new Error(START_GONE);
      const pieces = await this.hub.takesPieces().catch(() => null);
      if (this.cancelled) return this.done("nothing", { ok: true, text: "" });
      if (pieces === null) throw new Error(NOT_CONNECTED);
      if (pieces) {
        heard = await sendInPieces(this.hub, this.nextId(), this.len, (from, to) => this.read(from, to), { stopped: () => !this.retained, signal: this.off.signal });
      } else {
        went = "whole";
        heard = await this.hub.whole(this.read(0, this.len));
      }
    } catch (err) {
      // Kept for a retry: nothing written down yet.
      this.went = went;
      this.settled = true;
      throw err;
    }
    return this.done(this.cancelled ? "nothing" : went, heard);
  }

  /**
   * How it went. The samples are let go once the hub wrote them down (or nothing was there, or it was cancelled); a
   * refusal keeps them, so `retryWhole` sends them again with no word lost, until `release`.
   */
  private done(went: Went, heard: Heard): Heard {
    this.went = went;
    this.settled = true;
    if (heard.ok || this.cancelled || went === "nothing") this.release();
    return heard;
  }

  /**
   * Stops and keeps nothing: what is in flight lands on nothing, and the hub forgets the recording. While the begin is
   * unanswered, the abort waits for it: reads of one line are answered in no set order, so an abort sent beside its
   * begin could be read first, find nothing, and leave the begin to hold a stream for 90 seconds.
   */
  cancel() {
    if (this.cancelled) return;
    const told = this.failed || this.settled;
    this.cancelled = true;
    this.unwait?.();
    this.unwait = null;
    this.release();
    this.off.abort();
    if (told) return;
    if (this.ready) return this.hub.abort(this.stream);
    // `begun` never rejects; a begin refused holds nothing on the hub, so nothing to call off.
    void this.begun.then(() => {
      if (!this.failed) this.hub.abort(this.stream);
    });
  }

  /** What is kept let go: no retry from here on. */
  release() {
    this.blocks = [];
    this.base = 0;
    this.len = 0;
    this.sent = 0;
  }
}

const later = (ms: number, fn: () => void) => {
  const t = setTimeout(fn, ms);
  return () => clearTimeout(t);
};

function even(n: number): number {
  return n - (n % 2);
}

/** A recording's id: one the hub takes (letters, digits, `-`), different every time. */
export function streamId(random: () => string = () => globalThis.crypto.randomUUID()): string {
  return random().replace(/[^A-Za-z0-9_-]/g, "").slice(0, 64) || `rec-${Date.now()}`;
}

/** Whether the hub's dictation status says it takes streamed recordings: an older hub says nothing, so it does not. */
export function hubTakesStreams(status: unknown): boolean {
  const s = status as { streaming_pcm?: unknown; status?: { streaming_pcm?: unknown } } | null | undefined;
  return (s?.status ?? s)?.streaming_pcm === true;
}

/** Whether the hub's dictation status says it has `ffmpeg`, which makes a WAV of what a browser records: unsaid, it does not. */
export function hubConverts(status: unknown): boolean {
  const s = status as { ffmpeg?: unknown; status?: { ffmpeg?: unknown } } | null | undefined;
  return (s?.status ?? s)?.ffmpeg === true;
}

/**
 * Whether a recording is streamed as it is heard: only as a WAV (a local model, chat audio; a cloud transcriptions
 * endpoint takes the recording as the browser recorded it), with an audio worklet in the browser, to a hub that says
 * it takes it. Else the browser's recorder records it, and it goes whole.
 */
export function mayStream(o: { wav: boolean; worklet: boolean; hub: boolean }): boolean {
  return o.wav && o.worklet && o.hub;
}
