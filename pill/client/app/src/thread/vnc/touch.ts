// A finger on a cloud sandbox's screen, while a person drives it: a tap clicks, a long press right-clicks, two fingers
// scroll, a pinch zooms the view from 1x to 4x, and one finger moves the view once it is zoomed. At 1x one finger drags,
// as a swipe is on a phone's screen and a selection on a desktop's. Pure: told what the fingers do, it says what it means.

/** A finger, where it is on the page. */
export interface Finger {
  id: number;
  x: number;
  y: number;
}

/** How far a finger moves before it is no tap, and how long it rests before it is a long press. */
export const TOUCH_SLOP = 10;
export const LONG_PRESS_MS = 500;
/** How much further apart or closer two fingers come before they pinch, never scroll. */
export const PINCH_SLOP = 24;
export const ZOOM_MOST = 4;

export type TouchSays =
  | { kind: "tap" | "press"; x: number; y: number }
  | { kind: "drag"; phase: "start" | "move" | "end"; x: number; y: number }
  /** How far two fingers have gone since they landed, from where they landed. */
  | { kind: "scroll"; phase: "start" | "move" | "end"; x: number; y: number; dx: number; dy: number }
  /** The view `by` times larger about a point, and moved with the fingers. */
  | { kind: "zoom"; by: number; x: number; y: number; dx: number; dy: number }
  | { kind: "pan"; dx: number; dy: number };

export interface TouchOptions {
  zoomed: () => boolean;
  say: (what: TouchSays) => void;
  after: (ms: number, fn: () => void) => () => void;
}

const mid = (a: Finger, b: Finger) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
const apart = (a: Finger, b: Finger) => Math.hypot(a.x - b.x, a.y - b.y);

/** Reads the fingers on the screen each time they change (`e.touches`): none is every one lifted. */
export function createTouch(o: TouchOptions): { fingers: (now: readonly Finger[]) => void; cancel: () => void } {
  type Mode = "none" | "wait" | "drag" | "pan" | "two" | "scroll" | "pinch" | "done";
  let mode: Mode = "none";
  let from: Finger = { id: 0, x: 0, y: 0 };
  let last: Finger = from;
  let landed = { x: 0, y: 0, apart: 0 };
  let before = { x: 0, y: 0, apart: 0 };
  let stopWait: (() => void) | null = null;
  const still = () => {
    stopWait?.();
    stopWait = null;
  };
  /** Ends what was going on, as fingers lift or more land. */
  const end = () => {
    still();
    if (mode === "drag") o.say({ kind: "drag", phase: "end", x: last.x, y: last.y });
    if (mode === "scroll") o.say({ kind: "scroll", phase: "end", x: landed.x, y: landed.y, dx: before.x - landed.x, dy: before.y - landed.y });
  };
  return {
    cancel() {
      end();
      mode = "none";
    },
    fingers(now) {
      if (now.length === 0) {
        if (mode === "wait") o.say({ kind: "tap", x: from.x, y: from.y });
        end();
        mode = "none";
        return;
      }
      if (now.length === 1) {
        const f = now[0]!;
        if (mode === "none") {
          mode = "wait";
          from = last = f;
          stopWait = o.after(LONG_PRESS_MS, () => {
            stopWait = null;
            if (mode !== "wait") return;
            mode = "done";
            o.say({ kind: "press", x: from.x, y: from.y });
          });
          return;
        }
        // One of two lifted: what they did is over, and the one left does nothing until it lifts too.
        if (mode === "two" || mode === "scroll" || mode === "pinch") {
          end();
          mode = "done";
        }
        if (mode === "wait" && Math.hypot(f.x - from.x, f.y - from.y) > TOUCH_SLOP) {
          still();
          mode = o.zoomed() ? "pan" : "drag";
          if (mode === "drag") o.say({ kind: "drag", phase: "start", x: from.x, y: from.y });
        }
        if (mode === "drag") o.say({ kind: "drag", phase: "move", x: f.x, y: f.y });
        if (mode === "pan") o.say({ kind: "pan", dx: f.x - last.x, dy: f.y - last.y });
        last = f;
        return;
      }
      const [a, b] = now as [Finger, Finger];
      const at = { ...mid(a, b), apart: apart(a, b) };
      if (mode !== "two" && mode !== "scroll" && mode !== "pinch") {
        if (mode === "done") return;
        end();
        mode = "two";
        landed = before = at;
        return;
      }
      if (mode === "two") {
        if (Math.abs(at.apart - landed.apart) > PINCH_SLOP) mode = "pinch";
        else if (Math.hypot(at.x - landed.x, at.y - landed.y) > TOUCH_SLOP) {
          mode = "scroll";
          o.say({ kind: "scroll", phase: "start", x: landed.x, y: landed.y, dx: 0, dy: 0 });
        }
        if (mode === "pinch") before = at;
      }
      if (mode === "scroll") o.say({ kind: "scroll", phase: "move", x: landed.x, y: landed.y, dx: at.x - landed.x, dy: at.y - landed.y });
      if (mode === "pinch" && before.apart > 0) o.say({ kind: "zoom", by: at.apart / before.apart, x: at.x, y: at.y, dx: at.x - before.x, dy: at.y - before.y });
      if (mode !== "two") before = at;
    },
  };
}

/** A zoomed view: how many times larger the screen is than its box, and how far its corner stands from the box's. */
export interface View {
  zoom: number;
  x: number;
  y: number;
}
export const WHOLE: View = { zoom: 1, x: 0, y: 0 };

/**
 * `view` held to 1x to 4x, and to its box: never a gap at an edge. A picture smaller than its box (`inside`, its place in
 * it at 1x) is held by its own edges: in the middle while it is the smaller, filling the box once it is the larger.
 */
export function heldIn(view: View, box: { width: number; height: number }, inside = { x: 0, y: 0, width: box.width, height: box.height }): View {
  const zoom = Math.min(ZOOM_MOST, Math.max(1, Number.isFinite(view.zoom) ? view.zoom : 1));
  const hold = (v: number, size: number, at: number, long: number) => (long * zoom <= size ? (size - long * zoom) / 2 - at * zoom : Math.min(-at * zoom, Math.max(size - (at + long) * zoom, v))) || 0;
  return { zoom, x: hold(view.x, box.width, inside.x, inside.width), y: hold(view.y, box.height, inside.y, inside.height) };
}

/** `view` made `by` times larger about a point of its box (what is under it stays there), then moved. */
export function zoomAt(view: View, by: number, at: { x: number; y: number }, move: { dx: number; dy: number }, box: { width: number; height: number }, inside?: { x: number; y: number; width: number; height: number }): View {
  const zoom = Math.min(ZOOM_MOST, Math.max(1, view.zoom * by));
  const k = zoom / view.zoom;
  return heldIn({ zoom, x: at.x - (at.x - view.x) * k + move.dx, y: at.y - (at.y - view.y) * k + move.dy }, box, inside);
}
