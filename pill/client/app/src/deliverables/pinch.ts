// A trackpad's pinch over a file's canvas (a picture's view, a PDF's page), by every way a browser or the app's shell
// says one happened, so a pinch zooms the file and never the whole app:
//
//   - Chromium, Dia, Firefox and Tauri send a Ctrl+wheel (`ctrlKey`, also for a Magic Trackpad's pinch); each adapter
//     keeps its own wheel listener (not passive), and `pinchWheelFactor` is the picture's step for it;
//   - Safari and macOS's WKWebView send WebKit's `gesturestart`/`gesturechange`/`gestureend` (`scale` from the pinch's
//     start). Safari 15+ sends a Ctrl+wheel for the same pinch as well: while a gesture runs (`gesturing`) an adapter's
//     wheel is still cancelled (the page never zooms) but zooms nothing, so one pinch is never two zooms. On a touch
//     screen two fingers fire these as well as the pointer events an adapter pinches by itself: `touchPinching` says
//     so, and the gesture is then cancelled and nothing more;
//   - the iPad app (WKWebView with a Magic Keyboard's trackpad) gets neither: UIKit takes a trackpad's pinch for the web
//     view's own zoom. The shell (`MainViewController.swift`, `TrackpadPinchBridge`) hands it to the element under the
//     pointer as `pill:trackpad-pinch` (`phase` start, change or end, `scale` from the start, `clientX`/`clientY`), and
//     keeps the web view's own zoom out of it once this listener cancels the event (`defaultPrevented`);
//   - two fingers on a frame whose page this document never hears (a web page's Preview: an origin of its own) send it nothing. The phone and iPad apps hand those on as the same event, and only over a view that asks
//     for it (`PINCH_FRAME_ATTR`): `MainViewController.swift` and Android's `FramePinchBridge.kt`. A picture's or a PDF's
//     fingers are its own pointer events, never sent twice. A browser has no such shell: there the frame keeps them.
//
// A pinch zooms nothing until it has really changed size (`PINCH_DEAD_ZONE`): two fingers that only scroll or rest send
// a pinch of scale 1 or so, and must not take a fitted file out of its fit. Past that it is followed all the way, back
// through 1 too.
//
// The element listened on is marked `data-pinch-zoom` while it is: what the shell and tests find a pinch surface by.

/** The shell's own event for a trackpad's pinch on the iPad app (`MainViewController.swift`). */
export const TRACKPAD_PINCH_EVENT = "pill:trackpad-pinch";
/** Marks an element whose pinch is its own. */
export const PINCH_ATTR = "data-pinch-zoom";
/** Marks a view that holds a frame deaf to this document: the apps' shells hand it two fingers' pinch over the frame. */
export const PINCH_FRAME_ATTR = "data-pinch-iframe";
/** How far a Ctrl+wheel zooms a picture per pixel: a trackpad's pinch sends a few pixels an event, so this follows it. */
export const PINCH_WHEEL_PER_PX = 0.01;
/** The most one wheel event counts for: a mouse's notch (100px) is one step of about 1.28, never a jump. */
export const PINCH_WHEEL_MOST_PX = 25;

/** How far a pinch's scale must first go from 1 before it zooms at all. */
export const PINCH_DEAD_ZONE = 0.02;

export type PinchPhase = "start" | "change" | "end";

/** What `pill:trackpad-pinch` carries. */
export interface TrackpadPinchDetail {
  phase: PinchPhase;
  /** The pinch's scale since it started: 1 at its start. */
  scale: number;
  clientX: number;
  clientY: number;
}

/** A wheel's pixels, from its own unit (lines are 16px, pages 400px). */
export function wheelPx(delta: number, deltaMode = 0): number {
  return delta * (deltaMode === 1 ? 16 : deltaMode === 2 ? 400 : 1);
}

/** The factor a Ctrl+wheel (a pinch) zooms a picture by: in on a negative `deltaY`, bounded per event. */
export function pinchWheelFactor(deltaY: number, deltaMode = 0): number {
  const px = Math.max(-PINCH_WHEEL_MOST_PX, Math.min(PINCH_WHEEL_MOST_PX, wheelPx(deltaY, deltaMode)));
  return Math.exp(-px * PINCH_WHEEL_PER_PX);
}

export interface PinchHandlers {
  /** The zoom now: a pinch's start is measured from it. */
  zoom: () => number;
  /** Zooms to `z` (the adapter bounds it), the point under `clientX`/`clientY` held there. */
  zoomAt: (z: number, clientX: number, clientY: number) => void;
  /** Whether the element pinches at all now (a card's crop does not): false leaves every event to the page. */
  enabled?: () => boolean;
  /** Fingers already pinch it by pointer events (a touch screen): a WebKit gesture is then cancelled, never a second zoom. */
  touchPinching?: () => boolean;
  /** A pinch began (WebKit's or the shell's): a press it ends is never a click, and a mark being drawn is dropped. */
  onPinch?: () => void;
}

export interface Pinch {
  /** A WebKit gesture runs now: a Ctrl+wheel meanwhile is the same pinch, cancelled and not zoomed again. */
  gesturing: () => boolean;
  /** Stops listening and takes the mark off. */
  detach: () => void;
}

type GestureLike = Event & { scale?: number; clientX?: number; clientY?: number };

/**
 * Listens on `el` for WebKit's gestures and the shell's `pill:trackpad-pinch` (never passive: each is cancelled so the
 * page itself never zooms), and zooms through `h`. `win` is where a lost focus (`blur`) ends a gesture never ended.
 */
export function attachPinch(el: HTMLElement, h: PinchHandlers, win: Pick<Window, "addEventListener" | "removeEventListener"> | null = typeof window === "undefined" ? null : window): Pinch {
  /** A pinch under way: the zoom it began at, and whether it has left the dead zone. */
  type Run = { base: number; live: boolean };
  let gesture: Run | null = null;
  let trackpad: Run | null = null;
  const on = () => (h.enabled ? h.enabled() : true);
  const begin = (): Run => ({ base: h.zoom(), live: false });
  const step = (run: Run, scale: unknown, x: number, y: number) => {
    const s = typeof scale === "number" && Number.isFinite(scale) && scale > 0 ? scale : 1;
    run.live ||= Math.abs(s - 1) >= PINCH_DEAD_ZONE;
    if (run.live) h.zoomAt(run.base * s, x, y);
  };

  const gestureStart = (e: Event) => {
    if (!on()) return;
    e.preventDefault();
    gesture = begin();
    h.onPinch?.();
  };
  const gestureChange = (e: Event) => {
    if (!on()) return;
    e.preventDefault();
    const g = e as GestureLike;
    // Fingers on a touch screen pinch it by pointer events already: this one only keeps the page from zooming.
    if (h.touchPinching?.()) return;
    step((gesture ??= begin()), g.scale, g.clientX ?? 0, g.clientY ?? 0);
  };
  const gestureEnd = (e: Event) => {
    // Over, whether or not the element still pinches: a gesture left running would keep every Ctrl+wheel from zooming.
    gesture = null;
    if (on()) e.preventDefault();
  };
  const lost = () => void (gesture = null);

  const trackpadPinch = (e: Event) => {
    const d = (e as CustomEvent<TrackpadPinchDetail>).detail;
    if (!d || typeof d !== "object") return;
    if (d.phase === "end") trackpad = null;
    if (!on()) return;
    e.preventDefault();
    if (d.phase === "start") {
      trackpad = begin();
      h.onPinch?.();
      return;
    }
    if (d.phase === "end") return;
    step((trackpad ??= begin()), d.scale, Number(d.clientX) || 0, Number(d.clientY) || 0);
  };

  const opts = { passive: false } as AddEventListenerOptions;
  el.addEventListener("gesturestart", gestureStart, opts);
  el.addEventListener("gesturechange", gestureChange, opts);
  el.addEventListener("gestureend", gestureEnd, opts);
  el.addEventListener(TRACKPAD_PINCH_EVENT, trackpadPinch, opts);
  win?.addEventListener("blur", lost);
  el.setAttribute(PINCH_ATTR, "");
  return {
    gesturing: () => gesture !== null,
    detach: () => {
      el.removeEventListener("gesturestart", gestureStart, opts);
      el.removeEventListener("gesturechange", gestureChange, opts);
      el.removeEventListener("gestureend", gestureEnd, opts);
      el.removeEventListener(TRACKPAD_PINCH_EVENT, trackpadPinch, opts);
      win?.removeEventListener("blur", lost);
      el.removeAttribute(PINCH_ATTR);
      gesture = null;
      trackpad = null;
    },
  };
}
