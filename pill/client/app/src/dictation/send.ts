// A recording the browser's recorder made, sent once the member stops. One
// that fits a piece goes whole, in one message, as it always did. A longer
// one goes in pieces of at most 256 KB, each once the last is taken, so its
// length never meets what one message may carry (25 MiB; through a pill.link
// relay, about half a MiB): to a hub that takes it as it was recorded
// (`dictation_chunked_audio`), or, decoded here, as PCM to an older one that
// takes only that. A hub that said it takes no pieces gets one message, and
// only there may a recording be too long. No hub there to say is not such a
// hub: it is waited for (`knownTakes`), then the recording is not sent, and
// kept for a retry.
//
// On a slow line through a relay it goes as it was recorded where the hub can
// read that, in small pieces, and again from its start when the line drops
// (`sendSlowly`).
//
// Pure: the hub, the browser's decoder and the line's bounds are handed in
// (`record.ts` hands in the real ones), so tests drive it without a page.

import { leBytes, lineLost, sendInPieces, toInt16, NOT_CONNECTED, PIECE_MOST, RESTART_MS } from "./pcm";
import type { Heard, PieceHub, Recorded } from "./pcm";
import { RATE, checkSize, mono, resample, toUpload } from "./wav";
import type { Decode, Upload } from "./wav";

/**
 * How a hub takes a recording: in pieces as it was recorded or as PCM (`recorded`), in pieces as PCM alone, or whole.
 * `unknown`: none has said (no line, no welcome yet, no answer), so nothing is taken for granted of it.
 */
export type HubTakes = "recorded" | "pcm" | "whole" | "unknown";

/**
 * How the hub takes a recording, by what it said: its welcome came (`welcomed`), with `dictation_chunked_audio` in it
 * (`recordings`), and its dictation status said whether it takes PCM in pieces (`streams`; null: no answer). Only one
 * that welcomed this device and answered takes it whole.
 */
export function takesOf(said: { welcomed: boolean; recordings: boolean; streams: boolean | null }): HubTakes {
  if (said.recordings) return "recorded";
  if (!said.welcomed || said.streams === null) return "unknown";
  return said.streams ? "pcm" : "whole";
}

/** `ask` again until the hub has said how it takes a recording, for at most `most` ms (or until `stopped`): else `unknown`. */
export async function knownTakes(ask: () => Promise<HubTakes>, most: number, opts: { every?: number; stopped?: () => boolean } = {}): Promise<HubTakes> {
  const until = Date.now() + most;
  for (;;) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<HubTakes>((r) => (timer = setTimeout(() => r("unknown"), Math.max(0, until - Date.now()))));
    const takes = await Promise.race([ask().catch((): HubTakes => "unknown"), late]);
    clearTimeout(timer);
    const left = until - Date.now();
    if (takes !== "unknown" || left <= 0 || opts.stopped?.()) return takes;
    await new Promise<void>((r) => setTimeout(r, Math.min(opts.every ?? 250, left)));
  }
}

/**
 * The largest recording decoded here to go as a WAV where the hub takes it as it was recorded too: decoded, a minute of
 * 32 kb/s speech is nine times its size, so a longer one goes as it is and is read on the hub's disk.
 */
export const DECODE_MOST = 2 << 20;

/** The most one message or piece carries on a slow line through a relay: about 20 seconds of speech at 24 kb/s. */
export const SLOW_PIECE_MOST = 64 * 1024;
/** How often one recording is sent on a slow line before it is said not to have gone, and what is waited before the second (doubled each time). */
export const SLOW_TRIES = 4;
export const SLOW_AGAIN_MS = RESTART_MS;

export interface SendDeps {
  /** Whether it goes as a WAV where it can: a local model, chat audio (`wantsWav`). */
  asWav: boolean;
  /** The browser's decoder; null where it has none. */
  decode: Decode | null;
  /** The most audio one message carries on the line now (`audioMost`): read once the hub has said how it takes one. */
  readonly most: number;
  /** Whether the line is a slow one through a relay (`sync.ts` `isSlowRelay`), read as `most` is: `sendSlowly` then. */
  readonly lowBandwidth?: boolean;
  /** Whether the hub said it makes a WAV of what a browser records (`hubConverts`). Asked only on a slow line; left out: no. */
  converts?(): Promise<boolean>;
  /** Waits (`setTimeout`). */
  pause?(ms: number): Promise<void>;
  takes(): Promise<HubTakes>;
  hub: PieceHub;
  /** One message. */
  whole(bytes: Uint8Array, mime: string): Promise<Heard>;
  /** A new recording's id. */
  id(): string;
  /** Whether it was cancelled: nothing more goes then. */
  stopped?: () => boolean;
  /** Aborted once cancelled: as `stopped`, and a hub writing it down already is told to stop. */
  signal?: AbortSignal;
}

/** A recording's type without its parameters, and the name it goes by. */
export function fileOf(mime: string): Recorded {
  const bare = mime.split(";")[0]!.trim();
  return { mime: bare, filename: `speech.${bare.split("/")[1] ?? "webm"}` };
}

export async function sendRecorded(blob: Blob, mime: string, deps: SendDeps): Promise<Heard> {
  const none: Heard = { ok: true, text: "" };
  if (!blob.size) return none;
  const { signal } = deps;
  const stopped = () => signal?.aborted === true || deps.stopped?.() === true;
  const takes = await deps.takes();
  if (stopped()) return none;
  if (takes === "unknown") throw new Error(NOT_CONNECTED);
  if (takes === "recorded" && deps.lowBandwidth === true) return sendSlowly(blob, mime, deps, stopped);
  const most = deps.most;
  const bytesOf = async (part: Blob) => new Uint8Array(await part.arrayBuffer());
  // One that fits a message: a 16 kHz mono WAV where that is wanted, fits too, and the browser can decode what it
  // recorded (nothing to convert on the hub), else as it was recorded.
  if (blob.size <= most) {
    const decode = deps.asWav && (takes !== "recorded" || blob.size <= DECODE_MOST) ? deps.decode : null;
    const up = await toUpload(await bytesOf(blob), mime, decode, most);
    if (up.empty || stopped()) return none;
    if (takes !== "recorded" || up.bytes.length <= PIECE_MOST) return deps.whole(up.bytes, up.mime);
    return sendInPieces(deps.hub, deps.id(), up.bytes.length, (from, to) => up.bytes.subarray(from, to), { recorded: fileOf(up.mime), stopped, signal });
  }
  // Read a piece at a time: a long one is never in memory twice.
  if (takes === "recorded") return sendInPieces(deps.hub, deps.id(), blob.size, (from, to) => bytesOf(blob.slice(from, to)), { recorded: fileOf(mime), stopped, signal });
  const bytes = await bytesOf(blob);
  if (takes === "pcm" && deps.decode) {
    const pcm = await asPcm(bytes, deps.decode);
    if (stopped()) return none;
    if (pcm) return pcm.length ? sendInPieces(deps.hub, deps.id(), pcm.length, (from, to) => pcm.subarray(from, to), { stopped, signal }) : none;
  }
  if (stopped()) return none;
  // It fits nothing this hub takes: refused in the hub's own words, before anything goes.
  checkSize({ bytes, mime }, most);
  return deps.whole(bytes, mime);
}

/** Whether a hub refused a recording only for having no `ffmpeg` to read it with, or none yet (`NO_FFMPEG`, `FFMPEG_INSTALLING`). */
const lacksConverter = (heard: Heard): boolean => !heard.ok && /ffmpeg is needed|wait for ffmpeg/i.test(heard.error ?? "");

/**
 * A recording sent on a slow line through a relay, to a hub that takes it as it was recorded. It goes so, a ninth of its
 * WAV, unless it is wanted as a WAV and the hub has not said it makes one: then the WAV is made here, as on any line. A
 * hub that turns out to have no converter after all is sent the WAV too.
 */
async function sendSlowly(blob: Blob, mime: string, deps: SendDeps, stopped: () => boolean): Promise<Heard> {
  const none: Heard = { ok: true, text: "" };
  const compact = !deps.asWav || (await deps.converts?.().catch(() => false)) === true;
  if (stopped()) return none;
  if (!compact) {
    const wav = await wavHere(blob, mime, deps.decode);
    if (stopped() || wav?.empty) return none;
    if (wav) return sendUntilTaken(new Blob([wav.bytes as BlobPart]), wav.mime, deps, stopped);
  }
  const heard = await sendUntilTaken(blob, mime, deps, stopped);
  if (!compact || !deps.asWav || !lacksConverter(heard) || stopped()) return heard;
  const wav = await wavHere(blob, mime, deps.decode);
  if (stopped()) return none;
  return wav && !wav.empty ? sendUntilTaken(new Blob([wav.bytes as BlobPart]), wav.mime, deps, stopped) : heard;
}

/** A recording made a WAV here, of any length it is decoded at (`DECODE_MOST`); null where the browser cannot. */
async function wavHere(blob: Blob, mime: string, decode: Decode | null): Promise<Upload | null> {
  if (!decode || blob.size > DECODE_MOST) return null;
  const up = await toUpload(new Uint8Array(await blob.arrayBuffer()), mime, decode, Infinity);
  return up.empty || up.mime === "audio/wav" ? up : null;
}

/**
 * `part` sent whole where it fits a piece, else in pieces, and sent again from its start under a new id when the line
 * drops it (`lineLost`): at most `SLOW_TRIES` times, each once the line is back (`takes`). What the hub answers, a refusal
 * too, is never asked twice: it is said at once.
 */
async function sendUntilTaken(part: Blob, mime: string, deps: SendDeps, stopped: () => boolean): Promise<Heard> {
  const none: Heard = { ok: true, text: "" };
  const { signal } = deps;
  const read = async (from: number, to: number) => new Uint8Array(await part.slice(from, to).arrayBuffer());
  const pause = deps.pause ?? ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
  let failed: unknown;
  for (let n = 0; n < SLOW_TRIES; n++) {
    if (n > 0) {
      await pause(SLOW_AGAIN_MS * 2 ** (n - 1));
      if (stopped()) return none;
      const takes = await deps.takes();
      if (stopped()) return none;
      if (takes === "unknown") {
        failed = new Error(NOT_CONNECTED);
        continue;
      }
      // Another hub, from before it took these: nothing it reads.
      if (takes !== "recorded") break;
    }
    try {
      if (part.size <= SLOW_PIECE_MOST) return await deps.whole(await read(0, part.size), mime);
      return await sendInPieces(deps.hub, deps.id(), part.size, read, { recorded: fileOf(mime), pieceMost: SLOW_PIECE_MOST, stopped, ...(signal ? { signal } : {}) });
    } catch (err) {
      if (stopped()) return none;
      if (!lineLost(err)) throw err;
      failed = err;
    }
  }
  throw failed;
}

/** A recording decoded to the PCM a hub takes in pieces; null where the browser cannot. */
async function asPcm(bytes: Uint8Array, decode: Decode): Promise<Uint8Array | null> {
  try {
    const { channels, sampleRate } = await decode(bytes.slice().buffer);
    if (!channels.length || !sampleRate) return null;
    return leBytes(toInt16(resample(mono(channels), sampleRate, RATE)));
  } catch {
    return null;
  }
}
