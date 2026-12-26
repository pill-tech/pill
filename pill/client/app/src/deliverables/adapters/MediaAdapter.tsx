// Audio and video (`kind: "audio"` and `"video"`), streamed from the authenticated address by the browser's own
// `<audio>`/`<video>` (which reads it by HTTP Range, a part at a time). Both share one core (`useMedia`): the player's
// time and length, the anchor a note goes on (a `time` selector in whole microseconds, at most 2^53 - 1), choosing a
// note seeks to its `start_us`, and a ticket that ran out is minted again (`remint.ts`). There are no In, Out or Note
// buttons (`#19158`): with the surface's Notes open (`notesOpen`) the playhead itself is the anchor (`at 0:12`), a drag
// on the timeline marks a range, and `i` / `o` still mark In and Out. Letting go of the anchor (the `×` on its chip)
// drops a range back to the moment, and the moment to the whole file until the playhead moves again.
//
// Audio draws its waveform from the decoded samples (Web Audio, decoded at 8 kHz) where the file is small enough to
// download whole and its length, read from the player first, keeps the decoded PCM within `PCM_MOST`; longer recordings
// show the timeline alone, and plain bars stand in where the browser can't decode. It has its own scrubbable timeline
// with the notes' markers, a rate from 0.5x to 2x, keyboard play, pause and seek.
//
// Video plays in Video.js 10 (`@videojs/html`: `<video-player>` and its `<video-skin>`) wherever it is interactive (the
// Side Panel, Expanded, Compare, a phone): the player owns every playback control (play, the scrub bar, volume, speed,
// picture-in-picture, full screen, its keys and gestures). Under it a quiet review row holds the notes' chips. A drag
// on the player's own scrub bar while Notes is open marks a range too. The stage is a definite box (a floor of 200px), so no host (WebKit's auto heights included) collapses
// the picture while its sound plays. A video whose picture the browser can't decode (its sound plays, no frame) says so.
// In a card's crop (inline) either kind is a glimpse: no timeline, no tools, a small play mark with the length once the
// browser knows it; a video's bare frame edge to edge, a recording's waveform, or plain bars where it has none.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapter, DeliverableAdapterProps } from "./types";
import { capabilitiesFor, handles } from "./routing";
import { WAVEFORM_DECODE_MOST, WAVEFORM_RATE, waveformFits } from "./safety";
import { emitIfValid, formatUs, secondsToUs, timeSelector, usToSeconds } from "./selectors";
import { RATES, fallbackPeaks, peaksOf, seekAt } from "./docs";
import { anchorMoment, rangeFromDrag } from "./mediaAnchor";
import { Glyph, Notice, Tool, ToolGroup, isControl, notesOfKind, useBytes, useViewerSaveState } from "./shared";
import { useDeliverableHost } from "../hostContext";
import { createNativeVideo } from "../../media/nativeVideo";
import { typingIn } from "../../shell/typing";
import { TICKET_IDLE_MS, isTicketAddress, mediaErrorRemints, remintGuard, remintRearms, viewKey } from "./remint";

const BARS = 160;
/** A seek this close to where the playhead was let go of is the same place (a seek landing late), not a move. */
const SAME_PLACE_S = 0.05;
const SEEK_STEP_S = 5;
/** The player's own seek step (Video.js's arrows, `j` and `l`), kept by the view's keys when the view itself has focus. */
const PLAYER_SEEK_S = 10;
/** Assumed until the video says its own frame rate (by `requestVideoFrameCallback`). */
const FPS_GUESS = 30;

/**
 * A length as a clock reads it: `0:54`, `12:07`, `1:02:09`. Whole seconds floored, as Video.js's own clock reads them,
 * so a note at 12.6s says `0:12` beside the player's `0:12`, never `0:13` (#20062 M7).
 */
function clockOf(seconds: number): string {
  const t = Math.max(0, Math.floor(seconds));
  const h = Math.floor(t / 3600);
  const m = Math.floor(t / 60) % 60;
  const s = String(t % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

type VideoFrameMeta = { mediaTime: number; presentedFrames: number };
type FrameCallbackVideo = HTMLVideoElement & {
  requestVideoFrameCallback?: (cb: (now: number, meta: VideoFrameMeta) => void) => number;
  cancelVideoFrameCallback?: (id: number) => void;
};

type Wave = { s: "none" } | { s: "plain"; peaks: number[] } | { s: "real"; peaks: number[] };

/** `HTMLMediaElement.NETWORK_IDLE`: the element chose not to read (yet), as a phone in Low Power Mode does with `preload`. */
const NETWORK_IDLE = 1;

/**
 * A waveform's peaks. Nothing is read until the player knows the recording's length: then, only when the decoded PCM
 * at `WAVEFORM_RATE` would fit `PCM_MOST` (`waveformFits`) and the file is at most `WAVEFORM_DECODE_MOST`
 * (`revision.byte_size`, and the read itself stops there), it is downloaded and decoded at that low rate. Too long:
 * none (the timeline alone). Not decodable here: plain bars.
 */
function useWaveform(props: DeliverableAdapterProps, on: () => boolean, duration: () => number): () => Wave {
  // A memo: a revision read again (a new object, the same size) never decodes the recording again.
  const fits = createMemo(() => on() && waveformFits(duration()) && (props.revision?.byte_size ?? 0) <= WAVEFORM_DECODE_MOST);
  const bytes = useBytes(() => (fits() ? props.fileUrl : ""), WAVEFORM_DECODE_MOST);
  const [wave, setWave] = createSignal<Wave>({ s: "none" }, { ownedWrite: true });
  createEffect(
    () => [fits(), bytes()] as const,
    ([ok, b]) => {
      let live = true;
      if (!ok) return void setWave({ s: "none" });
      const Ctx = (globalThis as { OfflineAudioContext?: typeof OfflineAudioContext }).OfflineAudioContext;
      if (b.s === "wait") return void setWave({ s: "none" });
      if (b.s !== "ok" || !Ctx) return void setWave({ s: b.s === "big" ? "none" : "plain", peaks: fallbackPeaks(BARS) } as Wave);
      // An offline context only decodes: no device is opened, nothing plays. At 8 kHz its PCM is a fraction of 44.1 kHz.
      const ctx = new Ctx(1, 1, WAVEFORM_RATE);
      ctx
        .decodeAudioData(b.bytes.slice().buffer)
        .then((buf) => live && setWave(buf.numberOfChannels > 0 ? { s: "real", peaks: peaksOf(buf.getChannelData(0), BARS) } : { s: "plain", peaks: fallbackPeaks(BARS) }))
        .catch(() => live && setWave({ s: "plain", peaks: fallbackPeaks(BARS) }));
      return () => void (live = false);
    },
  );
  return wave;
}


/** The core both players share: the element, its time and length, the marks, the re-mint, seeking and the note chosen. */
function useMedia(props: DeliverableAdapterProps, video: boolean) {
  const [el, setEl] = createSignal<HTMLMediaElement | null>(null, { ownedWrite: true });
  const [time, setTime] = createSignal(0, { ownedWrite: true });
  const [duration, setDuration] = createSignal(0, { ownedWrite: true });
  const [playing, setPlaying] = createSignal(false, { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  /**
   * Whether the player knows enough to draw (its metadata, a frame, or it plays): until then, the loading surface. Any
   * sign of playing clears it too (`play`, `playing`, `timeupdate`), so a playing video is never under it.
   */
  const [ready, setReady] = createSignal(false, { ownedWrite: true });
  /** A video with data but no picture (`videoWidth` and `videoHeight` 0): its sound plays, its frames can't be decoded here. */
  const [audioOnly, setAudioOnly] = createSignal(false, { ownedWrite: true });
  const [markIn, setMarkIn] = createSignal<number | null>(null, { ownedWrite: true });
  const [markOut, setMarkOut] = createSignal<number | null>(null, { ownedWrite: true });
  const [fps, setFps] = createSignal<number | null>(null, { ownedWrite: true });
  /** The playhead is the anchor while Notes annotates, until the member lets go of it (then until it moves again). */
  const [follow, setFollow] = createSignal(true, { ownedWrite: true });
  const notes = createMemo(() => notesOfKind(props.notes, "time"));
  /** Notes is open and the file can take notes: the playhead (or the range marked) is the anchor. */
  const annotating = () => !!props.notesOpen && !props.readOnly && props.placement !== "inline";
  const host = useDeliverableHost();
  /**
   * A fresh address when the one given ran out (a paused video resumed after its ticket's two idle minutes, playback
   * past fifteen): asked of the host only for a network error, once per view (the file and revision shown), and the
   * place and play state carried over (`#13256` P2-4). Any other error, or one on the fresh address before it played,
   * is the notice (`#14990` P1-N1): a file the browser can't play is never minted again and again. A fresh address that
   * proves itself (`remintRearms`: it played on past the point it resumed at, or it loaded and outlived the ticket's
   * idle two minutes) arms the guard again, so a second ticket that runs out later (a pause past two minutes, a session
   * past thirty) is minted again too; loading alone never does (`#18969` R2-P2-1). A view is minted at most
   * `REMINT_MOST` times in a row for addresses that failed within the ticket's idle two minutes of being minted; one
   * that lived longer ran out as tickets do and starts the count again (`#19143` P2-1).
   */
  const [fresh, setFresh] = createSignal<string | null>(null, { ownedWrite: true });
  const guard = remintGuard();
  /** The fresh address on trial: where it resumed, when it was minted, and whether it loaded. Null once it proved itself. */
  let trial: { at: number; mintedAt: number; loaded: boolean } | null = null;
  /** When the address played now was given to this view: a failure sooner than a ticket's idle life is a fast one. */
  let srcSince = Date.now();
  /** Arms the guard again once the fresh address on trial has proven itself, at `time` (the player's position). */
  const prove = (time: number) => {
    if (!trial || untrack(fresh) === null) return;
    if (!remintRearms({ at: trial.at, time, loaded: trial.loaded, ageMs: Date.now() - trial.mintedAt })) return;
    trial = null;
    guard.reset(untrack(view));
  };
  /** The view shown, as words: a memo, so a record read again with the same ids is the same view. */
  const view = createMemo(() => viewKey(props.deliverable, props.revision));
  /** The address played, as words: a memo, so a record read again never builds a new player (`#15123` P1-N2). */
  const src = createMemo(() => fresh() ?? props.fileUrl);
  // A new address is a new player: it waits for its own metadata, and its own picture.
  createEffect(
    src,
    () => {
      setReady(false);
      setAudioOnly(false);
    },
    { defer: true },
  );
  // A player that already knows enough when it is attached (the browser had the file) never shows the loading surface.
  // Its play state too: a new player that did not start (autoplay refused after a re-mint) reads Play, never Pause (M-1).
  createEffect(el, (m) => {
    if (m && m.readyState >= 1) setReady(true);
    setPlaying(!!m && !m.paused);
  });
  const onMediaError = (e: Event) => {
    const m = e.currentTarget as HTMLMediaElement;
    if (mediaErrorRemints(m.error?.code)) prove(m.currentTime);
    const fast = Date.now() - srcSince < TICKET_IDLE_MS;
    if (!mediaErrorRemints(m.error?.code) || !host?.remintFileUrl || !isTicketAddress(src()) || !guard.take(untrack(view), fast)) return void setFailed(true);
    // A silent re-mint: the player's own listeners (Video.js's error dialog) never hear an error that is mended here.
    e.stopImmediatePropagation();
    // The address that failed is off trial at once: nothing it raises while the new one is minted arms the guard (M-2).
    trial = null;
    const at = m.currentTime;
    const wasPlaying = !m.paused;
    // What the member set on the player (its speed, its sound) goes with it: the fresh element starts at the defaults,
    // and Video.js reads its state from the element it plays.
    const kept = { rate: m.playbackRate, muted: m.muted, volume: m.volume };
    void host.remintFileUrl().then(
      (url) => {
        if (!url) return void setFailed(true);
        trial = { at, mintedAt: Date.now(), loaded: false };
        srcSince = trial.mintedAt;
        setFresh(url);
        queueMicrotask(() => {
          const now = el();
          if (!now) return;
          now.currentTime = at;
          now.playbackRate = kept.rate;
          now.muted = kept.muted;
          now.volume = kept.volume;
          if (wasPlaying) void now.play().catch(() => undefined);
        });
      },
      () => setFailed(true),
    );
  };

  // Another file or revision starts over. The address the re-mint gave (which the host passes on as `fileUrl` too)
  // keeps the marks, the frame rate and the guard: it is the same view.
  createEffect(
    view,
    () => {
      setFresh(null);
      trial = null;
      srcSince = Date.now();
      setFailed(false);
      setMarkIn(null);
      setMarkOut(null);
      setFps(null);
    },
    { defer: true },
  );
  // A newer address from the host than the re-minted one is the one played. Keyed on the address as words: a record
  // read again with the same address wakes nothing (`#38144`).
  const hostFileUrl = createMemo(() => props.fileUrl);
  createEffect(
    hostFileUrl,
    (url) => {
      const f = untrack(fresh);
      if (f !== null && f !== url) {
        setFresh(null);
        srcSince = Date.now();
      }
    },
    { defer: true },
  );

  // The video's own frame rate, from the gap between frames it presents.
  createEffect(el, (m) => {
    const v = m as FrameCallbackVideo | null;
    if (!video || !v?.requestVideoFrameCallback) return;
    let last: VideoFrameMeta | null = null;
    let id = 0;
    let stop = false;
    const tick = (_now: number, meta: VideoFrameMeta) => {
      if (stop) return;
      if (last && meta.presentedFrames > last.presentedFrames && meta.mediaTime > last.mediaTime) {
        const r = (meta.presentedFrames - last.presentedFrames) / (meta.mediaTime - last.mediaTime);
        if (r > 1 && r < 480) setFps(Math.round(r * 1000) / 1000);
      }
      last = meta;
      id = v.requestVideoFrameCallback!(tick);
    };
    id = v.requestVideoFrameCallback(tick);
    return () => {
      stop = true;
      v.cancelVideoFrameCallback?.(id);
    };
  });

  const seek = (s: number) => {
    const m = el();
    if (!m) return;
    const d = Number.isFinite(m.duration) ? m.duration : duration();
    m.currentTime = Math.max(0, Math.min(d || s, s));
    setTime(m.currentTime);
  };
  const toggle = () => {
    const m = el();
    if (!m) return;
    if (m.paused) void m.play().catch(() => undefined);
    else m.pause();
  };
  const frameStep = (dir: 1 | -1) => {
    const m = el();
    if (!m) return;
    m.pause();
    seek(m.currentTime + dir / (fps() ?? FPS_GUESS));
  };

  // Choosing a note seeks to where it starts.
  createEffect(
    () => props.selectedNoteId,
    (id) => {
      if (!id) return;
      const n = notes().find((x) => x.note.id === id);
      if (n) seek(usToSeconds(n.sel.start_us));
    },
  );

  /**
   * Where the player is now. A video reads its element: Video.js's own controls and keys seek it, and a mark made right
   * after (before the next `timeupdate`) is at the new place. A recording keeps its last time update, as before.
   */
  const here = () => {
    const m = untrack(el);
    return video && m ? m.currentTime : untrack(time);
  };
  const clearMarks = () => {
    setMarkIn(null);
    setMarkOut(null);
  };
  /** Marks a range by hand (a drag on the timeline): the anchor follows it. */
  const markRange = (a: number, b: number) => {
    setMarkIn(Math.min(a, b));
    setMarkOut(Math.max(a, b));
    setFollow(true);
  };

  // The anchor while Notes annotates (`#19158`): the range marked, else the playhead, to the whole second while it plays
  // (so the chip reads `0:12` without a write every frame) and exact once it stops. As words, so only a change emits.
  const anchorKey = createMemo((): string => {
    if (!annotating()) return "";
    const a = markIn();
    const b = markOut();
    if (a !== null && b !== null) return `${Math.min(a, b)}|${Math.max(a, b)}`;
    if (a === null && !follow()) return "";
    return `${a ?? anchorMoment(time(), playing())}|`;
  });
  createEffect(anchorKey, (k) => {
    if (!k) return;
    const [s0, e0] = k.split("|");
    const start = Number(s0);
    const end = e0 ? Number(e0) : null;
    const rate = untrack(fps);
    const extra = video && rate !== null ? { frame_index: Math.floor(start * rate + 1e-6) } : {};
    emitIfValid(timeSelector(start, end, extra), props.onSelectAnchor);
  });
  // The surface let go of the anchor (the `×` on its chip, or a note just added on it): a range drops back to the
  // moment; the moment to the whole file, until the playhead moves (a seek elsewhere, Play) or a range is marked again.
  /** Where the playhead stood when the member let go of its moment: a late `seeked` landing there re-arms nothing. */
  let letGoAt: number | null = null;
  createEffect(
    () => props.activeSelection,
    (sel) => {
      if (sel !== null || !untrack(annotating)) return;
      if (untrack(markIn) !== null || untrack(markOut) !== null) {
        clearMarks();
        setFollow(true);
      } else {
        letGoAt = here();
        setFollow(false);
      }
    },
    { defer: true },
  );
  /** The playhead moved by hand: it anchors again, unless it is still where the member let go of it. */
  const moved = (m: HTMLMediaElement) => {
    if (letGoAt !== null && Math.abs(m.currentTime - letGoAt) < SAME_PLACE_S) return;
    letGoAt = null;
    setFollow(true);
  };
  // Notes opened again: the playhead anchors again.
  createEffect(annotating, (on) => {
    if (on) setFollow(true);
  });

  /** Whether an event is the player's now, never one a player already replaced raised late. */
  const current = (e: Event): HTMLMediaElement | null => {
    const m = e.currentTarget as HTMLMediaElement;
    return m === untrack(el) ? m : null;
  };
  const lengthOf = (m: HTMLMediaElement) => (Number.isFinite(m.duration) ? m.duration : 0);
  /**
   * Whether a video that has data draws a picture: none (`videoWidth` and `videoHeight` 0, its `readyState` past
   * HAVE_NOTHING) is a picture this browser can't decode (H.264 4:4:4, HEVC with no decoder) while its sound plays.
   */
  const pictureOf = (m: HTMLMediaElement) => {
    if (!video || m.readyState < 1) return;
    const v = m as HTMLVideoElement;
    setAudioOnly(v.videoWidth === 0 && v.videoHeight === 0);
  };
  // A player attached with its data already read (the browser had the file) raises no loadeddata to say it: read now.
  createEffect(el, (m) => {
    if (m && m.readyState >= 2) pictureOf(m);
  });
  /** The player has data: it can draw. A re-minted address that got this far is loaded, though not yet proven. */
  const loaded = (e: Event) => {
    const m = current(e);
    if (!m) return;
    setReady(true);
    if (trial) trial.loaded = true;
    pictureOf(m);
  };
  /** The player's events, for its element (built once per address): every one checked as the player's now. */
  const events = {
    preload: "metadata" as const,
    onTimeUpdate: (e: Event) => {
      const m = current(e);
      if (!m) return;
      setTime(m.currentTime);
      setReady(true);
      prove(m.currentTime);
    },
    onDurationChange: (e: Event) => {
      const m = current(e);
      if (m) setDuration(lengthOf(m));
    },
    onLoadedMetadata: (e: Event) => {
      const m = current(e);
      if (!m) return;
      setDuration(lengthOf(m));
      setReady(true);
    },
    onLoadedData: loaded,
    onCanPlay: loaded,
    // A player that chose not to read even the metadata (`preload` declined, as in iOS Low Power Mode) is idle with
    // nothing: it reads once played, so the loading surface gives way rather than wait for good. Still reading
    // (`NETWORK_LOADING`) is a slow line, and the surface stays.
    onSuspend: (e: Event) => {
      const m = current(e);
      if (m && m.readyState === 0 && m.networkState === NETWORK_IDLE) setReady(true);
    },
    onPlay: (e: Event) => {
      if (!current(e)) return;
      setPlaying(true);
      setReady(true);
      letGoAt = null;
      setFollow(true);
    },
    // The playhead moved by hand: it is the anchor again (a late `seeked` where it was let go of is no move).
    onSeeked: (e: Event) => {
      const m = current(e);
      if (m) moved(m);
    },
    onPlaying: (e: Event) => {
      const m = current(e);
      if (!m) return;
      setReady(true);
      pictureOf(m);
    },
    // A picture whose size is known only later (a stream that says it once it decodes) is a picture after all.
    onResize: (e: Event) => {
      const m = current(e);
      if (m) pictureOf(m);
    },
    onPause: (e: Event) => void (current(e) && setPlaying(false)),
    onEnded: (e: Event) => void (current(e) && setPlaying(false)),
    onError: (e: Event) => {
      if (current(e)) onMediaError(e);
    },
  };
  onCleanup(() => {
    const m = el();
    if (!m) return;
    // Let the stream go at once rather than when the element is collected.
    m.pause();
    m.removeAttribute("src");
    m.load();
  });

  return {
    el,
    setEl,
    src,
    time,
    duration,
    playing,
    failed,
    ready,
    audioOnly,
    markIn,
    markOut,
    setMarkIn,
    setMarkOut,
    clearMarks,
    markRange,
    annotating,
    fps,
    notes,
    seek,
    toggle,
    frameStep,
    here,
    events,
  };
}

/** The play mark a glimpse shows, with the length once it is known. */
function Badge(props: { duration: number }): JSX.Element {
  return (
    <span class="dla-media-badge" aria-hidden="true">
      <Glyph i="i-play" class="dla-media-badge-i" />
      <Show when={props.duration > 0}>
        <span class="dla-media-badge-t">{clockOf(props.duration)}</span>
      </Show>
    </span>
  );
}

// ------------------------------------------------------------------------------------------------------------ audio

function AudioView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const m = useMedia(props, false);
  const { el, time, duration, markIn, markOut, setMarkIn, setMarkOut, seek, toggle } = m;
  const [rate, setRate] = createSignal(1, { ownedWrite: true });
  const wave = useWaveform(props, () => true, duration);
  /** The bars a recording shows: its waveform, or in a card's crop plain bars where it has none (never a blank glimpse). */
  const bars = createMemo<number[] | null>(() => {
    const w = wave();
    if (w.s !== "none") return w.peaks;
    return props.placement === "inline" ? fallbackPeaks(BARS) : null;
  });
  createEffect(
    () => [el(), rate()] as const,
    ([a, r]) => {
      if (a) a.playbackRate = r;
    },
  );

  const onKey = (e: KeyboardEvent) => {
    // A chord is never the player's (⌘K is Search's, ⌘\ the sidebar's).
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    // A button, the speed list or a field keeps its own keys (Space presses a button, arrows move in a list).
    if (isControl(e.target)) return;
    switch (e.key) {
      case " ":
      case "k":
        toggle();
        break;
      case "ArrowLeft":
      case "j":
        seek(time() - SEEK_STEP_S);
        break;
      case "ArrowRight":
      case "l":
        seek(time() + SEEK_STEP_S);
        break;
      case "i":
        setMarkIn(time());
        break;
      case "o":
        setMarkOut(time());
        break;
      case "Home":
        seek(0);
        break;
      case "End":
        seek(duration());
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  // ---------------------------------------------------------------- timeline
  let track: HTMLDivElement | undefined;
  let scrubbing = false;
  /** Where a press on the timeline started, while Notes annotates: a drag from it marks a range. */
  let pressedAt: number | null = null;
  const scrubTo = (e: PointerEvent) => {
    if (!track) return;
    const r = track.getBoundingClientRect();
    seek(seekAt(e.clientX - r.left, r.width, duration()));
  };
  const endScrub = (e: PointerEvent) => {
    scrubbing = false;
    const from = pressedAt;
    pressedAt = null;
    if (from === null || !track) return;
    const r = track.getBoundingClientRect();
    const range = rangeFromDrag(from - r.left, e.clientX - r.left, r.width, duration());
    if (range) m.markRange(range[0], range[1]);
  };
  const pct = (s: number) => `${duration() > 0 ? Math.min(100, Math.max(0, (s / duration()) * 100)) : 0}%`;
  const range = () => {
    const a = markIn();
    const b = markOut();
    if (a === null) return null;
    const lo = b === null ? a : Math.min(a, b);
    const hi = b === null ? a : Math.max(a, b);
    return { left: pct(lo), width: `calc(${pct(hi)} - ${pct(lo)})` };
  };
  const played = () => (duration() > 0 ? time() / duration() : 0);

  /**
   * The player, built once per address: only `src()` is followed here, so nothing else a read gives again (a new record
   * or revision object) builds a new `<audio>` (`#15123` P1-N2).
   */
  const media = () => {
    const url = m.src();
    return untrack(() => <audio ref={(a) => m.setEl(a)} class="dla-audio" src={url} {...m.events} aria-label={props.deliverable.name} />);
  };

  return (
    <div
      class="dla dla-media dla-media-a"
      data-placement={props.placement}
      data-ready={m.ready() ? "" : undefined}
      data-annotating={m.annotating() ? "" : undefined}
      data-mark-in={markIn() ?? undefined}
      data-mark-out={markOut() ?? undefined}
      tabindex="0"
      role="group"
      aria-label={props.deliverable.name}
      onKeyDown={onKey}
    >
      <Show when={!m.failed()} fallback={<Notice title="This recording can’t be played here" detail="The browser doesn’t play this format. Download it to play it elsewhere." />}>
        <div class="dla-media-stage">
          {media()}
          {/* A recording's glimpse has its mark at once: its bars stand there already. */}
          <Show when={props.placement === "inline"}>
            <Badge duration={duration()} />
          </Show>
          <Show when={bars()}>
            {(peaks) => (
              <div class="dla-wave" data-real={wave().s === "real" ? "" : undefined} aria-hidden="true">
                <For each={peaks()}>{(p, i) => <span class="dla-wave-bar" data-played={i() / BARS < played() ? "" : undefined} style={{ height: `${Math.max(4, p * 100)}%` }} />}</For>
              </div>
            )}
          </Show>
        </div>
        <div
          class="dla-track"
          ref={(t) => (track = t)}
          role="slider"
          tabindex="-1"
          aria-label="Position"
          aria-valuemin="0"
          aria-valuemax={String(Math.round(duration()))}
          aria-valuenow={String(Math.round(time()))}
          aria-valuetext={formatUs(secondsToUs(time()))}
          onPointerDown={(e) => {
            scrubbing = true;
            pressedAt = m.annotating() ? e.clientX : null;
            (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
            scrubTo(e);
          }}
          onPointerMove={(e) => scrubbing && scrubTo(e)}
          onPointerUp={endScrub}
          onPointerCancel={() => {
            scrubbing = false;
            pressedAt = null;
          }}
        >
          <span class="dla-track-played" style={{ width: pct(time()) }} />
          <Show when={range()}>{(r) => <span class="dla-track-range" style={r()} />}</Show>
          <For each={m.notes()}>
            {(n) => (
              <button
                type="button"
                class="dla-track-note"
                data-selected={props.selectedNoteId === n.note.id ? "" : undefined}
                data-resolved={n.note.status === "resolved" ? "" : undefined}
                style={{
                  left: pct(usToSeconds(n.sel.start_us)),
                  ...(n.sel.end_us !== undefined ? { width: `calc(${pct(usToSeconds(n.sel.end_us))} - ${pct(usToSeconds(n.sel.start_us))})` } : {}),
                }}
                aria-label={`Note ${n.n} at ${formatUs(n.sel.start_us)}`}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={() => props.onNoteSelect(n.note.id)}
              >
                <span class="dla-pin-n">{n.n}</span>
              </button>
            )}
          </For>
          <span class="dla-track-head" style={{ left: pct(time()) }} />
        </div>
        <div class="dla-tools dla-transport" role="toolbar" aria-label="Playback">
          <ToolGroup label="Play">
            <Tool icon="i-rew" label="Back 5 seconds" onClick={() => seek(time() - SEEK_STEP_S)} />
            <Tool icon={m.playing() ? "i-pause" : "i-play"} label={m.playing() ? "Pause" : "Play"} onClick={toggle} />
            <Tool icon="i-ffw" label="Forward 5 seconds" onClick={() => seek(time() + SEEK_STEP_S)} />
          </ToolGroup>
          <span class="dla-readout" aria-live="off">
            <bdi dir="ltr">{`${formatUs(secondsToUs(time()))} / ${formatUs(secondsToUs(duration()))}`}</bdi>
          </span>
          <label class="dla-rate dlv-pick dla-tools-end" title="Speed">
            <span class="dla-vh">Speed</span>
            <select value={String(rate())} onChange={(e) => setRate(Number((e.currentTarget as HTMLSelectElement).value) || 1)}>
              <For each={[...RATES]}>{(r) => <option value={String(r)}>{`${r}x`}</option>}</For>
            </select>
            <Glyph i="i-down" />
          </label>
        </div>
      </Show>
    </div>
  );
}

// ------------------------------------------------------------------------------------------------------------ video

/**
 * The skin's words in Pill's locked ones (rules, 2026-12-13): "Full screen", never "Fullscreen". English is always in
 * Video.js's locale chain, so this layer is read under any `lang`.
 */
const PLAYER_WORDS = {
  fullscreen: { enter: "Enter full screen", exit: "Exit full screen" },
  status: { fullscreen: "Full screen" },
};

/** Video.js 10's player and skin, defined once for the page, read only when an interactive video first shows. */
let videoJs: Promise<void> | null = null;
function defineVideoJs(): Promise<void> {
  videoJs ??= Promise.all([
    import("@videojs/html/video/player"),
    import("@videojs/html/video/skin"),
    // Best-effort: the words are cosmetic, so a chunk that fails to load never fails the player (nor shows the
    // browser's own controls under the skin).
    import("@videojs/html/i18n").then(({ registerI18n }) => registerI18n("en", PLAYER_WORDS), () => undefined),
  ]).then(
    () => undefined,
    (err: unknown) => {
      videoJs = null;
      throw err;
    },
  );
  return videoJs;
}
/** Whether Video.js's elements are defined here already (another video loaded them). */
const videoJsDefined = () => typeof customElements !== "undefined" && !!customElements.get("video-player") && !!customElements.get("video-skin");

/**
 * Pill's few rules inside the skin's shadow root, which no page style reaches (#20062 M4): the player's container is
 * the view's one tab stop, and it fills the stage exactly under the stage's `overflow:hidden`, so its ring is drawn
 * inside its edge (an outer one is clipped away). White: the stage is black in Ink and Paper alike. Never in full
 * screen, where the container is the whole screen and a ring round it would frame the film (#20941 P2-1).
 */
const SKIN_CSS = ".media-container:focus-visible:not(:fullscreen){outline:2px solid var(--media-focus-ring-color,#fff);outline-offset:-2px}";
let skinSheet: CSSStyleSheet | null = null;
/**
 * Dresses one drawn skin, once (a second call finds it dressed): Pill's shadow rules, and its right-click menu without
 * the "Video.js" link (third-party branding, a link out to videojs.org) or the rule over it; Play, Mute, Loop,
 * picture-in-picture and Full screen stay (#20062 M6). Removed, not hidden, so the menu's arrow keys never land on it.
 */
function dressSkin(skin: Element) {
  // An element made while not in the document is upgraded only once it is put there: upgraded here, so it is drawn now.
  if (!skin.shadowRoot && typeof customElements !== "undefined" && customElements.get("video-skin")) customElements.upgrade(skin);
  const root = skin.shadowRoot;
  if (!root) return false;
  const about = root.querySelector(".media-context-menu-about");
  if (about) {
    const rule = about.previousElementSibling;
    if (rule?.localName === "media-menu-separator") rule.remove();
    about.remove();
  }
  if ("adoptedStyleSheets" in root && typeof CSSStyleSheet === "function" && "replaceSync" in CSSStyleSheet.prototype) {
    if (!skinSheet) {
      skinSheet = new CSSStyleSheet();
      skinSheet.replaceSync(SKIN_CSS);
    }
    if (!root.adoptedStyleSheets.includes(skinSheet)) root.adoptedStyleSheets = [...root.adoptedStyleSheets, skinSheet];
  } else if (!root.querySelector("style[data-pill]")) {
    const style = document.createElement("style");
    style.dataset.pill = "";
    style.textContent = SKIN_CSS;
    root.append(style);
  }
  return true;
}

/** The keys a focused button or list uses itself, so the view leaves them to it. */
const PLAY_KEYS = new Set([" ", "k", "j", "l", "ArrowLeft", "ArrowRight"]);
/**
 * Whether a node on a press's path is the player's time (scrub) bar: Video.js's time slider element, or a slider that
 * says it seeks. Never its volume slider.
 */
export function isTimeSlider(n: EventTarget): boolean {
  if (!(typeof Element !== "undefined" && n instanceof Element)) return false;
  const label = `${n.getAttribute("aria-label") ?? ""} ${n.localName}`.toLowerCase();
  if (/volume/.test(label)) return false;
  return /time-slider/.test(n.localName) || (n.getAttribute("role") === "slider" && /seek|time|progress|position/.test(label));
}
/** Whether a key went to the player itself (its controls, its container): those keys are Video.js's. */
const fromPlayer = (e: Event) => e.composedPath().some((n) => n instanceof Element && n.localName === "video-player");

function VideoView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const m = useMedia(props, true);
  const { time, duration, setMarkIn, setMarkOut, seek, toggle, frameStep } = m;
  const inline = () => props.placement === "inline";
  /**
   * Video.js's elements: `ok` once defined, `wait` while their code is read, `off` when it could not be (the `<video>`
   * shows the browser's own controls then, never a picture with none).
   */
  const [skin, setSkin] = createSignal<"wait" | "ok" | "off">(videoJsDefined() ? "ok" : "wait", { ownedWrite: true });
  createEffect(inline, (glimpse) => {
    if (glimpse || untrack(skin) === "ok") return;
    let live = true;
    defineVideoJs().then(
      () => live && setSkin("ok"),
      () => live && setSkin("off"),
    );
    return () => void (live = false);
  });

  /**
   * Pill's review keys, ahead of the player's (a capture on the view, so `i` marks In rather than opening
   * picture-in-picture while a note can be made): `i` and `o` mark In and Out, `,` and `.` step a frame. Play, pause and
   * seeking are the player's own keys inside it; with the view itself focused they still work here.
   */
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey) return;
    // What has focus: the first node of the event's path, since inside the player's shadow root the target seen here
    // is retargeted to the skin itself. A field keeps every key (a letter typed is a letter); a button or a list keeps
    // the keys it uses (Space presses it, arrows move in it).
    const focused = e.composedPath()[0] ?? e.target;
    if (typingIn(focused, { anyField: true })) return;
    const own = fromPlayer(e);
    // Caps Lock or Shift never turns a mark key into another: `I` marks In as `i` does.
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (PLAY_KEYS.has(key) && isControl(focused)) return;
    switch (key) {
      case "i":
        if (props.readOnly || inline()) return;
        setMarkIn(m.here());
        break;
      case "o":
        if (props.readOnly || inline()) return;
        setMarkOut(m.here());
        break;
      case ",":
        frameStep(-1);
        break;
      case ".":
        frameStep(1);
        break;
      case " ":
      case "k":
        if (own) return;
        toggle();
        break;
      case "ArrowLeft":
      case "j":
        if (own) return;
        seek(time() - PLAYER_SEEK_S);
        break;
      case "ArrowRight":
      case "l":
        if (own) return;
        seek(time() + PLAYER_SEEK_S);
        break;
      default:
        return;
    }
    // Prevented, never stopped: Video.js's keys pass over an event already prevented (so `i` never opens
    // picture-in-picture here), and its activity listener still sees it (the controls show while frames are stepped).
    e.preventDefault();
  };
  /**
   * A drag on the player's own scrub bar while Notes annotates marks a range (`#19158`): where it was pressed and let
   * go, read off the bar's box, never off Video.js's own state (the player seeks as it always does meanwhile).
   */
  let scrub: { bar: Element; x: number } | null = null;
  const onScrubDown = (e: PointerEvent) => {
    scrub = null;
    if (!m.annotating() || e.button !== 0) return;
    const bar = e.composedPath().find(isTimeSlider);
    if (bar) scrub = { bar: bar as Element, x: e.clientX };
  };
  const onScrubUp = (e: PointerEvent) => {
    const s = scrub;
    scrub = null;
    if (!s || !s.bar.isConnected) return;
    const r = s.bar.getBoundingClientRect();
    const range = rangeFromDrag(s.x - r.left, e.clientX - r.left, r.width, duration());
    if (range) m.markRange(range[0], range[1]);
  };
  let root: HTMLDivElement | undefined;
  const bindKeys = (r: HTMLDivElement) => {
    root?.removeEventListener("keydown", onKey, true);
    root?.removeEventListener("pointerdown", onScrubDown, true);
    root = r;
    r.addEventListener("keydown", onKey, true);
    r.addEventListener("pointerdown", onScrubDown, true);
  };
  // Let go anywhere: a scrub bar holds the pointer, and a drag may end off the player.
  if (typeof window !== "undefined") {
    window.addEventListener("pointerup", onScrubUp, true);
    onCleanup(() => window.removeEventListener("pointerup", onScrubUp, true));
  }
  onCleanup(() => {
    root?.removeEventListener("keydown", onKey, true);
    root?.removeEventListener("pointerdown", onScrubDown, true);
  });

  /** The skin drawn here, dressed once Video.js has defined (and so drawn) it. */
  const [skinEl, setSkinEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  createEffect(
    () => (skin() === "ok" ? skinEl() : null),
    (el) => {
      if (!el || dressSkin(el)) return;
      // Not drawn yet (not connected when Video.js was defined): once it is.
      let live = true;
      void customElements.whenDefined("video-skin").then(() => queueMicrotask(() => live && dressSkin(el)));
      return () => void (live = false);
    },
  );

  /**
   * The `<video>`, built once per address (and per glimpse or player): only `src()` and the placement are followed here,
   * so nothing else a read gives again (a new record or revision object) builds a new one (`#15123` P1-N2). In a glimpse
   * it is bare and muted; in the player it carries no controls of its own (Video.js's skin draws them), unless Video.js
   * could not be read. Never played elsewhere (`disableremoteplayback`, AirPlay denied): its address is a ticket of this
   * session's, never one for a television on the network to fetch.
   */
  const media = () => {
    const url = m.src();
    const glimpse = inline();
    // Made in the live document, never a JSX template's clone: iOS 27 draws such a video black (`media/nativeVideo.ts`).
    return untrack(() =>
      createNativeVideo({
        ...m.events,
        ref: (v) => m.setEl(v),
        class: "dla-video",
        src: url,
        playsInline: true,
        disableRemotePlayback: true,
        muted: glimpse,
        controls: glimpse ? undefined : () => skin() === "off",
        "aria-label": () => props.deliverable.name,
      }),
    );
  };

  /** A note's place as the chip says it: `0:12`, or a range `0:45–0:52`. */
  const chipTime = (sel: { start_us: number; end_us?: number }) =>
    sel.end_us !== undefined ? `${clockOf(usToSeconds(sel.start_us))}–${clockOf(usToSeconds(sel.end_us))}` : clockOf(usToSeconds(sel.start_us));

  return (
    <div
      ref={bindKeys}
      class="dla dla-media dla-media-v"
      data-placement={props.placement}
      data-ready={m.ready() ? "" : undefined}
      data-playing={m.playing() ? "" : undefined}
      data-skin={inline() ? undefined : skin()}
      data-audio-only={m.audioOnly() ? "" : undefined}
      // One tab stop (#20062 M4): with the skin drawn its container is the stop (every one of its keys works there, and
      // Pill's own reach this view's capture from it); the view itself stays focusable, never a second stop.
      // A video that failed shows its notice, no player: the view is its stop again.
      tabindex={!inline() && skin() === "ok" && !m.failed() ? "-1" : "0"}
      data-annotating={m.annotating() ? "" : undefined}
      data-mark-in={m.markIn() ?? undefined}
      data-mark-out={m.markOut() ?? undefined}
      role="group"
      aria-label={props.deliverable.name}
    >
      <Show when={!m.failed()} fallback={<Notice title="This video can’t be played here" detail="The browser doesn’t play this format. Download it to play it elsewhere." />}>
        <div class="dla-media-stage dla-video-stage">
          <Show when={!inline()} fallback={media()}>
            <video-player class="dla-vjs">
              <video-skin ref={(el) => setSkinEl(el)} class="dla-vjs-skin">
                {media()}
              </video-skin>
            </video-player>
          </Show>
          <Show when={!m.ready()}>
            <div class="dla-media-wait" role="status" aria-label="Loading video">
              <span class="dla-media-wait-i" aria-hidden="true">
                <Glyph i="i-play" />
              </span>
              <span class="dla-media-wait-bar" aria-hidden="true" />
            </div>
          </Show>
          {/* A video's glimpse has its mark once it can draw. */}
          <Show when={inline() && m.ready()}>
            <Badge duration={duration()} />
          </Show>
          <Show when={m.audioOnly() && !inline()}>
            <p class="dla-video-audio" role="status">
              This browser can’t decode the video track (audio only). Download to watch externally.
            </p>
          </Show>
        </div>
        {/* Compare's read-only side with no notes keeps an empty, unseen row the editable side's height, so the two
            stages line up. */}
        <Show when={props.placement === "compare" && props.readOnly && m.notes().length === 0}>
          <div class="dla-review dla-review-spacer" aria-hidden="true" />
        </Show>
        {/* The review row: the notes' chips. Never in a glimpse; notes are made in Notes, never from here. */}
        <Show when={!inline() && m.notes().length > 0}>
          <div class="dla-review" role="toolbar" aria-label="Review">
            <Show when={m.notes().length > 0}>
              <div class="dla-review-notes">
                <For each={m.notes()}>
                  {(n) => (
                    <button
                      type="button"
                      class="dla-review-chip"
                      data-selected={props.selectedNoteId === n.note.id ? "" : undefined}
                      data-resolved={n.note.status === "resolved" ? "" : undefined}
                      aria-label={`Note ${n.n} at ${chipTime(n.sel)}`}
                      onClick={() => {
                        seek(usToSeconds(n.sel.start_us));
                        props.onNoteSelect(n.note.id);
                      }}
                    >
                      <span class="dla-review-n">#{n.n}</span>{" "}
                      <span class="dla-mono">{chipTime(n.sel)}</span>
                    </button>
                  )}
                </For>
              </div>
            </Show>
          </div>
        </Show>
      </Show>
    </div>
  );
}

export const audioAdapter: DeliverableAdapter = {
  id: "builtin.audio",
  kind: "audio",
  canHandle: handles("audio"),
  capabilities: (mime, ext) => capabilitiesFor("audio", mime, ext),
  Component: AudioView,
};

export const videoAdapter: DeliverableAdapter = {
  id: "builtin.video",
  kind: "video",
  canHandle: handles("video"),
  capabilities: (mime, ext) => capabilitiesFor("video", mime, ext),
  Component: VideoView,
};
