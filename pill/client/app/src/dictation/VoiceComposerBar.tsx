// The composer while its member speaks: the row of words gives way to one bar (the field stays, hidden, with whatever
// was typed, its caret, its chips and its uploads). Cancel at its start; the waveform across the middle, drawn from how
// loud the member speaks (`meter.ts`), the newest level coming in from the right and the older ones scrolling left;
// the time spoken beside it; and at its end the one primary button, Done, which stops and writes it down. While the
// words are written down the wave rests, dimmed, with "Transcribing…", and Cancel still drops them.
//
// Frames are drawn only while it records: starting, transcribing and idle draw once and keep no timer and no frame.
// With reduced motion the bars stand still and only their height follows the voice.

import { Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { SAMPLE_MS, Wave, barsFor, drawWave, filledWave, stillBars } from "./meter";
import { cancel, liveLevel, since, standingIn, stop } from "./record";
import { escapeIsBars } from "./escape";
import type { Phase } from "./record";
import { HOLD_REVEAL_MS, IDLE, cueOf, hold, move, press, pullOf, release, shows } from "./swipeSend";
import type { Swipe, SwipeState } from "./swipeSend";
import { hapticDetent, hapticNotify, hapticTick } from "../platform/haptics";
import { lessMotion, onMotion } from "../appearance/motion";

/** How often the time beside the wave changes, in milliseconds. */
const CLOCK_MS = 250;
/** With reduced motion: how often the still bars take the level. */
const STILL_MS = 140;

export const clock = (ms: number): string => {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

/** A bar on the page now, and how its recording is dropped. One recording at a time: at most one is live. */
type Live = { el: HTMLElement; drop: () => void };
const bars = new Set<Live>();
/** The live bar, if a recording (or its writing down) is on the page. */
const liveBar = (): Live | null => {
  let at: Live | null = null;
  for (const b of bars) if (b.el.isConnected) at = b;
  return at;
};

/**
 * The keys while a bar is live, heard on the window before anything of the page's: this listener is added as this
 * module loads, so it is first of every host's (a sheet's, full screen's, a comment box's, a
 * pinned frame's), whatever phase they listen in.
 * - Escape is the recording's first (`escapeIsBars`, escape.ts): dropped, the field keeping its words and its host staying open.
 *   The next Escape, the bar gone, is the host's.
 * - A plain key typed with the focus in the bar (A, J, K) is the bar's: no single-key shortcut of the page (approve,
 *   the next ask) goes from under a recording.
 */
function heard(e: KeyboardEvent): void {
  if (e.isComposing) return;
  const live = liveBar();
  if (!live) return;
  const at = e.target instanceof Element ? e.target : null;
  if (e.key === "Escape") {
    if (!escapeIsBars(live.el, at)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    live.drop();
    return;
  }
  if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey && at && live.el.contains(at)) e.stopImmediatePropagation();
}
if (typeof window !== "undefined") window.addEventListener("keydown", heard, true);

/** A swipe put up by hand (the tests and the screenshots): the Send pill shown, or armed, over a recording's tick. */
const [stagedSwipe, setStagedSwipe] = createSignal<"revealed" | "armed" | null>(null, { ownedWrite: true });
export const stageSwipe = (s: "revealed" | "armed" | null): void => void setStagedSwipe(s);

/** A click right after a gesture's release is the gesture's (already acted on), never a second Done. */
const CLICK_AFTER_GESTURE_MS = 600;

/**
 * The composer's bar while its own recording goes (`phase` not idle).
 * - `onSend`: while the words are written down, the tick becomes Send (`sendLabel`: Send, Queue, Start): the message
 *   goes once they are, and the member carries on meanwhile. Left out (a comment, an answer in words): the tick rests.
 * - `onInstantSend`: while it records, hold the tick and swipe up to the Send pill (or Cmd/Ctrl+Enter): stopped and sent
 *   once written down (`swipeSend.ts`).
 * - `sendDisabled`: Send waits (the hub updating, a queued message being edited).
 */
export function VoiceComposerBar(props: {
  phase: Phase;
  onDone?: () => void;
  onCancel?: () => void;
  onLeave?: () => void;
  onSend?: () => void;
  /** Answers false when the host held it back (a guard refused): nothing is felt as sent then. */
  onInstantSend?: () => boolean | void;
  sendLabel?: string;
  sendDisabled?: boolean;
}): JSX.Element {
  let canvas: HTMLCanvasElement | undefined;
  let bar: HTMLDivElement | undefined;
  const wave = new Wave();
  const [now, setNow] = createSignal(Date.now());
  // What the live region says: empty as it is drawn, then the phase's word, so a screen reader hears each change.
  const [said, setSaid] = createSignal("", { ownedWrite: true });
  // The canvas's size in CSS pixels: a plain value, read at once by the frame drawn right after it changes (a signal's
  // new value would only be read once the update has run).
  let size = { w: 0, h: 0 };
  /**
   * Reads the canvas's box into `size` (room for as many levels as bars, the inks read again where it changed); false
   * while it has none (not laid out yet, or folded away), the last size kept then. Its layout box, never
   * `getBoundingClientRect`: a host scaling in as it mounts would lock the scaled width (no observer fires on a transform).
   */
  const measure = (): boolean => {
    if (!canvas) return false;
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    if (!w || !h) return false;
    if (w !== size.w || h !== size.h) {
      size = { w, h };
      freshInks();
      wave.room(barsFor(w) + 2);
    }
    return true;
  };
  // Asked once and followed, read at every frame.
  let less = lessMotion();
  onCleanup(onMotion((now) => (less = now)));
  const reduced = () => less;
  const recording = createMemo(() => props.phase === "recording");

  /**
   * The colours the wave is drawn in: the canvas's own text colour, and the quiet tick's (`--vcb-quiet`, a registered
   * colour, so it reads back resolved). Where the browser keeps it unresolved, the ink at half strength.
   */
  const readInks = () => {
    if (!canvas) return { ink: "#888", quiet: "rgb(136 136 136 / 0.5)" };
    const cs = getComputedStyle(canvas);
    const q = cs.getPropertyValue("--vcb-quiet").trim();
    const quiet = q && !q.includes("var(") ? q : cs.color.replace(/^rgb\((\d+), (\d+), (\d+)\)$/, "rgb($1 $2 $3 / 0.45)");
    return { ink: cs.color, quiet };
  };
  /** The inks as last read: read again at a phase's change, a resize, and once a second while it records (a theme
   *  switched mid-recording), never at every sample. */
  let inkCache: { ink: string; quiet: string } | null = null;
  let inkAt = 0;
  const inks = () => {
    const t = Date.now();
    if (!inkCache || t - inkAt > 1_000) ((inkCache = readInks()), (inkAt = t));
    return inkCache;
  };
  const freshInks = () => (inkCache = null);

  /** One frame: the levels as they stand, at the canvas's size and pixel ratio. */
  const paint = (levels: readonly number[]) => {
    const g = canvas?.getContext("2d");
    // Never drawn at the canvas's default 300x150: a frame before the size is first observed measures the box itself.
    if (!size.w || !size.h) measure();
    const { w, h } = size;
    if (!canvas || !g || !w || !h) return;
    const dpr = Math.max(1, Math.min(3, globalThis.devicePixelRatio || 1));
    const pw = Math.round(w * dpr);
    const ph = Math.round(h * dpr);
    if (canvas.width !== pw || canvas.height !== ph) {
      canvas.width = pw;
      canvas.height = ph;
    }
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    const { ink, quiet } = inks();
    drawWave(g, w, h, levels, ink, quiet);
  };

  const still = () => {
    // Before the bars are counted: the first still frame may be the first to need the size.
    measure();
    paint(stillBars(liveLevel(Date.now()), barsFor(size.w)));
  };
  /** What is drawn when no frame runs: flat while it starts, the wave as it was while it is written down. */
  const rest = () => {
    if (reduced() && props.phase === "working") return still();
    paint(props.phase === "starting" ? [] : wave.all());
  };

  // The canvas follows its box: room for as many levels as bars, drawn again at the new size. Watched from the moment
  // the canvas is made (its `ref`), never from a settle that may come late: an unsized canvas stays at 300x150.
  const seen = typeof ResizeObserver === "function" ? new ResizeObserver(() => measure() && !untrack(recording) && rest()) : null;
  onCleanup(() => seen?.disconnect());
  onSettled(() => {
    // Its keys are heard on the window first (`heard`), Escape from wherever the focus went.
    const me: Live | null = bar ? { el: bar, drop: () => drop() } : null;
    if (me) bars.add(me);
    // Focus moves onto the bar itself, so Enter is Done (never Cancel), Escape cancels, Tab reaches its buttons, and a
    // phone's keyboard goes down with the hidden field.
    queueMicrotask(() => bar?.focus({ preventScroll: true }));
    return () => me && bars.delete(me);
  });

  // While it records, and only then: a frame each time the screen draws, a level taken every `SAMPLE_MS`.
  createEffect(recording, (on) => {
    if (!on) {
      queueMicrotask(rest);
      return;
    }
    // A stand-in voice (the tests, the screenshots) fills the wave at once, so its first frame is a full one.
    if (standingIn() && !wave.all().length) {
      if (!size.w) measure();
      for (const v of filledWave(barsFor(size.w) + 2, (t) => liveLevel(t))) wave.push(v);
      // Its first frame at once, not a frame later: a page whose frames are held back (a hidden tab) still shows it.
      queueMicrotask(() => paint(wave.all()));
    }
    let raf = 0;
    let lastSample = 0;
    let lastClock = 0;
    const frame = (t: number) => {
      raf = requestAnimationFrame(frame);
      const wall = Date.now();
      if (wall - lastClock >= CLOCK_MS) ((lastClock = wall), setNow(wall));
      if (reduced()) {
        if (t - lastSample < STILL_MS) return;
        lastSample = t;
        return still();
      }
      if (t - lastSample < SAMPLE_MS) return;
      // A frame that came late takes the samples it missed, so the wave scrolls at one speed.
      const due = lastSample ? Math.min(4, Math.floor((t - lastSample) / SAMPLE_MS)) : 1;
      lastSample = t;
      const level = liveLevel(wall);
      for (let i = 0; i < due; i++) wave.push(level);
      paint(wave.all());
    };
    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  });
  // Starting or transcribing: one frame at the phase's change, none after.
  createEffect(
    () => props.phase,
    (p) => {
      freshInks();
      if (p !== "recording") queueMicrotask(rest);
      // Done pressed is Done disabled, and a disabled button lets the focus fall to the page: the bar keeps it, so an
      // Escape while the words are written down is still the bar's.
      if (p === "working")
        queueMicrotask(() => {
          const at = document.activeElement;
          if (bar && (!at || at === document.body || (at instanceof HTMLButtonElement && at.disabled && bar.contains(at)))) bar.focus({ preventScroll: true });
        });
      // The live region is there from the start and its words change, so a screen reader says each one.
      queueMicrotask(() => setSaid(p === "starting" ? "Listening…" : p === "working" ? "Transcribing…" : ""));
    },
  );

  // Gone, with the focus in it (or already let go with it): whoever drew it takes the focus back once it is off the
  // page. `onLeave` takes it only where nothing has it, so a focus the member moved elsewhere stays there.
  onCleanup(() => {
    const at = document.activeElement;
    if (!at || at === document.body || bar?.contains(at)) queueMicrotask(() => props.onLeave?.());
  });
  const done = () => (props.onDone ? props.onDone() : stop());
  const drop = () => (props.onCancel ? props.onCancel() : cancel());
  const label = () => props.sendLabel || "Send";
  /** Send while the words are written down: offered only where the host sends. */
  const sends = () => props.phase === "working" && !!props.onSend;
  const sendNow = () => {
    if (!props.onSend || props.sendDisabled) return;
    props.onSend();
  };
  /** Stopped and sent once written down: offered only where the host sends. */
  const instant = () => {
    if (!props.onInstantSend || props.sendDisabled || props.phase !== "recording") return;
    if (props.onInstantSend() !== false) hapticNotify("success");
  };

  // ---- hold the tick, swipe up (`swipeSend.ts`)
  const [swipe, setSwipe] = createSignal<Swipe>(IDLE, { ownedWrite: true });
  // The gesture as it stands, read at once by the next pointer event (a signal's new value is read only once its update
  // has run); the signal is what is drawn.
  let at: Swipe = IDLE;
  let holdTimer = 0;
  let pointer: number | null = null;
  let gestureAt = 0;
  const swipes = () => props.phase === "recording" && !!props.onInstantSend && !props.sendDisabled;
  /** The state shown: the finger's, else one staged by hand. */
  const swipeState = (): SwipeState => {
    const st = swipe().state;
    if (st !== "idle") return st;
    return swipes() ? (stagedSwipe() ?? "idle") : "idle";
  };
  const pull = () => (swipe().state === "idle" ? (stagedSwipe() === "armed" ? 1 : stagedSwipe() === "revealed" ? 0.4 : 0) : pullOf(swipe()));
  /** A new state, felt as it changes. */
  const to = (next: Swipe) => {
    const cue = cueOf(at.state, next.state);
    at = next;
    setSwipe(next);
    if (cue === "tick") hapticTick();
    else if (cue === "detent") hapticDetent();
  };
  const endGesture = () => {
    clearTimeout(holdTimer);
    pointer = null;
    at = IDLE;
    setSwipe(IDLE);
  };
  onCleanup(() => clearTimeout(holdTimer));
  // The recording ended some other way (Cancel, Escape, nothing heard): the gesture goes with it.
  createEffect(
    () => props.phase,
    (p) => {
      if (p !== "recording" && at.state !== "idle") endGesture();
    },
  );
  const onDown = (e: PointerEvent) => {
    if (!swipes() || pointer !== null || (e.pointerType === "mouse" && e.button !== 0)) return;
    pointer = e.pointerId;
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      // A pointer the browser no longer has: the moves still come while it is over the tick.
    }
    to(press(e.clientX, e.clientY, e.timeStamp));
    const started = e.timeStamp;
    holdTimer = window.setTimeout(() => {
      if (pointer !== null) to(hold(at, started + HOLD_REVEAL_MS));
    }, HOLD_REVEAL_MS);
  };
  const onMove = (e: PointerEvent) => {
    if (e.pointerId !== pointer) return;
    to(move(at, e.clientX, e.clientY));
  };
  const onUp = (e: PointerEvent) => {
    if (e.pointerId !== pointer) return;
    const s = move(at, e.clientX, e.clientY);
    endGesture();
    gestureAt = Date.now();
    const what = release(s);
    if (what === "send") instant();
    else if (what === "done") done();
  };
  const onLost = (e: PointerEvent) => {
    if (e.pointerId !== pointer) return;
    endGesture();
    gestureAt = Date.now();
  };

  return (
    <div
      ref={(el: HTMLDivElement) => (bar = el)}
      class="vcb"
      tabindex="-1"
      data-voice-phase={props.phase}
      role="group"
      aria-label="Dictation"
      onKeyDown={(e: KeyboardEvent) => {
        // Escape inside the bar cancels, and goes no further (`heard` takes it first; this is the same where it did not).
        if (e.key === "Escape" && !e.isComposing) {
          e.preventDefault();
          e.stopPropagation();
          drop();
          return;
        }
        if (e.key !== "Enter" || e.isComposing || (e.target as Element | null)?.closest?.(".vcb-cancel")) return;
        // Enter held down: its repeats are nothing (Done, then a repeat sending the words still being written down).
        if (e.repeat) {
          e.preventDefault();
          return;
        }
        // Cmd/Ctrl+Enter while it records: stopped and sent once written down, where the host sends.
        if (props.phase === "recording" && (e.metaKey || e.ctrlKey) && props.onInstantSend) {
          e.preventDefault();
          instant();
          return;
        }
        if (props.phase === "recording") {
          e.preventDefault();
          done();
          return;
        }
        // Being written down: Enter is Send, where the host sends.
        if (sends()) {
          e.preventDefault();
          sendNow();
        }
      }}
    >
      <button type="button" class="ib vcb-cancel" aria-label="Cancel recording" title="Cancel" onClick={drop}>
        <Ic i="i-x" class="ic s" />
      </button>
      <span class="vcb-mid">
        <canvas ref={(el: HTMLCanvasElement) => ((canvas = el), seen?.observe(el))} class="vcb-wave" aria-hidden="true" />
        <span class="vcb-st" role="status" aria-live="polite">
          {said()}
        </span>
      </span>
      <Show when={props.phase === "recording"}>
        <span class="vcb-time num" role="timer" aria-live="off">
          {clock(now() - since())}
        </span>
      </Show>
      <Show
        when={sends()}
        fallback={
          <button
            type="button"
            class={{ ib: true, tn: true, "vcb-done": true, "vcb-swipe": swipes() }}
            aria-label="Stop and transcribe"
            aria-keyshortcuts={swipes() ? "Enter Control+Enter Meta+Enter" : undefined}
            title="Done"
            disabled={props.phase !== "recording"}
            data-swipe={swipeState() === "idle" ? undefined : swipeState()}
            onPointerDown={onDown}
            onPointerMove={onMove}
            onPointerUp={onUp}
            onPointerCancel={onLost}
            onLostPointerCapture={onLost}
            onContextMenu={(e: MouseEvent) => swipes() && e.preventDefault()}
            onClick={() => {
              // The gesture's own release acted already (Done, sent, or let go): its click is nothing more.
              if (swipes() && Date.now() - gestureAt < CLICK_AFTER_GESTURE_MS) return;
              done();
            }}
          >
            <Ic i="i-check" />
          </button>
        }
      >
        <button
          type="button"
          class="ib tn vcb-done vcb-send"
          aria-label={`${label()} once transcribed`}
          title={label()}
          disabled={!!props.sendDisabled}
          onClick={sendNow}
        >
          <Ic i="i-up" />
        </button>
      </Show>
      {/* The Send pill risen over the tick while it is held: drawn for the finger alone (the keyboard's way is
          Cmd/Ctrl+Enter), never in the tab order. */}
      <Show when={shows(swipeState())}>
        <span class="vcb-up" data-armed={swipeState() === "armed" ? "" : undefined} style={{ "--vcb-pull": pull().toFixed(3) }} aria-hidden="true">
          <span class="vcb-up-l">{label()}</span>
          <Ic i="i-up" />
        </span>
      </Show>
    </div>
  );
}
