// The place an ask was read at when it was answered. An answer goes at once and the screen moves on (another ask, the
// list), so an ask the hub refuses is drawn afresh, which alone would start it at its top: screens away, on a long one,
// from why it was refused and from the button to press again. The page comes back to where it was read, the reason and
// the button on screen with it, and holds there while it is still being drawn. An access request, which never leaves
// the screen, keeps its place the same way.

import { pageFocus } from "../thread/parked";

/** Which button sent an answer: a verdict of its own, or the one that sends what was picked. Drawn on it as `data-answers`. */
export type AnswerButton = "yes" | "no" | "always" | "send";

/** Where an ask's page was read as its answer went, and the button that sent it. */
export type Place = { readonly top: number; readonly button: AnswerButton };

/**
 * Whether the page's focus is nowhere the member put it: on nothing, in a pane out of sight that has yet to let go of it
 * (the ask this one comes back over), or on the title the screen itself gave it to as it opened (the list's, after the
 * last ask). A title takes no key of its own, so one pressed there would be the ask's: a yes, where a no was refused.
 */
function focusNowhere(): boolean {
  const on = pageFocus();
  return !on || on === document.body || !!on.closest("[inert]") || on.matches('h1[tabindex="-1"]');
}

/** What the member does to the page: from then on it is theirs to move. */
const BY_HAND = ["wheel", "touchstart", "touchmove", "pointerdown", "keydown"] as const;

/**
 * `pane` as an answer goes from it by `button`: where it is read, followed for as long as the member moves it while the
 * answer is on its way (`top`), until `stop`. A page moved by its own redrawing is not followed: drawn as answered it is
 * shorter, which alone leaves it at its new end.
 */
export function placeOf(pane: HTMLElement | undefined, button: AnswerButton): Place & { stop: () => void } {
  let top = pane?.scrollTop ?? 0;
  const off = new AbortController();
  if (pane) {
    let hand = false;
    const tall = pane.scrollHeight;
    const byHand = () => void (hand = true);
    for (const type of BY_HAND) window.addEventListener(type, byHand, { capture: true, passive: true, signal: off.signal });
    const moved = () => {
      const cut = pane.scrollHeight < tall && pane.scrollTop >= pane.scrollHeight - pane.clientHeight - 1;
      if (hand && pane.isConnected && !cut) top = pane.scrollTop;
    };
    pane.addEventListener("scroll", moved, { passive: true, signal: off.signal });
  }
  return {
    get top() {
      return top;
    },
    button,
    stop: () => off.abort(),
  };
}

/** How long an ask on its way back has to be drawn: opened later than that, it is opened as any other. */
const BACK_MS = 5000;
/** The ask being brought back, until its page is drawn (`AskView.tsx`). One at most: each opens in the last one's place. */
let coming: { ask: string; place: Place; at: number } | null = null;

/** `ask` is on its way back to the screen, to be drawn as it was at `place`. */
export const comesBackAt = (ask: string, { top, button }: Place): void => void (coming = { ask, place: { top, button }, at: performance.now() });

/** Where `ask` was read, for its page as it is drawn: once, null for one opened any other way. */
export function cameBackAt(ask: string): Place | null {
  if (coming?.ask !== ask) return null;
  const { place, at } = coming;
  coming = null;
  return performance.now() - at < BACK_MS ? place : null;
}

/** How long a page is held as what it brings (its files, pictures and pages) is drawn. */
const HOLD_MS = 1500;
/** Why the answer was not taken, and what answers it again: the bar where that says it, else the question that does. */
function reasonIn(pane: HTMLElement): { why: HTMLElement; bar: HTMLElement | null } | null {
  const bar = pane.querySelector<HTMLElement>(".akv-a > .akb");
  const why = bar?.querySelector("[role=alert]") ? bar : pane.querySelector<HTMLElement>(".akv-b .ask-err");
  return why ? { why, bar } : null;
}

/** Scrolls `pane`, and nothing around it, no further than brings the reason whole on screen: under its header, over its bar. */
function show(pane: HTMLElement, { why, bar }: { why: HTMLElement; bar: HTMLElement | null }): void {
  const p = pane.getBoundingClientRect();
  const r = why.getBoundingClientRect();
  const head = pane.querySelector(":scope > :is(header, .akv-nav)")?.getBoundingClientRect().bottom ?? p.top;
  const top = Math.max(p.top, head);
  const foot = bar && bar !== why ? Math.min(p.bottom, bar.getBoundingClientRect().top) : p.bottom;
  // One taller than the room there is lands at its start.
  if (r.bottom > foot + 1) pane.scrollTop += Math.ceil(Math.min(r.bottom - foot, r.top - top));
  else if (r.top < top - 1) pane.scrollTop -= Math.ceil(top - r.top);
}

/**
 * Keeps `pane`, an ask's page, at `top` with the refusal on screen, until the member moves it or it has had time to be
 * drawn. The focus goes back to the button that was pressed only where it is nowhere: that button left the page with its
 * focus, or was held back while the answer was on its way. Never to another: the key that sent a no, pressed again, would
 * send a yes. Where the one pressed is not drawn, the title has it. Says how to stop.
 */
export function keepPlace(pane: HTMLElement, { top, button }: Place): () => void {
  const hand = new AbortController();
  const drawn = new ResizeObserver(() => put());
  const stop = (): void => {
    drawn.disconnect();
    hand.abort();
    clearTimeout(timer);
  };
  const timer = setTimeout(() => {
    // A button held back all this while has its turn now.
    refocus(reasonIn(pane)?.bar ?? null);
    stop();
  }, HOLD_MS);
  const refocus = (bar: HTMLElement | null): void => {
    if (!focusNowhere()) return;
    const again = bar?.querySelector<HTMLButtonElement>(`[data-answers="${button}"]`);
    // Still held back: looked at again as the page is drawn, and at the end.
    if (again?.disabled) return;
    (again ?? pane.querySelector<HTMLElement>(".akv-t"))?.focus({ preventScroll: true });
  };
  const put = (): void => {
    if (!pane.isConnected) return stop();
    if (Math.abs(pane.scrollTop - top) > 1) pane.scrollTop = top;
    const at = reasonIn(pane);
    if (!at) return;
    show(pane, at);
    refocus(at.bar);
  };
  for (const type of BY_HAND) window.addEventListener(type, stop, { capture: true, passive: true, signal: hand.signal });
  drawn.observe(pane);
  for (const part of pane.children) drawn.observe(part);
  put();
  return stop;
}
