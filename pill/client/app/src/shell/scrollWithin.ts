// Bringing a part into view inside the pane it scrolls in, and nowhere else. `scrollIntoView` scrolls every box
// around the part that can scroll, `overflow: hidden` ones too: the settings window's panel and the app's frame,
// which are never meant to move. Scrolled by script, the frame slid the whole window (and the screen under it) up
// and out of place. Here only the nearest pane that scrolls by design (`overflow-y: auto | scroll`: the settings
// window's `.db`, a page's `.main`) moves, and only as far as it can.

/** The page and the app's frame: never scrolled, and never looked past for a pane. The sign-in gate (`.scr.gate`), a
 * screen that scrolls by design, is no frame. */
const FRAME = "html, body, .scr.app";

/**
 * The nearest box around `el` that scrolls up and down by design and has more to show than fits, short of the app's
 * frame; null when there is none. A box that scrolls only sideways, or holds no more than it shows, is passed over.
 */
export function scrollPane(el: Element): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    if (p.matches(FRAME)) return null;
    const y = getComputedStyle(p).overflowY;
    if ((y === "auto" || y === "scroll") && p.scrollHeight > p.clientHeight) return p;
  }
  return null;
}

export interface ScrollWithinOptions {
  /** Where the part lands: its top at the pane's top (less `margin`), or its middle at the pane's middle. */
  block?: "start" | "center";
  /** Room kept above the part when it lands at the top, in pixels. */
  margin?: number;
}

/**
 * Scrolls the pane `el` sits in so `el` shows, by how far it is from where it should be: the pane only, clamped to
 * how far the pane goes. False when `el` sits in no pane (nothing moves).
 */
export function scrollWithin(el: Element, opts: ScrollWithinOptions = {}): boolean {
  const pane = scrollPane(el);
  if (!pane) return false;
  const box = pane.getBoundingClientRect();
  const at = el.getBoundingClientRect();
  // The pane's view starts inside its border.
  const top = box.top + pane.clientTop;
  // A part taller than the pane lands at its top, never with its start scrolled past.
  const center = opts.block === "center" && at.height < pane.clientHeight;
  const delta = center ? at.top - top - (pane.clientHeight - at.height) / 2 : at.top - top - (opts.margin ?? 0);
  const most = Math.max(0, pane.scrollHeight - pane.clientHeight);
  const to = Math.round(Math.min(most, Math.max(0, pane.scrollTop + delta)));
  if (to !== pane.scrollTop) pane.scrollTo({ top: to, behavior: "auto" });
  return true;
}

/**
 * A foot pinned over a pane's last rows (an ask's answer bar, a flow's actions, a sheet's buttons, Places' drawer's
 * actions, a deliverable's answers or Steer bar and its pages, Review's foot, Dismiss's two buttons): never a field's place.
 */
const PINNED_FOOT = ".akb, .u-phone-foot, .u-sheet-f, .pdr > .pdf, .dlv-foot, .dlv-bottom, .rvft, .akd-ph .akd-b";

export interface FieldVisibleOptions {
  /** Room kept clear around the field, in pixels. */
  margin?: number;
  /** What of the window can be seen, top and foot (the visual viewport above the keyboard), in the page's own terms. */
  viewTop?: number;
  viewBottom?: number;
  /**
   * How long the pane takes to get there, in ms, eased as the keyboard's slide is: the field rises with the keys. 0 (or
   * left out): at once.
   */
  duration?: number;
}

/** The keyboard's own curve (shell/viewport.ts `SLIDE_EASE`): `cubic-bezier(0.38, 0.7, 0.125, 1)`. */
const EASE = [0.38, 0.7, 0.125, 1] as const;

/** `cubic-bezier(x1, y1, x2, y2)` at `x` (0..1): the curve's `t` for `x` found by Newton's method, bisection as the fallback. */
export function bezier(x: number, [x1, y1, x2, y2]: readonly [number, number, number, number] = EASE): number {
  if (x <= 0) return 0;
  if (x >= 1) return 1;
  const at = (a: number, b: number, t: number) => ((1 - 3 * b + 3 * a) * t + (3 * b - 6 * a)) * t * t + 3 * a * t;
  const slope = (a: number, b: number, t: number) => 3 * (1 - 3 * b + 3 * a) * t * t + 2 * (3 * b - 6 * a) * t + 3 * a;
  let t = x;
  for (let i = 0; i < 8; i++) {
    const d = at(x1, x2, t) - x;
    if (Math.abs(d) < 1e-6) return at(y1, y2, t);
    const s = slope(x1, x2, t);
    if (Math.abs(s) < 1e-6) break;
    t -= d / s;
  }
  let lo = 0;
  let hi = 1;
  t = x;
  for (let i = 0; i < 30; i++) {
    const v = at(x1, x2, t);
    if (Math.abs(v - x) < 1e-6) break;
    if (v < x) lo = t;
    else hi = t;
    t = (lo + hi) / 2;
  }
  return at(y1, y2, t);
}

/** The one eased scroll under way (a new one, or a finger on its pane, stops it where it is). */
let tween: { frame: number; stop: AbortController } | null = null;

/** Any eased scroll of a field's pane stopped where it is. */
export function cancelFieldScroll(): void {
  if (!tween) return;
  if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(tween.frame);
  tween.stop.abort();
  tween = null;
}

/** `pane` scrolled to `to`: at once, or eased over `ms`, a finger or a wheel on it taking it over at once. */
function scrollPaneTo(pane: HTMLElement, to: number, ms: number): void {
  cancelFieldScroll();
  if (!(ms > 0) || typeof requestAnimationFrame !== "function") {
    pane.scrollTo({ top: to, behavior: "auto" });
    return;
  }
  const from = pane.scrollTop;
  const stop = new AbortController();
  const mine: { frame: number; stop: AbortController } = { frame: 0, stop };
  tween = mine;
  for (const type of ["pointerdown", "touchstart", "wheel"]) pane.addEventListener(type, () => mine === tween && cancelFieldScroll(), { passive: true, signal: stop.signal });
  let start = -1;
  const step = (now: number) => {
    if (tween !== mine) return;
    if (start < 0) start = now;
    const k = Math.min(1, (now - start) / ms);
    pane.scrollTop = Math.round(from + (to - from) * bezier(k));
    if (k < 1) mine.frame = requestAnimationFrame(step);
    else {
      stop.abort();
      tween = null;
    }
  };
  mine.frame = requestAnimationFrame(step);
}

/** The caret's box in an editor that has the focus, when the selection is in `el` and the browser draws it. */
function caretIn(el: Element): DOMRect | null {
  const sel = typeof document.getSelection === "function" ? document.getSelection() : null;
  if (!sel || !sel.rangeCount) return null;
  const range = sel.getRangeAt(0);
  if (!el.contains(range.endContainer)) return null;
  const r = range.getBoundingClientRect();
  return r.height > 0 || r.top !== 0 ? r : null;
}

/**
 * Scrolls the pane a focused field sits in so the field shows above the keyboard and any foot pinned over the pane,
 * `margin` clear of both (spec #18443 3.2): the pane only (`scrollPane`, never `scrollIntoView`), and only when the field
 * is outside what can be seen. A field taller than what can be seen is left where it is while any of it shows (a long
 * draft being written): an editor has its caret brought into sight if it is not; one wholly out of sight lands with its
 * top in view. False when nothing moved.
 */
export function ensureFieldVisible(el: Element, opts: FieldVisibleOptions = {}): boolean {
  const pane = scrollPane(el);
  if (!pane) return false;
  const margin = opts.margin ?? 16;
  const box = pane.getBoundingClientRect();
  let top = Math.max(box.top + pane.clientTop, opts.viewTop ?? -Infinity);
  let bottom = Math.min(box.top + pane.clientTop + pane.clientHeight, opts.viewBottom ?? Infinity);
  // A field in an ask's answer bar shows with the bar round it (its Send under it), when the bar fits.
  const bar = el.closest?.(".akb");
  const barBox = bar?.getBoundingClientRect();
  let at = barBox && barBox.height + 2 * margin <= bottom - top ? barBox : el.getBoundingClientRect();
  // A foot pinned over the lower half of what can be seen (not one the field is in) takes its height off it: one over
  // this pane, never one beside it (an ask's answer bar in the main pane, for a row of the sidebar).
  const half = (top + bottom) / 2;
  for (const f of document.querySelectorAll(PINNED_FOOT)) {
    if (f.contains(el) || (bar && f === bar) || f.closest?.("[data-parked]")) continue;
    const r = f.getBoundingClientRect();
    if (r.right <= box.left || r.left >= box.right) continue;
    if (r.height > 0 && r.top > half && r.top < bottom && r.bottom > top) bottom = r.top;
  }
  // A field at fault shows with its sentence under it, when both fit in what is left (on a phone on its side, the field alone).
  const whole = bar ? undefined : el.closest?.(".u-field[data-state='error']")?.getBoundingClientRect();
  if (whole && whole.height + 2 * margin <= bottom - top) at = whole;
  const shows = at.bottom > top && at.top < bottom;
  top += margin;
  bottom -= margin;
  if (bottom <= top) return false;
  let delta = 0;
  if (at.height > bottom - top) {
    if (!shows) delta = at.top - top;
    else {
      // Partly in sight: an editor's caret is what must show; a tall textarea is left as it is.
      const caret = (el as HTMLElement).isContentEditable ? caretIn(el) : null;
      if (!caret) return false;
      if (caret.bottom > bottom) delta = caret.bottom - bottom;
      else if (caret.top < top) delta = caret.top - top;
    }
  } else if (at.top < top) delta = at.top - top;
  else if (at.bottom > bottom) delta = at.bottom - bottom;
  if (Math.abs(delta) < 1) return false;
  const most = Math.max(0, pane.scrollHeight - pane.clientHeight);
  const to = Math.round(Math.min(most, Math.max(0, pane.scrollTop + delta)));
  if (to === pane.scrollTop) return false;
  scrollPaneTo(pane, to, opts.duration ?? 0);
  return true;
}
