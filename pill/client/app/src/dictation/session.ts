// One recording at a time, wherever it was started: the mic opened, what it
// records sent to the hub, and the words given back. Each attempt has its
// own number; a cancel, or the mic going away, moves the number on, so
// whatever an earlier attempt was still waiting for (the microphone, the
// hub) lands on nothing: its stream is closed and its words dropped.
//
// Where the hub takes it, what the mic hears is streamed to it as it is
// heard (a capture, `pcm.ts`): only the last piece is left to send once the
// member stops. Else, and wherever a capture cannot start, the browser's
// recorder records and the recording goes when they stop (`send.ts`).
//
// Pure: the browser's microphone and recorder and the hub are handed in,
// so tests drive it without a page.

import type { Meter } from "./meter";

export type Phase = "idle" | "starting" | "recording" | "working";

export interface Track {
  stop(): void;
}
export interface StreamLike {
  getTracks(): Track[];
}
export interface RecorderLike {
  readonly state: string;
  readonly mimeType: string;
  ondataavailable: ((e: { data: { size: number } }) => void) | null;
  onstop: (() => void) | null;
  onerror: (() => void) | null;
  start(slice: number): void;
  stop(): void;
}
export interface Heard {
  ok: boolean;
  text?: string;
  error?: string | null;
  needs_setup?: boolean;
  cleanup_warning?: string | null;
}

/**
 * A recording streamed as it is heard. `finish`: the member stopped; what was heard is written down (streamed, or sent
 * again where streaming failed), `release` called to let the microphone go once what it still holds is taken, so the
 * last of what was said is kept. `cancel`: nothing is kept, the microphone's audio is let go and the hub told to forget
 * it.
 */
export interface Capture {
  finish(release?: () => void): Promise<Heard>;
  cancel(): void;
  /** A finish the hub refused sent again, from the samples the capture still keeps; left out: none kept. */
  retry?(): Promise<Heard>;
  /** Whether every sample is still kept for `retry`: of a very long recording they are not. Left out: they are. */
  canRetry?(): boolean;
  /** The samples kept for a retry let go. */
  release?(): void;
  /** How loud it is as it records (`meter.ts`), read on the capture's own audio context; none where it has no analyser. */
  meter?: Meter;
  /** `fn` told once if the recording ends though nobody stopped it, at once if it has already. */
  watch?(fn: (end: CaptureEnd) => void): void;
}

/** Why a capture ended by itself: it is as long as the hub takes, or its connection was lost with its start let go. */
export type CaptureEnd = { why: "full"; seconds: number } | { why: "lost" };

/** The longest the recorder records, in ms: as long as the hub writes down (`DICTATION_STREAM_SECONDS`). */
export const RECORD_MOST_MS = 14_400_000;

/** What is said of a long recording whose connection was lost: there is nothing to try again. */
const LOST = "Connection lost during a long recording";

/** What is said of a recording stopped at the longest it may be, `seconds`: what was heard is written down. */
export function stoppedAt(seconds: number): string {
  return seconds >= 3_600 ? `Stopped at the ${Math.floor(seconds / 3_600)}-hour limit` : `Stopped at the ${Math.floor(seconds / 60)}-minute limit`;
}

/** Where a recording is spoken from: the hub adds the names of the projects seen from there to the vocabulary. */
export interface DictationContext {
  project?: string;
  thread?: string;
}

export interface Deps {
  /** Whether this browser records at all. */
  can(): boolean;
  getStream(): Promise<StreamLike>;
  /** The recorder format to ask for, or "" for the browser's own. */
  type(): string;
  recorder(stream: StreamLike, type: string): RecorderLike;
  /**
   * A recorder that asks for no more than `type`, tried where `recorder`'s is refused as it starts; null (or a throw, or
   * left out) where that one asked for no more either.
   */
  plainRecorder?(stream: StreamLike, type: string): RecorderLike | null;
  /**
   * What was recorded, sent, with where it was spoken from as it stood when it started; the hub's answer. Once `signal`
   * is aborted (cancelled) nothing more of it goes.
   */
  send(chunks: unknown[], type: string, ctx?: DictationContext, signal?: AbortSignal): Promise<Heard>;
  /**
   * A capture that streams what `stream` hears to the hub as it is heard, spoken from `ctx`; null (or a throw) where
   * none can start here (a hub that takes recordings whole, a browser with no audio worklet, a cloud endpoint that
   * takes the recording as recorded): the recorder records then. Left out: always the recorder.
   */
  capture?(stream: StreamLike, ctx?: DictationContext): Promise<Capture | null>;
  /**
   * The microphone is open: the hub may ready what this recording's transcription and cleanup will need while the
   * member speaks. Fire and forget: never awaited, and whatever it throws is passed over.
   */
  warm?(ctx?: DictationContext): void;
  /**
   * How loud the recorder's recording is as it records (`meter.ts`): a meter of its own on `stream`, closed when the
   * recording stops or is cancelled. Null, or left out, where there is none: the waveform lies flat.
   */
  meter?(stream: StreamLike): Meter | null;
  now(): number;
  /** `fn` run once, `ms` from now, unless what it answers is called first. Left out: `setTimeout`. */
  after?(ms: number, fn: () => void): () => void;
  /** How a detached recording's state is kept (`DictationHandle`): reactive where the host makes it so. Left out: plain. */
  cell?: Cell;
}

/** How long a second warm for the same place is passed over. */
export const WARM_DEBOUNCE_MS = 1_500;

/** How long a recorder that ended by an error is given to hand over its last piece and stop (`hear`). */
export const ERROR_STOP_MS = 1_000;

const afterTimeout = (ms: number, fn: () => void) => {
  const t = setTimeout(fn, ms);
  return () => clearTimeout(t);
};

export interface View {
  phase(p: Phase): void;
  owner(who: string | null): void;
  since(at: number): void;
  said(s: { owner: string; why: string } | null): void;
  /** The level meter of the recording now (none once it stops, is cancelled, or where it has none). */
  meter?(m: Meter | null): void;
}

/**
 * A hub's reason as the member reads it: never a model's id, an HTTP body,
 * a field's or a command's name.
 */
export function plainError(error: unknown): string {
  const e = typeof error === "string" ? error : error instanceof Error ? error.message : "";
  const has = (...words: string[]) => words.some((w) => e.toLowerCase().includes(w));
  if (has("needs an api key")) return "Add an API key in Settings";
  if (has("not one kept for dictation", "not kept on this hub", "no secret is kept")) return "Add the API key again in Settings";
  if (has("not downloaded")) return "Download the model in Settings first";
  if (has("answered 401", "answered 403", "key was not taken")) return "The provider turned the key down";
  if (has("answered 429")) return "The provider is busy. Try again.";
  if (has("lost during a long recording")) return LOST;
  if (e === "offline" || has("not connected to the hub", "the line dropped")) return "Not connected to the hub. Try again.";
  if (has("at once from one screen", "as many streamed recordings", "has no room for this recording")) return "The hub is busy. Try again.";
  if (has("took over", "timed out")) return "It took too long. Try again.";
  // What is missing on the hub's machine, said before what it could not read.
  if (has("still installing")) return "Still setting up the model on the hub";
  if (has("no parakeet runner")) return "The hub needs a Parakeet runner";
  if (has("no whisper runner")) return "The hub needs a Whisper runner";
  if (has("ffmpeg is needed")) return "The hub needs ffmpeg to read this recording";
  if (has("local runner failed", "local runner did not start")) return "The model failed on the hub. Try again.";
  if (has("ffmpeg", "could not be made ready", "could not read the audio", "could not be read as a wav", "is not audio")) return "The hub could not read this recording";
  if (has("recording is at most", "through the pill.link relay")) return "That recording is too long";
  if (has("runner")) return "The hub cannot run this model yet";
  if (has("no audio came")) return "Nothing heard";
  if (has("members only", "not allowed")) return "Only a member can change this";
  // What Settings is told when a change is refused.
  if (has("provider's address", "is https://")) return "Use an https:// address";
  if (has("model id")) return "Enter the model as the provider names it";
  if (has("bcp-47", "a language is")) return "Use a language code such as en";
  if (has("dictation key", "key cannot be kept", "holds a sign-in", "hub's own")) return "Paste the API key again";
  if (has("model in use")) return "Choose another model first";
  if (has("not a verified local model")) return "That model is not offered";
  if (has("a provider is")) return "Choose a provider";
  if (has("cloud provider needs its address")) return "Enter the provider's address";
  if (has("cloud provider needs a model")) return "Enter a model";
  if (has("does not run", "no account serves", "needs an api provider")) return "Choose a model an API provider serves";
  if (has("no harness", "names a harness")) return "Choose a harness";
  if (has("cleanup prompt is at most")) return "The prompt is too long";
  if (has("holds no terms")) return "The file holds no terms";
  if (has("csv is at most")) return "The file is too large";
  if (has("never closed")) return "A quote in the file is never closed";
  if (has("in the vocabulary already")) return "Already in vocabulary";
  if (has("vocabulary holds at most")) return "The vocabulary is full";
  if (has("a term is at most", "a term is one line", "a term has")) return "Use a shorter, one-line term";
  if (has("spoken forms")) return "Too many heard-as forms";
  return "";
}

/** Why a recording was not written down, as the member reads it. `kept`: whether there is any of it left to try again. */
function whyNot(error: unknown, kept: boolean): string {
  const why = plainError(error) || "Not written down. Try again.";
  return kept ? why : why.replace(/\. Try again\.$/, "");
}

/** Where a detached recording stands (`DictationHandle`). */
export type DictationState = "transcribing" | "done" | "error" | "cancelled";

/**
 * A recording still being written down, apart from any mic (`detach`, `stopAndDetach`): a message sent while it is
 * transcribed waits on it (`thread/uploadSend.ts`, `chat/inAppData.ts`), as one sent while a file uploads waits on its
 * `UploadHandle`. The mic it came from is free at once (a new recording may start anywhere), and leaving the screen
 * never stops it: only `cancel` does. A failure the hub may get past (busy, a timeout, the line dropped) keeps the
 * recording for `retry`; one it never will (nothing heard, no model set) lets it go.
 */
export interface DictationHandle {
  readonly id: string;
  state(): DictationState;
  /** The words written down, once `done`. */
  text(): string | null;
  /** Why not, as the member reads it, once `error`. */
  error(): string | null;
  /** The cleanup did not run, and the words are as spoken: the hub's reason, once `done`. */
  cleanupWarning(): string | null;
  /** Whether it is still being written down. */
  active(): boolean;
  /** Whether `retry` sends it again: failed, with the recording still kept. */
  canRetry(): boolean;
  /** Called on every change of state. */
  listen(fn: () => void): () => void;
  /** Stopped: what it still waits for lands on nothing, the microphone and the recording let go. */
  cancel(): void;
  /** A failed one written down again, from the recording kept. */
  retry(): void;
}

/** A value and its change, read reactively where the host makes it so (`record.ts`: a signal). */
export type Cell = <T>(init: T) => { get: () => T; set: (v: T) => void };
const plainCell: Cell = <T>(init: T) => {
  let v = init;
  return { get: () => v, set: (x: T) => void (v = x) };
};

/** What a detached recording still has to do: its first attempt, a way to send it again, and to let it go. */
export interface Job {
  run(): Promise<Heard>;
  retry?: (() => Promise<Heard>) | null;
  /** Whether `retry` still has the whole recording to send, asked as an attempt fails. Left out: it has. */
  canRetry?: (() => boolean) | null;
  /** Its audio let go: nothing more of it kept (written down, cancelled, or a failure never to be retried). */
  release?: (() => void) | null;
  /** Called off while it still goes: the microphone, the capture, the hub's stream. */
  abort?: (() => void) | null;
}

let handles = 0;

/** A job as a `DictationHandle`, started at once. */
export function dictationHandle(job: Job, cell: Cell = plainCell, id = `dic_${++handles}`): DictationHandle {
  const state = cell<DictationState>("transcribing");
  const text = cell<string | null>(null);
  const error = cell<string | null>(null);
  const warning = cell<string | null>(null);
  const retryable = cell(false);
  const listeners = new Set<() => void>();
  let attempt = 0;
  let released = false;
  const tell = () => {
    for (const fn of [...listeners]) fn();
  };
  const release = () => {
    if (released) return;
    released = true;
    try {
      job.release?.();
    } catch {
      // Let go already.
    }
  };
  const fail = (why: string, again: boolean) => {
    if (!again) release();
    retryable.set(again);
    error.set(why);
    state.set("error");
    tell();
  };
  const kept = () => job.canRetry?.() !== false;
  const again = () => !!job.retry && kept();
  const settle = (r: Heard) => {
    if (r.needs_setup) return fail("Choose a transcription model first", false);
    if (!r.ok) return fail(whyNot(r.error, kept()), again());
    const words = r.text?.trim() ?? "";
    if (!words) return fail("Nothing heard", false);
    release();
    text.set(words);
    warning.set(r.cleanup_warning || null);
    state.set("done");
    tell();
  };
  const safely = (f: () => Promise<Heard>): Promise<Heard> => {
    try {
      return Promise.resolve(f());
    } catch (err) {
      return Promise.reject(err);
    }
  };
  const start = (p: Promise<Heard>) => {
    const n = ++attempt;
    const mine = () => n === attempt && state.get() === "transcribing";
    p.then(
      (r) => void (mine() && settle(r)),
      (err: unknown) => void (mine() && fail(whyNot(err, kept()), again())),
    );
  };
  const handle: DictationHandle = {
    id,
    state: state.get,
    text: text.get,
    error: error.get,
    cleanupWarning: warning.get,
    active: () => state.get() === "transcribing",
    canRetry: () => state.get() === "error" && retryable.get(),
    listen(fn) {
      listeners.add(fn);
      return () => void listeners.delete(fn);
    },
    cancel() {
      const s = state.get();
      if (s === "done" || s === "cancelled") return release();
      attempt++;
      try {
        job.abort?.();
      } catch {
        // Stopped already.
      }
      release();
      retryable.set(false);
      state.set("cancelled");
      tell();
    },
    retry() {
      if (!handle.canRetry() || !job.retry) return;
      const send = job.retry;
      retryable.set(false);
      error.set(null);
      state.set("transcribing");
      tell();
      start(safely(send));
    },
  };
  start(safely(() => job.run()));
  return handle;
}

export interface Session {
  phase(): Phase;
  owner(): string | null;
  toggle(who: string, ready: boolean, onText: (text: string) => void, onSetup: () => void, ctx?: DictationContext): Promise<void>;
  stop(): void;
  cancel(): void;
  /**
   * `who`'s recording, being written down now, taken from its mic: its words go to the handle (never to the mic), and
   * the session is idle at once. Null unless `who` is writing one down.
   */
  detach(who: string): DictationHandle | null;
  /** `who`'s recording, still recording: stopped, and taken from its mic as `detach` takes one. Null unless it records. */
  stopAndDetach(who: string): DictationHandle | null;
}

/** A recorder's recording as it records (`hear`): what it holds, its format, where it was spoken from, its microphone. */
interface Recording {
  chunks: unknown[];
  type: string;
  at: DictationContext | undefined;
  stream: StreamLike;
  /** Called once, when the recorder has ended and nothing more of it comes: the mic's, until a Send takes it. */
  ended: () => void;
  /** The recorder heard no more: `ended` is never called after. */
  unbind(): void;
}

export function createSession(deps: Deps, view: View): Session {
  let gen = 0;
  let phase: Phase = "idle";
  let owner: string | null = null;
  let recorder: RecorderLike | null = null;
  let stream: StreamLike | null = null;
  /** The capture of this attempt, until what it heard is written down. */
  let capture: Capture | null = null;
  /** Stops the capture and has it written down: set while it records. `notice`: why, where nobody stopped it. */
  let stopCapture: ((notice?: string) => void) | null = null;
  /** The last warm: where from, and when. */
  let warmed: { key: string; at: number } | null = null;
  /** How loud this attempt is as it records: set only while it records. */
  let meter: Meter | null = null;
  /** The recorder's recording, until the recorder has ended. */
  let rec: Recording | null = null;
  /** What this attempt is being written down by, while it is (`detach` takes it). */
  let working: { job: Job; p: Promise<Heard> } | null = null;
  const cell = deps.cell ?? plainCell;
  const after = deps.after ?? afterTimeout;
  /** The meter is let go: closed, and the view told there is none. */
  const dropMeter = () => {
    const m = meter;
    meter = null;
    if (!m) return;
    m.close();
    view.meter?.(null);
  };
  /** The meter of the recording now, told to the view. */
  const useMeter = (m: Meter | null | undefined) => {
    dropMeter();
    meter = m ?? null;
    if (meter) view.meter?.(meter);
  };

  /** Tells the hub a recording began, at most once a while for the same place; never throws, never waits. */
  const warm = (ctx: DictationContext | undefined) => {
    if (!deps.warm) return;
    const key = `${ctx?.project ?? ""}|${ctx?.thread ?? ""}`;
    const now = deps.now();
    if (warmed && warmed.key === key && now - warmed.at < WARM_DEBOUNCE_MS) return;
    warmed = { key, at: now };
    try {
      deps.warm(ctx);
    } catch {
      // A warm is only ever a head start: the recording goes on without it.
    }
  };

  const set = (p: Phase, who: string | null) => {
    phase = p;
    owner = who;
    view.phase(p);
    view.owner(who);
  };
  const close = (s: StreamLike | null) => s?.getTracks().forEach((t) => t.stop());
  /** Back to idle, if `my` is still the attempt. */
  const reset = (my: number) => {
    if (my !== gen) return;
    dropMeter();
    close(stream);
    stream = null;
    recorder = null;
    rec = null;
    capture = null;
    stopCapture = null;
    working = null;
    set("idle", null);
  };

  /**
   * A capture's recording as a job. The microphone is let go once the capture has what it still holds (`release`),
   * whichever attempt is the session's by then: a recording detached never holds it open.
   */
  const captureJob = (c: Capture, mine: StreamLike | null): Job => {
    const letGo = () => {
      close(mine);
      if (stream === mine) stream = null;
    };
    return {
      run: () => c.finish(letGo),
      retry: c.retry ? () => c.retry!() : null,
      canRetry: () => c.canRetry?.() !== false,
      release: () => c.release?.(),
      abort: () => (c.cancel(), letGo()),
    };
  };
  /** The recorder's recording, whole, as a job: sent again from what it holds. */
  const recorderJob = (chunks: unknown[], type: string, at: DictationContext | undefined): Job => {
    const off = new AbortController();
    const sendIt = () => deps.send(chunks, type, at, off.signal);
    return { run: sendIt, retry: sendIt, release: () => void (chunks.length = 0), abort: () => off.abort() };
  };

  /**
   * `r` heard until it ends, which is once: at its stop, or by an error. An error that ends it is mostly followed by its
   * last piece and its stop, so they are waited for; WebKit sends neither where the recorder failed to start or the page
   * went into the back/forward cache, and it ends `ERROR_STOP_MS` later with the pieces it has.
   */
  const hear = (r: RecorderLike, type: string, at: DictationContext | undefined, from: StreamLike, ended: () => void): Recording => {
    let giveUp: (() => void) | null = null;
    const heard: Recording = {
      chunks: [],
      type,
      at,
      stream: from,
      ended,
      unbind() {
        giveUp?.();
        giveUp = null;
        r.onstop = null;
        r.ondataavailable = null;
        r.onerror = null;
      },
    };
    const end = () => {
      heard.unbind();
      heard.ended();
    };
    r.ondataavailable = (e) => {
      if (e.data.size) heard.chunks.push(e.data);
    };
    r.onstop = end;
    r.onerror = () => {
      // Still recording: not an ending.
      if (r.state === "inactive") giveUp ??= after(ERROR_STOP_MS, end);
    };
    return heard;
  };

  /**
   * Has what was heard written down (`heard`, none when nothing was), and gives the words where the mic was. `notice`:
   * why it stopped by itself, said as it does and left standing beside its words.
   */
  async function finish(my: number, job: Job | null, who: string, give: (t: string) => void, onSetup: () => void, notice?: string) {
    if (my !== gen) return;
    if (!job) {
      view.said({ owner: who, why: "Nothing heard" });
      return reset(my);
    }
    set("working", who);
    if (notice) view.said({ owner: who, why: notice });
    let p: Promise<Heard>;
    try {
      p = job.run();
    } catch (err) {
      p = Promise.reject(err);
    }
    working = { job, p };
    try {
      const r = await p;
      if (my !== gen) return;
      if (r.needs_setup) {
        onSetup();
        view.said({ owner: who, why: "Choose a transcription model first" });
      } else if (!r.ok) view.said({ owner: who, why: whyNot(r.error, job.canRetry?.() !== false) });
      else if (r.text?.trim()) {
        give(r.text.trim());
        // Given, its words may have put away what was said: that some of it was never heard comes first.
        if (notice) view.said({ owner: who, why: notice });
        else if (r.cleanup_warning) view.said({ owner: who, why: "Kept as spoken" });
      } else view.said({ owner: who, why: "Nothing heard" });
    } catch (err) {
      if (my === gen) view.said({ owner: who, why: whyNot(err, job.canRetry?.() !== false) });
    } finally {
      // Written down (or not) here, at the mic: nothing of it is kept for a retry. Detached, it is the handle's.
      if (my === gen) job.release?.();
      reset(my);
    }
  }

  function stop() {
    if (stopCapture) return stopCapture();
    if (recorder && recorder.state !== "inactive") {
      dropMeter();
      recorder.stop();
    }
  }

  function cancel() {
    // Whatever this attempt still waits for lands on nothing.
    gen++;
    dropMeter();
    const c = capture;
    capture = null;
    stopCapture = null;
    // Stopped, its audio let go, and the hub told to forget it.
    c?.cancel();
    // The recorder's, still going up: no more of it does.
    if (!c) working?.job.abort?.();
    rec?.unbind();
    const r = recorder;
    recorder = null;
    if (r && r.state !== "inactive") r.stop();
    close(stream);
    stream = null;
    rec = null;
    working = null;
    if (phase !== "idle") set("idle", null);
  }

  /** The session idle at once, its attempt moved on: whatever was taken from it (`detach`) is the handle's alone. */
  const letGoOf = () => {
    gen++;
    dropMeter();
    capture = null;
    stopCapture = null;
    recorder = null;
    rec = null;
    working = null;
    // Never closed here: a capture still handing over its last samples lets the microphone go itself (`captureJob`).
    stream = null;
    set("idle", null);
  };

  function detach(who: string): DictationHandle | null {
    if (phase !== "working" || owner !== who || !working) return null;
    const w = working;
    letGoOf();
    return dictationHandle({ ...w.job, run: () => w.p }, cell);
  }

  function stopAndDetach(who: string): DictationHandle | null {
    if (phase !== "recording" || owner !== who) return null;
    let job: Job | null = null;
    if (capture && stopCapture) job = captureJob(capture, stream);
    else if (recorder && rec) {
      const r = recorder;
      const taken = rec;
      const { chunks, type, at, stream: s } = taken;
      const off = new AbortController();
      const sendIt = () => deps.send(chunks, r.mimeType || type, at, off.signal);
      job = {
        // The recorder's last piece comes as it stops: the job's to wait for, never the session's attempt's (moved on).
        run: () =>
          new Promise<Heard>((resolve, reject) => {
            taken.ended = () => {
              close(s);
              if (!chunks.length) return resolve({ ok: true, text: "" });
              sendIt().then(resolve, reject);
            };
            // Stopped already (Done just before) or ended by an error: its end is still to come, and waited for here. One
            // that came has let `rec` go (`toggle`), so there is always one left: its stop, or the wait after its error.
            if (r.state !== "inactive") r.stop();
          }),
        retry: sendIt,
        release: () => void (chunks.length = 0),
        abort: () => {
          off.abort();
          taken.unbind();
          if (r.state !== "inactive") r.stop();
          close(s);
        },
      };
    }
    if (!job) return null;
    letGoOf();
    return dictationHandle(job, cell);
  }

  async function toggle(who: string, ready: boolean, onText: (text: string) => void, onSetup: () => void, ctx?: DictationContext) {
    if (phase === "recording" && owner === who) return stop();
    if (phase !== "idle") return;
    view.said(null);
    if (!ready) return onSetup();
    if (!deps.can()) return view.said({ owner: who, why: "This browser cannot record" });
    const my = ++gen;
    // Where it is spoken from, as it stands now: this attempt's alone.
    const at: DictationContext | undefined = ctx ? { ...(ctx.project ? { project: ctx.project } : {}), ...(ctx.thread ? { thread: ctx.thread } : {}) } : undefined;
    set("starting", who);
    let got: StreamLike;
    try {
      got = await deps.getStream();
    } catch {
      if (my !== gen) return;
      reset(my);
      view.said({ owner: who, why: "No microphone access" });
      return;
    }
    // Cancelled while the browser asked for the microphone: closed at once.
    if (my !== gen) return close(got);
    stream = got;
    // The member is about to speak: the hub readies the cleanup meanwhile.
    warm(at);
    if (deps.capture) {
      let c: Capture | null = null;
      try {
        c = await deps.capture(got, at);
      } catch {
        c = null;
      }
      // Cancelled while it started: stopped at once (the stream is closed already).
      if (my !== gen) return c?.cancel();
      if (c) {
        const streamed = c;
        capture = streamed;
        stopCapture = (notice) => {
          if (my !== gen || stopCapture === null) return;
          stopCapture = null;
          dropMeter();
          // The microphone is let go once the capture has what it still holds (or at the latest when this ends).
          void finish(my, captureJob(streamed, stream), who, onText, onSetup, notice);
        };
        view.since(deps.now());
        useMeter(streamed.meter);
        set("recording", who);
        streamed.watch?.((end) => {
          // Stopped already, or taken by a Send: how it went is said there.
          if (my !== gen || stopCapture === null) return;
          if (end.why === "full") return stopCapture(stoppedAt(end.seconds));
          // Nothing of it can be written down any more: the microphone is never left open for it.
          streamed.cancel();
          reset(my);
          view.said({ owner: who, why: LOST });
        });
        return;
      }
    }
    const type = deps.type();
    let r: RecorderLike;
    try {
      r = deps.recorder(got, type);
    } catch {
      reset(my);
      view.said({ owner: who, why: "This browser cannot record" });
      return;
    }
    /** `r` recording from now; false where it is refused as it starts: it never records, and nothing more is heard of it. */
    const starts = (r: RecorderLike): boolean => {
      recorder = r;
      let notice: string | undefined;
      const mine = hear(r, type, at, got, () => {
        if (my !== gen) return;
        dropMeter();
        close(stream);
        stream = null;
        rec = null;
        void finish(my, mine.chunks.length ? recorderJob(mine.chunks, r.mimeType || type, at) : null, who, onText, onSetup, notice);
      });
      rec = mine;
      const began = deps.now();
      const keep = r.ondataavailable;
      r.ondataavailable = (e) => {
        keep?.(e);
        if (my !== gen || r.state === "inactive" || deps.now() - began < RECORD_MOST_MS) return;
        notice = stoppedAt(RECORD_MOST_MS / 1_000);
        dropMeter();
        r.stop();
      };
      try {
        r.start(250);
        return true;
      } catch {
        mine.unbind();
        return false;
      }
    };
    /**
     * One that asks for no more than the format, where more was refused only now. WebKit's `start` throws where it cannot
     * make an encoder (MediaRecorder.cpp); a rate alone it passes over for its own (AudioSampleBufferConverter.mm).
     */
    const startsPlain = (): boolean => {
      try {
        const plain = deps.plainRecorder?.(got, type);
        return !!plain && starts(plain);
      } catch {
        return false;
      }
    };
    if (!starts(r) && !startsPlain()) {
      // The browser takes this format, and no rate was asked for in the end: what is left to refuse is most likely the
      // microphone, gone since it was granted.
      reset(my);
      view.said({ owner: who, why: "No microphone access" });
      return;
    }
    view.since(deps.now());
    let m: Meter | null = null;
    try {
      m = deps.meter?.(got) ?? null;
    } catch {
      m = null;
    }
    useMeter(m);
    set("recording", who);
  }

  return { phase: () => phase, owner: () => owner, toggle, stop, cancel, detach, stopAndDetach };
}
