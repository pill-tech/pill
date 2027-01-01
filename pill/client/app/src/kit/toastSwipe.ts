// A toast card's swipe (`Toast.tsx`): drag right or up to dismiss (left gives a little, down a little and never dismisses),
// on every screen and with every pointer (mouse, touch, pen). One at an ask's foot goes down, not up. Its own module,
// with what it moves and holds handed in, so it is run with no page (`test/toast-swipe.test.mjs`).
//
// Held, a card is a solid thing: it follows the finger whole and opaque, lifted over the stack (`data-dragging`,
// unified.css), so the words of the card under it never show through its own. It fades only once let go, on its way out.
// The line at an ask's foot has no card under it and, in the answer bar, no ground of its own: it fades as it goes.
//
// A touch's pointer is captured, from its `pointerdown`, by the element under the finger: often the card's words, not
// the card. Taking the capture to the card once the drag starts makes that child lose it, and its `lostpointercapture`
// bubbles up to the card: only the card's own lost capture (its target the card itself) ends the drag, so a swipe that
// starts on the words still dismisses (Step 3 QA, P2). Only the pointer that started the drag moves it.
//
// Before the drag starts no capture is taken, so a press's `pointerup` or `pointercancel` can land off the card (a mouse
// released elsewhere, a pen with no implicit capture, a touch whose captured node was swapped out): the window, in its
// capture phase, hears that pointer's release while it is tracked and ends the press there (Review 1 #17155, Minor-1/2).
// So any press keeps the card until it lifts, and a stale one never holds the card nor drags it from where it began.
// A mouse let go outside the browser still reaches the window (the OS keeps the press's capture on the frame); the
// release the page truly never hears is one lost to the window losing focus or the OS interrupting mid-press. That
// stale press ends on its next move over the card with no button down, or on the same pointer's next press anywhere,
// heard on the window in its capture phase too (Review 1 #17234, Minor-1): pressed off the card and dragged across it,
// it never drags from where the stale press began.

/** What the swipe reads of the card. */
export interface SwipeEl {
  addEventListener(type: string, fn: (e: PointerEvent) => void): void;
  setPointerCapture?(pointerId: number): void;
  dataset: DOMStringMap;
  style: { setProperty(name: string, value: string): void };
}

/** Where a press's release, or the same pointer's next press, is heard wherever it lands: the window, in its capture phase. */
export interface SwipeWin {
  addEventListener(type: string, fn: (e: PointerEvent) => void, capture: boolean): void;
  removeEventListener(type: string, fn: (e: PointerEvent) => void, capture: boolean): void;
}

/** What a swipe moves and holds, handed in by the stack. */
export interface SwipeDeps {
  /** Whether the toast is still up: one going takes no drag. */
  on(): boolean;
  /** Whether it stands at the page's foot: there the way off the screen is down, and it fades as it is dragged. */
  low?(): boolean;
  /** Holds every toast's time while a drag is under way, and lets go of it. */
  hold(): void;
  release(): void;
  /** Takes the toast down as the member did. */
  dismiss(): void;
  /** Puts the stack back in place. */
  layout(): void;
  /** The window, to hear a press's release, or its pointer's next press, off the card. */
  win: SwipeWin;
}

/** Wires the swipe on `el`. Says how to let go of a drag under way (the card gone mid-drag). */
export function wireSwipe(el: SwipeEl, d: SwipeDeps): () => void {
  let x0 = 0;
  let y0 = 0;
  let t0 = 0;
  let dx = 0;
  let dy = 0;
  let axis: "x" | "y" | null = null;
  /** The way off the screen, up or down: up (-1), or down (1) at the page's foot. */
  let out = -1;
  let tracking = false;
  let pointer: number | null = null;
  const RELEASES = ["pointerup", "pointercancel"] as const;
  // The tracked press's release, heard on the window before the card (or anything else) sees it. `end` is the card's
  // own: whichever hears it first ends the press, the other finds it no longer tracked.
  const released = (e: PointerEvent) => end(e);
  // The tracked pointer pressed again, anywhere: its last release never reached the page, so that press is over. Heard
  // before the card's own `pointerdown`, which then starts over on a press no longer tracked.
  const pressed = (e: PointerEvent) => {
    if (mine(e)) drop();
  };
  // While a press is tracked the window has these three listeners; once it is not, none (`untrack`).
  const track = (id: number) => {
    tracking = true;
    pointer = id;
    for (const t of RELEASES) d.win.addEventListener(t, released, true);
    d.win.addEventListener("pointerdown", pressed, true);
  };
  const untrack = () => {
    if (tracking) {
      for (const t of RELEASES) d.win.removeEventListener(t, released, true);
      d.win.removeEventListener("pointerdown", pressed, true);
    }
    tracking = false;
    pointer = null;
  };
  const mine = (e: PointerEvent) => tracking && (pointer === null || e.pointerId === pointer);
  el.addEventListener("pointerdown", (e) => {
    if ((e.pointerType === "mouse" && e.button !== 0) || !d.on()) return;
    if ((e.target as Element | null)?.closest?.("button, a, input, pre")) return;
    // A second pointer while one is pressed: the first keeps the card. Its release is heard wherever it lands, so a
    // press still tracked is one still down.
    if (tracking && e.pointerId !== pointer) return;
    // The same pointer pressed again (its release never reached the page): it starts over, any drag let go. In a page
    // the window's `pressed` has already let it go and this finds nothing tracked; it keeps the card's own handler whole.
    drop();
    track(e.pointerId);
    axis = null;
    dx = dy = 0;
    x0 = e.clientX;
    y0 = e.clientY;
    t0 = performance.now();
  });
  el.addEventListener("pointermove", (e) => {
    if (!mine(e)) return;
    // No button down: the press ended where the page never heard it (focus lost or the OS interrupting mid-press). It
    // ends here and never drags (m-a); a drag under way goes back in place. Only an explicit 0: the node fakes, which leave `buttons`
    // out, are taken as pressed. A browser's `new PointerEvent("pointermove", {...})` without `buttons` reports 0, so a
    // page test that drags a toast must pass `buttons: 1` (Review 1 #17155, n1).
    if (e.buttons === 0) {
      drop();
      return;
    }
    const mx = e.clientX - x0;
    const my = e.clientY - y0;
    if (!axis) {
      if (Math.abs(mx) < 6 && Math.abs(my) < 6) return;
      out = d.low?.() ? 1 : -1;
      // Up (mostly up) swipes it up on every screen, down at the foot; sideways, right; mostly the other way is no drag of the card's.
      axis = my * out > 0 && Math.abs(my) > Math.abs(mx) ? "y" : Math.abs(mx) >= Math.abs(my) ? "x" : null;
      if (!axis) {
        untrack();
        return;
      }
      // A pointer the browser let go of between two moves cannot be captured, and says so by throwing: the drag goes on.
      try {
        el.setPointerCapture?.(e.pointerId);
      } catch {
        /* Followed by the window's own events all the same. */
      }
      el.dataset.dragging = "1";
      d.hold();
    }
    if (axis === "x") {
      dx = mx < 0 ? mx * 0.22 : mx;
      el.style.setProperty("--u-toast-dx", `${dx}px`);
      if (out > 0) el.style.setProperty("--u-toast-o", Math.max(0.2, 1 - Math.max(0, dx) / 220).toFixed(3));
    } else {
      dy = my * out > 0 ? my : my * 0.2;
      el.style.setProperty("--u-toast-dy", `${dy}px`);
      if (out > 0) el.style.setProperty("--u-toast-o", Math.max(0.2, 1 - Math.max(0, dy) / 120).toFixed(3));
    }
  });
  const end = (e: PointerEvent) => {
    if (!mine(e)) return;
    untrack();
    if (!axis) return;
    const dt = Math.max(1, performance.now() - t0);
    delete el.dataset.dragging;
    d.release();
    if (axis === "x" && (dx > 76 || dx / dt > 0.45)) {
      el.style.setProperty("--u-toast-exit-x", `${Math.max(140, dx + 80)}px`);
      el.style.setProperty("--u-toast-exit-y", "0px");
      d.dismiss();
    } else if (axis === "y" && (dy * out > 32 || (dy * out) / dt > 0.35)) {
      // 32px is enough: the stack sits a few dozen pixels under the screen's top, so a finger or a mouse has only
      // that much room above it.
      el.style.setProperty("--u-toast-exit-x", "0px");
      // On from where the finger left it, never back: at least 64px, 48px past a long drag.
      el.style.setProperty("--u-toast-exit-y", `${out * Math.max(64, Math.round(dy * out + 48))}px`);
      d.dismiss();
    } else {
      el.style.setProperty("--u-toast-dx", "0px");
      el.style.setProperty("--u-toast-dy", "0px");
      d.layout();
    }
  };
  el.addEventListener("pointerup", end);
  el.addEventListener("pointercancel", end);
  // The capture lost (the card taken down mid-drag, the window left), or the card gone: the drag's hold goes with it
  // (Review 1, P2-4b).
  const drop = () => {
    if (!tracking) return;
    untrack();
    if (!axis) return;
    delete el.dataset.dragging;
    el.style.setProperty("--u-toast-dx", "0px");
    el.style.setProperty("--u-toast-dy", "0px");
    d.release();
    d.layout();
  };
  // The card's own lost capture alone: a child's (the words the finger first touched, giving the capture up to the
  // card as the drag starts) bubbles here too, and must not end the drag.
  el.addEventListener("lostpointercapture", (e) => {
    if ((e.target as unknown) === el && mine(e)) drop();
  });
  return drop;
}
