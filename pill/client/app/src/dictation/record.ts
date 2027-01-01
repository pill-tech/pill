// Speech in, words out: the browser records, the hub writes it down (with
// the dictation set in Settings), and the words go where the mic was.
// One recording at a time, wherever it was started.
//
// Where the hub takes it (its welcome says `dictation_chunked_audio`, or an
// older one's dictation status `streaming_pcm`) and the recording goes as a
// WAV (a local model, chat audio), what the mic hears is streamed to the hub
// as it is heard, through an audio worklet (`pcm.ts`):
// nothing is left to decode or send whole once the member stops, and a
// recording of any length crosses a pill.link relay. On a slow line through
// one (`isSlowRelay`), 256 kb/s of PCM would never keep up: there, where the
// hub reads what a browser records (`hubConverts`), and anywhere else, the
// browser's recorder records, and the recording goes once they stop: whole
// where it is short, else in pieces (`send.ts`).

import { createSignal, untrack } from "solid-js";
import type { Pill, Row } from "@pill/sync";
import type { DictationResult } from "@pill/sync";
import { relayFragment } from "../files/stream";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/voice";
import type { Key } from "../i18n/types";
import { hubSaidFeatures, hubTakesRecordings, isSlowRelay, link, mayCrossRelay, started, status, the } from "../sync";
import { WORKLET, startCapture } from "./capture";
import type { AudioContextLike, CaptureDeps, WorkletNodeLike } from "./capture";
import { DICTATION_STREAM_SECONDS_OLDER } from "../../../sync/src/dictation.js";
import { PCM_MOST, PCM_RATE, hubConverts, hubTakesStreams, mayStream, streamId, toBase64 } from "./pcm";
import type { PieceHub } from "./pcm";
import workletUrl from "./pcm-worklet.ts?worker&url";
import { demoLevel, openMeter } from "./meter";
import type { Meter, MeterContextLike } from "./meter";
import { fileOf, knownTakes, sendRecorded, takesOf } from "./send";
import type { HubTakes } from "./send";
import { createSession, dictationHandle, plainError as whyOf } from "./session";
import type { Cell, DictationContext, DictationHandle, Heard, Phase, RecorderLike } from "./session";
import { audioMost, browserDecode, checkSize, wantsWav, wavOfPcm } from "./wav";

export type { DictationContext, DictationHandle, Phase };

const [phase, setPhase] = createSignal<Phase>("idle", { ownedWrite: true });
const [owner, setOwner] = createSignal<string | null>(null, { ownedWrite: true });
const [since, setSince] = createSignal(0, { ownedWrite: true });
// Kept as `session.ts` says it, in English, and read out in the app's language (`said`).
const [saidNow, setSaid] = createSignal<{ owner: string; why: string } | null>(null, { ownedWrite: true });
export { phase, owner, since };

/**
 * What `session.ts` says of a recording or a refused change, by its words there: that one is pure, and tells its own
 * sentences apart. One missing here is shown in English.
 */
const WHY = {
  "Add an API key in Settings": "voice.dictation.why.addKey",
  "Add the API key again in Settings": "voice.dictation.why.addKeyAgain",
  "Download the model in Settings first": "voice.dictation.why.downloadFirst",
  "The provider turned the key down": "voice.dictation.why.keyRefused",
  "The provider is busy": "voice.dictation.why.providerBusy",
  "The provider is busy. Try again.": "voice.dictation.why.providerBusyAgain",
  "Connection lost during a long recording": "voice.dictation.why.lost",
  "Not connected to the hub": "voice.dictation.why.notConnected",
  "Not connected to the hub. Try again.": "voice.dictation.why.notConnectedAgain",
  "The hub is busy": "voice.dictation.why.hubBusy",
  "The hub is busy. Try again.": "voice.dictation.why.hubBusyAgain",
  "It took too long": "voice.dictation.why.tookLong",
  "It took too long. Try again.": "voice.dictation.why.tookLongAgain",
  "Still setting up the model on the hub": "voice.dictation.why.settingUp",
  "The hub needs a Parakeet runner": "voice.dictation.why.needsParakeet",
  "The hub needs a Whisper runner": "voice.dictation.why.needsWhisper",
  "The hub needs ffmpeg to read this recording": "voice.dictation.why.needsFfmpeg",
  "The model failed on the hub": "voice.dictation.why.modelFailed",
  "The model failed on the hub. Try again.": "voice.dictation.why.modelFailedAgain",
  "The hub could not read this recording": "voice.dictation.why.unreadable",
  "That recording is too long": "voice.dictation.why.tooLong",
  "The hub cannot run this model yet": "voice.dictation.why.cannotRun",
  "Nothing heard": "voice.dictation.why.nothingHeard",
  "Only a member can change this": "voice.dictation.why.memberOnly",
  "Use an https:// address": "voice.dictation.why.useHttps",
  "Enter the model as the provider names it": "voice.dictation.why.modelName",
  "Use a language code such as en": "voice.dictation.why.languageCode",
  "Paste the API key again": "voice.dictation.why.pasteKeyAgain",
  "Choose another model first": "voice.dictation.why.anotherModel",
  "That model is not offered": "voice.dictation.why.notOffered",
  "Choose a provider": "voice.dictation.why.chooseProvider",
  "Enter the provider's address": "voice.dictation.why.enterAddress",
  "Enter a model": "voice.dictation.why.enterModel",
  "Choose a model an API provider serves": "voice.dictation.why.apiModel",
  "Choose a harness": "voice.dictation.why.chooseHarness",
  "The prompt is too long": "voice.dictation.why.promptLong",
  "The file holds no terms": "voice.dictation.why.noTerms",
  "The file is too large": "voice.dictation.why.fileLarge",
  "A quote in the file is never closed": "voice.dictation.why.openQuote",
  "Already in vocabulary": "voice.dictation.why.inVocabulary",
  "The vocabulary is full": "voice.dictation.why.vocabularyFull",
  "Use a shorter, one-line term": "voice.dictation.why.shorterTerm",
  "Too many heard-as forms": "voice.dictation.why.tooManyForms",
  "Not written down": "voice.dictation.why.notWritten",
  "Not written down. Try again.": "voice.dictation.why.notWrittenAgain",
  "Choose a transcription model first": "voice.dictation.why.chooseModel",
  "Kept as spoken": "voice.dictation.why.keptAsSpoken",
  "This browser cannot record": "voice.dictation.why.cannotRecord",
  "No microphone access": "voice.dictation.why.noMicrophone",
} as const satisfies Record<string, Key>;
/** `stoppedAt`'s, whose number changes. */
const LIMIT = /^Stopped at the (\d+)-(hour|minute) limit$/;

/** One of those sentences in the language the app speaks; any other as it is. */
function inWords(why: string): string {
  if (Object.hasOwn(WHY, why)) return t(WHY[why as keyof typeof WHY]);
  const limit = LIMIT.exec(why);
  return limit ? t(limit[2] === "hour" ? "voice.dictation.why.hourLimit" : "voice.dictation.why.minuteLimit", { n: limit[1]! }) : why;
}

/** What a mic said last, and whose it was. */
export const said = (): { owner: string; why: string } | null => {
  const s = saidNow();
  return s && { owner: s.owner, why: inWords(s.why) };
};

/** A hub's reason as the member reads it (`session.ts`), in the language the app speaks. */
export const plainError = (error: unknown): string => inWords(whyOf(error));

/** A detached recording whose error is said in the language the app speaks. */
const spoken = (h: DictationHandle): DictationHandle => ({
  ...h,
  error: () => {
    const why = h.error();
    return why === null ? null : inWords(why);
  },
});

/** The level meter of the recording now: read by the waveform as it draws a frame, never watched (`meter.ts`). */
let live: Meter | null = null;
/** A level of its own for the waveform, the same at every run (the tests and the screenshots): `standInLevels`. */
let standIn: ((t: number) => number) | null = null;

/** How loud the member speaks now, in [0, 1]: 0 while nothing records or the browser gives no meter. `t`: now, in ms. */
export function liveLevel(t: number): number {
  if (standIn) return standIn(t);
  return live?.level() ?? 0;
}

/** Whether the levels come from a stand-in now (`standInLevels`). */
export const standingIn = (): boolean => standIn !== null;

/** Sets a stand-in for the levels (`"demo"`: a voice that is the same at every run); null takes it away. Tests only. */
export function standInLevels(fn: ((t: number) => number) | "demo" | null): void {
  standIn = fn === "demo" ? demoLevel : fn;
}

/** Each mic's words handler, by its owner id: what a staged recording gives its words to (`stage`). */
const mics = new Map<string, (text: string) => void>();
/** A mic says where its words go; the returned call takes it back. */
export function registerMic(who: string, onText: (text: string) => void): () => void {
  mics.set(who, onText);
  return () => {
    if (mics.get(who) === onText) mics.delete(who);
  };
}

/** Whether the phase on screen is a staged one (`stage`), not the session's. */
let staged = false;

/**
 * A recording put up by hand for `who` (the tests and the screenshots, as `__pill.showSync` does the sync): its phase,
 * when it began, and, with `text`, the words given to its mic as a recording's are. `null` takes it down; with `said`,
 * the mic then says why nothing came, as a failed recording's does ("No microphone access"). Never while a real
 * recording goes.
 */
export function stage(p: Phase | null, who?: string | null, opts: { since?: number; text?: string; said?: string } = {}): boolean {
  if (session.phase() !== "idle") return false;
  if (p === null || p === "idle") {
    // As a real recording ends: the words given while it is still written down (the composer's field still hidden),
    // then back to idle.
    if (who && opts.text) mics.get(who)?.(opts.text);
    staged = false;
    setPhase("idle");
    setOwner(null);
    if (who && opts.said) setSaid({ owner: who, why: opts.said });
    return true;
  }
  if (!who) return false;
  staged = true;
  setSaid(null);
  setSince(opts.since ?? Date.now());
  setOwner(who);
  setPhase(p);
  return true;
}

/** Settings opened from a mic before dictation was set: says why it opened. */
const [setupHint, setSetupHint] = createSignal(false, { ownedWrite: true });
export { setupHint, setSetupHint };

/** The recorder formats the hub takes, best first. */
const TYPES = ["audio/webm;codecs=opus", "audio/webm", "audio/mp4", "audio/ogg;codecs=opus", "audio/ogg"];

export function pickType(can: (t: string) => boolean): string {
  return TYPES.find((t) => can(t)) ?? "";
}

/** What speech is recorded at on a slow line through a relay, in bits a second: clear to a speech model, 180 KB a minute. */
export const SLOW_SPEECH_BITS = 24_000;

/** A recorder of `stream` as `type` ("": the browser's own), at `SLOW_SPEECH_BITS` when `slow`, where the browser takes a rate. */
export function openRecorder(Recorder: new (stream: MediaStream, options?: MediaRecorderOptions) => MediaRecorder, stream: MediaStream, type: string, slow: boolean): MediaRecorder {
  const as = type ? { mimeType: type } : undefined;
  if (slow) {
    try {
      return new Recorder(stream, { ...as, audioBitsPerSecond: SLOW_SPEECH_BITS });
    } catch {
      // Not at that rate: at the browser's own.
    }
  }
  return new Recorder(stream, as);
}

/** Whether the dictation row says speech can be written down. */
export function configured(row: Row | null | undefined): boolean {
  const t = (row?.transcription as Row | undefined) ?? {};
  if (t.mode === "local") return !!t.local_model;
  if (t.mode === "api") return !!t.model && !!t.base_url;
  return false;
}

/** Whether this recording goes as a WAV: set by the dictation row as it starts. */
let asWav = true;

/**
 * How long a mic press waits for the hub to say how it takes a recording (the app just opened, or an older hub asked):
 * past it, the recorder records, as long as it likes, and what it records goes once the hub has said. A hub that said
 * `dictation_chunked_audio` is never waited for.
 */
const STATUS_WAIT_MS = 1_000;
/** How long a recording made waits for the line, and for the same, before it is said not to have gone: it is kept. */
const SEND_STATUS_WAIT_MS = 20_000;

/** What the hub on the line now said of how it takes speech: whether an older one takes streamed recordings, and whether it converts them. */
interface HubSaid {
  streams: boolean;
  converts: boolean;
}
/** Asked once a line; a read that failed is asked again next time. `now`: what it said, once it has. */
let saidAt: { pill: Pill; link: number; said: Promise<HubSaid | null>; now?: HubSaid | null } | null = null;

/** Whether the hub said last that it converts them, on whichever of its lines: it stands while a new line has not answered. */
let convertsLast: { pill: Pill; converts: boolean } | null = null;

/** Null where none answered. */
function hubStatus(): Promise<HubSaid | null> {
  let pill: Pill;
  try {
    pill = the();
  } catch {
    return Promise.resolve(null);
  }
  const at = untrack(link);
  if (!saidAt || saidAt.pill !== pill || saidAt.link !== at) {
    const said = pill.dictationStatus().then(
      (s): HubSaid => ({ streams: hubTakesStreams(s), converts: hubConverts(s) }),
      () => null,
    );
    const asked: NonNullable<typeof saidAt> = { pill, link: at, said };
    saidAt = asked;
    void said.then((now) => {
      asked.now = now;
      if (now) convertsLast = { pill, converts: now.converts };
      if (now === null && saidAt === asked) saidAt = null;
    });
  }
  return saidAt.said;
}

/**
 * Whether the hub makes a WAV of what a browser records, as it said within `most` ms, else as it said last
 * (`convertsLast`): false where it never did. What `dictation_chunked_audio` takes, it may still have no `ffmpeg` to read;
 * one that has none any more is sent a WAV after all (`send.ts` `sendSlowly`).
 */
async function converts(most: number): Promise<boolean> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((r) => (timer = setTimeout(() => r(null), most)));
  const said = await Promise.race([hubStatus(), late]);
  clearTimeout(timer);
  if (said) return said.converts;
  return convertsLast?.pill === started() && convertsLast?.converts === true;
}

/**
 * Asks the hub whether it converts a recording before any press, for a mic shown on a slow line (`VoiceButton`): its
 * answer takes longer there than a press waits (`STATUS_WAIT_MS`), and with none the first recording would stream PCM the
 * line cannot carry. Asked once a line, and only where it decides anything: as `row` has speech written down, from a WAV.
 */
export function askAhead(row: Row | null | undefined): void {
  if (configured(row) && wantsWav(row) && hubTakesRecordings()) void hubStatus();
}

/** How the hub takes a recording: known from its welcome, or asked of an older one; `unknown` where neither came. */
function hubTakes(): Promise<HubTakes> {
  if (hubTakesRecordings()) return Promise.resolve("recorded");
  // Read once it answered: welcomed meanwhile (the line was coming back), it may have said it after all.
  return hubStatus().then((said) => takesOf({ welcomed: untrack(hubSaidFeatures), recordings: hubTakesRecordings(), streams: said && said.streams }));
}

/** `hubTakes` for a recording about to go, once the line is there to take it: waited for a while. */
function takesNow(stopped?: () => boolean): Promise<HubTakes> {
  const ask = (): Promise<HubTakes> => (untrack(status)?.line === "open" ? hubTakes() : Promise.resolve("unknown"));
  return knownTakes(ask, SEND_STATUS_WAIT_MS, stopped ? { stopped } : {});
}

/** The most one message may carry now. */
const messageMost = (): number => audioMost(mayCrossRelay(), relayFragment());

/** A recording sent whole, in one message: one too large for it is refused before it goes. */
async function sendWhole(bytes: Uint8Array, mime: string, ctx: DictationContext | undefined): Promise<DictationResult> {
  const up = checkSize({ bytes, mime }, messageMost());
  const as = fileOf(up.mime);
  return the().dictate(toBase64(up.bytes), as.mime, { filename: as.filename, project: ctx?.project, thread: ctx?.thread });
}

/** The hub on the line now, for a recording sent in pieces, spoken from `ctx`. */
function pieceHub(ctx: DictationContext | undefined): PieceHub {
  const pill = the();
  return {
    begin: (id, as) => pill.dictationBegin(id, { project: ctx?.project, thread: ctx?.thread, ...(as ? { mimeType: as.mime, filename: as.filename } : {}) }),
    chunk: (id, seq, piece) => pill.dictationChunk(id, seq, piece),
    end: (id) => pill.dictationEnd(id),
    abort: (id) => void pill.dictationAbort(id),
  };
}

type AudioContextClass = new () => AudioContext;

/** The browser's own audio objects and this hub, for a streamed recording spoken from `ctx` (`capture.ts`). */
function captureDeps(Context: AudioContextClass, ctx: DictationContext | undefined, takes: HubTakes): CaptureDeps {
  return {
    context: () => new Context() as unknown as AudioContextLike,
    node: (audio) => new AudioWorkletNode(audio as unknown as AudioContext, WORKLET, { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1] }) as unknown as WorkletNodeLike,
    worklet: workletUrl,
    hub: () => ({
      ...pieceHub(ctx),
      takesPieces: () => takesNow().then((takes) => (takes === "unknown" ? null : takes !== "whole")),
      whole: (pcm) => sendWhole(wavOfPcm(pcm), "audio/wav", ctx),
    }),
    most: takes === "recorded" ? PCM_MOST : DICTATION_STREAM_SECONDS_OLDER * PCM_RATE * 2,
    id: () => streamId(),
  };
}

/** A detached recording's state, read where it is drawn: a value read at once as written, and tracked (`uploadSend.ts` `cell`). */
const signalCell: Cell = <T>(init: T) => {
  let now = init;
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  return {
    get: () => (version(), now),
    set: (v: T) => {
      now = v;
      setVersion((n) => n + 1);
    },
  };
};

const session = createSession(
  {
    cell: signalCell,
    can: () => typeof MediaRecorder !== "undefined" && !!navigator.mediaDevices?.getUserMedia,
    getStream: () => navigator.mediaDevices.getUserMedia({ audio: true }),
    type: () => pickType((t) => MediaRecorder.isTypeSupported(t)),
    recorder: (stream, type) => openRecorder(MediaRecorder, stream as MediaStream, type, isSlowRelay()) as unknown as RecorderLike,
    // Only where a rate was asked for: one made with none, refused, would be again.
    plainRecorder: (stream, type) => (isSlowRelay() ? (openRecorder(MediaRecorder, stream as MediaStream, type, false) as unknown as RecorderLike) : null),
    // Whole where it is short, else in pieces, however long and whatever the line (`send.ts`).
    send: async (chunks, type, ctx, signal) => {
      const recorded = type || "audio/webm";
      return sendRecorded(new Blob(chunks as Blob[], { type: recorded }), recorded, {
        asWav,
        decode: browserDecode(),
        get most() {
          return messageMost();
        },
        get lowBandwidth() {
          return isSlowRelay();
        },
        converts: () => converts(SEND_STATUS_WAIT_MS),
        takes: () => takesNow(signal ? () => signal.aborted : undefined),
        hub: pieceHub(ctx),
        whole: (bytes, mime) => sendWhole(bytes, mime, ctx),
        id: () => streamId(),
        ...(signal ? { signal } : {}),
      });
    },
    // Streamed as it is heard: only for a WAV (a cloud transcriptions endpoint takes the recording as recorded), where
    // the hub says it takes it and the browser has an audio worklet. Anything else records as before, and so does a hub
    // that has said nothing yet: a recording is never held to an older hub's ten minutes on a guess. A slow line through a
    // relay records too, a tenth of the bytes, but only where the hub said it can read that.
    capture: async (stream, ctx) => {
      const g = globalThis as unknown as Record<string, unknown>;
      const Context = (g.AudioContext ?? g.webkitAudioContext) as AudioContextClass | undefined;
      const worklet = !!Context && typeof g.AudioWorkletNode === "function";
      if (!mayStream({ wav: asWav, worklet, hub: true })) return null;
      const takes = await knownTakes(hubTakes, STATUS_WAIT_MS);
      if (!mayStream({ wav: asWav, worklet, hub: takes === "recorded" || takes === "pcm" })) return null;
      if (takes === "recorded" && isSlowRelay() && (await converts(STATUS_WAIT_MS))) return null;
      return startCapture(stream, captureDeps(Context!, ctx, takes));
    },
    // Never awaited: an older hub, or none, is passed over.
    warm: (ctx) => void the().dictationWarm({ project: ctx?.project, thread: ctx?.thread }),
    // The recorder's recording has no audio context of its own: one is opened for its meter alone, closed with it.
    meter: (stream) =>
      openMeter(stream, () => {
        const g = globalThis as unknown as Record<string, unknown>;
        const Context = (g.AudioContext ?? g.webkitAudioContext) as AudioContextClass | undefined;
        return Context ? (new Context() as unknown as MeterContextLike) : null;
      }),
    now: () => Date.now(),
  },
  {
    phase: (p) => ((staged = false), setPhase(p)),
    owner: (o) => setOwner(o),
    since: (t) => setSince(t),
    said: (s) => setSaid(s),
    meter: (m) => (live = m),
  },
);

/**
 * Starts recording for `who`, or stops it if it is recording. `onText` gets
 * the words; `onSetup` opens the settings when there is nothing to write
 * speech down with. `ctx`: where it is spoken from, kept for this recording.
 */
export function toggle(who: string, row: Row | null | undefined, onText: (text: string) => void, onSetup: () => void, ctx?: DictationContext): Promise<void> {
  // A staged recording (`stage`) is stopped as a real one is, and starts nothing.
  if (staged) {
    if (phase() === "recording" && owner() === who) stop();
    return Promise.resolve();
  }
  if (phase() === "idle") {
    asWav = wantsWav(row);
    // Asked while the browser asks for the microphone, so the press waits on neither.
    if (configured(row)) {
      void hubTakes();
      if (asWav && isSlowRelay()) {
        // A hub that had no converter may have installed one since.
        if (saidAt?.now?.converts === false) saidAt = null;
        void hubStatus();
      }
    }
  }
  return session.toggle(who, configured(row), onText, onSetup, ctx);
}

/** A staged recording's attempts, by its handle's id: each settled by hand (`settleStaged`), as the hub would answer. */
const stagedJobs = new Map<string, (heard: Heard) => void>();
let stagedSeq = 0;

/** A staged recording, detached: a handle the tests and the screenshots settle by hand (`settleStaged`). */
function stagedHandle(): DictationHandle {
  const id = `dic_staged_${++stagedSeq}`;
  const attempt = () => new Promise<Heard>((resolve) => stagedJobs.set(id, resolve));
  staged = false;
  setPhase("idle");
  setOwner(null);
  return spoken(dictationHandle({ run: attempt, retry: attempt, release: () => void stagedJobs.delete(id) }, signalCell, id));
}

/**
 * `who`'s recording, being written down, taken from its mic (`Session.detach`): its words go to the handle returned,
 * and a new recording may start anywhere at once. Null unless `who` is writing one down.
 */
export function detach(who: string): DictationHandle | null {
  if (staged) return phase() === "working" && owner() === who ? stagedHandle() : null;
  const h = session.detach(who);
  return h && spoken(h);
}

/** `who`'s recording, still recording, stopped and taken from its mic as `detach` takes one. */
export function stopAndDetach(who: string): DictationHandle | null {
  if (staged) return phase() === "recording" && owner() === who ? stagedHandle() : null;
  const h = session.stopAndDetach(who);
  return h && spoken(h);
}

/** A staged handle's attempt answered as the hub would (`id` left out: the newest waiting). Tests only. */
export function settleStaged(heard: Heard, id?: string): boolean {
  const at = id ?? [...stagedJobs.keys()].at(-1);
  const done = at ? stagedJobs.get(at) : undefined;
  if (!at || !done) return false;
  stagedJobs.delete(at);
  done(heard);
  return true;
}

/** Stops and writes it down. */
export function stop(): void {
  if (staged && phase() === "recording") return void setPhase("working");
  session.stop();
}

/** Stops and keeps nothing: the microphone is let go at once, and words still coming are dropped. */
export function cancel(): void {
  if (staged) {
    staged = false;
    setPhase("idle");
    setOwner(null);
    return;
  }
  session.cancel();
}

/** What a mic said last is put away (a typed edit since, or a send), if it was `who`'s. */
export function clearSaid(who: string): void {
  if (saidNow()?.owner === who) setSaid(null);
}

/** Puts words at a field's cursor (`insert.ts`, kept free of the recorder for screens that only write words in). */
export { insertAt } from "./insert";
