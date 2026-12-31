// A press while a file is carried between its places (`morph.ts`). The browser hit-tests nothing a view transition holds,
// and it holds the whole page: a mouse or a finger comes down on `<html>`, whatever `pointer-events` the pictures over the
// page are given. So the press ends the move there and then, the page under it is where it will rest, and the press goes
// to what is under it, as if it had come down there.
//
// What follows it is the browser's own, but for a mouse's `mousedown` and `click`, which it had settled on `<html>`: those
// are handed on too. A finger's, it settles as the finger lifts, so a tap is right by itself. A finger's drag begun in that
// moment is not taken, and the next one is: its touch events stay with `<html>`, and so does what the browser may do with
// it (`touch-action`), so Chromium makes a pan of it within a move or two and ends its pointer (`pointercancel`).

/** The innermost element drawn at a point, in open shadow roots too (a video's own controls). */
function under(x: number, y: number): Element | null {
  let el = document.elementFromPoint(x, y);
  for (;;) {
    const deeper = el?.shadowRoot?.elementFromPoint(x, y);
    if (!deeper || deeper === el) return el;
    el = deeper;
  }
}

/** `el` and all it is in, out through shadow roots. */
function around(el: Node): Node[] {
  const out: Node[] = [];
  for (let n: Node | null = el; n; n = n.parentNode ?? (n instanceof ShadowRoot ? n.host : null)) out.push(n);
  return out;
}

/** Whether a mouse on `el` is on a control that is off: the browser sends it neither `mousedown` nor `click`. */
const off = (el: EventTarget): boolean => el instanceof Element && !!el.closest(":is(button, input, select, textarea):disabled");

/** A box typed in that is no field (the composer's): it takes focus with no `tabindex`, and what is inside it does not. */
const typedIn = (el: HTMLElement): boolean => el.isContentEditable && !el.parentElement?.isContentEditable;

/** Focus as a mouse's press gives it: to the nearest thing that takes it, else away from what had it. */
function focusFrom(el: Element, e: MouseEvent): void {
  const to = around(el).find((n): n is HTMLElement => n instanceof HTMLElement && (n.tabIndex >= 0 || n.hasAttribute("tabindex") || typedIn(n)));
  if (!to) {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    return;
  }
  to.focus({ preventScroll: true });
  if (e.button === 0 && typedIn(to)) caretTo(to, e.clientX, e.clientY);
}

/** The caret in `box` where it was pressed: focus alone leaves it at the start, or where it last was. */
function caretTo(box: HTMLElement, x: number, y: number): void {
  const d = document as Document & {
    caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
    caretRangeFromPoint?: (x: number, y: number) => Range | null;
  };
  const p = d.caretPositionFromPoint?.(x, y);
  const r = p ? null : d.caretRangeFromPoint?.(x, y);
  const node = p?.offsetNode ?? r?.startContainer;
  if (node && box.contains(node)) document.getSelection()?.collapse(node, p?.offset ?? r?.startOffset ?? 0);
}

/** Hands a press that comes while the page is held to what is under it, once `end` has let the page go. Returns what stops it. */
export function pressThrough(end: () => void): () => void {
  const root = document.documentElement;
  const heard = new AbortController();
  const down = (e: PointerEvent): void => {
    if (!e.isTrusted || e.target !== root) return;
    heard.abort();
    end();
    const to = under(e.clientX, e.clientY);
    if (!to || to === root) return;
    e.stopImmediatePropagation();
    // A finger's pointer stays with what it came down on.
    if (e.pointerType !== "mouse") {
      try {
        to.setPointerCapture(e.pointerId);
      } catch {
        // Lifted already.
      }
    }
    follow(to, root);
    if (!to.dispatchEvent(new PointerEvent("pointerdown", e))) e.preventDefault();
  };
  window.addEventListener("pointerdown", down, { capture: true, signal: heard.signal });
  return () => heard.abort();
}

/** The rest of a mouse's press that came down on `to`, until its click or the next press. */
function follow(to: Element, root: Element): void {
  const press = new AbortController();
  const at = { capture: true, signal: press.signal };
  /** Where it was let go: innermost first. */
  let up: EventTarget[] = [];
  window.addEventListener("pointerdown", (e) => e.isTrusted && press.abort(), at);
  window.addEventListener("pointercancel", () => press.abort(), at);
  window.addEventListener(
    "mousedown",
    (e) => {
      if (!e.isTrusted || e.target !== root) return;
      e.stopImmediatePropagation();
      // The browser's own answer to it would be for `<html>`: focus taken from everything.
      e.preventDefault();
      if (!off(to) && to.dispatchEvent(new MouseEvent("mousedown", e)) && to.isConnected) focusFrom(to, e);
    },
    at,
  );
  // Its `pointerup`: a control that cancels `pointerdown` (a chip in the composer) is sent no `mouseup`, and a click all the same.
  window.addEventListener("pointerup", (e) => e.isTrusted && (up = e.composedPath()), at);
  window.addEventListener(
    "click",
    (e) => {
      if (!e.isTrusted) return;
      press.abort();
      if (e.target !== root) return;
      e.stopImmediatePropagation();
      // A click is on the innermost element it both came down and was let go on: slid off a button, none is on it.
      const line = new Set<EventTarget>(to.isConnected ? around(to) : []);
      const on = up.find((n) => line.has(n));
      if (on && on !== root && !off(on) && !on.dispatchEvent(new PointerEvent("click", e))) e.preventDefault();
    },
    at,
  );
}
