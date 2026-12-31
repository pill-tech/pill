// A file over the whole window, pulled away by a finger (Wave N9e), as Photos lets a picture go: it comes with the finger,
// growing smaller as it is pulled down, and the room it covered clears behind it in step with how far it has come. Let go
// far enough, or flicked, it lands in the card it was opened from; else it springs back to where it was, whole.
//
// A phone's and an iPad's, under one finger alone. It never takes a gesture that is something else: a drag that starts
// sideways or upward, one on a picture zoomed in (that pans it) or being marked, one over words or rows scrolled down
// (that scrolls them back up first), a press in a field, on a slider or in Notes (a sheet with a pull of its own).
//
// What is under the finger is the file itself, moved by `translate` and `scale` on the one element, never laid out again,
// written once a frame. Its close steps are run before it goes anywhere: one with unsaved edits comes home first, and is
// asked about (or saved) there, in sight. Caught again on its way home it goes on from where it stands. With less motion
// asked nothing is taken: Done and Back are there, as ever. Nor while a video in it has the browser's full screen.

import { hapticDetent } from "../platform/haptics";
import { EASE_ARRIVE, EASE_NAV, reducedMotion, springEase } from "../shell/spatialTransition";
import { touchMoves } from "../shell/touchMoves";
import { plays } from "./pieces";

export const PULL_ID = "n9e";
/** How far a finger moves before the drag is read. */
export const SLOP_PX = 8;
/** Let go past this, it goes: a part of the window's height, at most so many px. */
export const AWAY_PART = 0.16;
export const AWAY_PX = 132;
/** Flicked down at this speed (px/ms) it goes from nearly anywhere; pushed back up at `BACK`, it never does. */
export const FLICK = 0.45;
export const BACK = -0.2;
/** The smallest it gets under the finger. */
export const LEAST = 0.62;
/** The finger's speed is read over its last moves within this. */
const SPEED_MS = 90;
/** How long its close steps may take with the file held where it was let go: past it, it goes home while they run. */
const STEPS_MS = 40;
/** The shadow of a page in the hand reaches no further than this round it. */
const SHADOW_PX = 80;
/** Caught on its way home: over this much of the finger's way, what it had left to go is made up. */
const CATCH_PX = 80;

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

/** A pull upward gives less the further it goes, and never much. */
export const rubber = (d: number, room: number): number => (d * 0.42 * room) / (room + 0.42 * Math.abs(d));

/** What the file looks like with the finger `dx`, `dy` from where it came down: where it is, how big, and how much of the room it still covers. */
export function pulled(dx: number, dy: number, height: number): { x: number; y: number; scale: number; cover: number } {
  const y = dy >= 0 ? dy : rubber(dy, height * 0.3);
  const down = Math.max(0, dy);
  return { x: dy >= 0 ? dx : dx * 0.4, y, scale: Math.max(LEAST, 1 - down / (height * 1.5)), cover: Math.max(0, 1 - down / (height * 0.4)) };
}

/** How much is left of its bars at this size: they are the screen's, not the picture's, and gone once it has come away. */
export const barsAt = (scale: number): number => Math.max(0, 1 - (1 - scale) * 14);

/** Whether a pull this far, at this speed downward (px/ms) as it was let go, takes the file away. */
export function goesAway(dy: number, speed: number, height: number): boolean {
  if (speed <= BACK || dy <= 0) return false;
  return (speed >= FLICK && dy > 2 * SLOP_PX) || dy >= Math.min(AWAY_PX, height * AWAY_PART);
}

/**
 * Where a frame goes for the picture in it (`shown`, in the frame's own box) to cover `target` on the page: its size, its
 * place (from the page's corner, its own corner the origin), and what of it shows, so only the target's part is seen.
 * `top`: a page lands by its head, as its card shows it; a picture by its middle.
 */
export function landing(shown: Box, target: Box, top = false): { x: number; y: number; scale: number; inset: [number, number, number, number]; } {
  const scale = Math.max(target.width / Math.max(1, shown.width), target.height / Math.max(1, shown.height));
  const x = target.left + target.width / 2 - (shown.left + shown.width / 2) * scale;
  const y = top ? target.top - shown.top * scale : target.top + target.height / 2 - (shown.top + shown.height / 2) * scale;
  const left = (target.left - x) / scale;
  const head = (target.top - y) / scale;
  return { x, y, scale, inset: [head, left + target.width / scale, head + target.height / scale, left] };
}

// ------------------------------------------------------------------------------------------------ the page

export interface Pulled {
  /** The file as it is drawn over the window: what follows the finger. */
  held: () => HTMLElement | null;
  /** The card it was opened from, where it is on screen now: it lands there. None: it goes on down, and out. */
  home?: () => Element | null;
  /** What is seen behind it, where the page has nothing there of its own: put up as the pull begins. */
  under?: () => { el: HTMLElement; settle(): void } | null;
  /** Whether it holds unsaved work now: it is home again, in sight, before its close steps run. */
  unsaved?: () => boolean;
  /** Its close steps (unsaved edits saved, or asked about): false keeps it. */
  steps?: () => Promise<boolean>;
  /**
   * Takes the file down, its close steps run. `landed`: it has been carried where it goes; else it stands home, and is
   * closed as its own Back closes it. False when it stays (a guard of the screen's own asks first): it comes back.
   */
  leave: (landed: boolean) => boolean | Promise<boolean>;
}

const FIELDS = 'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="slider"], [role="textbox"], [role="menu"], [role="listbox"]';
/** A video player's bars (Video.js): only the thumb on one says it is a slider, and a finger comes down anywhere along it. */
const PLAYER = "media-time-slider, media-volume-slider";
/**
 * What a finger drags in a file by itself: whatever says a drag there is its own and never the swipe back's (a model
 * turned, a slide's shape and its handles, a page's picture, a PDF being edited), a stroke on a PDF, a sheet's fill
 * handle and the edges of its rows and columns. A picture's own frame says so at all times: `data-fitted` tells there.
 */
const DRAGS = "[data-no-swipe-back]:not(.dla-viewport), .dla-3d-host, .pdfe-overlay[data-drawing], .dlv-fill-handle, .dlv-row-rs, .dlv-col-rs";
/**
 * Never pulled by these: Notes has its own pull, a mark being drawn is the finger's, a zoomed picture pans, and Compare's
 * two sides are looked at together (Back leaves it).
 */
export const KEEPS = `${FIELDS}, ${PLAYER}, ${DRAGS}, .dlv-notes, [data-annotating], .dla-viewport:not([data-fitted]), .dlv[data-placement=compare], [data-no-pull]`;
/** Whether the browser shows something full screen (a video's own Full screen): the file under it is out of sight. */
const browserFull = (): boolean => !!(document.fullscreenElement ?? (document as Document & { webkitFullscreenElement?: Element | null }).webkitFullscreenElement);
/** Whether a finger pulls a full-screen file away at all: a fitted picture under it is then not panned as well. */
export const pulls = (): boolean => plays("files") && !reducedMotion() && !browserFull();
const BARS = ":scope > :is(.dlv-bar, .dlv-row, .dlv-banner-stack, .dlv-foot, .dlv-nav, .dlv-host-foot), .dla-tools";
/** The picture a card or a row shows of its file. */
const PICTURE = "img, video, canvas";
/** What stands on its own with no page under it: seen alone as it is pulled, its bars gone. */
const ALONE = ".dla-stage:not([data-wait]) .dla-img, .dla-media video";

/** Whether anything on a touch's way (`path`, innermost first) up to `root` that scrolls is scrolled down: that drag is its. */
function scrolledIn(path: readonly Element[], root: Element): boolean {
  for (const el of path) {
    if (el === root) break;
    if (el.scrollTop > 0 && el.scrollHeight > el.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(el).overflowY)) return true;
  }
  return false;
}
const boxOf = (el: Element): Box => {
  const r = el.getBoundingClientRect();
  return { top: r.top, left: r.left, width: r.width, height: r.height };
};
const inWindow = (b: Box): boolean => b.width > 8 && b.height > 8 && b.top < window.innerHeight - 8 && b.top + b.height > 8 && b.left < window.innerWidth && b.left + b.width > 0;

/**
 * Its stop; and `land`, the same going with no finger (an iPad's Back): false where there is no card in sight to land in.
 * Asked again while it is on its way, it is the same going: true, and nothing more.
 */
export interface Puller {
  (): void;
  land(): boolean;
}

/** Lets the file over `root` be pulled away. */
export function pullAway(root: HTMLElement, o: Pulled): Puller {
  interface Look {
    x: number;
    y: number;
    scale: number;
    cover: number;
    bars: number;
  }
  interface Pull {
    id: number;
    x0: number;
    y0: number;
    held: HTMLElement;
    rest: Box;
    alone: HTMLElement | null;
    bars: HTMLElement[];
    scrim: HTMLElement;
    under: HTMLElement | null;
    /** Its picture in the card seen behind it: not there while the file is in the hand. */
    seat: HTMLElement | null;
    /** What it stands in while it is pulled: beside what is pulled, never inside it. */
    host: Element;
    /** Where the finger came down (or caught it), how far the file had come by then, and what that alone does not say. */
    grab: { x: number; y: number };
    from: { dx: number; dy: number };
    slack: Look;
    moved: number;
    at: Look;
    armed: boolean;
    points: Array<[t: number, y: number]>;
    /** The moves playing on it now, and which going (home, or away) they are of. */
    anims: Animation[];
    turn: number;
  }
  let touch: { id: number; x: number; y: number } | null = null;
  let pull: Pull | null = null;
  let frame = 0;
  /** Let go: on its way home (a finger may catch it), or away (none may). */
  let going: "" | "home" | "away" = "";
  /** Its close steps run with it at home: not pulled again until they said. */
  let asking = false;
  let stopped = false;

  /** Where the frame's corner is, and its size, with the point under the finger held there. */
  const place = (p: Pull) => {
    const px = p.x0 - p.rest.left;
    const py = p.y0 - p.rest.top;
    return { x: p.at.x + px - px * p.at.scale, y: p.at.y + py - py * p.at.scale };
  };
  const draw = () => {
    frame = 0;
    const p = pull;
    if (!p) return;
    const { x, y } = place(p);
    p.held.style.translate = `${x}px ${y}px`;
    p.held.style.scale = String(p.at.scale);
    p.scrim.style.opacity = String(p.at.cover);
    if (p.alone) for (const b of p.bars) b.style.opacity = String(p.at.bars);
  };
  const still = (p: Pull) => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    for (const a of p.anims.splice(0)) a.cancel();
  };
  const clean = (p: Pull) => {
    // Taken off part way (left another way, the window turned): nothing it was doing goes on where the file is next.
    still(p);
    for (const k of ["translate", "scale", "transform-origin", "clip-path", "opacity"]) p.held.style.removeProperty(k);
    for (const b of p.bars) b.style.removeProperty("opacity");
    p.seat?.style.removeProperty("opacity");
    p.scrim.remove();
    // Unless whoever took the file down has put it over the page meanwhile (`shell/behind.ts`).
    if (p.under?.parentElement === p.host) p.under.remove();
    delete root.dataset.pull;
    if (pull !== p) return;
    pull = null;
    going = "";
  };
  /** The picture in the card it lands on, where that has one: on that, never on the words beside it. Else the card. */
  const seatNow = (): Element | null => {
    const card = o.home?.() ?? null;
    return card?.querySelector(PICTURE) ?? card;
  };

  const begin = (t: { x: number; y: number }, id: number): boolean => {
    const held = o.held();
    if (!held?.isConnected) return false;
    const rest = boxOf(held);
    const alone = held.querySelector<HTMLElement>(ALONE);
    const scrim = document.createElement("div");
    scrim.className = "pull-room";
    scrim.setAttribute("aria-hidden", "true");
    root.prepend(scrim);
    // In the frame, beside the pane the file is in: the boards' styles stop at a pane (`@scope … to (.main)`), and a
    // screen pictured inside one is drawn with none of them.
    const host = root.parentElement ?? root;
    const under = o.under?.() ?? null;
    let seat: HTMLElement | null = null;
    if (under) {
      under.el.classList.add("pull-under");
      under.el.setAttribute("aria-hidden", "true");
      under.el.setAttribute("inert", "");
      host.append(under.el);
      under.settle();
    }
    // The file is in the hand, not in its card as well: its place there is empty until it lands. Over the page itself (the
    // Deliverable Overlay) that is the page's own picture; a card or a row with none stays as it is.
    const s = seatNow();
    if (s instanceof HTMLElement && (under?.el.contains(s) || s.matches(PICTURE))) (seat = s).style.opacity = "0";
    root.dataset.pull = alone ? "alone" : "page";
    held.style.transformOrigin = "0 0";
    pull = {
      id, x0: t.x, y0: t.y, held, rest, alone, bars: [...held.querySelectorAll<HTMLElement>(BARS)], scrim, under: under?.el ?? null, seat, host,
      grab: { x: t.x, y: t.y }, from: { dx: 0, dy: 0 }, slack: { x: 0, y: 0, scale: 0, cover: 0, bars: 0 }, moved: 0,
      at: { x: 0, y: 0, scale: 1, cover: 1, bars: 1 }, armed: false, points: [], anims: [], turn: 0,
    };
    return true;
  };

  /** How far a finger at `x`, `y` has brought the file, wherever it was taken from. */
  const come = (p: Pull, x: number, y: number) => ({ dx: p.from.dx + x - p.grab.x, dy: p.from.dy + y - p.grab.y });
  const look = (p: Pull, dx: number, dy: number): Look => {
    const l = pulled(dx, dy, window.innerHeight);
    const k = Math.max(0, 1 - p.moved / CATCH_PX);
    const s = p.slack;
    return { x: l.x + s.x * k, y: l.y + s.y * k, scale: l.scale + s.scale * k, cover: l.cover + s.cover * k, bars: barsAt(l.scale) + s.bars * k };
  };
  const line = () => Math.min(AWAY_PX, window.innerHeight * AWAY_PART);

  /** Caught on its way home: it stops under the finger, and goes on from there as it stands, nothing in it jumping. */
  const caught = (p: Pull, t: Touch) => {
    const s = getComputedStyle(p.held);
    const [cx = 0, cy = 0] = s.translate === "none" ? [] : s.translate.split(" ").map(parseFloat);
    const scale = s.scale === "none" ? 1 : parseFloat(s.scale);
    const cover = Number(getComputedStyle(p.scrim).opacity);
    const bars = p.alone && p.bars[0] ? Number(getComputedStyle(p.bars[0]).opacity) : barsAt(scale);
    p.turn++;
    still(p);
    going = "";
    const x = cx - (p.x0 - p.rest.left) * (1 - scale);
    const y = cy - (p.y0 - p.rest.top) * (1 - scale);
    p.id = t.identifier;
    p.grab = { x: t.clientX, y: t.clientY };
    p.from = { dx: x, dy: Math.max(0, y) };
    p.moved = 0;
    p.points = [];
    const l = pulled(p.from.dx, p.from.dy, window.innerHeight);
    p.slack = { x: x - l.x, y: y - l.y, scale: scale - l.scale, cover: cover - l.cover, bars: bars - barsAt(l.scale) };
    p.at = { x, y, scale, cover, bars };
    p.armed = p.from.dy >= line();
    touch = { id: t.identifier, x: t.clientX, y: t.clientY };
    draw();
  };

  const animate = (p: Pull, to: { x: number; y: number; scale: number }, more: { clip?: [string, string]; fade?: boolean; bars: number; ms: number; ease: string }): Promise<void> => {
    if (frame) cancelAnimationFrame(frame), draw();
    const from = place(p);
    const how = { duration: more.ms, easing: more.ease, id: PULL_ID, fill: "forwards" as const };
    const all = [
      p.held.animate([{ translate: `${from.x}px ${from.y}px`, scale: String(p.at.scale) }, { translate: `${to.x}px ${to.y}px`, scale: String(to.scale) }], how),
      p.scrim.animate([{ opacity: p.at.cover }, { opacity: more.bars }], { ...how, easing: "linear", duration: more.ms * 0.7 }),
    ];
    if (more.clip) all.push(p.held.animate([{ clipPath: more.clip[0] }, { clipPath: more.clip[1] }], how));
    if (more.fade) {
      // Over its place in the card, which is empty until now. The same picture is there at once, under the last of this
      // one; words are not the same words, so the page's have all but gone before the card's can be read.
      const [stays, gone] = !p.seat ? [0.62, 1] : p.alone ? [0.8, 1] : [0.6, 0.84];
      all.push(p.held.animate([{ opacity: 1 }, { opacity: 1, offset: stays }, { opacity: 0, offset: gone }, ...(gone < 1 ? [{ opacity: 0 }] : [])], { ...how, easing: "linear" }));
      if (p.seat) all.push(p.seat.animate([{ opacity: 0 }, { opacity: 0, offset: 0.78 }, ...(p.alone ? [{ opacity: 1, offset: 0.8 }] : []), { opacity: 1 }], { ...how, easing: "linear" }));
    }
    // A quick flick lets go with its bars still there: gone, from what is left of them, before it is anywhere else.
    if (!more.bars && p.alone && p.at.bars > 0) for (const b of p.bars) all.push(b.animate([{ opacity: p.at.bars }, { opacity: 0 }], { ...how, easing: "linear", duration: 90 }));
    if (more.bars && p.alone) for (const b of p.bars) all.push(b.animate([{ opacity: p.at.bars }, { opacity: 1 }], { ...how, easing: "linear", duration: 160 }));
    p.anims = all;
    return Promise.all(all.map((a) => a.finished.catch(() => undefined))).then(() => {
      for (const a of all) a.cancel();
      if (p.anims === all) p.anims = [];
    });
  };

  /** Springs back to where it was. False when it did not come to rest there: caught again, or taken off. */
  const home = (p: Pull): Promise<boolean> => {
    going = "home";
    const turn = ++p.turn;
    return animate(p, { x: 0, y: 0, scale: 1 }, { bars: 1, ms: 340, ease: springEase(EASE_ARRIVE) }).then(() => {
      if (pull !== p || p.turn !== turn) return false;
      clean(p);
      return true;
    });
  };
  const steps = (): Promise<boolean> => (o.steps ? o.steps().catch(() => false) : Promise.resolve(true));
  /** Its close steps have something to do: it is home, whole and in sight, while they save or ask, and closed from there. */
  const ask = async (p: Pull, running?: Promise<boolean>): Promise<void> => {
    asking = true;
    try {
      const back = home(p);
      if (!running && !(await back)) return;
      if (!(await (running ?? steps()))) return;
      await back;
      if (!stopped) await o.leave(false);
    } catch {
      // It stays, as it stands.
    } finally {
      asking = false;
    }
  };

  /** `ran`: its close steps have run already (its own Back's). */
  const away = async (p: Pull, speed: number, ran = false) => {
    going = "away";
    p.turn++;
    if (!ran) {
      if (o.unsaved?.()) return ask(p);
      const running = steps();
      const said = await Promise.race([running, new Promise<null>((r) => setTimeout(r, STEPS_MS, null))]);
      if (pull !== p) return;
      if (said === false) return void home(p);
      if (said === null) return ask(p, running);
    }
    const seat = seatNow();
    const target = seat?.isConnected ? boxOf(seat) : null;
    const ms = Math.round(Math.max(210, 330 - Math.max(0, speed) * 60));
    const px = (v: number) => `${Math.round(v * 100) / 100}px`;
    if (target && inWindow(target)) {
      const w = p.rest.width;
      const h = p.rest.height;
      const shown = p.alone ? (() => {
        // Where it stands at rest in its frame, read back out of where the finger has it.
        if (frame) cancelAnimationFrame(frame), draw();
        const r = boxOf(p.alone!);
        const at = place(p);
        const s = p.at.scale;
        return { left: (r.left - p.rest.left - at.x) / s, top: (r.top - p.rest.top - at.y) / s, width: r.width / s, height: r.height / s };
      })() : { left: 0, top: 0, width: w, height: h };
      const to = landing(shown, { ...target, left: target.left - p.rest.left, top: target.top - p.rest.top }, !p.alone);
      const [t, r, b, l] = to.inset;
      const cut = (T: number, R: number, B: number, L: number, round: number) => `inset(${px(T)} ${px(w - R)} ${px(h - B)} ${px(L)} round ${px(round)})`;
      // From all that is seen of it: its bars while any are left, a page's shadow round it.
      const whole = !p.alone ? cut(-SHADOW_PX, w + SHADOW_PX, h + SHADOW_PX, -SHADOW_PX, 20) : p.at.bars > 0 ? cut(0, w, h, 0, 0) : cut(shown.top, shown.left + shown.width, shown.top + shown.height, shown.left, 0);
      // Its corners end as those of what it lands on.
      const corner = p.alone ? parseFloat(getComputedStyle(seat!).borderTopLeftRadius) || 0 : 12;
      await animate(p, to, { clip: [whole, cut(Math.max(t, p.alone ? shown.top : 0), r, b, l, corner / to.scale)], fade: true, bars: 0, ms, ease: EASE_NAV });
    } else {
      const at = place(p);
      await animate(p, { x: at.x, y: at.y + window.innerHeight * 0.5, scale: p.at.scale * 0.94 }, { fade: true, bars: 0, ms: Math.min(ms, 260), ease: "cubic-bezier(0.3, 0.3, 0.6, 1)" });
    }
    // Left another way meanwhile (a second Back, Android's, a swipe): it has gone already, and is never left twice.
    if (pull !== p) return;
    // Landed: what it covered is clear, and stays so until it is taken down.
    p.at.cover = 0;
    p.held.style.opacity = p.scrim.style.opacity = "0";
    p.seat?.style.removeProperty("opacity");
    let gone = false;
    try {
      gone = await o.leave(true);
    } catch {
      gone = false;
    }
    if (pull !== p) return;
    p.held.style.removeProperty("opacity");
    // The screen kept it (a guard of its own asks first): it is back, whole.
    if (!gone) return void home(p);
    clean(p);
  };

  const down = (e: TouchEvent) => {
    if (going === "away" || asking) return;
    if (e.touches.length !== 1) {
      touch = null;
      if (pull && !going) void home(pull);
      return;
    }
    const t = e.touches[0]!;
    const on = e.target instanceof Element ? e.target : null;
    // All it came down in, through open shadow roots: a video's controls are drawn in one, and `target` stops at its host.
    const path = e.composedPath().filter((n): n is Element => n instanceof Element);
    const mine = !!on && pulls() && root.contains(on) && !path.some((el) => el.matches(KEEPS)) && String(getSelection()?.type) !== "Range";
    if (pull) return void (mine && caught(pull, t));
    touch = mine && !scrolledIn(path, root) ? { id: t.identifier, x: t.clientX, y: t.clientY } : null;
  };
  const move = (e: TouchEvent) => {
    if (going || !touch) return;
    const t = [...e.touches].find((x) => x.identifier === touch!.id);
    if (!t) return;
    const dx = t.clientX - touch.x;
    const dy = t.clientY - touch.y;
    if (!pull) {
      if (Math.hypot(dx, dy) < SLOP_PX) return;
      // Down, and more down than across: else it is the page's, for the whole of this touch.
      if (dy <= 0 || dy < Math.abs(dx) * 1.15 || !e.cancelable) return void (touch = null);
      // From here on, so nothing jumps by the slop.
      touch.x = t.clientX;
      touch.y = t.clientY;
      if (!begin({ x: t.clientX, y: t.clientY }, t.identifier)) return void (touch = null);
    }
    if (e.cancelable) e.preventDefault();
    const p = pull!;
    p.moved = Math.max(p.moved, Math.hypot(t.clientX - p.grab.x, t.clientY - p.grab.y));
    const far = come(p, t.clientX, t.clientY);
    p.at = look(p, far.dx, far.dy);
    p.points.push([e.timeStamp, t.clientY]);
    while (p.points.length > 2 && e.timeStamp - p.points[0]![0] > SPEED_MS) p.points.shift();
    const armed = far.dy >= line();
    if (armed !== p.armed) hapticDetent();
    p.armed = armed;
    if (!frame) frame = requestAnimationFrame(draw);
  };
  const up = (e: TouchEvent) => {
    const p = pull;
    if (!p || going) return void (touch = null);
    if ([...e.touches].some((x) => x.identifier === p.id)) return;
    touch = null;
    const [a, b] = [p.points[0], p.points.at(-1)];
    // Held still before it was let go, it has no speed left.
    const speed = a && b && b[0] > a[0] && e.timeStamp - b[0] < 60 ? (b[1] - a[1]) / (b[0] - a[0]) : 0;
    // Caught and let go with no move of the finger, it goes on home.
    if (e.type === "touchend" && b && p.moved >= SLOP_PX && goesAway(come(p, 0, b[1]).dy, speed, window.innerHeight)) void away(p, speed);
    else void home(p);
  };
  const land = (): boolean => {
    if (going === "away") return true;
    if (asking || pull || !pulls() || !begin({ x: window.innerWidth / 2, y: window.innerHeight / 2 }, -1)) return false;
    const p = pull!;
    const seat = seatNow();
    if (!p.under || !seat || !inWindow(boxOf(seat))) {
      clean(p);
      return false;
    }
    void away(p, 0, true);
    return true;
  };
  root.addEventListener("touchstart", down, { passive: true });
  // From the start, never only once a finger is down (`shell/touchMoves.ts`): a pull begins only on a move it can refuse,
  // and with the page busy as the finger lands, the first ones after a listener added then are past refusing. On the
  // document, not the file: with the toasts' host open over the window (`kit/Toast.tsx`, open from the first toast on,
  // whether one shows or not) Chromium lets a finger's first moves go past a listener on the file under it. A finger
  // that came down anywhere else is nobody's here (`touch`), and the document has none once the file is closed.
  const moves = touchMoves(document, move, { late: false });
  root.addEventListener("touchend", up, { passive: true });
  root.addEventListener("touchcancel", up, { passive: true });
  const stop = () => {
    stopped = true;
    root.removeEventListener("touchstart", down);
    moves.stop();
    root.removeEventListener("touchend", up);
    root.removeEventListener("touchcancel", up);
    if (pull) clean(pull);
  };
  return Object.assign(stop, { land });
}
